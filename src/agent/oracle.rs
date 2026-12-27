use crate::agent::bash::{sanitize_terminal_output, truncate_middle};
use crate::agent::Config;
use crate::http::CANCELLED_ERR;
use crate::json::Value;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{ErrorKind, Read};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

extern "C" {
    fn kill(pid: i32, sig: i32) -> i32;
}
const SIGTERM: i32 = 15;
const SIGKILL: i32 = 9;
const TERMINATE_GRACE_MS: u64 = 1000;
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

/// Redact any known secrets and classify SQLite contention errors clearly.
pub(crate) fn classify_oracle_error(raw: &str) -> String {
    let mut cleaned = raw.trim().to_string();
    for var in ["OPENCODE_PASSWORD", "OPENCODE_API_KEY"] {
        if let Ok(pw) = std::env::var(var) {
            let pw = pw.trim();
            if !pw.is_empty() {
                cleaned = cleaned.replace(pw, "[REDACTED]");
            }
        }
    }
    let low = cleaned.to_ascii_lowercase();
    if low.contains("sqlite_busy") || low.contains("database is locked") {
        format!(
            "OpenCode database is busy (another opencode process holds the lock — retry shortly): {cleaned}"
        )
    } else {
        cleaned
    }
}

/// Gracefully terminate a process group: SIGTERM, wait up to 1s (matching T3's
/// OPENCODE_SERVER_TERMINATE_GRACE), then escalate to SIGKILL if still alive.
fn terminate_process_group(child: &mut std::process::Child) {
    let pgid = -(child.id() as i32);
    unsafe {
        kill(pgid, SIGTERM);
    }
    let deadline = Instant::now() + Duration::from_millis(TERMINATE_GRACE_MS);
    loop {
        match child.try_wait() {
            Ok(Some(_)) => return,
            Ok(None) if Instant::now() < deadline => {
                thread::sleep(Duration::from_millis(25));
            }
            _ => break,
        }
    }
    unsafe {
        kill(pgid, SIGKILL);
    }
    let _ = child.kill();
    let _ = child.wait();
}

#[derive(Clone, Debug, PartialEq)]
pub struct OpenCodeModelInfo {
    pub slug: String,
    pub name: String,
    pub provider: String,
    pub variants: Vec<String>,
    pub is_default: bool,
    pub deprecated: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct OpenCodeAgentInfo {
    pub id: String,
    pub name: String,
    pub mode: String,
    pub read_only: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct OpenCodeCatalog {
    pub version: String,
    pub default_model: Option<String>,
    pub models: Vec<OpenCodeModelInfo>,
    pub agents: Vec<OpenCodeAgentInfo>,
}

/// Split `"provider/model#variant"` into `(base_slug, Some(variant))`.
/// Empty variant tails (e.g. `"provider/model#"`) return `None`.
pub fn split_oracle_model_variant(spec: &str) -> (&str, Option<&str>) {
    let trimmed = spec.trim();
    if let Some((base, var)) = trimmed.split_once('#') {
        let base = base.trim();
        let var = var.trim();
        if !var.is_empty() {
            return (base, Some(var));
        }
        return (base, None);
    }
    (trimmed, None)
}

/// Join a base `"provider/model"` slug and optional reasoning variant with `'#'`.
pub fn format_oracle_model_variant(base: &str, variant: Option<&str>) -> String {
    let base = base.trim();
    match variant.map(str::trim).filter(|v| !v.is_empty()) {
        Some(v) => format!("{base}#{v}"),
        None => base.to_string(),
    }
}

fn opencode_bin() -> String {
    crate::agent::env_var("OPENCODE_BIN")
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "opencode".to_string())
}

fn opencode_server_url() -> Option<String> {
    crate::agent::env_var("OPENCODE_SERVER")
        .or_else(|| crate::agent::env_var("OPENCODE_ATTACH_URL"))
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn run_opencode_cli(
    bin: &str,
    args: &[&str],
    workdir: &Path,
    timeout: Duration,
) -> Result<String, String> {
    let mut cmd = Command::new(bin);
    cmd.args(args)
        .current_dir(workdir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0);
    let mut child = cmd.spawn().map_err(|e| {
        if e.kind() == ErrorKind::NotFound {
            "OpenCode CLI (`opencode`) is not installed or not on PATH.".to_string()
        } else {
            format!("failed to launch '{bin}': {e}")
        }
    })?;
    let (stdout, out_done) = match child.stdout.take() {
        Some(h) => {
            let (b, rx) = spawn_pipe_reader(h);
            (Some(b), Some(rx))
        }
        None => (None, None),
    };
    let (stderr, err_done) = match child.stderr.take() {
        Some(h) => {
            let (b, rx) = spawn_pipe_reader(h);
            (Some(b), Some(rx))
        }
        None => (None, None),
    };
    let start = Instant::now();
    let (timed_out, code) = loop {
        match child.try_wait() {
            Ok(Some(st)) => break (false, st.code()),
            Ok(None) => {
                if start.elapsed() >= timeout {
                    terminate_process_group(&mut child);
                    break (true, None);
                }
                thread::sleep(Duration::from_millis(25));
            }
            Err(e) => return Err(format!("opencode poll failed: {e}")),
        }
    };
    if let Some(rx) = out_done {
        let _ = rx.recv_timeout(Duration::from_secs(1));
    }
    if let Some(rx) = err_done {
        let _ = rx.recv_timeout(Duration::from_secs(1));
    }
    if timed_out {
        return Err(format!("opencode timed out after {}s", timeout.as_secs()));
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
    if !matches!(code, Some(0)) {
        let detail = if !err.trim().is_empty() {
            err.trim().to_string()
        } else {
            out.trim().to_string()
        };
        return Err(classify_oracle_error(&detail));
    }
    Ok(out)
}

pub(crate) fn parse_opencode_version(raw: &str) -> String {
    let line = raw
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("");
    let rest = line
        .strip_prefix("opencode")
        .or_else(|| line.strip_prefix("OpenCode"))
        .map(str::trim)
        .unwrap_or(line);
    rest.strip_prefix('v')
        .or_else(|| rest.strip_prefix('V'))
        .unwrap_or(rest)
        .trim()
        .split_whitespace()
        .next()
        .unwrap_or("")
        .to_string()
}

pub(crate) fn parse_opencode_providers(raw: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let Ok(v) = crate::json::parse(raw.trim()) else {
        return map;
    };
    let Some(arr) = v.get("data").and_then(|d| d.as_arr()) else {
        return map;
    };
    for item in arr {
        let Some(id) = item.get_str("id").map(str::trim).filter(|s| !s.is_empty()) else {
            continue;
        };
        let name = item
            .get_str("name")
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(id);
        map.insert(id.to_string(), name.to_string());
    }
    map
}

pub(crate) fn parse_opencode_default_model(raw: &str) -> Option<String> {
    let v = crate::json::parse(raw.trim()).ok()?;
    let data = v.get("data")?;
    let provider_id = data.get_str("providerID").map(str::trim).filter(|s| !s.is_empty())?;
    let model_id = data
        .get_str("id")
        .or_else(|| data.get_str("modelID"))
        .map(str::trim)
        .filter(|s| !s.is_empty())?;
    Some(format!("{provider_id}/{model_id}"))
}

pub(crate) fn parse_opencode_agents(raw: &str) -> Vec<OpenCodeAgentInfo> {
    let Ok(v) = crate::json::parse(raw.trim()) else {
        return Vec::new();
    };
    let Some(arr) = v.get("data").and_then(|d| d.as_arr()) else {
        return Vec::new();
    };
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for item in arr {
        if matches!(item.get("hidden"), Some(Value::Bool(true))) {
            continue;
        }
        let mode = item.get_str("mode").unwrap_or("").trim();
        if mode != "primary" && mode != "all" {
            continue;
        }
        let Some(id) = item.get_str("id").map(str::trim).filter(|s| !s.is_empty()) else {
            continue;
        };
        if !seen.insert(id.to_string()) {
            continue;
        }
        let name = item
            .get_str("name")
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(id);
        let read_only = if let Some(perms) = item
            .get("permissions")
            .and_then(|p| p.as_arr())
            .filter(|a| !a.is_empty())
        {
            let mut edit_allowed = true;
            for rule in perms {
                let action = rule.get_str("action").unwrap_or("").trim();
                let resource = rule.get_str("resource").unwrap_or("").trim();
                let effect = rule.get_str("effect").unwrap_or("").trim();
                if (action == "*" || action == "edit") && resource == "*" {
                    edit_allowed = effect == "allow";
                }
            }
            !edit_allowed
        } else {
            id.eq_ignore_ascii_case("plan")
                || item
                    .get_str("description")
                    .map(|d| d.to_ascii_lowercase().contains("read-only"))
                    .unwrap_or(false)
        };
        out.push(OpenCodeAgentInfo {
            id: id.to_string(),
            name: name.to_string(),
            mode: mode.to_string(),
            read_only,
        });
    }
    out.sort_by(|a, b| {
        let ap = if a.id == "plan" { 0 } else { 1 };
        let bp = if b.id == "plan" { 0 } else { 1 };
        ap.cmp(&bp)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    out
}

pub(crate) fn parse_opencode_api_models(
    raw: &str,
    providers: &HashMap<String, String>,
    default_slug: Option<&str>,
) -> Vec<OpenCodeModelInfo> {
    let Ok(v) = crate::json::parse(raw.trim()) else {
        return Vec::new();
    };
    let Some(arr) = v.get("data").and_then(|d| d.as_arr()) else {
        return Vec::new();
    };
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for item in arr {
        if matches!(item.get("enabled"), Some(Value::Bool(false))) {
            continue;
        }
        let Some(provider_id) = item
            .get_str("providerID")
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        let Some(model_id) = item
            .get_str("id")
            .or_else(|| item.get_str("modelID"))
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        let slug = format!("{provider_id}/{model_id}");
        if !seen.insert(slug.clone()) {
            continue;
        }
        let name = item
            .get_str("name")
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(model_id)
            .to_string();
        let provider = providers
            .get(provider_id)
            .cloned()
            .unwrap_or_else(|| provider_id.to_string());
        let mut variants = Vec::new();
        if let Some(vars) = item.get("variants").and_then(|x| x.as_arr()) {
            for var in vars {
                if let Some(vid) = var.get_str("id").map(str::trim).filter(|s| !s.is_empty()) {
                    if !variants.iter().any(|x: &String| x == vid) {
                        variants.push(vid.to_string());
                    }
                }
            }
        }
        let deprecated = item.get_str("status").map(|s| s == "deprecated").unwrap_or(false);
        let is_default = default_slug == Some(slug.as_str());
        out.push(OpenCodeModelInfo {
            slug,
            name,
            provider,
            variants,
            is_default,
            deprecated,
        });
    }
    out.sort_by(|a, b| {
        a.deprecated
            .cmp(&b.deprecated)
            .then_with(|| a.provider.to_lowercase().cmp(&b.provider.to_lowercase()))
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    out
}

pub(crate) fn parse_opencode_models_output(raw: &str) -> Vec<OpenCodeModelInfo> {
    let cleaned = sanitize_terminal_output(raw);
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for line in cleaned.lines() {
        let s = line.trim();
        if s.is_empty()
            || s.chars().any(char::is_whitespace)
            || s.starts_with('-')
            || s.starts_with('[')
        {
            continue;
        }
        let Some((provider, name)) = s.split_once('/') else {
            continue;
        };
        if provider.is_empty() || name.is_empty() {
            continue;
        }
        if !seen.insert(s.to_string()) {
            continue;
        }
        out.push(OpenCodeModelInfo {
            slug: s.to_string(),
            name: name.to_string(),
            provider: provider.to_string(),
            variants: Vec::new(),
            is_default: false,
            deprecated: false,
        });
    }
    out.sort_by(|a, b| {
        a.provider
            .to_lowercase()
            .cmp(&b.provider.to_lowercase())
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    out
}

/// Probe the installed OpenCode CLI for version, real models, variants, default model,
/// and primary agents. Uses OpenCode v2 `api GET` endpoints with a cold-daemon settle
/// retry and falls back to plain `opencode models`.
pub fn probe_opencode(workdir: &Path) -> Result<OpenCodeCatalog, String> {
    let bin = opencode_bin();
    let server = opencode_server_url();
    let cwd = if workdir.is_dir() {
        workdir
    } else {
        Path::new(".")
    };

    let version_raw = run_opencode_cli(&bin, &["--version"], cwd, Duration::from_secs(8))?;
    let version = parse_opencode_version(&version_raw);

    fn with_prefix<'a>(server: Option<&'a str>, tail: &[&'a str]) -> Vec<&'a str> {
        let mut args = Vec::with_capacity(tail.len() + 2);
        if let Some(u) = server {
            args.push("--server");
            args.push(u);
        }
        args.extend_from_slice(tail);
        args
    }

    let mut raw_models: Option<String> = None;
    let empty_providers = HashMap::new();
    for attempt in 0..3 {
        let args = with_prefix(server.as_deref(), &["api", "GET", "/api/model"]);
        match run_opencode_cli(&bin, &args, cwd, Duration::from_secs(8)) {
            Ok(out) => {
                let parsed = parse_opencode_api_models(&out, &empty_providers, None);
                raw_models = Some(out);
                if !parsed.is_empty() || attempt == 2 {
                    break;
                }
                thread::sleep(Duration::from_millis(350));
            }
            Err(_) => break,
        }
    }

    let (providers_res, default_res, agents_res) = if raw_models.is_some() {
        thread::scope(|s| {
            let bin_ref = bin.as_str();
            let server_ref = server.as_deref();
            let p_handle = s.spawn(move || {
                let mut args = Vec::with_capacity(5);
                if let Some(u) = server_ref {
                    args.push("--server");
                    args.push(u);
                }
                args.extend_from_slice(&["api", "GET", "/api/provider"]);
                run_opencode_cli(bin_ref, &args, cwd, Duration::from_secs(8)).ok()
            });
            let d_handle = s.spawn(move || {
                let mut args = Vec::with_capacity(5);
                if let Some(u) = server_ref {
                    args.push("--server");
                    args.push(u);
                }
                args.extend_from_slice(&["api", "GET", "/api/model/default"]);
                run_opencode_cli(bin_ref, &args, cwd, Duration::from_secs(8)).ok()
            });
            let a_handle = s.spawn(move || {
                let mut args = Vec::with_capacity(5);
                if let Some(u) = server_ref {
                    args.push("--server");
                    args.push(u);
                }
                args.extend_from_slice(&["api", "GET", "/api/agent"]);
                run_opencode_cli(bin_ref, &args, cwd, Duration::from_secs(8)).ok()
            });
            (
                p_handle.join().ok().flatten(),
                d_handle.join().ok().flatten(),
                a_handle.join().ok().flatten(),
            )
        })
    } else {
        (None, None, None)
    };

    let providers = providers_res
        .as_deref()
        .map(parse_opencode_providers)
        .unwrap_or_default();
    let default_model = default_res
        .as_deref()
        .and_then(parse_opencode_default_model);
    let agents = agents_res
        .as_deref()
        .map(parse_opencode_agents)
        .unwrap_or_default();

    let mut models = raw_models
        .as_deref()
        .map(|raw| parse_opencode_api_models(raw, &providers, default_model.as_deref()))
        .unwrap_or_default();

    if models.is_empty() {
        let args = with_prefix(server.as_deref(), &["models"]);
        let out = run_opencode_cli(&bin, &args, cwd, Duration::from_secs(12))?;
        models = parse_opencode_models_output(&out);
        if let Some(ref def) = default_model {
            for m in &mut models {
                m.is_default = m.slug == *def;
            }
        }
    }

    Ok(OpenCodeCatalog {
        version,
        default_model,
        models,
        agents,
    })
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
        matches!(self.mode.trim().to_ascii_lowercase().as_str(), "confirm" | "auto")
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

fn validate_workspace_files(workdir: &Path, files: &[String]) -> Result<Vec<(String, PathBuf)>, String> {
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

fn read_git_diff(workdir: &Path) -> Option<String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(workdir)
        .args(["diff"])
        .stdin(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    if text.trim().is_empty() {
        None
    } else {
        Some(truncate_middle(&text, MAX_DIFF_CHARS, None))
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

fn spawn_pipe_reader<R: Read + Send + 'static>(mut pipe: R) -> (Arc<Mutex<Vec<u8>>>, mpsc::Receiver<()>) {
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
                }
                Err(_) => break,
            }
        }
        let _ = tx.send(());
    });
    (buf, rx)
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

        let mut child = cmd.spawn().map_err(|e| {
        if e.kind() == ErrorKind::NotFound {
            "OpenCode CLI (`opencode`) is not installed or not on PATH.".to_string()
        } else {
            format!("failed to launch '{bin}': {e}")
        }
    })?;
    let (stdout, out_done) = match child.stdout.take() {
        Some(h) => {
            let (b, rx) = spawn_pipe_reader(h);
            (Some(b), Some(rx))
        }
        None => (None, None),
    };
    let (stderr, err_done) = match child.stderr.take() {
        Some(h) => {
            let (b, rx) = spawn_pipe_reader(h);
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
    if let Some(rx) = out_done {
        let _ = rx.recv_timeout(Duration::from_secs(1));
    }
    if let Some(rx) = err_done {
        let _ = rx.recv_timeout(Duration::from_secs(1));
    }
    if cancelled {
        return Err(CANCELLED_ERR.to_string());
    }
    if timed_out {
        return Err(format!("oracle timed out after {}s", timeout.as_secs()));
    }
    let out = stdout
        .as_ref()
        .map(|b| b.lock().map(|g| String::from_utf8_lossy(&g).into_owned()).unwrap_or_default())
        .unwrap_or_default();
    let err = stderr
        .as_ref()
        .map(|b| b.lock().map(|g| String::from_utf8_lossy(&g).into_owned()).unwrap_or_default())
        .unwrap_or_default();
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
        Ok(truncate_middle(&parsed, cfg.max_output_chars.min(20_000), None))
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
        if matches!(low.as_str(), "## steps" | "### steps" | "## plan" | "### plan") {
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
                tail.strip_prefix(". ")
                    .or_else(|| tail.strip_prefix(") "))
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
        read_git_diff(&cfg.workdir)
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

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    pub(crate) static OPENCODE_ENV_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn parse_opencode_output_extracts_text_parts_and_falls_back() {
        let jsonl = r#"{"type":"step_start","part":{"type":"step-start"}}
{"type":"text","part":{"type":"text","text":"First finding."}}
{"type":"text","part":{"type":"text","text":"Second line."}}"#;
        assert_eq!(parse_opencode_output(jsonl), "First finding.\nSecond line.");
        assert_eq!(parse_opencode_output("plain answer"), "plain answer");
        assert_eq!(parse_opencode_output("   "), "");
    }

    #[test]
    fn validate_workspace_files_rejects_traversal_and_absolute() {
        let dir = std::env::temp_dir().join(format!("folk-oracle-ws-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("ok.txt"), "hello").unwrap();
        let ok = validate_workspace_files(&dir, &["ok.txt".to_string()]).unwrap();
        assert_eq!(ok.len(), 1);
        assert!(validate_workspace_files(&dir, &["../etc/passwd".to_string()]).is_err());
        assert!(validate_workspace_files(&dir, &["/etc/passwd".to_string()]).is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn opencode_backend_runs_stub_binary_with_archived_flag() {
        let dir = std::env::temp_dir().join(format!("folk-oracle-bin-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("sample.rs"), "fn main() {}\n").unwrap();
        let stub = dir.join("fake-opencode.sh");
        fs::write(
            &stub,
            "#!/bin/sh\nprintf '{\"type\":\"text\",\"part\":{\"type\":\"text\",\"text\":\"advice for %s\"}}\\n' \"$1\"\n",
        )
        .unwrap();
        let mut perms = fs::metadata(&stub).unwrap().permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&stub, perms).unwrap();
        let _guard = OPENCODE_ENV_LOCK.lock().unwrap();
        std::env::set_var("FOLK_OPENCODE_BIN", &stub);
        let mut cfg = Config {
            workdir: dir.clone(),
            ..Config::default()
        };
        cfg.oracle.mode = "auto".into();
        let req = OracleRequest {
            kind: "debug".into(),
            question: "why fail?".into(),
            files: vec!["sample.rs".into()],
            include_diff: false,
            model_label: "test-model".into(),
        };
        let res = run_oracle(&cfg, &req, None).unwrap();
        std::env::remove_var("FOLK_OPENCODE_BIN");
        drop(_guard);
        assert!(res.contains("advice for run"), "got: {res}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn build_opencode_config_content_disables_background_compaction_and_preserves_user_keys() {
        assert_eq!(
            build_opencode_config_content(None),
            r#"{"compaction":{"background":false}}"#
        );
        assert_eq!(
            build_opencode_config_content(Some("not-json")),
            r#"{"compaction":{"background":false}}"#
        );
        let merged = build_opencode_config_content(Some(
            r#"{"model":"foo","compaction":{"auto":true,"background":true}}"#,
        ));
        let v = crate::json::parse(&merged).unwrap();
        assert_eq!(v.get_str("model"), Some("foo"));
        let comp = v.get("compaction").unwrap();
        assert!(matches!(comp.get("auto"), Some(Value::Bool(true))));
        assert!(matches!(comp.get("background"), Some(Value::Bool(false))));
    }

    #[test]
    fn classify_oracle_error_flags_sqlite_busy_and_redacts_secret() {
        let _guard = OPENCODE_ENV_LOCK.lock().unwrap();
        std::env::set_var("OPENCODE_PASSWORD", "sk-super-secret");
        let msg = classify_oracle_error("Error: SQLITE_BUSY with key sk-super-secret");
        assert!(msg.starts_with("OpenCode database is busy"));
        assert!(!msg.contains("sk-super-secret"));
        assert!(msg.contains("[REDACTED]"));
        let plain = classify_oracle_error("network timeout bearer sk-super-secret");
        std::env::remove_var("OPENCODE_PASSWORD");
        drop(_guard);
        assert!(!plain.starts_with("OpenCode database is busy"));
        assert!(!plain.contains("sk-super-secret"));
    }

    #[test]
    fn opencode_backend_cancel_terminates_cleanly_with_sigterm() {
        let dir = std::env::temp_dir().join(format!("folk-oracle-cancel-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let marker = dir.join("got-sigterm");
        let stub = dir.join("slow-opencode.sh");
        fs::write(
            &stub,
            format!(
                "#!/bin/sh\ntrap 'echo yes > \"{}\"; exit 0' TERM\nsleep 10\n",
                marker.display()
            ),
        )
        .unwrap();
        let mut perms = fs::metadata(&stub).unwrap().permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&stub, perms).unwrap();
        let _guard = OPENCODE_ENV_LOCK.lock().unwrap();
        std::env::set_var("FOLK_OPENCODE_BIN", &stub);
        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_bg = cancel.clone();
        let flipper = thread::spawn(move || {
            thread::sleep(Duration::from_millis(120));
            cancel_bg.store(true, Ordering::Relaxed);
        });
        let mut cfg = Config {
            workdir: dir.clone(),
            ..Config::default()
        };
        cfg.oracle.mode = "auto".into();
        let req = OracleRequest {
            kind: "debug".into(),
            question: "cancel me".into(),
            files: vec![],
            include_diff: false,
            model_label: "test-model".into(),
        };
        let t0 = Instant::now();
        let res = run_oracle(&cfg, &req, Some(&cancel));
        flipper.join().unwrap();
        std::env::remove_var("FOLK_OPENCODE_BIN");
        drop(_guard);
        assert_eq!(res.unwrap_err(), CANCELLED_ERR);
        assert!(t0.elapsed() < Duration::from_secs(2));
        assert!(marker.exists(), "child should have received SIGTERM before SIGKILL");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn parse_opencode_api_catalog_extracts_providers_variants_default_and_agents() {
        assert_eq!(parse_opencode_version("opencode v2.6.7\n"), "2.6.7");
        assert_eq!(parse_opencode_version("1.4.2"), "1.4.2");
        assert_eq!(parse_opencode_version("opencode v2.6.7 (abc1234)"), "2.6.7");
        assert_eq!(parse_opencode_version("  opencode 2.6.7  extra  "), "2.6.7");

        assert_eq!(split_oracle_model_variant("opencode-go/glm-5.4#high"), ("opencode-go/glm-5.4", Some("high")));
        assert_eq!(split_oracle_model_variant("opencode-go/glm-5.4#"), ("opencode-go/glm-5.4", None));
        assert_eq!(split_oracle_model_variant("  opencode-go/glm-5.4 "), ("opencode-go/glm-5.4", None));
        assert_eq!(format_oracle_model_variant("opencode-go/glm-5.4", Some("high")), "opencode-go/glm-5.4#high");
        assert_eq!(format_oracle_model_variant("opencode-go/glm-5.4", None), "opencode-go/glm-5.4");

        let providers = parse_opencode_providers(
            r#"{"data":[{"id":"opencode-go","name":"OpenCode Go"},{"id":"basalt","name":"Basalt"}]}"#,
        );
        let default = parse_opencode_default_model(
            r#"{"data":{"providerID":"opencode-go","id":"glm-5.4"}}"#,
        );
        assert_eq!(default.as_deref(), Some("opencode-go/glm-5.4"));

        let models = parse_opencode_api_models(
            r#"{"data":[
                {"providerID":"opencode-go","id":"glm-5.4","name":"GLM-5.4","status":"active","enabled":true,"variants":[{"id":"low"},{"id":"high"}]},
                {"providerID":"opencode-go","id":"old-m","name":"Old M","status":"deprecated","enabled":true,"variants":[]},
                {"providerID":"basalt","id":"disabled-m","name":"Disabled","status":"active","enabled":false,"variants":[]},
                {"providerID":"opencode-go","id":"glm-5.4","name":"GLM-5.4 dup","status":"active","enabled":true}
            ]}"#,
            &providers,
            default.as_deref(),
        );
        assert_eq!(models.len(), 2);
        assert_eq!(models[0].slug, "opencode-go/glm-5.4");
        assert_eq!(models[0].provider, "OpenCode Go");
        assert_eq!(models[0].variants, vec!["low", "high"]);
        assert!(models[0].is_default);
        assert!(!models[0].deprecated);
        assert_eq!(models[1].slug, "opencode-go/old-m");
        assert!(models[1].deprecated);

        let agents = parse_opencode_agents(
            r#"{"data":[
                {"id":"build","name":"Build","mode":"primary","hidden":false,"permissions":[{"action":"*","resource":"*","effect":"allow"}]},
                {"id":"goal","name":"goal","mode":"primary","hidden":false,"permissions":[{"action":"*","resource":"*","effect":"allow"},{"action":"subagent","resource":"*","effect":"allow"}]},
                {"id":"title","name":"Title","mode":"primary","hidden":true},
                {"id":"explore","name":"Explore","mode":"subagent","hidden":false},
                {"id":"plan","name":"Plan","mode":"primary","hidden":false,"permissions":[{"action":"*","resource":"*","effect":"allow"},{"action":"edit","resource":"*","effect":"deny"},{"action":"edit","resource":"/tmp/plan/*","effect":"allow"}]}
            ]}"#,
        );
        assert_eq!(agents.len(), 3);
        assert_eq!(agents[0].id, "plan");
        assert!(agents[0].read_only);
        assert_eq!(agents[1].id, "build");
        assert!(!agents[1].read_only);
        assert_eq!(agents[2].id, "goal");
        assert!(!agents[2].read_only);
    }

    #[test]
    fn parse_opencode_models_output_handles_plain_slugs_and_noise() {
        let raw = "\n\x1b[32mopencode-go/glm-5.4\x1b[0m\nbasalt/inkling2\nINFO loading\n\nopencode-go/glm-5.4\n--flag\nno-slash\n";
        let models = parse_opencode_models_output(raw);
        assert_eq!(models.len(), 2);
        assert_eq!(models[0].slug, "basalt/inkling2");
        assert_eq!(models[0].provider, "basalt");
        assert_eq!(models[0].name, "inkling2");
        assert_eq!(models[1].slug, "opencode-go/glm-5.4");
    }

    #[test]
    fn probe_opencode_reads_v2_api_and_falls_back_to_models() {
        let dir = std::env::temp_dir().join(format!("folk-oracle-probe-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let stub_v2 = dir.join("fake-opencode-v2.sh");
        fs::write(
            &stub_v2,
            r#"#!/bin/sh
if [ "$1" = "--version" ]; then echo "opencode v2.6.7"; exit 0; fi
if [ "$1" = "api" ] && [ "$2" = "GET" ]; then
  case "$3" in
    /api/model) echo '{"data":[{"providerID":"opencode-go","id":"glm-5.4","name":"GLM-5.4","status":"active","enabled":true,"variants":[{"id":"low"},{"id":"high"}]}]}' ;;
    /api/provider) echo '{"data":[{"id":"opencode-go","name":"OpenCode Go"}]}' ;;
    /api/model/default) echo '{"data":{"providerID":"opencode-go","id":"glm-5.4"}}' ;;
    /api/agent) echo '{"data":[{"id":"build","name":"Build","mode":"primary","hidden":false},{"id":"plan","name":"Plan","mode":"primary","hidden":false}]}' ;;
    *) exit 1 ;;
  esac
  exit 0
fi
exit 1
"#,
        )
        .unwrap();
        let mut perms = fs::metadata(&stub_v2).unwrap().permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&stub_v2, perms).unwrap();

        let stub_fb = dir.join("fake-opencode-fb.sh");
        fs::write(
            &stub_fb,
            r#"#!/bin/sh
if [ "$1" = "--version" ]; then echo "opencode v1.9.0"; exit 0; fi
if [ "$1" = "models" ]; then printf 'opencode-go/kimi-k3\nbasalt/inkling2\n'; exit 0; fi
exit 1
"#,
        )
        .unwrap();
        let mut perms2 = fs::metadata(&stub_fb).unwrap().permissions();
        perms2.set_mode(0o755);
        fs::set_permissions(&stub_fb, perms2).unwrap();

        let _guard = OPENCODE_ENV_LOCK.lock().unwrap();
        std::env::set_var("FOLK_OPENCODE_BIN", &stub_v2);
        let cat_v2 = probe_opencode(&dir);
        std::env::set_var("FOLK_OPENCODE_BIN", &stub_fb);
        let cat_fb = probe_opencode(&dir);
        std::env::remove_var("FOLK_OPENCODE_BIN");
        drop(_guard);

        let cat_v2 = cat_v2.unwrap();
        assert_eq!(cat_v2.version, "2.6.7");
        assert_eq!(cat_v2.default_model.as_deref(), Some("opencode-go/glm-5.4"));
        assert_eq!(cat_v2.models.len(), 1);
        assert_eq!(cat_v2.models[0].provider, "OpenCode Go");
        assert_eq!(cat_v2.models[0].variants, vec!["low", "high"]);
        assert!(cat_v2.models[0].is_default);
        assert_eq!(cat_v2.agents.len(), 2);
        assert_eq!(cat_v2.agents[0].id, "plan");

        let cat_fb = cat_fb.unwrap();
        assert_eq!(cat_fb.version, "1.9.0");
        assert_eq!(cat_fb.models.len(), 2);
        assert_eq!(cat_fb.models[0].slug, "basalt/inkling2");
        assert_eq!(cat_fb.models[1].slug, "opencode-go/kimi-k3");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn oracle_plan_builder_and_step_parser_extract_clean_steps() {
        let q = build_oracle_plan_question("Add dark mode", "src/theme.rs\n  L1: pub struct Theme");
        assert!(q.contains("Add dark mode"));
        assert!(q.contains("## Steps"));
        assert!(q.contains("src/theme.rs"));

        let reply = "Overview paragraph\n\n## Steps\n1. **Update** `src/theme.rs` tokens\n2. Add toggle in `src/settings.rs`\n- [ ] Verify with `cargo test`\n\n## Risks\n- Keep contrast readable\n";
        let steps = parse_oracle_plan_steps(reply);
        assert_eq!(
            steps,
            vec![
                "Update src/theme.rs tokens",
                "Add toggle in src/settings.rs",
                "Verify with cargo test",
            ]
        );

        let fallback = "- First check foo.rs\n- First check foo.rs\n* Run tests\n";
        assert_eq!(
            parse_oracle_plan_steps(fallback),
            vec!["First check foo.rs", "Run tests"]
        );
    }
}
