use crate::agent::models::{context_length_from_models, slots_from_models};
use crate::agent::Config;
use crate::http::Client;
use crate::json::Value;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

static SESSION_SEQ: AtomicU64 = AtomicU64::new(1);

/// Read the `FOLK_<suffix>` environment variable.
pub fn env_var(suffix: &str) -> Option<String> {
    std::env::var(format!("FOLK_{suffix}")).ok()
}

/// State directory: `FOLK_HOME`, else `~/.folk`.
/// Under `#[cfg(test)]`, defaults to a PID-scoped temp dir so tests never touch `$HOME`.
pub fn folk_home_dir() -> PathBuf {
    if let Ok(v) = std::env::var("FOLK_HOME") {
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

/// Total inference slots from a llama.cpp / Basalt `/props` payload.
pub(crate) fn slots_from_props(v: &Value) -> Option<usize> {
    let pos = |n: f64| (n.is_finite() && n >= 1.0 && n < 1024.0).then(|| n.round() as usize);
    v.get_num("total_slots")
        .and_then(pos)
        .or_else(|| v.get_num("slots").and_then(pos))
}

/// Auto-detect concurrent inference slots exposed by the local server
/// (`/props` `total_slots`, `/models` `basalt.slots`, then `/slots` length).
/// Returns 0 when unknown (e.g. remote OpenAI-compatible API).
pub fn resolve_slots(client: &Client, cfg: &Config) -> usize {
    if cfg.server_slots > 0 {
        return cfg.server_slots;
    }
    if !crate::agent::is_local_url(&cfg.base_url) {
        return 0;
    }
    let root = Client {
        host: client.host.clone(),
        port: client.port,
        prefix: String::new(),
        api_key: client.api_key.clone(),
    };
    if let Ok((200, bytes)) = root.get_timeout("/props", Duration::from_secs(2)) {
        if let Ok(v) = crate::json::parse(std::str::from_utf8(&bytes).unwrap_or("")) {
            if let Some(n) = slots_from_props(&v) {
                return n;
            }
        }
    }
    if let Ok((200, bytes)) = client.get_timeout("/models", Duration::from_secs(2)) {
        if let Ok(v) = crate::json::parse(std::str::from_utf8(&bytes).unwrap_or("")) {
            if let Some(n) = slots_from_models(&v) {
                return n;
            }
        }
    }
    if let Ok((200, bytes)) = root.get_timeout("/slots", Duration::from_secs(2)) {
        if let Ok(Value::Arr(items)) = crate::json::parse(std::str::from_utf8(&bytes).unwrap_or(""))
        {
            if !items.is_empty() {
                return items.len();
            }
        }
    }
    0
}

fn caps_cache() -> &'static std::sync::Mutex<std::collections::HashMap<(String, String), (std::time::Instant, usize, usize)>> {
    static CACHE: std::sync::OnceLock<
        std::sync::Mutex<std::collections::HashMap<(String, String), (std::time::Instant, usize, usize)>>,
    > = std::sync::OnceLock::new();
    CACHE.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

/// Auto-detect both context window and concurrent inference slots in a single
/// probe sequence (`/props` first, then `/models`, then `/slots` on local URLs),
/// caching discovered capabilities for 30s per `(base_url, model)`.
/// When `cfg.context_window > 0`, avoids extra HTTP probes (reusing any cached
/// local slot count if `cfg.server_slots == 0`) so offline/mock servers are safe.
pub fn resolve_server_caps(client: &Client, cfg: &Config) -> (usize, usize) {
    let cache_key = (cfg.base_url.trim().to_string(), cfg.model.trim().to_string());
    let cached = caps_cache().lock().ok().and_then(|m| {
        let (ts, w, s) = *m.get(&cache_key)?;
        (ts.elapsed() < Duration::from_secs(30)).then_some((w, s))
    });
    if cfg.context_window > 0 {
        let slots = if cfg.server_slots > 0 {
            cfg.server_slots
        } else {
            cached.map(|(_, s)| s).unwrap_or(0)
        };
        return (cfg.context_window, slots);
    }
    if let Some((w, s)) = cached {
        let slots = if cfg.server_slots > 0 { cfg.server_slots } else { s };
        return (w, slots);
    }
    let is_local = crate::agent::is_local_url(&cfg.base_url);
    let mut window: Option<usize> = None;
    let mut slots: usize = cfg.server_slots;
    let root = Client {
        host: client.host.clone(),
        port: client.port,
        prefix: String::new(),
        api_key: client.api_key.clone(),
    };
    if let Ok((200, bytes)) = root.get_timeout("/props", Duration::from_secs(2)) {
        if let Ok(v) = crate::json::parse(std::str::from_utf8(&bytes).unwrap_or("")) {
            window = n_ctx_from_props(&v);
            if slots == 0 && is_local {
                if let Some(n) = slots_from_props(&v) {
                    slots = n;
                }
            }
        }
    }
    if window.is_none() || (slots == 0 && is_local) {
        if let Ok((200, bytes)) = client.get_timeout("/models", Duration::from_secs(3)) {
            if let Ok(v) = crate::json::parse(std::str::from_utf8(&bytes).unwrap_or("")) {
                if window.is_none() {
                    window = context_length_from_models(&v);
                }
                if slots == 0 && is_local {
                    if let Some(n) = slots_from_models(&v) {
                        slots = n;
                    }
                }
            }
        }
    }
    if slots == 0 && is_local {
        if let Ok((200, bytes)) = root.get_timeout("/slots", Duration::from_secs(2)) {
            if let Ok(Value::Arr(items)) =
                crate::json::parse(std::str::from_utf8(&bytes).unwrap_or(""))
            {
                if !items.is_empty() {
                    slots = items.len();
                }
            }
        }
    }
    let resolved_w = window.unwrap_or(32768);
    if window.is_some() || slots > 0 {
        if let Ok(mut m) = caps_cache().lock() {
            if m.len() > 32 {
                m.clear();
            }
            m.insert(cache_key, (std::time::Instant::now(), resolved_w, slots));
        }
    }
    (resolved_w, slots)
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
        assert_eq!(slots_from_props(&v), Some(4));
    }

    #[test]
    fn resolve_server_caps_reads_window_and_slots_in_one_props_request() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let hits = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let hits_srv = hits.clone();
        let srv = std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            hits_srv.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let mut buf = [0u8; 1024];
            let _ = s.read(&mut buf);
            let body = r#"{"default_generation_settings":{"n_ctx":262144},"total_slots":4}"#;
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = s.write_all(resp.as_bytes());
        });
        let cfg = Config {
            base_url: format!("http://127.0.0.1:{port}/v1"),
            context_window: 0,
            server_slots: 0,
            ..Config::default()
        };
        let client = crate::http::parse_base_url(&cfg.base_url).unwrap();
        let (window, slots) = resolve_server_caps(&client, &cfg);
        srv.join().unwrap();
        assert_eq!((window, slots), (262144, 4));
        assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), 1);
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
