use super::{
    classify_oracle_error, opencode_bin, opencode_server_url, spawn_pipe_reader,
    terminate_process_group, MAX_ORACLE_CAPTURE_BYTES,
};
use crate::agent::bash::truncate_middle;
use crate::agent::Config;
use crate::http::CANCELLED_ERR;
use crate::json::Value;
use std::fs;
use std::io::ErrorKind;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

const MAX_ORACLE_FILES: usize = 5;
const MAX_DIFF_CHARS: usize = 24_000;

/// Build `OPENCODE_CONFIG_CONTENT` ensuring OpenCode background compaction is disabled
/// without clobbering any existing JSON keys configured by the user.
pub(crate) fn build_opencode_config_content(existing: Option<&str>) -> String {
    if let Some(raw) = existing.map(str::trim).filter(|s| !s.is_empty()) {
        if let Ok(Value::Obj(mut entries)) = crate::json::parse(raw) {
            let mut found_compaction = false;
            for (k, v) in &mut entries {
                if k == "compaction" {
                    found_compaction = true;
                    if let Value::Obj(ref mut c_entries) = v {
                        let mut found_bg = false;
                        for (ck, cv) in c_entries.iter_mut() {
                            if ck == "background" {
                                *cv = Value::Bool(false);
                                found_bg = true;
                            }
                        }
                        if !found_bg {
                            c_entries.push(("background".to_string(), Value::Bool(false)));
                        }
                    } else {
                        *v = Value::obj(vec![("background".to_string(), Value::Bool(false))]);
                    }
                }
            }
            if !found_compaction {
                entries.push((
                    "compaction".to_string(),
                    Value::obj(vec![("background".to_string(), Value::Bool(false))]),
                ));
            }
            return Value::Obj(entries).to_json();
        }
    }
    r#"{"compaction":{"background":false}}"#.to_string()
}

#[derive(Clone, Debug, PartialEq)]
pub struct OracleConfig {
    /// "off" | "confirm" | "auto"
    pub mode: String,
    /// OpenCode model slug ("provider/model" or "provider/model#variant"); empty uses OpenCode's default.
    pub model: String,
    /// Optional read-only OpenCode agent name (e.g. "plan")
    pub agent: String,
    pub max_calls: usize,
    pub timeout_secs: u64,
}

impl Default for OracleConfig {
    fn default() -> Self {
        Self {
            mode: "off".to_string(),
            model: String::new(),
            agent: "plan".to_string(),
            max_calls: 3,
            timeout_secs: 180,
        }
    }
}

impl OracleConfig {
    pub fn is_enabled(&self) -> bool {
        matches!(
            self.mode.trim().to_ascii_lowercase().as_str(),
            "confirm" | "auto"
        )
    }

    pub fn model_display(&self) -> String {
        if !self.model.trim().is_empty() {
            self.model.trim().to_string()
        } else {
            "opencode default".to_string()
        }
    }
}

#[derive(Clone, Debug)]
pub struct OracleRequest {
    pub kind: String,
    pub question: String,
    pub files: Vec<String>,
    pub include_diff: bool,
    pub model_label: String,
}

pub(super) fn validate_workspace_files(
    workdir: &Path,
    files: &[String],
) -> Result<Vec<(String, PathBuf)>, String> {
    let root = fs::canonicalize(workdir).unwrap_or_else(|_| workdir.to_path_buf());
    let mut out = Vec::new();
    for raw in files.iter().take(MAX_ORACLE_FILES) {
        let rel = raw.trim();
        if rel.is_empty() {
            continue;
        }
        let candidate = Path::new(rel);
        if candidate.is_absolute() {
            return Err(format!("oracle file must be workspace-relative: {rel}"));
        }
        let joined = root.join(candidate);
        let canon = fs::canonicalize(&joined)
            .map_err(|e| format!("cannot read oracle file '{rel}': {e}"))?;
        if !canon.starts_with(&root) {
            return Err(format!("oracle file escapes workspace: {rel}"));
        }
        if !canon.is_file() {
            return Err(format!("oracle file is not a regular file: {rel}"));
        }
        out.push((rel.to_string(), canon));
    }
    Ok(out)
}

fn read_git_diff_bounded(workdir: &Path) -> Result<Option<String>, String> {
    let mut cmd = Command::new("git");
    cmd.arg("-C").arg(workdir).args(["diff"]);
    let out = crate::agent::bounded_output(
        &mut cmd,
        Duration::from_secs(10),
        MAX_ORACLE_CAPTURE_BYTES,
    )
    .map_err(|e| format!("cannot collect Oracle diff preview: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "cannot read Oracle diff preview: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    if text.trim().is_empty() {
        Ok(None)
    } else {
        let omitted = text.chars().count().saturating_sub(MAX_DIFF_CHARS);
        let preview = truncate_middle(&text, MAX_DIFF_CHARS, None);
        if omitted > 0 {
            Ok(Some(format!(
                "{preview}\n[Oracle diff preview omitted {omitted} middle characters. The complete diff was not sent.]"
            )))
        } else {
            Ok(Some(preview))
        }
    }
}

fn build_oracle_prompt(req: &OracleRequest, diff: Option<&str>) -> String {
    let mut p = format!(
        "You are a read-only senior advisor consulted by a local coding agent. \
         Do NOT edit files or run destructive commands. Return concise, concrete \
         analysis, diagnosis, or review findings with file:line references.\n\n\
         Consultation kind: {}\n\nQuestion:\n{}",
        req.kind, req.question
    );
    if let Some(d) = diff {
        p.push_str("\n\nGit diff:\n```diff\n");
        p.push_str(d);
        p.push_str("\n```");
    }
    p
}

/// Extract assistant text blocks from `opencode run --format json` JSONL/JSON output,
/// falling back cleanly to raw trimmed stdout when unparseable.
pub(crate) fn parse_opencode_output(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let mut texts: Vec<String> = Vec::new();
    let mut saw_json = false;
    for line in trimmed.lines() {
        let l = line.trim();
        if !l.starts_with('{') {
            continue;
        }
        let Ok(v) = crate::json::parse(l) else {
            continue;
        };
        saw_json = true;
        if let Some(part) = v.get("part") {
            let ptype = part.get_str("type").unwrap_or("");
            if ptype == "text" || ptype.is_empty() {
                if let Some(t) = part.get_str("text").filter(|s| !s.trim().is_empty()) {
                    texts.push(t.to_string());
                }
            }
        } else if v.get_str("type") == Some("text") {
            if let Some(t) = v.get_str("text").filter(|s| !s.trim().is_empty()) {
                texts.push(t.to_string());
            }
        } else if let Some(t) = v.get_str("content").filter(|s| !s.trim().is_empty()) {
            texts.push(t.to_string());
        } else if let Some(parts) = v.get("parts").and_then(|p| p.as_arr()) {
            for p in parts {
                if p.get_str("type").unwrap_or("text") == "text" {
                    if let Some(t) = p.get_str("text").filter(|s| !s.trim().is_empty()) {
                        texts.push(t.to_string());
                    }
                }
            }
        }
    }
    if !texts.is_empty() {
        texts.join("\n").trim().to_string()
    } else if saw_json {
        if let Ok(v) = crate::json::parse(trimmed) {
            if let Some(t) = v
                .get_str("response")
                .or_else(|| v.get_str("text"))
                .or_else(|| v.get_str("content"))
            {
                return t.trim().to_string();
            }
        }
        trimmed.to_string()
    } else {
        trimmed.to_string()
    }
}

fn run_opencode_oracle(
    cfg: &Config,
    req: &OracleRequest,
    files: &[(String, PathBuf)],
    diff: Option<&str>,
    cancel: Option<&AtomicBool>,
) -> Result<String, String> {
    let bin = opencode_bin();
    let prompt = build_oracle_prompt(req, diff);
    let mut cmd = Command::new(&bin);
    cmd.args(["run", "--archived", "--format", "json"]);
    if let Some(server_url) = opencode_server_url() {
        cmd.args(["--server", &server_url]);
    }
    let existing_oc_cfg = std::env::var("OPENCODE_CONFIG_CONTENT").ok();
    cmd.env(
        "OPENCODE_CONFIG_CONTENT",
        build_opencode_config_content(existing_oc_cfg.as_deref()),
    );
    if !cfg.oracle.model.trim().is_empty() {
        cmd.args(["--model", cfg.oracle.model.trim()]);
    }
    if !cfg.oracle.agent.trim().is_empty() {
        cmd.args(["--agent", cfg.oracle.agent.trim()]);
    }
    for (_, abs) in files {
        cmd.arg("--file").arg(abs);
    }
    cmd.arg(&prompt)
        .current_dir(&cfg.workdir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0);
    crate::agent::configure_child(&mut cmd);

    let mut child = cmd.spawn().map_err(|e| {
        if e.kind() == ErrorKind::NotFound {
            "OpenCode CLI (`opencode`) is not installed or not on PATH.".to_string()
        } else {
            format!("failed to launch '{bin}': {e}")
        }
    })?;
    let (stdout, out_done) = match child.stdout.take() {
        Some(h) => {
            let (b, rx) = spawn_pipe_reader(h, MAX_ORACLE_CAPTURE_BYTES);
            (Some(b), Some(rx))
        }
        None => (None, None),
    };
    let (stderr, err_done) = match child.stderr.take() {
        Some(h) => {
            let (b, rx) = spawn_pipe_reader(h, MAX_ORACLE_CAPTURE_BYTES);
            (Some(b), Some(rx))
        }
        None => (None, None),
    };

    let timeout = Duration::from_secs(cfg.oracle.timeout_secs.max(10));
    let start = Instant::now();
    let (timed_out, cancelled, code) = loop {
        match child.try_wait() {
            Ok(Some(st)) => break (false, false, st.code()),
            Ok(None) => {
                if cancel.map(|c| c.load(Ordering::Relaxed)).unwrap_or(false) {
                    terminate_process_group(&mut child);
                    break (false, true, None);
                }
                if start.elapsed() >= timeout {
                    terminate_process_group(&mut child);
                    break (true, false, None);
                }
                thread::sleep(Duration::from_millis(50));
            }
            Err(e) => return Err(format!("oracle poll failed: {e}")),
        }
    };
    let stdout_closed = out_done
        .map(|rx| rx.recv_timeout(Duration::from_secs(1)).is_ok())
        .unwrap_or(true);
    let stderr_closed = err_done
        .map(|rx| rx.recv_timeout(Duration::from_secs(1)).is_ok())
        .unwrap_or(true);
    if !stdout_closed || !stderr_closed {
        terminate_process_group(&mut child);
        return Err("OpenCode output pipe did not close".to_string());
    }
    if cancelled {
        return Err(CANCELLED_ERR.to_string());
    }
    if timed_out {
        return Err(format!("oracle timed out after {}s", timeout.as_secs()));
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
    if out.len() > MAX_ORACLE_CAPTURE_BYTES || err.len() > MAX_ORACLE_CAPTURE_BYTES {
        return Err(format!(
            "OpenCode output exceeded the {} MiB capture limit",
            MAX_ORACLE_CAPTURE_BYTES / (1024 * 1024)
        ));
    }
    if !matches!(code, Some(0)) {
        let detail = if !err.trim().is_empty() {
            err.trim().to_string()
        } else {
            out.trim().to_string()
        };
        let classified = classify_oracle_error(&detail);
        return Err(format!(
            "oracle exited with {:?}: {}",
            code,
            truncate_middle(&classified, 2000, None)
        ));
    }
    let parsed = parse_opencode_output(&out);
    if parsed.is_empty() {
        Ok("(oracle returned an empty response)".to_string())
    } else {
        Ok(truncate_middle(
            &parsed,
            cfg.max_output_chars.min(20_000),
            None,
        ))
    }
}

/// Build a structured read-only planning prompt for OpenCode Oracle before
/// handing implementation off to the local model.
pub fn build_oracle_plan_question(task: &str, repo_map: &str) -> String {
    let mut out = format!(
        "Create a crisp, minimal 3-7 step implementation plan for the task below. \
         Cite exact file paths and a static verification command. End with a \
         `## Steps` section containing numbered checklist lines (`1. ...`).\n\n\
         Task:\n{}",
        task.trim()
    );
    let map_trim = repo_map.trim();
    if !map_trim.is_empty() && !map_trim.starts_with("No matching ") {
        let excerpt: String = map_trim.chars().take(3000).collect();
        out.push_str("\n\nWorkspace outline (repo_map):\n```\n");
        out.push_str(&excerpt);
        out.push_str("\n```");
    }
    out
}

/// Extract concise checklist step goals from an Oracle plan reply.
pub fn parse_oracle_plan_steps(reply: &str) -> Vec<String> {
    let lines: Vec<&str> = reply.lines().collect();
    let mut slice: &[&str] = &lines;
    for (idx, line) in lines.iter().enumerate() {
        let low = line.trim().to_ascii_lowercase();
        if matches!(
            low.as_str(),
            "## steps" | "### steps" | "## plan" | "### plan"
        ) {
            let start = idx + 1;
            let end = lines[start..]
                .iter()
                .position(|l| l.trim().starts_with('#'))
                .map(|off| start + off)
                .unwrap_or(lines.len());
            slice = &lines[start..end];
            break;
        }
    }
    let clean_item = |raw: &str| -> String {
        let stripped = raw
            .replace("**", "")
            .replace('`', "")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        stripped.chars().take(120).collect()
    };
    let mut out: Vec<String> = Vec::new();
    for raw in slice {
        let t = raw.trim();
        let body = if let Some(rest) = t
            .strip_prefix("- [ ] ")
            .or_else(|| t.strip_prefix("- [x] "))
            .or_else(|| t.strip_prefix("- [X] "))
            .or_else(|| t.strip_prefix("* [ ] "))
        {
            Some(rest)
        } else if let Some(rest) = t.strip_prefix("- ").or_else(|| t.strip_prefix("* ")) {
            Some(rest)
        } else {
            let digits_end = t.find(|c: char| !c.is_ascii_digit()).unwrap_or(0);
            if digits_end > 0 {
                let tail = &t[digits_end..];
                tail.strip_prefix(". ").or_else(|| tail.strip_prefix(") "))
            } else {
                None
            }
        };
        if let Some(b) = body {
            let cleaned = clean_item(b);
            if !cleaned.is_empty() && !out.iter().any(|x| x == &cleaned) {
                out.push(cleaned);
                if out.len() >= 10 {
                    break;
                }
            }
        }
    }
    out
}

pub fn run_oracle(
    cfg: &Config,
    req: &OracleRequest,
    cancel: Option<&AtomicBool>,
) -> Result<String, String> {
    if req.question.trim().is_empty() {
        return Err("oracle question is empty".to_string());
    }
    let files = validate_workspace_files(&cfg.workdir, &req.files)?;
    let diff = if req.include_diff {
        read_git_diff_bounded(&cfg.workdir)?
    } else {
        None
    };
    run_opencode_oracle(cfg, req, &files, diff.as_deref(), cancel)
}

/// Persist a direct `/oracle <question>` consultation into `transcript.json` so
/// reloads keep it and the local model sees the advisor's answer on the next turn.
pub fn append_oracle_exchange(
    cfg: &Config,
    session_dir: &Path,
    kind: &str,
    model: &str,
    question: &str,
    reply: &str,
) {
    let tpath = session_dir.join("transcript.json");
    let mut msgs = crate::agent::load_transcript_file(&tpath);
    if msgs.is_empty() {
        msgs.push(crate::agent::system_message_with_options(
            &tpath.display().to_string(),
            &cfg.workdir,
            cfg.oracle.is_enabled(),
            false,
        ));
    }
    msgs.push(Value::obj(vec![
        ("role".into(), Value::str("user")),
        (
            "content".into(),
            Value::str(format!("[Oracle consultation ({kind})]: {question}")),
        ),
    ]));
    msgs.push(Value::obj(vec![
        ("role".into(), Value::str("assistant")),
        (
            "content".into(),
            Value::str(format!("[Oracle ({model})]:\n{reply}")),
        ),
    ]));
    let mut wcfg = cfg.clone();
    wcfg.session_dir = Some(session_dir.to_path_buf());
    let _ = crate::agent::transcript::write_transcript(&wcfg, &msgs);
}
