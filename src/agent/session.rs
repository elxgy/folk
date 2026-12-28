use crate::agent::models::context_length_from_models;
use crate::agent::Config;
use crate::http::Client;
use crate::json::Value;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

static SESSION_SEQ: AtomicU64 = AtomicU64::new(1);

/// Read `FOLK_<suffix>` first, falling back to `MINAG_<suffix>` for legacy callers.
pub fn env_var(suffix: &str) -> Option<String> {
    if let Ok(v) = std::env::var(format!("FOLK_{suffix}")) {
        return Some(v);
    }
    std::env::var(format!("MINAG_{suffix}")).ok()
}

/// Primary state directory: `FOLK_HOME`, else `MINAG_HOME`, else `~/.folk`.
/// Under `#[cfg(test)]`, defaults to a PID-scoped temp dir so tests never touch `$HOME`.
pub fn folk_home_dir() -> PathBuf {
    if let Ok(v) = std::env::var("FOLK_HOME") {
        let trimmed = v.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    if let Ok(v) = std::env::var("MINAG_HOME") {
        let trimmed = v.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    #[cfg(test)]
    {
        std::env::temp_dir().join(format!("folk-test-home-{}", std::process::id()))
    }
    #[cfg(not(test))]
    {
        let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".into());
        PathBuf::from(home).join(".folk")
    }
}

/// Read-only legacy `~/.minag` fallback, disabled whenever `FOLK_HOME` or `MINAG_HOME`
/// is explicitly set so tests and isolated runs never leak into the user's real state.
pub fn legacy_minag_dir() -> Option<PathBuf> {
    let has_explicit = ["FOLK_HOME", "MINAG_HOME"].iter().any(|k| {
        std::env::var(k)
            .ok()
            .map(|v| !v.trim().is_empty())
            .unwrap_or(false)
    });
    if has_explicit {
        return None;
    }
    let home = std::env::var("HOME").ok()?;
    let p = PathBuf::from(home).join(".minag");
    if p.is_dir() && p != folk_home_dir() {
        Some(p)
    } else {
        None
    }
}

pub fn new_session_dir(explicit: Option<&Path>) -> PathBuf {
    if let Some(p) = explicit { return p.to_path_buf(); }
    let seq = SESSION_SEQ.fetch_add(1, Ordering::Relaxed);
    folk_home_dir().join("sessions").join(format!(
        "{}-{}-{}",
        SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis(),
        std::process::id(),
        seq
    ))
}

/// Context length from a llama.cpp / Basalt `/props` payload. llama.cpp puts
/// `n_ctx` at the top level; Basalt (Qwen4 on 8082) nests it under
/// `default_generation_settings.n_ctx` (and repeats it in params).
pub(crate) fn n_ctx_from_props(v: &Value) -> Option<usize> {
    let pos = |n: f64| (n > 0.0).then(|| n as usize);
    v.get_num("n_ctx")
        .and_then(pos)
        .or_else(|| {
            v.get("default_generation_settings")
                .and_then(|g| g.get_num("n_ctx"))
                .and_then(pos)
        })
        .or_else(|| {
            v.get("default_generation_settings")
                .and_then(|g| g.get("params"))
                .and_then(|p| p.get_num("n_ctx"))
                .and_then(pos)
        })
}

/// Auto-detect the model's context window. Tries `/props` first (llama.cpp
/// style, and Basalt's nested shape), then `/models` (`meta.n_ctx` /
/// `context_length`), and only then falls back to 131,072. Probes are capped
/// at a few seconds so an unreachable host never stalls the GUI at startup.
pub fn resolve_window(client: &Client, cfg: &Config) -> usize {
    if cfg.context_window > 0 { return cfg.context_window; }
    let root = Client {
        host: client.host.clone(),
        port: client.port,
        prefix: String::new(),
        api_key: client.api_key.clone(),
    };
    if let Ok((200, bytes)) = root.get_timeout("/props", Duration::from_secs(2)) {
        if let Ok(v) = crate::json::parse(std::str::from_utf8(&bytes).unwrap_or("")) {
            if let Some(n) = n_ctx_from_props(&v) { return n; }
        }
    }
    if let Ok((200, bytes)) = client.get_timeout("/models", Duration::from_secs(3)) {
        if let Ok(v) = crate::json::parse(std::str::from_utf8(&bytes).unwrap_or("")) {
            if let Some(n) = context_length_from_models(&v) { return n; }
        }
    }
    32768
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn n_ctx_top_level_llamacpp() {
        let v = crate::json::parse(r#"{"n_ctx":32768,"model_alias":"muse"}"#).unwrap();
        assert_eq!(n_ctx_from_props(&v), Some(32768));
    }

    #[test]
    fn n_ctx_nested_basalt_qwen() {
        let v = crate::json::parse(
            r#"{"default_generation_settings":{"n_ctx":262144,"params":{"temperature":1.0}},"total_slots":4,"model_alias":"Qwen4-35B-A3B"}"#,
        )
        .unwrap();
        assert_eq!(n_ctx_from_props(&v), Some(262144));
    }

    #[test]
    fn new_session_dir_unique_within_process() {
        let a = new_session_dir(None);
        let b = new_session_dir(None);
        assert_ne!(a, b);
    }

    #[test]
    fn n_ctx_missing_or_zero_is_none() {
        assert_eq!(n_ctx_from_props(&crate::json::parse("{}").unwrap()), None);
        assert_eq!(
            n_ctx_from_props(&crate::json::parse(r#"{"n_ctx":0}"#).unwrap()),
            None
        );
        assert_eq!(
            n_ctx_from_props(
                &crate::json::parse(r#"{"default_generation_settings":{"n_ctx":0}}"#).unwrap()
            ),
            None
        );
    }

    #[test]
    fn append_run_metric_to_writes_jsonl() {
        let path = std::env::temp_dir().join(format!(
            "folk-metric-test-{}.jsonl",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&path);
        append_run_metric_to(
            &path,
            &RunMetric {
                session_id: "sess-123".into(),
                project: "/tmp/proj".into(),
                outcome: "ok".into(),
                model: "Qwen4-35B-A3B".into(),
                effort: "low".into(),
                loop_mode: "auto".into(),
                turns: 3,
                edits: 1,
                edit_fails: 2,
                bash_calls: 4,
                bash_blocked: 1,
                json_repairs: 3,
                oracle_calls: 0,
                prompt_tokens: 1200,
                completion_tokens: 340,
                subagent_prompt_tokens: 0,
                subagent_completion_tokens: 0,
                elapsed_secs: 4,
                kv_hit_pct: Some(92),
                decode_tps: 112.4,
                ok: true,
            },
        );
        let raw = std::fs::read_to_string(&path).unwrap();
        let line = raw.trim();
        let v = crate::json::parse(line).unwrap();
        assert_eq!(v.get_str("session_id"), Some("sess-123"));
        assert_eq!(v.get_str("project"), Some("/tmp/proj"));
        assert_eq!(v.get_str("outcome"), Some("ok"));
        assert_eq!(v.get_str("model"), Some("Qwen4-35B-A3B"));
        assert_eq!(v.get_num("turns"), Some(3.0));
        assert_eq!(v.get_num("edits"), Some(1.0));
        assert_eq!(v.get_num("edit_fails"), Some(2.0));
        assert_eq!(v.get_num("bash_calls"), Some(4.0));
        assert_eq!(v.get_num("bash_blocked"), Some(1.0));
        assert_eq!(v.get_num("json_repairs"), Some(3.0));
        assert_eq!(v.get_num("kv_hit_pct"), Some(92.0));
        assert_eq!(v.get("ok"), Some(&Value::Bool(true)));
        let _ = std::fs::remove_file(&path);
    }
}

#[derive(Clone, Debug)]
pub struct RunMetric {
    pub session_id: String,
    pub project: String,
    pub outcome: String,
    pub model: String,
    pub effort: String,
    pub loop_mode: String,
    pub turns: usize,
    pub edits: usize,
    pub edit_fails: usize,
    pub bash_calls: usize,
    pub bash_blocked: usize,
    pub json_repairs: usize,
    pub oracle_calls: usize,
    pub prompt_tokens: usize,
    pub completion_tokens: usize,
    pub subagent_prompt_tokens: usize,
    pub subagent_completion_tokens: usize,
    pub elapsed_secs: u64,
    pub kv_hit_pct: Option<usize>,
    pub decode_tps: f64,
    pub ok: bool,
}

pub fn append_run_metric_to(path: &Path, m: &RunMetric) {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let mut fields = vec![
        ("ts".into(), Value::num(ts as f64)),
        ("outcome".into(), Value::str(m.outcome.clone())),
        ("model".into(), Value::str(m.model.clone())),
        ("effort".into(), Value::str(m.effort.clone())),
        ("loop_mode".into(), Value::str(m.loop_mode.clone())),
        ("turns".into(), Value::num(m.turns as f64)),
        ("edits".into(), Value::num(m.edits as f64)),
        ("edit_fails".into(), Value::num(m.edit_fails as f64)),
        ("bash_calls".into(), Value::num(m.bash_calls as f64)),
        ("bash_blocked".into(), Value::num(m.bash_blocked as f64)),
        ("json_repairs".into(), Value::num(m.json_repairs as f64)),
        ("oracle_calls".into(), Value::num(m.oracle_calls as f64)),
        ("prompt_tokens".into(), Value::num(m.prompt_tokens as f64)),
        ("completion_tokens".into(), Value::num(m.completion_tokens as f64)),
        ("elapsed_secs".into(), Value::num(m.elapsed_secs as f64)),
        ("decode_tps".into(), Value::num((m.decode_tps * 10.0).round() / 10.0)),
        ("ok".into(), Value::Bool(m.ok)),
    ];
    if !m.session_id.is_empty() {
        fields.push(("session_id".into(), Value::str(m.session_id.clone())));
    }
    if !m.project.is_empty() {
        fields.push(("project".into(), Value::str(m.project.clone())));
    }
    if let Some(kv) = m.kv_hit_pct {
        fields.push(("kv_hit_pct".into(), Value::num(kv as f64)));
    }
    if m.subagent_prompt_tokens > 0 {
        fields.push((
            "subagent_prompt_tokens".into(),
            Value::num(m.subagent_prompt_tokens as f64),
        ));
    }
    if m.subagent_completion_tokens > 0 {
        fields.push((
            "subagent_completion_tokens".into(),
            Value::num(m.subagent_completion_tokens as f64),
        ));
    }
    let line = format!("{}\n", Value::obj(fields).to_json());
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = f.write_all(line.as_bytes());
    }
}

pub fn append_run_metric(m: &RunMetric) {
    #[cfg(test)]
    {
        let _ = m;
    }
    #[cfg(not(test))]
    {
        let path = folk_home_dir().join("metrics.jsonl");
        append_run_metric_to(&path, m);
    }
}
