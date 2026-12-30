use crate::agent::Config;
use std::fs;
use std::collections::VecDeque;
use std::io::{Read, Write};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

// Raw libc kill(2) so a timed-out or cancelled command can be torn down as a
// whole process group (bash + its children), not just the bash process itself.
extern "C" {
    fn kill(pid: i32, sig: i32) -> i32;
}
const SIGKILL: i32 = 9;
const STREAM_CHUNK_CAP: usize = 4096;
const LIVE_QUEUE_CAP: usize = 8;
const MAX_CAPTURE_BYTES: usize = 64 * 1024;
const LOGIN_PATH_CAPTURE_BYTES: usize = 16 * 1024;
static SPILL_SEQ: AtomicU64 = AtomicU64::new(1);

/// Drain the login-shell probe while retaining only a small prefix.
fn spawn_reader<R: Read + Send + 'static>(
    mut pipe: R,
    live_tx: Option<SyncSender<String>>,
) -> (Arc<Mutex<Vec<u8>>>, mpsc::Receiver<()>) {
    let buf = Arc::new(Mutex::new(Vec::new()));
    let b = buf.clone();
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let mut chunk = [0u8; 8192];
        loop {
            match pipe.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => {
                    if let Ok(mut g) = b.lock() {
                        let remaining = LOGIN_PATH_CAPTURE_BYTES.saturating_sub(g.len());
                        g.extend_from_slice(&chunk[..n.min(remaining)]);
                    }
                    if let Some(ref ltx) = live_tx {
                        let text = String::from_utf8_lossy(&chunk[..n]).into_owned();
                        let _ = ltx.try_send(text);
                    }
                }
                Err(_) => break,
            }
        }
        let _ = tx.send(());
    });
    (buf, rx)
}

const DEFAULT_MAX_SPILL_BYTES: usize = 64 * 1024 * 1024;

fn max_spill_bytes() -> usize {
    std::env::var("FOLK_MAX_SPILL_MIB")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .map(|mib| mib.clamp(1, 512) * 1024 * 1024)
        .unwrap_or(DEFAULT_MAX_SPILL_BYTES)
}

fn utf8_floor_boundary(bytes: &[u8]) -> usize {
    let mut end = bytes.len();
    let back = end.min(4);
    for _ in 0..back {
        if std::str::from_utf8(&bytes[..end]).is_ok() {
            return end;
        }
        end -= 1;
    }
    bytes.len()
}

fn utf8_ceil_boundary(bytes: &[u8]) -> usize {
    let mut start = 0usize;
    let max_skip = bytes.len().min(4);
    while start < max_skip && (bytes[start] & 0b1100_0000) == 0b1000_0000 {
        start += 1;
    }
    start
}

struct BoundedOutput {
    head: Vec<u8>,
    tail: VecDeque<u8>,
    total: usize,
    limit: usize,
    spill_quota: usize,
    spill_written: usize,
    target_path: Option<PathBuf>,
    temp_path: Option<PathBuf>,
    spill: Option<fs::File>,
    spill_failed: bool,
}

impl BoundedOutput {
    fn new(limit: usize, spill_path: Option<PathBuf>) -> Self {
        Self {
            head: Vec::new(),
            tail: VecDeque::new(),
            total: 0,
            limit: limit.max(1024),
            spill_quota: max_spill_bytes(),
            spill_written: 0,
            target_path: spill_path,
            temp_path: None,
            spill: None,
            spill_failed: false,
        }
    }

    fn abort_spill(&mut self) {
        self.spill_failed = true;
        self.spill = None;
        if let Some(path) = self.temp_path.take() {
            let _ = fs::remove_file(path);
        }
    }

    fn push(&mut self, bytes: &[u8]) {
        let next_total = self.total.saturating_add(bytes.len());
        if self.spill.is_none() && !self.spill_failed && next_total > self.limit {
            let overflow_at = self.limit.saturating_sub(self.head.len()).min(bytes.len());
            self.head.extend_from_slice(&bytes[..overflow_at]);
            if let Some(path) = &self.target_path {
                let first_total = self.head.len().saturating_add(bytes.len() - overflow_at);
                if first_total > self.spill_quota {
                    self.spill_failed = true;
                } else {
                    if let Some(parent) = path.parent() {
                        let _ = fs::create_dir_all(parent);
                    }
                    let seq = SPILL_SEQ.fetch_add(1, Ordering::Relaxed);
                    let tmp =
                        path.with_extension(format!("folk-{}-{seq}.tmp", std::process::id()));
                    match fs::File::create(&tmp) {
                        Ok(mut file) => {
                            if file.write_all(&self.head).is_ok()
                                && file.write_all(&bytes[overflow_at..]).is_ok()
                            {
                                self.temp_path = Some(tmp);
                                self.spill = Some(file);
                                self.spill_written = first_total;
                            } else {
                                let _ = fs::remove_file(tmp);
                                self.spill_failed = true;
                            }
                        }
                        Err(_) => self.spill_failed = true,
                    }
                }
            } else {
                self.spill_failed = true;
            }
            self.head.truncate(self.limit / 2);
        } else if self.spill.is_some() {
            if self.spill_written.saturating_add(bytes.len()) > self.spill_quota {
                self.abort_spill();
            } else if self
                .spill
                .as_mut()
                .is_some_and(|file| file.write_all(bytes).is_err())
            {
                self.abort_spill();
            } else {
                self.spill_written = self.spill_written.saturating_add(bytes.len());
            }
        } else if self.total <= self.limit && self.head.len() < self.limit {
            let take = (self.limit - self.head.len()).min(bytes.len());
            self.head.extend_from_slice(&bytes[..take]);
        }

        let tail_limit = self.limit / 2;
        self.tail.extend(bytes.iter().copied());
        while self.tail.len() > tail_limit {
            self.tail.pop_front();
        }
        self.total = next_total;
    }

    fn displayed_bytes(&self) -> Vec<u8> {
        if self.total <= self.limit {
            return self.head.clone();
        }
        let head_end = utf8_floor_boundary(&self.head);
        let tail_vec: Vec<u8> = self.tail.iter().copied().collect();
        let tail_start = utf8_ceil_boundary(&tail_vec);
        let mut out = Vec::with_capacity(head_end + tail_vec.len().saturating_sub(tail_start) + 64);
        out.extend_from_slice(&self.head[..head_end]);
        out.extend_from_slice(b"\n... [tool output truncated in memory] ...\n");
        out.extend_from_slice(&tail_vec[tail_start..]);
        out
    }

    fn full_bytes(&self) -> Option<Vec<u8>> {
        (self.total <= self.limit).then(|| self.head.clone())
    }

    fn spilled_path(&self) -> Option<&Path> {
        self.temp_path
            .as_deref()
            .filter(|_| !self.spill_failed && self.total > self.limit)
    }
}

impl Drop for BoundedOutput {
    fn drop(&mut self) {
        self.spill = None;
        if let Some(path) = self.temp_path.take() {
            let _ = fs::remove_file(path);
        }
    }
}

struct CaptureSnapshot {
    display: Vec<u8>,
    full: Option<Vec<u8>>,
    spill: Option<PathBuf>,
    had_output: bool,
}

fn capture_snapshot(capture: &Arc<Mutex<BoundedOutput>>, complete: bool) -> CaptureSnapshot {
    let Ok(mut capture) = capture.lock() else {
        return CaptureSnapshot {
            display: Vec::new(),
            full: Some(Vec::new()),
            spill: None,
            had_output: false,
        };
    };
    let display = capture.displayed_bytes();
    let full = capture.full_bytes();
    let had_output = capture.total > 0;
    let spill = if complete {
        capture
            .spilled_path()
            .map(Path::to_path_buf)
            .and_then(|_| capture.temp_path.take())
    } else {
        if let Some(path) = capture.temp_path.take() {
            let _ = fs::remove_file(path);
        }
        None
    };
    if capture.spill_failed {
        if let Some(path) = capture.temp_path.take() {
            let _ = fs::remove_file(path);
        }
    }
    CaptureSnapshot {
        display,
        full,
        spill,
        had_output,
    }
}

fn cleanup_snapshot_spill(capture: Option<&CaptureSnapshot>) {
    if let Some(path) = capture.and_then(|s| s.spill.as_ref()) {
        let _ = fs::remove_file(path);
    }
}

fn write_capture_section(
    file: &mut fs::File,
    label: &str,
    capture: Option<&CaptureSnapshot>,
) -> std::io::Result<()> {
    writeln!(file, "[{label}]")?;
    if let Some(capture) = capture {
        if let Some(path) = &capture.spill {
            let mut source = fs::File::open(path)?;
            std::io::copy(&mut source, file)?;
        } else if let Some(full) = &capture.full {
            file.write_all(full)?;
        } else {
            return Err(std::io::Error::new(
                std::io::ErrorKind::Other,
                "complete output was not retained",
            ));
        }
    }
    Ok(())
}

fn write_full_spill(
    path: &Path,
    status: &str,
    stdout: Option<&CaptureSnapshot>,
    stderr: Option<&CaptureSnapshot>,
) -> bool {
    let stdout_complete = stdout.map_or(true, |s| s.full.is_some() || s.spill.is_some());
    let stderr_complete = stderr.map_or(true, |s| !s.had_output || s.full.is_some() || s.spill.is_some());
    if !stdout_complete || !stderr_complete {
        cleanup_snapshot_spill(stdout);
        cleanup_snapshot_spill(stderr);
        return false;
    }
    let seq = SPILL_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = path.with_extension(format!("folk-{}-{seq}.tmp", std::process::id()));
    if let Some(parent) = path.parent() {
        if fs::create_dir_all(parent).is_err() {
            cleanup_snapshot_spill(stdout);
            cleanup_snapshot_spill(stderr);
            return false;
        }
    }
    let result = (|| {
        let mut file = fs::File::create(&tmp)?;
        writeln!(file, "{status}")?;
        write_capture_section(&mut file, "stdout", stdout)?;
        if stderr.is_some_and(|s| s.had_output) {
            write_capture_section(&mut file, "stderr", stderr)?;
        }
        file.flush()?;
        fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    cleanup_snapshot_spill(stdout);
    cleanup_snapshot_spill(stderr);
    result.is_ok()
}

fn spawn_bounded_reader<R: Read + Send + 'static>(
    mut pipe: R,
    capture_limit: usize,
    spill_path: Option<PathBuf>,
    live_tx: Option<SyncSender<String>>,
) -> (Arc<Mutex<BoundedOutput>>, Receiver<()>) {
    let buf = Arc::new(Mutex::new(BoundedOutput::new(capture_limit, spill_path)));
    let b = buf.clone();
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let mut chunk = [0u8; 8192];
        loop {
            match pipe.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => {
                    if let Ok(mut capture) = b.lock() {
                        capture.push(&chunk[..n]);
                    }
                    if let Some(ref ltx) = live_tx {
                        let text = String::from_utf8_lossy(&chunk[..n]).into_owned();
                        let _ = ltx.try_send(text);
                    }
                }
                Err(_) => break,
            }
        }
        if let Ok(mut capture) = b.lock() {
            if let Some(file) = capture.spill.as_mut() {
                let _ = file.flush();
            }
            capture.spill.take();
        }
        let _ = tx.send(());
    });
    (buf, rx)
}

fn drain_live(live_rx: &mpsc::Receiver<String>, on_chunk: Option<&dyn Fn(&str)>) {
    let Some(cb) = on_chunk else { return };
    let mut emitted = String::new();
    while let Ok(s) = live_rx.try_recv() {
        if emitted.len() < STREAM_CHUNK_CAP {
            let left = STREAM_CHUNK_CAP - emitted.len();
            if s.len() <= left {
                emitted.push_str(&s);
            } else {
                let mut end = left;
                while end > 0 && !s.is_char_boundary(end) {
                    end -= 1;
                }
                emitted.push_str(&s[..end]);
            }
        }
    }
    if !emitted.is_empty() {
        cb(&emitted);
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DestructiveCommand {
    pub command: String,
    pub reason: String,
}

fn split_shell_segments(cmd: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_sq = false;
    let mut in_dq = false;
    let mut esc = false;
    let chars: Vec<char> = cmd.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if esc {
            cur.push(c);
            esc = false;
            i += 1;
            continue;
        }
        if in_sq {
            cur.push(c);
            if c == '\'' {
                in_sq = false;
            }
            i += 1;
            continue;
        }
        if in_dq {
            cur.push(c);
            if c == '\\' {
                esc = true;
            } else if c == '"' {
                in_dq = false;
            }
            i += 1;
            continue;
        }
        match c {
            '\\' => {
                esc = true;
                cur.push(c);
            }
            '\'' => {
                in_sq = true;
                cur.push(c);
            }
            '"' => {
                in_dq = true;
                cur.push(c);
            }
            ';' | '\n' => {
                if !cur.trim().is_empty() {
                    out.push(cur.trim().to_string());
                }
                cur.clear();
            }
            '&' if chars.get(i + 1) == Some(&'&') => {
                if !cur.trim().is_empty() {
                    out.push(cur.trim().to_string());
                }
                cur.clear();
                i += 1;
            }
            '|' => {
                if !cur.trim().is_empty() {
                    out.push(cur.trim().to_string());
                }
                cur.clear();
                if chars.get(i + 1) == Some(&'|') {
                    i += 1;
                }
            }
            _ => cur.push(c),
        }
        i += 1;
    }
    if !cur.trim().is_empty() {
        out.push(cur.trim().to_string());
    }
    out
}

fn is_dangerous_rm_target(target: &str, workdir: &Path) -> bool {
    let t = target.trim_matches(|c| c == '"' || c == '\'');
    if t.is_empty() {
        return false;
    }
    if matches!(t, "/" | "~" | "~/" | "$HOME" | "${HOME}" | "." | "./" | ".." | "../" | "*") {
        return true;
    }
    if t.starts_with('~') || t.starts_with("$HOME/") || t.starts_with("${HOME}/") {
        return true;
    }
    if t.starts_with('/') {
        let canon_wd = fs::canonicalize(workdir).unwrap_or_else(|_| workdir.to_path_buf());
        let p = Path::new(t);
        if p == canon_wd || p == workdir {
            return true;
        }
        if p.starts_with(&canon_wd) || p.starts_with(workdir) {
            return false;
        }
        if t.starts_with("/tmp/") || t == "/tmp" {
            return t == "/tmp" || t == "/tmp/";
        }
        return true;
    }
    t.starts_with("../")
}

fn extract_embedded_subshells(cmd: &str) -> Vec<String> {
    let mut out = Vec::new();
    let chars: Vec<char> = cmd.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '$' && chars.get(i + 1) == Some(&'(') {
            let start = i + 2;
            let mut depth = 1usize;
            let mut j = start;
            while j < chars.len() && depth > 0 {
                if chars[j] == '$' && chars.get(j + 1) == Some(&'(') {
                    depth += 1;
                    j += 2;
                    continue;
                } else if chars[j] == ')' {
                    depth -= 1;
                    if depth == 0 {
                        let inner: String = chars[start..j].iter().collect();
                        if !inner.trim().is_empty() {
                            out.push(inner);
                        }
                        break;
                    }
                }
                j += 1;
            }
            i = j + 1;
            continue;
        }
        if chars[i] == '`' {
            let start = i + 1;
            let mut j = start;
            while j < chars.len() && chars[j] != '`' {
                j += 1;
            }
            if j < chars.len() {
                let inner: String = chars[start..j].iter().collect();
                if !inner.trim().is_empty() {
                    out.push(inner);
                }
            }
            i = j + 1;
            continue;
        }
        i += 1;
    }
    out
}

/// Advisory safety tripwire for high-blast-radius shell commands (not a sandbox).
/// Normal commands inside the workspace always return `None`.
pub fn detect_destructive_bash(cmd: &str, workdir: &Path) -> Option<String> {
    detect_destructive_bash_inner(cmd, workdir, 0)
}

/// Default line threshold above which un-piped whole-file `bash` reads are
/// redirected to targeted `repo_map` reads with an inline symbol outline.
pub const LARGE_BASH_READ_MIN_LINES: usize = 300;
const LARGE_BASH_READ_SLICE_LIMIT: usize = 120;
const LARGE_BASH_READ_BYTE_SLICE_LIMIT: usize = 12 * 1024;
const MAX_GUARD_SCAN_BYTES: usize = 2 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BashReadSpan {
    WholeFile,
    FirstLines(usize),
    LastLines(usize),
    ExceptLastLines(usize),
    FromLineToEnd(usize),
    LineRange(usize, usize),
    FirstBytes(usize),
    LastBytes(usize),
    FromByteToEnd(usize),
}

impl BashReadSpan {
    fn would_exceed(
        self,
        file_lines: usize,
        file_bytes: usize,
        min_lines: usize,
        slice_limit: usize,
    ) -> bool {
        if file_lines < min_lines {
            return false;
        }
        match self {
            Self::WholeFile => true,
            Self::FirstLines(n) | Self::LastLines(n) => {
                n > slice_limit && n.min(file_lines) > slice_limit
            }
            Self::ExceptLastLines(k) => file_lines.saturating_sub(k) > slice_limit,
            Self::FromLineToEnd(start) => {
                file_lines.saturating_sub(start.saturating_sub(1)) > slice_limit
            }
            Self::LineRange(start, end) => {
                if end < start {
                    return false;
                }
                let eff_end = end.min(file_lines);
                eff_end >= start && (eff_end - start + 1) > slice_limit
            }
            Self::FirstBytes(n) | Self::LastBytes(n) => {
                n > LARGE_BASH_READ_BYTE_SLICE_LIMIT && file_bytes > LARGE_BASH_READ_BYTE_SLICE_LIMIT
            }
            Self::FromByteToEnd(start) => {
                file_bytes.saturating_sub(start.saturating_sub(1)) > LARGE_BASH_READ_BYTE_SLICE_LIMIT
            }
        }
    }
}

struct BashReadIntent {
    paths: Vec<String>,
    span: BashReadSpan,
}

fn is_env_assignment(tok: &str) -> bool {
    let Some((k, _)) = tok.split_once('=') else {
        return false;
    };
    let mut chars = k.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    (first.is_ascii_alphabetic() || first == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Fail-open tokenizer for a single un-piped, un-redirected shell command.
/// Returns `None` on any shell pipeline, redirection, chaining, subshell,
/// variable expansion, glob, comment, multiline script, or unclosed quote.
fn tokenize_simple_shell_command(cmd: &str) -> Option<Vec<String>> {
    if cmd.trim().is_empty() || cmd.contains('\n') || cmd.contains('\r') {
        return None;
    }
    let mut tokens: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut in_token = false;
    let mut chars = cmd.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            ' ' | '\t' => {
                if in_token {
                    tokens.push(std::mem::take(&mut cur));
                    in_token = false;
                }
            }
            '\'' => {
                in_token = true;
                let mut closed = false;
                for sc in chars.by_ref() {
                    if sc == '\'' {
                        closed = true;
                        break;
                    }
                    cur.push(sc);
                }
                if !closed {
                    return None;
                }
            }
            '"' => {
                in_token = true;
                let mut closed = false;
                while let Some(dc) = chars.next() {
                    match dc {
                        '"' => {
                            closed = true;
                            break;
                        }
                        '\\' => {
                            let next = chars.next()?;
                            if matches!(next, '"' | '\\' | '$' | '`') {
                                cur.push(next);
                            } else {
                                cur.push('\\');
                                cur.push(next);
                            }
                        }
                        '$' | '`' => return None,
                        _ => cur.push(dc),
                    }
                }
                if !closed {
                    return None;
                }
            }
            '\\' => {
                in_token = true;
                let next = chars.next()?;
                cur.push(next);
            }
            '|' | '&' | ';' | '>' | '<' | '(' | ')' | '`' | '$' | '*' | '?' | '[' | ']' | '~'
            | '#' => {
                return None;
            }
            _ => {
                in_token = true;
                cur.push(c);
            }
        }
    }
    if in_token {
        tokens.push(cur);
    }
    let start = tokens
        .iter()
        .position(|t| !is_env_assignment(t))
        .unwrap_or(tokens.len());
    if start >= tokens.len() {
        return None;
    }
    Some(tokens[start..].to_vec())
}

fn parse_byte_count_arg(raw: &str) -> Option<(Option<char>, usize)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let (sign, rest) = if let Some(r) = trimmed.strip_prefix('+') {
        (Some('+'), r)
    } else if let Some(r) = trimmed.strip_prefix('-') {
        (Some('-'), r)
    } else {
        (None, trimmed)
    };
    let split = rest
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(rest.len());
    if split == 0 {
        return None;
    }
    let base: usize = rest[..split].parse().ok()?;
    let mult: usize = match &rest[split..] {
        "" => 1,
        "b" => 512,
        "kB" | "KB" => 1000,
        "K" | "KiB" | "k" => 1024,
        "MB" => 1_000_000,
        "M" | "MiB" | "m" => 1024 * 1024,
        "GB" => 1_000_000_000,
        "G" | "GiB" | "g" => 1024 * 1024 * 1024,
        _ => return None,
    };
    Some((sign, base.saturating_mul(mult)))
}

fn parse_bat_line_range(spec: &str) -> Option<BashReadSpan> {
    let (a, b) = spec.split_once(':')?;
    let a = a.trim();
    let b = b.trim();
    match (a.is_empty(), b.is_empty()) {
        (true, true) => Some(BashReadSpan::WholeFile),
        (true, false) => Some(BashReadSpan::FirstLines(b.parse().ok()?)),
        (false, true) => Some(BashReadSpan::FromLineToEnd(a.parse().ok()?)),
        (false, false) => {
            let start: usize = a.parse().ok()?;
            if let Some(delta) = b.strip_prefix('+') {
                let d: usize = delta.parse().ok()?;
                Some(BashReadSpan::LineRange(start, start.saturating_add(d)))
            } else {
                Some(BashReadSpan::LineRange(start, b.parse().ok()?))
            }
        }
    }
}

fn parse_sed_print_span(expr: &str, quiet: bool) -> Option<BashReadSpan> {
    let trimmed = expr.trim().trim_end_matches(';').trim();
    if trimmed == "p" || (!quiet && trimmed.is_empty()) {
        return Some(BashReadSpan::WholeFile);
    }
    if !quiet {
        return None;
    }
    let body = trimmed.strip_suffix('p')?.trim();
    if body.is_empty() {
        return Some(BashReadSpan::WholeFile);
    }
    let (a_raw, b_raw) = body.split_once(',')?;
    let start: usize = a_raw.trim().parse().ok()?;
    if start == 0 {
        return None;
    }
    let b_trim = b_raw.trim();
    if b_trim == "$" {
        Some(BashReadSpan::FromLineToEnd(start))
    } else {
        let end: usize = b_trim.parse().ok()?;
        Some(BashReadSpan::LineRange(start, end))
    }
}

fn parse_bash_read_intent(tokens: &[String]) -> Option<BashReadIntent> {
    let head = tokens.first()?;
    let head_base = Path::new(head)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(head.as_str());
    let args = &tokens[1..];
    if args.is_empty() {
        return None;
    }
    match head_base {
        "cat" | "less" | "more" => {
            let mut paths = Vec::new();
            let mut after_dd = false;
            let mut i = 0usize;
            while i < args.len() {
                let tok = &args[i];
                if !after_dd && tok == "--" {
                    after_dd = true;
                    i += 1;
                    continue;
                }
                if !after_dd && tok == "-" {
                    return None;
                }
                if !after_dd && tok.starts_with('-') {
                    if matches!(head_base, "less" | "more")
                        && matches!(tok.as_str(), "-p" | "-P" | "-x" | "-j" | "-b" | "-h")
                    {
                        i += 2;
                        continue;
                    }
                    i += 1;
                    continue;
                }
                paths.push(tok.clone());
                i += 1;
            }
            (!paths.is_empty()).then_some(BashReadIntent {
                paths,
                span: BashReadSpan::WholeFile,
            })
        }
        "nl" => {
            let mut paths = Vec::new();
            let mut after_dd = false;
            let mut i = 0usize;
            while i < args.len() {
                let tok = &args[i];
                if !after_dd && tok == "--" {
                    after_dd = true;
                    i += 1;
                    continue;
                }
                if !after_dd && tok == "-" {
                    return None;
                }
                if !after_dd && tok.starts_with('-') {
                    if matches!(
                        tok.as_str(),
                        "-b" | "-d"
                            | "-f"
                            | "-h"
                            | "-i"
                            | "-l"
                            | "-n"
                            | "-s"
                            | "-v"
                            | "-w"
                            | "--body-numbering"
                            | "--section-delimiter"
                            | "--footer-numbering"
                            | "--header-numbering"
                            | "--line-increment"
                            | "--join-blank-lines"
                            | "--number-format"
                            | "--number-separator"
                            | "--starting-line-number"
                            | "--number-width"
                    ) {
                        i += 2;
                        continue;
                    }
                    i += 1;
                    continue;
                }
                paths.push(tok.clone());
                i += 1;
            }
            (!paths.is_empty()).then_some(BashReadIntent {
                paths,
                span: BashReadSpan::WholeFile,
            })
        }
        "bat" | "batcat" => {
            let mut paths = Vec::new();
            let mut after_dd = false;
            let mut range_count = 0usize;
            let mut span = BashReadSpan::WholeFile;
            let mut i = 0usize;
            while i < args.len() {
                let tok = &args[i];
                if !after_dd && tok == "--" {
                    after_dd = true;
                    i += 1;
                    continue;
                }
                if !after_dd && tok == "-" {
                    return None;
                }
                if !after_dd && tok.starts_with('-') {
                    if tok == "-r" || tok == "--line-range" {
                        let spec = args.get(i + 1)?;
                        range_count += 1;
                        if range_count > 1 {
                            return None;
                        }
                        span = parse_bat_line_range(spec)?;
                        i += 2;
                        continue;
                    }
                    if let Some(spec) = tok
                        .strip_prefix("--line-range=")
                        .or_else(|| tok.strip_prefix("-r"))
                    {
                        if !spec.is_empty() {
                            range_count += 1;
                            if range_count > 1 {
                                return None;
                            }
                            span = parse_bat_line_range(spec)?;
                            i += 1;
                            continue;
                        }
                    }
                    if matches!(
                        tok.as_str(),
                        "-l" | "--language"
                            | "--theme"
                            | "--style"
                            | "--color"
                            | "--paging"
                            | "--pager"
                            | "--tabs"
                            | "--wrap"
                            | "-H"
                            | "--highlight-line"
                            | "--map-syntax"
                            | "--file-name"
                    ) {
                        i += 2;
                        continue;
                    }
                    i += 1;
                    continue;
                }
                paths.push(tok.clone());
                i += 1;
            }
            (!paths.is_empty()).then_some(BashReadIntent { paths, span })
        }
        "head" | "tail" => {
            let is_head = head_base == "head";
            let mut paths = Vec::new();
            let mut span: Option<BashReadSpan> = None;
            let mut after_dd = false;
            let mut i = 0usize;
            while i < args.len() {
                let tok = &args[i];
                if !after_dd && tok == "--" {
                    after_dd = true;
                    i += 1;
                    continue;
                }
                if !after_dd && tok == "-" {
                    return None;
                }
                if !after_dd && tok.starts_with('-') {
                    if !is_head
                        && (tok == "-f"
                            || tok == "-F"
                            || tok == "--follow"
                            || tok.starts_with("--follow="))
                    {
                        return None;
                    }
                    let (is_bytes, val_opt) = if tok == "-n" || tok == "--lines" {
                        let v = args.get(i + 1)?.as_str();
                        i += 2;
                        (false, Some(v))
                    } else if let Some(v) = tok.strip_prefix("--lines=") {
                        i += 1;
                        (false, Some(v))
                    } else if let Some(v) = tok.strip_prefix("-n") {
                        i += 1;
                        (false, Some(v))
                    } else if tok == "-c" || tok == "--bytes" {
                        let v = args.get(i + 1)?.as_str();
                        i += 2;
                        (true, Some(v))
                    } else if let Some(v) = tok.strip_prefix("--bytes=") {
                        i += 1;
                        (true, Some(v))
                    } else if let Some(v) = tok.strip_prefix("-c") {
                        i += 1;
                        (true, Some(v))
                    } else if tok.len() > 1 && tok[1..].chars().all(|c| c.is_ascii_digit()) {
                        i += 1;
                        (false, Some(&tok[1..]))
                    } else if matches!(
                        tok.as_str(),
                        "-q" | "-v"
                            | "-z"
                            | "--quiet"
                            | "--silent"
                            | "--verbose"
                            | "--zero-terminated"
                    ) {
                        i += 1;
                        continue;
                    } else {
                        return None;
                    };
                    if let Some(val) = val_opt {
                        let (sign, n) = parse_byte_count_arg(val)?;
                        span = Some(match (is_head, is_bytes, sign) {
                            (true, false, Some('-')) => BashReadSpan::ExceptLastLines(n),
                            (true, false, _) => BashReadSpan::FirstLines(n),
                            (false, false, Some('+')) => BashReadSpan::FromLineToEnd(n),
                            (false, false, _) => BashReadSpan::LastLines(n),
                            (true, true, Some('-')) => return None,
                            (true, true, _) => BashReadSpan::FirstBytes(n),
                            (false, true, Some('+')) => BashReadSpan::FromByteToEnd(n),
                            (false, true, _) => BashReadSpan::LastBytes(n),
                        });
                    }
                    continue;
                }
                paths.push(tok.clone());
                i += 1;
            }
            // Bare `head file` / `tail file` defaults to 10 lines — never block.
            let span = span?;
            (!paths.is_empty()).then_some(BashReadIntent { paths, span })
        }
        "sed" => {
            let mut quiet = false;
            let mut exprs: Vec<String> = Vec::new();
            let mut paths: Vec<String> = Vec::new();
            let mut after_dd = false;
            let mut i = 0usize;
            while i < args.len() {
                let tok = &args[i];
                if !after_dd && tok == "--" {
                    after_dd = true;
                    i += 1;
                    continue;
                }
                if !after_dd && tok == "-" {
                    return None;
                }
                if !after_dd && tok.starts_with('-') {
                    if tok == "-i"
                        || tok == "--in-place"
                        || tok.starts_with("--in-place=")
                        || tok == "-f"
                        || tok == "--file"
                        || tok.starts_with("--file=")
                    {
                        return None;
                    }
                    if tok == "-n" || tok == "--quiet" || tok == "--silent" {
                        quiet = true;
                        i += 1;
                        continue;
                    }
                    if tok == "-e" || tok == "--expression" {
                        exprs.push(args.get(i + 1)?.clone());
                        i += 2;
                        continue;
                    }
                    if let Some(e) = tok.strip_prefix("--expression=") {
                        exprs.push(e.to_string());
                        i += 1;
                        continue;
                    }
                    if !tok.starts_with("--") {
                        // Combined short flags like `-ne` or `-nr` (reject `-i` / `-f`).
                        let flags = &tok[1..];
                        if flags.contains('i') || flags.contains('f') {
                            return None;
                        }
                        if flags.contains('n') {
                            quiet = true;
                        }
                        if let Some(pos) = flags.find('e') {
                            let rest = &flags[pos + 1..];
                            if rest.is_empty() {
                                exprs.push(args.get(i + 1)?.clone());
                                i += 2;
                            } else {
                                exprs.push(rest.to_string());
                                i += 1;
                            }
                            continue;
                        }
                        i += 1;
                        continue;
                    }
                    i += 1;
                    continue;
                }
                if exprs.is_empty() {
                    exprs.push(tok.clone());
                } else {
                    paths.push(tok.clone());
                }
                i += 1;
            }
            if exprs.len() != 1 || paths.is_empty() {
                return None;
            }
            let span = parse_sed_print_span(&exprs[0], quiet)?;
            Some(BashReadIntent { paths, span })
        }
        _ => None,
    }
}

fn count_file_lines_bounded(path: &Path) -> Option<(usize, usize, bool)> {
    let meta = fs::metadata(path).ok()?;
    if !meta.is_file() {
        return None;
    }
    let file_len = usize::try_from(meta.len()).unwrap_or(usize::MAX);
    let mut file = fs::File::open(path).ok()?;
    let mut buf = [0u8; 8192];
    let mut lines = 0usize;
    let mut scanned = 0usize;
    let mut last_byte = b'\n';
    let mut capped = false;
    loop {
        let remaining = MAX_GUARD_SCAN_BYTES.saturating_sub(scanned);
        if remaining == 0 {
            capped = file_len > MAX_GUARD_SCAN_BYTES;
            break;
        }
        let want = buf.len().min(remaining);
        let n = file.read(&mut buf[..want]).ok()?;
        if n == 0 {
            break;
        }
        for &b in &buf[..n] {
            if b == b'\n' {
                lines += 1;
            }
        }
        last_byte = buf[n - 1];
        scanned += n;
    }
    if scanned > 0 && last_byte != b'\n' && !capped {
        lines += 1;
    }
    Some((lines, file_len, capped))
}

fn resolve_guard_target(
    raw: &str,
    workdir: &Path,
    session_dir: Option<&Path>,
) -> Option<(PathBuf, String, bool)> {
    let candidate = if Path::new(raw).is_absolute() {
        PathBuf::from(raw)
    } else {
        workdir.join(raw)
    };
    let meta = fs::metadata(&candidate).ok()?;
    if !meta.is_file() {
        return None;
    }
    let canon = fs::canonicalize(&candidate).ok()?;
    if let Some(sd) = session_dir {
        if let Ok(canon_out) = fs::canonicalize(sd.join("outputs")) {
            if let Ok(rel) = canon.strip_prefix(&canon_out) {
                let display = format!("outputs/{}", rel.display());
                return Some((canon, display, false));
            }
        }
    }
    if let Ok(canon_wd) = fs::canonicalize(workdir) {
        if let Ok(rel) = canon.strip_prefix(&canon_wd) {
            let display = rel.display().to_string();
            return Some((canon, display, true));
        }
    }
    None
}

pub(crate) fn check_large_bash_read_with_threshold(
    cmd: &str,
    workdir: &Path,
    session_dir: Option<&Path>,
    min_lines: usize,
) -> Option<String> {
    if min_lines == 0 {
        return None;
    }
    let slice_limit = min_lines.min(LARGE_BASH_READ_SLICE_LIMIT);
    let tokens = tokenize_simple_shell_command(cmd)?;
    let intent = parse_bash_read_intent(&tokens)?;
    for raw in &intent.paths {
        let Some((canon, display_path, in_workdir)) =
            resolve_guard_target(raw, workdir, session_dir)
        else {
            continue;
        };
        let Some((lines, file_bytes, capped)) = count_file_lines_bounded(&canon) else {
            continue;
        };
        if !intent
            .span
            .would_exceed(lines, file_bytes, min_lines, slice_limit)
        {
            continue;
        }
        let size_note = if capped {
            format!(
                "{lines}+ lines (>{} MiB)",
                MAX_GUARD_SCAN_BYTES / (1024 * 1024)
            )
        } else {
            format!("{lines} lines")
        };
        let path_json = crate::json::Value::str(&display_path).to_json();
        let mut msg = format!(
            "Large file read redirected: `{display_path}` has {size_note} (guard threshold: {min_lines} lines).\n\
             Avoid dumping whole large files via bash. Use targeted reads instead:\n\
             - `repo_map` with {{\"mode\": \"read\", \"path\": {path_json}, \"start_line\": 1, \"max_lines\": 120}}"
        );
        if in_workdir {
            msg.push_str(&format!(
                "\n- `repo_map` with {{\"mode\": \"search\", \"path\": {path_json}, \"query\": \"<symbol>\"}}"
            ));
            let outline = crate::agent::repomap::build_repo_map(workdir, Some(&display_path), None, 1);
            let trimmed = outline.trim();
            if !trimmed.is_empty()
                && !trimmed.starts_with("error:")
                && !trimmed.starts_with("No matching ")
            {
                msg.push_str("\n\nFile outline:\n");
                msg.push_str(trimmed);
            }
        } else {
            msg.push_str(&format!(
                "\n- Or filter specific matches with `rg -n \"<pattern>\" {raw}`"
            ));
        }
        return Some(msg);
    }
    None
}

/// Fail-open guard that intercepts un-piped whole-file `bash` reads above
/// `FOLK_BASH_READ_MAX_LINES` (default 300; set to 0 to disable) and redirects
/// them to `repo_map` with an inline symbol outline.
pub fn check_large_bash_read(
    cmd: &str,
    workdir: &Path,
    session_dir: Option<&Path>,
) -> Option<String> {
    let min_lines = std::env::var("FOLK_BASH_READ_MAX_LINES")
        .ok()
        .and_then(|v| v.trim().parse::<usize>().ok())
        .unwrap_or(LARGE_BASH_READ_MIN_LINES);
    check_large_bash_read_with_threshold(cmd, workdir, session_dir, min_lines)
}

fn detect_destructive_bash_inner(cmd: &str, workdir: &Path, depth: u8) -> Option<String> {
    if depth < 3 {
        for sub in extract_embedded_subshells(cmd) {
            if let Some(hit) = detect_destructive_bash_inner(&sub, workdir, depth + 1) {
                return Some(hit);
            }
        }
    }
    for seg in split_shell_segments(cmd) {
        let tokens: Vec<&str> = seg.split_whitespace().collect();
        let Some(&head) = tokens.first() else {
            continue;
        };
        let head_base = Path::new(head)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(head);

        if matches!(head_base, "sudo" | "su" | "doas") {
            return Some(format!("privilege escalation ({head_base})"));
        }
        if matches!(head_base, "mkfs" | "fdisk" | "parted" | "wipefs" | "shutdown" | "reboot" | "poweroff")
            || head_base.starts_with("mkfs.")
        {
            return Some(format!("system/disk command ({head_base})"));
        }
        if head_base == "dd" && tokens.iter().any(|t| t.starts_with("if=")) {
            return Some("raw disk/block write (dd)".to_string());
        }
        if head_base == "find" && tokens.iter().any(|t| *t == "-delete") {
            return Some("destructive find -delete".to_string());
        }
        if matches!(head_base, "chmod" | "chown")
            && tokens
                .iter()
                .skip(1)
                .take_while(|t| !t.starts_with("--"))
                .any(|t| *t == "-R" || *t == "--recursive" || (t.starts_with('-') && t.contains('R')))
        {
            return Some(format!("recursive permission change ({head_base} -R)"));
        }
        if head_base == "git" {
            let mut gi = 1usize;
            while gi < tokens.len() && tokens[gi].starts_with('-') {
                if matches!(tokens[gi], "-C" | "-c") {
                    gi += 2;
                } else {
                    gi += 1;
                }
            }
            if let Some(&sub) = tokens.get(gi) {
                let rest = &tokens[gi + 1..];
                if sub == "push" {
                    return Some("remote git push".to_string());
                }
                if sub == "reset" && rest.contains(&"--hard") {
                    return Some("destructive git reset --hard".to_string());
                }
                if sub == "clean"
                    && rest.iter().any(|t| *t == "--force" || (t.starts_with('-') && !t.starts_with("--") && t.contains('f')))
                {
                    return Some("destructive git clean -f".to_string());
                }
                if sub == "checkout" {
                    if let Some(pos) = rest.iter().position(|t| *t == "--") {
                        if rest[pos + 1..].iter().any(|t| *t == "." || *t == "./") {
                            return Some("discard all changes (git checkout -- .)".to_string());
                        }
                    }
                }
                if sub == "restore" && rest.iter().any(|t| *t == "." || *t == "./") {
                    return Some("discard all changes (git restore .)".to_string());
                }
                if sub == "branch" && rest.contains(&"-D") {
                    return Some("force branch delete (git branch -D)".to_string());
                }
            }
        }
        if head_base == "rm" {
            let mut recursive = false;
            let mut after_dd = false;
            for tok in tokens.iter().skip(1) {
                if !after_dd && *tok == "--" {
                    after_dd = true;
                    continue;
                }
                if !after_dd && tok.starts_with('-') && *tok != "-" {
                    if *tok == "--recursive"
                        || (!tok.starts_with("--") && (tok.contains('r') || tok.contains('R')))
                    {
                        recursive = true;
                    }
                    continue;
                }
                if recursive && is_dangerous_rm_target(tok, workdir) {
                    return Some(format!("recursive delete targeting {tok}"));
                }
            }
        }
        // Check redirections to sensitive absolute or home-dot paths.
        for (idx, tok) in tokens.iter().enumerate() {
            let target = if matches!(*tok, ">" | ">>" | "1>" | "2>") {
                tokens.get(idx + 1).copied()
            } else if let Some(rest) = tok.strip_prefix(">>") {
                (!rest.is_empty()).then_some(rest)
            } else if let Some(rest) = tok.strip_prefix('>') {
                (!rest.is_empty() && !rest.starts_with('&')).then_some(rest)
            } else {
                None
            };
            if let Some(raw_t) = target {
                let t = raw_t.trim_matches(|c| c == '"' || c == '\'');
                if t.starts_with("~/")
                    || t.starts_with("/etc/")
                    || t.starts_with("/usr/")
                    || t.starts_with("/boot/")
                    || t.starts_with("/dev/sd")
                    || t.starts_with("/dev/nvme")
                {
                    return Some(format!("write redirection outside workspace ({t})"));
                }
            }
        }
    }
    None
}

pub fn run_bash_with_code(cfg: &Config, command: &str, timeout_secs: u64) -> (String, bool) {
    run_bash_streaming(cfg, command, timeout_secs, None, None, None)
}

const PATH_START_SENTINEL: &str = "__FOLK_LOGIN_PATH_START__";
const PATH_END_SENTINEL: &str = "__FOLK_LOGIN_PATH_END__";

fn extract_sentinel_path(raw: &str) -> Option<String> {
    let after = raw.split_once(PATH_START_SENTINEL)?.1;
    let body = after.split_once(PATH_END_SENTINEL)?.0.trim();
    if body.is_empty() || body.contains('\n') || body.contains('\0') {
        None
    } else {
        Some(body.to_string())
    }
}

fn merge_paths(current: &str, login: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for seg in current.split(':').chain(login.split(':')) {
        if !seg.is_empty() && !parts.contains(&seg) {
            parts.push(seg);
        }
    }
    parts.join(":")
}

/// Probe the user's login shell `PATH` once per process (with a 2s hard timeout
/// and sentinel framing so `.bash_profile` banners/MOTDs cannot corrupt it).
/// Subsequent tool invocations run fast non-login `bash -c` with the merged PATH.
fn cached_login_path() -> Option<&'static str> {
    static LOGIN_PATH: OnceLock<Option<String>> = OnceLock::new();
    LOGIN_PATH
        .get_or_init(|| {
            let probe = format!(
                "printf '\\n{PATH_START_SENTINEL}%s{PATH_END_SENTINEL}\\n' \"$PATH\""
            );
            let mut child = Command::new("bash")
                .arg("-lc")
                .arg(&probe)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .process_group(0)
                .spawn()
                .ok()?;
            let pid = child.id() as i32;
            let (out_buf, out_done) = spawn_reader(child.stdout.take()?, None);
            let deadline = Instant::now() + Duration::from_secs(2);
            loop {
                match child.try_wait() {
                    Ok(Some(st)) => {
                        let _ = out_done.recv_timeout(Duration::from_millis(250));
                        if !st.success() {
                            return None;
                        }
                        let raw = out_buf
                            .lock()
                            .ok()
                            .map(|g| String::from_utf8_lossy(&g).into_owned())
                            .unwrap_or_default();
                        return extract_sentinel_path(&raw);
                    }
                    Ok(None) if Instant::now() < deadline => {
                        thread::sleep(Duration::from_millis(20));
                    }
                    _ => {
                        unsafe {
                            kill(-pid, SIGKILL);
                        }
                        let _ = child.wait();
                        return None;
                    }
                }
            }
        })
        .as_deref()
}

fn effective_bash_path() -> Option<String> {
    let current = std::env::var("PATH").unwrap_or_default();
    let login = cached_login_path().unwrap_or("");
    let merged = merge_paths(&current, login);
    (!merged.is_empty()).then_some(merged)
}

pub fn run_bash_streaming(
    cfg: &Config,
    command: &str,
    timeout_secs: u64,
    cancel: Option<&AtomicBool>,
    spill_path: Option<&Path>,
    on_chunk: Option<&dyn Fn(&str)>,
) -> (String, bool) {
    if cancel.map(|c| c.load(Ordering::Relaxed)).unwrap_or(false) {
        return ("[stopped by user]\n".to_string(), true);
    }
    let Some(_permit) = super::resources::acquire(cancel) else {
        return ("[stopped by user]".into(), true);
    };
    let mut cmd = match super::resources::shell() {
        Ok(cmd) => cmd,
        Err(err) => return (err, true),
    };
    super::resources::configure_child(&mut cmd);
    cmd.arg("-c")
        .arg(command)
        .current_dir(&cfg.workdir)
        // never inherit the agent's stdin: in MCP/ACP it is the JSON-RPC pipe
        // and in interactive CLI mode it is the user's next task line
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        // own process group (pgid == pid) so timeouts/cancels kill descendants
        .process_group(0);
    if let Some(path) = effective_bash_path() {
        cmd.env("PATH", path);
    }
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => return (format!("failed to spawn bash: {}", e), true),
    };
    let (live_tx, live_rx) = if on_chunk.is_some() {
        let (tx, rx) = mpsc::sync_channel(LIVE_QUEUE_CAP);
        (Some(tx), Some(rx))
    } else {
        (None, None)
    };
    let capture_limit = cfg
        .max_output_chars
        .saturating_sub(256)
        .clamp(1_024, MAX_CAPTURE_BYTES);
    let (stdout, stdout_done) = match child.stdout.take() {
        Some(h) => {
            let stream_path = spill_path.map(|p| p.with_extension("stdout"));
            let (b, rx) = spawn_bounded_reader(h, capture_limit, stream_path, live_tx.clone());
            (Some(b), Some(rx))
        }
        None => (None, None),
    };
    let (stderr, stderr_done) = match child.stderr.take() {
        Some(h) => {
            let stream_path = spill_path.map(|p| p.with_extension("stderr"));
            let (b, rx) = spawn_bounded_reader(h, capture_limit, stream_path, live_tx);
            (Some(b), Some(rx))
        }
        None => (None, None),
    };

    let start = Instant::now();
    let (timed_out, was_cancelled, code, signal_num) = loop {
        if let Some(ref lrx) = live_rx {
            drain_live(lrx, on_chunk);
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                #[cfg(unix)]
                let sig = std::os::unix::process::ExitStatusExt::signal(&status);
                #[cfg(not(unix))]
                let sig: Option<i32> = None;
                break (false, false, status.code(), sig);
            }
            Ok(None) => {
                if cancel.map(|c| c.load(Ordering::Relaxed)).unwrap_or(false) {
                    unsafe {
                        kill(-(child.id() as i32), SIGKILL);
                    }
                    let _ = child.kill();
                    let _ = child.wait();
                    break (false, true, None, None);
                }
                if start.elapsed() >= Duration::from_secs(timeout_secs) {
                    unsafe {
                        kill(-(child.id() as i32), SIGKILL);
                    }
                    let _ = child.kill();
                    let _ = child.wait();
                    break (true, false, None, None);
                }
                thread::sleep(Duration::from_millis(50));
            }
            Err(e) => {
                unsafe {
                    kill(-(child.id() as i32), SIGKILL);
                }
                let _ = child.kill();
                let _ = child.wait();
                return (format!("poll failed: {}", e), true);
            }
        }
    };
    let grace = if timed_out || was_cancelled {
        Duration::from_secs(1)
    } else {
        Duration::from_millis(300)
    };
    let stdout_complete = stdout_done
        .map(|rx| rx.recv_timeout(grace).is_ok())
        .unwrap_or(true);
    let stderr_complete = stderr_done
        .map(|rx| rx.recv_timeout(grace).is_ok())
        .unwrap_or(true);
    if let Some(ref lrx) = live_rx {
        drain_live(lrx, on_chunk);
    }
    let stdout_capture = stdout.as_ref().map(|b| capture_snapshot(b, stdout_complete));
    let stderr_capture = stderr.as_ref().map(|b| capture_snapshot(b, stderr_complete));
    let out = stdout_capture
        .as_ref()
        .map(|c| String::from_utf8_lossy(&c.display).into_owned())
        .unwrap_or_default();
    let err = stderr_capture
        .as_ref()
        .map(|c| String::from_utf8_lossy(&c.display).into_owned())
        .unwrap_or_default();

    let status_line = if was_cancelled {
        "[stopped by user]".to_string()
    } else if timed_out {
        format!("[timed out after {}s]", timeout_secs)
    } else if let Some(c) = code {
        format!("exit code: {}", c)
    } else if let Some(sig) = signal_num {
        format!("exit code: ? (killed by signal {sig})")
    } else {
        "exit code: ?".to_string()
    };
    let mut result = format!("{status_line}\n");
    result.push_str(&out);
    if !err.trim().is_empty() {
        result.push_str("\n[stderr]\n");
        result.push_str(&err);
    }
    let is_error = was_cancelled || timed_out || code.map_or(true, |c| c != 0);
    let cleaned = sanitize_terminal_output(&result);
    if let Some(preferred) = spill_path {
        let has_full_spill = stdout_capture.as_ref().is_some_and(|c| c.spill.is_some())
            || stderr_capture.as_ref().is_some_and(|c| c.spill.is_some());
        if has_full_spill && stdout_complete && stderr_complete {
            if let Some(p) = reserve_spill_path(preferred) {
                if write_full_spill(
                    &p,
                    &status_line,
                    stdout_capture.as_ref(),
                    stderr_capture.as_ref(),
                ) {
                    prune_spill_directory(&p);
                    if cleaned.chars().count() > cfg.max_output_chars {
                        return (
                            truncate_middle_with_existing_spill(
                                &cleaned,
                                cfg.max_output_chars,
                                Some(&p),
                            ),
                            is_error,
                        );
                    }
                    let cleaned = cleaned.replace(
                        "[tool output truncated in memory]",
                        &format!("[tool output truncated; full output saved to {}]", p.display()),
                    );
                    return (cleaned, is_error);
                }
                let _ = fs::remove_file(&p);
            }
        }
    }
    if cleaned.chars().count() > cfg.max_output_chars {
        let complete_in_memory = stdout_capture
            .as_ref()
            .map_or(true, |c| c.full.is_some())
            && stderr_capture.as_ref().map_or(true, |c| c.full.is_some());
        let saved = if complete_in_memory {
            spill_path
                .and_then(reserve_spill_path)
                .filter(|path| write_reserved_spill(path, &cleaned))
        } else {
            None
        };
        if let Some(path) = saved.as_deref() {
            prune_spill_directory(path);
        }
        let output = truncate_middle_with_existing_spill(
            &cleaned,
            cfg.max_output_chars,
            saved.as_deref(),
        );
        cleanup_snapshot_spill(stdout_capture.as_ref());
        cleanup_snapshot_spill(stderr_capture.as_ref());
        return (output, is_error);
    }
    cleanup_snapshot_spill(stdout_capture.as_ref());
    cleanup_snapshot_spill(stderr_capture.as_ref());
    (cleaned, is_error)
}

/// Reserve a unique, non-overwriting destination for one command's archived
/// output. Always appends a process/timestamp/sequence suffix and reserves the
/// file with `create_new(true)` so paths are never reused across invocations or
/// retention cycles.
pub(crate) fn reserve_spill_path(preferred: &Path) -> Option<PathBuf> {
    if let Some(parent) = preferred.parent() {
        fs::create_dir_all(parent).ok()?;
    }
    let parent = preferred.parent().unwrap_or_else(|| Path::new("."));
    let stem = preferred.file_stem()?.to_string_lossy();
    let ext = preferred.extension().map(|e| e.to_string_lossy());
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    for _ in 0..128 {
        let seq = SPILL_SEQ.fetch_add(1, Ordering::Relaxed);
        let name = match ext.as_deref() {
            Some(ext) => format!("{stem}_{}_{stamp}_{seq}.{ext}", std::process::id()),
            None => format!("{stem}_{}_{stamp}_{seq}", std::process::id()),
        };
        let path = parent.join(name);
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(file) => {
                drop(file);
                return Some(path);
            }
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(_) => return None,
        }
    }
    None
}

pub(crate) fn write_reserved_spill(path: &Path, content: &str) -> bool {
    match fs::OpenOptions::new().write(true).truncate(true).open(path) {
        Ok(mut file) => {
            if file.write_all(content.as_bytes()).is_ok() {
                true
            } else {
                let _ = fs::remove_file(path);
                false
            }
        }
        _ => {
            let _ = fs::remove_file(path);
            false
        }
    }
}

pub(crate) fn prune_spill_directory(path: &Path) {
    if let Some(parent) = path.parent() {
        super::transcript::prune_output_files_keeping(
            parent,
            super::transcript::MAX_OUTPUT_ARCHIVES,
            super::transcript::MAX_OUTPUT_ARCHIVE_BYTES,
            Some(path),
        );
    }
}

/// Strip ANSI CSI/OSC escape sequences and collapse `\r`-overwritten progress
/// lines (cargo/npm/pytest spinners) while keeping normal `\r\n` newlines.
pub(crate) fn sanitize_terminal_output(raw: &str) -> String {
    let mut no_ansi = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\x1b' {
            match chars.peek().copied() {
                Some('[') => {
                    chars.next();
                    for c in chars.by_ref() {
                        if ('@'..='~').contains(&c) {
                            break;
                        }
                    }
                    continue;
                }
                Some(']') => {
                    chars.next();
                    while let Some(c) = chars.next() {
                        if c == '\x07' {
                            break;
                        }
                        if c == '\x1b' && chars.peek() == Some(&'\\') {
                            chars.next();
                            break;
                        }
                    }
                    continue;
                }
                _ => {
                    continue;
                }
            }
        }
        no_ansi.push(ch);
    }
    let normalized = no_ansi.replace("\r\n", "\n");
    let had_trailing_nl = normalized.ends_with('\n');
    let mut out_lines = Vec::new();
    for line in normalized.lines() {
        if line.contains('\r') {
            let trimmed = line.trim_end_matches('\r');
            let kept = trimmed.rsplit('\r').next().unwrap_or("");
            out_lines.push(kept);
        } else {
            out_lines.push(line);
        }
    }
    let mut joined = out_lines.join("\n");
    if had_trailing_nl && !joined.ends_with('\n') {
        joined.push('\n');
    }
    joined
}

fn truncate_middle_with_existing_spill(s: &str, max: usize, spill_path: Option<&Path>) -> String {
    let total = s.chars().count();
    if total <= max {
        return s.to_string();
    }
    let head_len = max * 45 / 100;
    let tail_len = max * 45 / 100;
    let omitted = total.saturating_sub(head_len + tail_len);
    let head: String = s.chars().take(head_len).collect();
    let tail: String = s.chars().skip(total.saturating_sub(tail_len)).collect();
    match spill_path.filter(|p| p.is_file()) {
        Some(p) => format!(
            "{head}\n... [omitted {omitted} chars; full output saved to {}] ...\n{tail}",
            p.display()
        ),
        None => format!("{head}\n... [omitted {omitted} chars of tool output] ...\n{tail}"),
    }
}

/// Keep both the start and end of bulky output so stack traces and errors at
/// the tail are never discarded. When `spill_path` is provided, writes the full
/// output to disk and leaves a pointer in the marker.
pub(crate) fn truncate_middle(s: &str, max: usize, spill_path: Option<&Path>) -> String {
    let total = s.chars().count();
    if total <= max {
        return s.to_string();
    }
    let saved_path = spill_path.and_then(|p| {
        if let Some(parent) = p.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(p)
            .ok()?;
        if file.write_all(s.as_bytes()).is_err() {
            let _ = fs::remove_file(p);
            return None;
        }
        Some(p.display().to_string())
    });
    let head_len = max * 45 / 100;
    let tail_len = max * 45 / 100;
    let omitted = total.saturating_sub(head_len + tail_len);
    let head: String = s.chars().take(head_len).collect();
    let tail: String = s
        .chars()
        .skip(total.saturating_sub(tail_len))
        .collect();
    match saved_path {
        Some(p) => format!(
            "{head}\n... [omitted {omitted} chars; full output saved to {p}] ...\n{tail}"
        ),
        None => format!("{head}\n... [omitted {omitted} chars of tool output] ...\n{tail}"),
    }
}

#[cfg(test)]
pub(crate) fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let kept: String = s.chars().take(max).collect();
        format!(
            "{}\n... [truncated {} chars of tool output]",
            kept,
            s.chars().count() - max
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    fn cfg() -> Config {
        Config {
            workdir: std::env::temp_dir(),
            ..Config::default()
        }
    }

    #[test]
    fn truncate_keeps_short_and_marks_long() {
        assert_eq!(truncate("abc", 10), "abc");
        let t = truncate("abcdefghij", 4);
        assert!(t.starts_with("abcd") && t.contains("truncated 6 chars"));
    }

    #[test]
    fn truncate_middle_preserves_head_tail_and_spills_to_disk() {
        let spill = std::env::temp_dir().join(format!(
            "folk-spill-test-{}-{}.txt",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let body = format!("START_MARKER\n{}\nEND_ERROR_MARKER", "x".repeat(2000));
        let out = truncate_middle(&body, 200, Some(&spill));
        assert!(out.contains("START_MARKER"), "missing head: {out}");
        assert!(out.contains("END_ERROR_MARKER"), "missing tail: {out}");
        assert!(out.contains("full output saved to"), "missing spill ptr: {out}");
        let disk = fs::read_to_string(&spill).unwrap();
        assert_eq!(disk, body);
        let _ = fs::remove_file(&spill);
    }

    #[test]
    fn truncate_middle_never_overwrites_an_existing_archive() {
        let spill = std::env::temp_dir().join(format!(
            "folk-spill-existing-{}-{}.txt",
            std::process::id(),
            SPILL_SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        fs::write(&spill, "original archive").unwrap();
        let out = truncate_middle("x".repeat(2000).as_str(), 200, Some(&spill));
        assert!(!out.contains("full output saved to"));
        assert_eq!(fs::read_to_string(&spill).unwrap(), "original archive");
        let _ = fs::remove_file(&spill);
    }

    #[test]
    fn bash_capture_is_bounded_and_preserves_full_spill() {
        let dir = std::env::temp_dir().join(format!(
            "folk-bash-capture-{}-{}",
            std::process::id(),
            SPILL_SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&dir).unwrap();
        let spill = dir.join("tool-output.txt");
        let mut config = cfg();
        config.max_output_chars = 2048;
        let (output, failed) = run_bash_streaming(
            &config,
            "printf 'BEGIN\\n'; head -c 1048576 /dev/zero | tr '\\000' x; printf '\\nEND_MARKER\\n'",
            10,
            None,
            Some(&spill),
            None,
        );
        assert!(!failed, "{output}");
        assert!(output.contains("BEGIN"), "missing head: {output}");
        assert!(output.contains("END_MARKER"), "missing tail: {output}");
        assert!(output.contains("full output saved to"), "missing spill link: {output}");
        let saved_path = output
            .split("full output saved to ")
            .nth(1)
            .expect("saved path")
            .split([']', ')', ' ', '\n'])
            .next()
            .unwrap();
        let saved = fs::read_to_string(saved_path).unwrap();
        assert!(saved.len() > 1_000_000, "spill was truncated to {} bytes", saved.len());
        assert!(saved.contains("BEGIN") && saved.contains("END_MARKER"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn repeated_bash_calls_keep_distinct_spill_files() {
        let dir = std::env::temp_dir().join(format!(
            "folk-bash-repeat-spill-{}-{}",
            std::process::id(),
            SPILL_SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&dir).unwrap();
        let preferred = dir.join("t001_c01.txt");
        let mut config = cfg();
        config.max_output_chars = 2048;
        let (first, first_error) = run_bash_streaming(
            &config,
            "printf 'FIRST_ARCHIVE_MARKER\\n'; head -c 100000 /dev/zero | tr '\\000' x",
            10,
            None,
            Some(&preferred),
            None,
        );
        let (second, second_error) = run_bash_streaming(
            &config,
            "printf 'SECOND_ARCHIVE_MARKER\\n'; head -c 100000 /dev/zero | tr '\\000' y",
            10,
            None,
            Some(&preferred),
            None,
        );
        assert!(!first_error, "{first}");
        assert!(!second_error, "{second}");
        let saved_path = |output: &str| {
            PathBuf::from(
                output
                    .split("full output saved to ")
                    .nth(1)
                    .expect("spill marker")
                    .split([']', ')', ' '])
                    .next()
                    .unwrap(),
            )
        };
        let first_path = saved_path(&first);
        let second_path = saved_path(&second);
        assert_ne!(first_path, second_path);
        assert!(fs::read_to_string(first_path)
            .unwrap()
            .contains("FIRST_ARCHIVE_MARKER"));
        assert!(fs::read_to_string(second_path)
            .unwrap()
            .contains("SECOND_ARCHIVE_MARKER"));

        // In-memory truncation (above max_output_chars, below streaming cap) also allocates distinct paths.
        let (third, third_error) = run_bash_streaming(
            &config,
            "printf 'THIRD_INMEM_MARKER\\n'; head -c 4096 /dev/zero | tr '\\000' a",
            10,
            None,
            Some(&preferred),
            None,
        );
        let (fourth, fourth_error) = run_bash_streaming(
            &config,
            "printf 'FOURTH_INMEM_MARKER\\n'; head -c 4096 /dev/zero | tr '\\000' b",
            10,
            None,
            Some(&preferred),
            None,
        );
        assert!(!third_error, "{third}");
        assert!(!fourth_error, "{fourth}");
        let third_path = saved_path(&third);
        let fourth_path = saved_path(&fourth);
        assert_ne!(third_path, fourth_path);
        assert!(fs::read_to_string(third_path)
            .unwrap()
            .contains("THIRD_INMEM_MARKER"));
        assert!(fs::read_to_string(fourth_path)
            .unwrap()
            .contains("FOURTH_INMEM_MARKER"));

        // Short commands that do not spill must not create empty files in outputs/.
        let count_before = fs::read_dir(&dir).unwrap().count();
        let (short, short_error) =
            run_bash_streaming(&config, "printf 'short\\n'", 10, None, Some(&preferred), None);
        assert!(!short_error, "{short}");
        assert_eq!(fs::read_dir(&dir).unwrap().count(), count_before);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn signaled_shell_exit_is_an_error() {
        let (output, failed) = run_bash_with_code(&cfg(), "kill -TERM $$", 5);
        assert!(failed, "signaled command was treated as success: {output}");
    }

    #[test]
    fn timeout_kills_and_returns_quickly() {
        let t0 = Instant::now();
        let (out, is_err) = run_bash_with_code(&cfg(), "sleep 10", 1);
        assert!(is_err);
        assert!(out.contains("[timed out after 1s]"), "got: {out}");
        assert!(t0.elapsed() < Duration::from_secs(4), "took {:?}", t0.elapsed());
    }

    #[test]
    fn timeout_kills_descendants_in_group() {
        let t0 = Instant::now();
        let (out, is_err) = run_bash_with_code(&cfg(), "sleep 10 & sleep 10 & wait", 1);
        assert!(is_err);
        assert!(out.contains("[timed out after 1s]"));
        assert!(t0.elapsed() < Duration::from_secs(4), "took {:?}", t0.elapsed());
    }

    #[test]
    fn cancel_kills_running_bash_promptly() {
        let cancel = Arc::new(AtomicBool::new(false));
        let c2 = cancel.clone();
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(150));
            c2.store(true, Ordering::Relaxed);
        });
        let t0 = Instant::now();
        let (out, is_err) =
            run_bash_streaming(&cfg(), "sleep 30", 60, Some(&cancel), None, None);
        assert!(is_err);
        assert!(out.contains("[stopped by user]"), "got: {out}");
        assert!(t0.elapsed() < Duration::from_secs(2), "took {:?}", t0.elapsed());
    }

    #[test]
    fn background_child_holding_stdout_does_not_hang() {
        let t0 = Instant::now();
        let (out, is_err) = run_bash_with_code(&cfg(), "sleep 4 & echo done", 30);
        assert!(!is_err, "got: {out}");
        assert!(out.contains("done"), "got: {out}");
        assert!(t0.elapsed() < Duration::from_secs(3), "took {:?}", t0.elapsed());
    }

    #[test]
    fn stdin_is_null_so_cat_does_not_steal_input() {
        let t0 = Instant::now();
        let (out, is_err) = run_bash_with_code(&cfg(), "cat", 5);
        assert!(!is_err, "got: {out}");
        assert!(t0.elapsed() < Duration::from_secs(3));
        let (out2, _) = run_bash_with_code(&cfg(), "read x; echo got:$x", 5);
        assert!(out2.contains("exit code: 0"), "got: {out2}");
    }

    #[test]
    fn sanitize_strips_ansi_and_collapses_cr_progress() {
        let raw = "\x1b[32mOK\x1b[0m\r\nloading 10%\rloading 50%\rloading 100%\r\n\x1b]0;title\x07café\n";
        let clean = sanitize_terminal_output(raw);
        assert_eq!(clean, "OK\nloading 100%\ncafé\n");
        let osc_st = "\x1b]8;;https://example.com\x1b\\link\x1b]8;;\x1b\\";
        assert_eq!(sanitize_terminal_output(osc_st), "link");
        assert_eq!(sanitize_terminal_output("line1\r\nline2\r\n"), "line1\nline2\n");
    }

    #[test]
    fn detect_destructive_bash_flags_danger_and_allows_normal_cmds() {
        let wd = Path::new("/tmp/folk-safe-repo");
        assert!(detect_destructive_bash("sudo pacman -Syu", wd).is_some());
        assert!(detect_destructive_bash("ls && sudo rm foo", wd).is_some());
        assert!(detect_destructive_bash("git push origin main", wd).is_some());
        assert!(detect_destructive_bash("git reset --hard HEAD~1", wd).is_some());
        assert!(detect_destructive_bash("git clean -fd", wd).is_some());
        assert!(detect_destructive_bash("git checkout -- .", wd).is_some());
        assert!(detect_destructive_bash("git restore .", wd).is_some());
        assert!(detect_destructive_bash("git branch -D feat", wd).is_some());
        assert!(detect_destructive_bash("rm -rf /", wd).is_some());
        assert!(detect_destructive_bash("rm -rf ~", wd).is_some());
        assert!(detect_destructive_bash("rm -rf ..", wd).is_some());
        assert!(detect_destructive_bash("rm -rf /home/user/other", wd).is_some());
        assert!(detect_destructive_bash("rm -rf /tmp/folk-safe-repo", wd).is_some());
        assert!(detect_destructive_bash("dd if=/dev/zero of=x", wd).is_some());
        assert!(detect_destructive_bash("chmod -R 777 .", wd).is_some());
        assert!(detect_destructive_bash("echo bad > /etc/hosts", wd).is_some());
        assert!(detect_destructive_bash("echo $(sudo rm -rf /)", wd).is_some());
        assert!(detect_destructive_bash("echo `git reset --hard`", wd).is_some());
        assert!(detect_destructive_bash("find . -name '*.rs' -delete", wd).is_some());
        assert!(detect_destructive_bash("rm -rf ~other/dir", wd).is_some());

        // Safe everyday commands inside workdir or /tmp subdirs stay unblocked.
        assert!(detect_destructive_bash("rg TODO src/", wd).is_none());
        assert!(detect_destructive_bash("cargo test --offline", wd).is_none());
        assert!(detect_destructive_bash("git status --short && git diff", wd).is_none());
        assert!(detect_destructive_bash("git add -A && git commit -m 'msg'", wd).is_none());
        assert!(detect_destructive_bash("rm -rf target/tmp", wd).is_none());
        assert!(detect_destructive_bash("rm -rf /tmp/folk-scratch-123", wd).is_none());
        assert!(detect_destructive_bash("echo 'sudo rm -rf /'", wd).is_none());
        assert!(detect_destructive_bash("git reset --soft HEAD~1", wd).is_none());
    }

    #[test]
    fn non_login_bash_merges_login_path_and_ignores_profile_banners() {
        let noisy = format!(
            "Welcome to Arch!\n{PATH_START_SENTINEL}/home/u/.cargo/bin:/usr/bin{PATH_END_SENTINEL}\nbye\n"
        );
        assert_eq!(
            extract_sentinel_path(&noisy).as_deref(),
            Some("/home/u/.cargo/bin:/usr/bin")
        );
        assert_eq!(
            merge_paths("/custom/bin:/usr/bin", "/home/u/.cargo/bin:/usr/bin:/usr/local/bin"),
            "/custom/bin:/usr/bin:/home/u/.cargo/bin:/usr/local/bin"
        );
        let (out, is_err) = run_bash_with_code(
            &cfg(),
            "shopt -q login_shell && echo LOGIN || echo NONLOGIN",
            5,
        );
        assert!(!is_err, "got: {out}");
        assert!(out.contains("NONLOGIN"), "expected non-login bash -c, got: {out}");
    }

    #[test]
    fn large_bash_read_guard_redirects_oversized_reads_and_fails_open() {
        let dir = std::env::temp_dir().join(format!(
            "folk-read-guard-{}-{}",
            std::process::id(),
            SPILL_SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let session_dir = std::env::temp_dir().join(format!(
            "folk-read-guard-session-{}-{}",
            std::process::id(),
            SPILL_SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let outside = std::env::temp_dir().join(format!(
            "folk-read-guard-outside-{}.txt",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&session_dir);
        fs::create_dir_all(dir.join("src")).unwrap();
        fs::create_dir_all(session_dir.join("outputs")).unwrap();

        let mut big_rs = String::from("pub struct Router {}\npub fn dispatch_request() {}\n");
        for i in 0..350 {
            big_rs.push_str(&format!("// body line {i}\n"));
        }
        fs::write(dir.join("src/big.rs"), &big_rs).unwrap();
        fs::write(dir.join("src/quoted file.rs"), &big_rs).unwrap();
        fs::write(dir.join("src/small.rs"), "pub fn tiny() {}\n".repeat(40)).unwrap();
        let spill_log = session_dir.join("outputs/t001_c01.txt");
        fs::write(&spill_log, "log line\n".repeat(400)).unwrap();
        fs::write(&outside, "external line\n".repeat(400)).unwrap();

        // Oversized un-piped reads must redirect with line count and inline outline.
        for cmd in [
            "cat src/big.rs",
            "cat -n src/big.rs",
            "nl -ba src/big.rs",
            "less src/big.rs",
            "more src/big.rs",
            "bat --style=plain src/big.rs",
            "bat -r 1:300 src/big.rs",
            "head -n 250 src/big.rs",
            "head -250 src/big.rs",
            "tail -n 200 src/big.rs",
            "tail -n +1 src/big.rs",
            "sed -n '1,300p' src/big.rs",
            "sed -n '1,$p' src/big.rs",
            "sed -ne '1,200p' src/big.rs",
            "LC_ALL=C cat \"src/quoted file.rs\"",
        ] {
            let msg = check_large_bash_read_with_threshold(cmd, &dir, Some(&session_dir), 300)
                .unwrap_or_else(|| panic!("expected guard to intercept `{cmd}`"));
            assert!(msg.contains("Large file read redirected"), "`{cmd}` -> {msg}");
            assert!(msg.contains("352 lines"), "`{cmd}` -> {msg}");
            assert!(msg.contains("dispatch_request"), "missing inline outline for `{cmd}` -> {msg}");
            assert!(msg.contains("\"mode\": \"read\""), "`{cmd}` -> {msg}");
            assert!(msg.contains("\"mode\": \"search\""), "`{cmd}` -> {msg}");
        }

        // Oversized session spill output redirects to `outputs/...` without workspace `search`.
        let spill_cmd = format!("cat {}", spill_log.display());
        let spill_msg =
            check_large_bash_read_with_threshold(&spill_cmd, &dir, Some(&session_dir), 300)
                .expect("expected guard to intercept oversized session spill");
        assert!(spill_msg.contains("outputs/t001_c01.txt"), "{spill_msg}");
        assert!(spill_msg.contains("400 lines"), "{spill_msg}");
        assert!(!spill_msg.contains("\"mode\": \"search\""), "{spill_msg}");
        assert!(spill_msg.contains("rg -n"), "{spill_msg}");

        // Small files, targeted slices, pipelines, redirections, edits, globs, and
        // external paths outside workdir/session outputs must fail open (`None`).
        for allowed in [
            "cat src/small.rs",
            "head src/big.rs",
            "tail src/big.rs",
            "head -n 80 src/big.rs",
            "tail -n 60 src/big.rs",
            "tail -n +300 src/big.rs",
            "tail -f src/big.rs",
            "sed -n '10,90p' src/big.rs",
            "sed -n '/dispatch_request/p' src/big.rs",
            "sed -i 's/foo/bar/g' src/big.rs",
            "bat -r 1:80 src/big.rs",
            "cat src/big.rs | rg dispatch_request",
            "cat src/big.rs > copy.rs",
            "cat src/big.rs && echo done",
            "cat src/*.rs",
            "cat src/does-not-exist.rs",
            "cat \"unclosed",
            "cat -",
            &format!("cat {}", outside.display()),
        ] {
            assert!(
                check_large_bash_read_with_threshold(allowed, &dir, Some(&session_dir), 300)
                    .is_none(),
                "expected guard to allow `{allowed}`"
            );
        }

        // Threshold 0 disables the guard cleanly.
        assert!(check_large_bash_read_with_threshold(
            "cat src/big.rs",
            &dir,
            Some(&session_dir),
            0
        )
        .is_none());

        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&session_dir);
        let _ = fs::remove_file(&outside);
    }
}
