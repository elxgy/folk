mod catalog;
mod runner;
#[cfg(test)]
pub(crate) mod tests;

pub use catalog::probe_opencode;
pub use runner::{
    append_oracle_exchange, build_oracle_plan_question, parse_oracle_plan_steps, run_oracle,
    OracleConfig, OracleRequest,
};
pub(crate) use runner::validate_workspace_files;

use std::io::Read;
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

extern "C" {
    fn kill(pid: i32, sig: i32) -> i32;
}
const SIGTERM: i32 = 15;
const SIGKILL: i32 = 9;
const TERMINATE_GRACE_MS: u64 = 1000;
pub(super) const MAX_ORACLE_CAPTURE_BYTES: usize = 4 * 1024 * 1024;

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
pub(super) fn terminate_process_group(child: &mut std::process::Child) {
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

pub(super) fn spawn_pipe_reader<R: Read + Send + 'static>(
    mut pipe: R,
    limit: usize,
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
                        let remaining = limit.saturating_add(1).saturating_sub(g.len());
                        g.extend_from_slice(&chunk[..n.min(remaining)]);
                    }
                }
                Err(_) => break,
            }
        }
        let _ = tx.send(());
    });
    (buf, rx)
}

pub(super) fn opencode_bin() -> String {
    crate::agent::env_var("OPENCODE_BIN")
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "opencode".to_string())
}

pub(super) fn opencode_server_url() -> Option<String> {
    crate::agent::env_var("OPENCODE_SERVER")
        .or_else(|| crate::agent::env_var("OPENCODE_ATTACH_URL"))
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}
