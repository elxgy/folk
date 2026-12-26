use crate::agent::Config;
use std::fs;
use std::io::Read;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

// Raw libc kill(2) so a timed-out or cancelled command can be torn down as a
// whole process group (bash + its children), not just the bash process itself.
extern "C" {
    fn kill(pid: i32, sig: i32) -> i32;
}
const SIGKILL: i32 = 9;
const STREAM_CHUNK_CAP: usize = 4096;

/// Reader thread that drains a pipe into `buf` without holding its lock across
/// the blocking read, signals completion, and optionally forwards raw chunks
/// over `live_tx` for real-time UI streaming.
fn spawn_reader<R: Read + Send + 'static>(
    mut pipe: R,
    live_tx: Option<mpsc::Sender<String>>,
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
                        g.extend_from_slice(&chunk[..n]);
                    }
                    if let Some(ref ltx) = live_tx {
                        let text = String::from_utf8_lossy(&chunk[..n]).into_owned();
                        let _ = ltx.send(text);
                    }
                }
                Err(_) => break,
            }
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

pub fn run_bash_with_code(cfg: &Config, command: &str, timeout_secs: u64) -> (String, bool) {
    run_bash_streaming(cfg, command, timeout_secs, None, None, None)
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
    let mut child = match Command::new("bash")
        .arg("-lc")
        .arg(command)
        .current_dir(&cfg.workdir)
        // never inherit the agent's stdin: in MCP/ACP it is the JSON-RPC pipe
        // and in interactive CLI mode it is the user's next task line
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        // own process group (pgid == pid) so timeouts/cancels kill descendants
        .process_group(0)
        .spawn()
    {
        Ok(c) => c,
        Err(e) => return (format!("failed to spawn bash: {}", e), true),
    };
    let (live_tx, live_rx) = if on_chunk.is_some() {
        let (tx, rx) = mpsc::channel();
        (Some(tx), Some(rx))
    } else {
        (None, None)
    };
    let (stdout, stdout_done) = match child.stdout.take() {
        Some(h) => {
            let (b, rx) = spawn_reader(h, live_tx.clone());
            (Some(b), Some(rx))
        }
        None => (None, None),
    };
    let (stderr, stderr_done) = match child.stderr.take() {
        Some(h) => {
            let (b, rx) = spawn_reader(h, live_tx);
            (Some(b), Some(rx))
        }
        None => (None, None),
    };

    let start = Instant::now();
    let (timed_out, was_cancelled, code) = loop {
        if let Some(ref lrx) = live_rx {
            drain_live(lrx, on_chunk);
        }
        match child.try_wait() {
            Ok(Some(status)) => break (false, false, status.code()),
            Ok(None) => {
                if cancel.map(|c| c.load(Ordering::Relaxed)).unwrap_or(false) {
                    unsafe {
                        kill(-(child.id() as i32), SIGKILL);
                    }
                    let _ = child.kill();
                    let _ = child.wait();
                    break (false, true, None);
                }
                if start.elapsed() >= Duration::from_secs(timeout_secs) {
                    unsafe {
                        kill(-(child.id() as i32), SIGKILL);
                    }
                    let _ = child.kill();
                    let _ = child.wait();
                    break (true, false, None);
                }
                thread::sleep(Duration::from_millis(50));
            }
            Err(e) => return (format!("poll failed: {}", e), true),
        }
    };
    let grace = if timed_out || was_cancelled {
        Duration::from_secs(1)
    } else {
        Duration::from_millis(300)
    };
    if let Some(rx) = stdout_done {
        let _ = rx.recv_timeout(grace);
    }
    if let Some(rx) = stderr_done {
        let _ = rx.recv_timeout(grace);
    }
    if let Some(ref lrx) = live_rx {
        drain_live(lrx, on_chunk);
    }
    let out = stdout
        .as_ref()
        .map(|b| {
            b.lock()
                .map(|g| String::from_utf8_lossy(&g).into_owned())
                .unwrap_or_default()
        })
        .unwrap_or_default();
    let err = stderr
        .as_ref()
        .map(|b| {
            b.lock()
                .map(|g| String::from_utf8_lossy(&g).into_owned())
                .unwrap_or_default()
        })
        .unwrap_or_default();

    let mut result = String::new();
    if was_cancelled {
        result.push_str("[stopped by user]\n");
    } else if timed_out {
        result.push_str(&format!("[timed out after {}s]\n", timeout_secs));
    } else if let Some(c) = code {
        result.push_str(&format!("exit code: {}\n", c));
    } else {
        result.push_str("exit code: ?\n");
    }
    result.push_str(&out);
    if !err.trim().is_empty() {
        result.push_str("\n[stderr]\n");
        result.push_str(&err);
    }
    let is_error = was_cancelled || timed_out || matches!(code, Some(c) if c != 0);
    let cleaned = sanitize_terminal_output(&result);
    if cleaned.chars().count() > cfg.max_output_chars {
        if let Some(p) = spill_path {
            if let Some(parent) = p.parent() {
                let _ = fs::create_dir_all(parent);
            }
            let _ = fs::write(p, &result);
            return (
                truncate_middle_with_existing_spill(&cleaned, cfg.max_output_chars, Some(p)),
                is_error,
            );
        }
    }
    (
        truncate_middle(&cleaned, cfg.max_output_chars, spill_path),
        is_error,
    )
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
        fs::write(p, s).ok().map(|_| p.display().to_string())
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
}
