// Model discovery: what does the server at `base_url` actually serve?
// Basalt (8082, Qwen4) extends the OpenAI `/v1/models` shape with `meta.n_ctx`,
// `status.value` and `reasoning.*`; llama.cpp only lists `id` + `meta.n_ctx`.
// The GUI uses this to map the base URL to the loaded model instead of
// guessing a model id that the server may not have.

use crate::http::parse_base_url;
use crate::json::Value;
use std::time::Duration;

#[derive(Clone, Debug, PartialEq)]
pub struct ModelInfo {
    pub id: String,
    /// 0 when the server did not report one.
    pub context_length: usize,
    /// Number of concurrent inference slots reported by the server (Basalt `basalt.slots`
    /// or llama.cpp `/props` `total_slots`); 0 when unknown.
    pub slots: usize,
    /// True when the server says this model is loaded (Basalt status.value).
    pub loaded: bool,
    /// True when the server reports this model asleep in RAM (Basalt).
    pub asleep: bool,
    /// Reasoning efforts the server accepts (Qwen4: none/low/high/xhigh).
    pub reasoning_efforts: Vec<String>,
    pub default_effort: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SlotStatus {
    pub total: usize,
    pub busy: Option<usize>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ServerHealth {
    pub is_basalt: bool,
    pub starting: bool,
    pub loaded: bool,
    pub loading: bool,
    pub asleep: bool,
    pub percent: Option<u8>,
    pub model: Option<String>,
    pub max_context: usize,
    pub slots_total: Option<usize>,
    pub slots_busy: Option<usize>,
}

/// Strip a trailing `/v1` or `/v1/` suffix so root-level Basalt endpoints
/// (`/health`, `/sleep`, `/wake`) resolve cleanly.
pub(crate) fn root_base_url(base_url: &str) -> String {
    let trimmed = base_url.trim().trim_end_matches('/');
    if let Some(root) = trimmed.strip_suffix("/v1") {
        root.trim_end_matches('/').to_string()
    } else {
        trimmed.to_string()
    }
}

pub fn parse_health(v: &Value) -> ServerHealth {
    let service = v.get_str("service").unwrap_or("");
    let status = v.get_str("status").unwrap_or("");
    let is_basalt = service.eq_ignore_ascii_case("basalt");
    let starting = status.eq_ignore_ascii_case("starting");
    let loaded = matches!(v.get("loaded"), Some(Value::Bool(true)));
    let loading = matches!(v.get("loading"), Some(Value::Bool(true)));
    let asleep = matches!(v.get("asleep"), Some(Value::Bool(true)))
        || matches!(v.get("paused"), Some(Value::Bool(true)));
    let percent = v
        .get_num("percent")
        .filter(|n| n.is_finite() && *n >= 0.0)
        .map(|n| n.clamp(0.0, 100.0).round() as u8);
    let model = v
        .get_str("model")
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let max_context = positive_usize(v, "max_context").unwrap_or(0);
    let slot_info = parse_slot_fields(v);
    ServerHealth {
        is_basalt,
        starting,
        loaded,
        loading,
        asleep,
        percent,
        model,
        max_context,
        slots_total: slot_info.as_ref().map(|s| s.total).filter(|&n| n > 0),
        slots_busy: slot_info.and_then(|s| s.busy),
    }
}

pub fn fetch_health_timeout(
    base_url: &str,
    timeout: Duration,
    api_key: Option<&str>,
) -> Option<ServerHealth> {
    let root = root_base_url(base_url);
    let client =
        parse_base_url(&root).ok()?.with_api_key(api_key.map(|s| s.trim().to_string()));
    let (status, bytes) = client.get_timeout("/health", timeout).ok()?;
    if status != 200 && status != 503 {
        return None;
    }
    let text = std::str::from_utf8(&bytes).ok()?;
    let v = crate::json::parse(text).ok()?;
    Some(parse_health(&v))
}

pub fn basalt_control(
    base_url: &str,
    action: &str,
    api_key: Option<&str>,
) -> Result<String, String> {
    let (path, timeout) = match action {
        "sleep" => ("/sleep", Duration::from_secs(15)),
        "wake" => ("/wake", Duration::from_secs(30)),
        "unload" => ("/v1/unload", Duration::from_secs(20)),
        "load" => ("/v1/load", Duration::from_secs(180)),
        other => return Err(format!("unsupported basalt action: {other}")),
    };
    let root = root_base_url(base_url);
    let client = parse_base_url(&root)?.with_api_key(api_key.map(|s| s.trim().to_string()));
    let (status, bytes) = client.post_timeout(path, &Value::obj(vec![]), timeout)?;
    let text = String::from_utf8_lossy(&bytes).trim().to_string();
    if status == 200 {
        if let Ok(v) = crate::json::parse(&text) {
            if let Some(st) = v.get_str("status").filter(|s| !s.is_empty()) {
                return Ok(st.to_string());
            }
        }
        return Ok(action.to_string());
    }
    let msg = crate::json::parse(&text)
        .ok()
        .and_then(|v| {
            v.get("error")
                .and_then(|e| e.get_str("message"))
                .or_else(|| v.get_str("status"))
                .map(str::to_string)
        })
        .unwrap_or_else(|| {
            if text.is_empty() {
                format!("HTTP {status}")
            } else {
                format!("HTTP {status}: {text}")
            }
        });
    Err(msg)
}

pub fn find_basalt_bin() -> Option<std::path::PathBuf> {
    if let Some(p) = crate::agent::env_var("BASALT_BIN") {
        let pb = std::path::PathBuf::from(p.trim());
        if pb.is_file() {
            return Some(pb);
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        let pb = std::path::PathBuf::from(home).join(".local/bin/basalt");
        if pb.is_file() {
            return Some(pb);
        }
    }
    if crate::agent::command_exists("basalt") {
        return Some(std::path::PathBuf::from("basalt"));
    }
    None
}

pub fn start_local_basalt() -> Result<u32, String> {
    use std::os::unix::process::CommandExt;
    let bin = find_basalt_bin()
        .ok_or_else(|| "basalt launcher not found (~/.local/bin/basalt or PATH)".to_string())?;
    let log = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open("/tmp/basalt-folk.log")
        .map_err(|e| format!("cannot open /tmp/basalt-folk.log: {e}"))?;
    let log_err = log
        .try_clone()
        .map_err(|e| format!("cannot clone log fd: {e}"))?;
    let child = std::process::Command::new(&bin)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::from(log))
        .stderr(std::process::Stdio::from(log_err))
        .process_group(0)
        .spawn()
        .map_err(|e| format!("failed to launch {}: {e}", bin.display()))?;
    Ok(child.id())
}

pub fn stop_local_basalt() -> Result<usize, String> {
    let pattern = "[b]asalt.*(--serve|serve --config|serve\\.server)";
    let out = std::process::Command::new("pkill")
        .args(["-TERM", "-f", pattern])
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| format!("failed to stop basalt: {e}"))?;
    match out.status.code() {
        Some(0) => {
            // Wait briefly for the server socket to close so the follow-up probe sees it stopped.
            for _ in 0..15 {
                std::thread::sleep(Duration::from_millis(100));
                let alive = std::process::Command::new("pgrep")
                    .args(["-f", pattern])
                    .stdin(std::process::Stdio::null())
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .status()
                    .map(|s| s.success())
                    .unwrap_or(false);
                if !alive {
                    break;
                }
            }
            Ok(1)
        }
        Some(1) => Ok(0),
        _ => Err(String::from_utf8_lossy(&out.stderr).trim().to_string()),
    }
}

fn positive_usize(v: &Value, key: &str) -> Option<usize> {
    v.get_num(key)
        .filter(|n| n.is_finite() && *n > 0.0 && *n < 1.0e9)
        .map(|n| n as usize)
}

fn nonneg_usize(v: &Value, key: &str) -> Option<usize> {
    v.get_num(key)
        .filter(|n| n.is_finite() && *n >= 0.0 && *n < 1.0e6)
        .map(|n| n.round() as usize)
}

fn slot_item_is_busy(item: &Value) -> bool {
    if let Some(Value::Bool(b)) = item.get("is_processing") {
        return *b;
    }
    if let Some(state) = item.get_str("state") {
        let low = state.trim().to_ascii_lowercase();
        return matches!(low.as_str(), "processing" | "busy" | "active" | "running");
    }
    if let Some(state_num) = item.get_num("state") {
        return state_num.is_finite() && state_num >= 1.0;
    }
    if let Some(id_task) = item.get_num("id_task") {
        return id_task.is_finite() && id_task >= 0.0;
    }
    false
}

fn parse_slot_fields(v: &Value) -> Option<SlotStatus> {
    if let Some(items) = v.get("slots").and_then(|s| s.as_arr()) {
        if !items.is_empty() {
            let busy = items.iter().filter(|it| slot_item_is_busy(it)).count();
            return Some(SlotStatus {
                total: items.len(),
                busy: Some(busy),
            });
        }
    }
    if let Some(nested) = v.get("slots").filter(|s| matches!(s, Value::Obj(_))) {
        if let Some(st) = parse_slot_fields(nested) {
            return Some(st);
        }
    }
    let total = positive_usize(v, "total_slots")
        .or_else(|| positive_usize(v, "max_slots"))
        .or_else(|| positive_usize(v, "total"))
        .or_else(|| positive_usize(v, "slots"))
        .unwrap_or(0);
    let busy = nonneg_usize(v, "busy_slots")
        .or_else(|| nonneg_usize(v, "active_slots"))
        .or_else(|| nonneg_usize(v, "slots_busy"))
        .or_else(|| nonneg_usize(v, "slots_processing"))
        .or_else(|| nonneg_usize(v, "in_flight"))
        .or_else(|| nonneg_usize(v, "active_requests"))
        .or_else(|| nonneg_usize(v, "processing"))
        .or_else(|| nonneg_usize(v, "busy"))
        .or_else(|| nonneg_usize(v, "active"))
        .or_else(|| {
            if total == 0 {
                return None;
            }
            let avail = nonneg_usize(v, "available_slots")
                .or_else(|| nonneg_usize(v, "free_slots"))
                .or_else(|| nonneg_usize(v, "slots_idle"))
                .or_else(|| nonneg_usize(v, "available"))
                .or_else(|| nonneg_usize(v, "free"))?;
            Some(total.saturating_sub(avail))
        });
    if total == 0 && busy.is_none() {
        None
    } else {
        Some(SlotStatus { total, busy })
    }
}

/// Parse live server slot capacity and busy count from llama.cpp `/slots` arrays
/// or Basalt/proxy object payloads.
pub fn parse_slot_status(v: &Value) -> Option<SlotStatus> {
    match v {
        Value::Arr(items) => {
            if items.is_empty() {
                None
            } else {
                let busy = items.iter().filter(|it| slot_item_is_busy(it)).count();
                Some(SlotStatus {
                    total: items.len(),
                    busy: Some(busy),
                })
            }
        }
        Value::Obj(_) => parse_slot_fields(v),
        _ => None,
    }
}

/// Parse an OpenAI-style `/models` payload into model records. Tolerates both
/// `data` (spec) and `models` (Basalt also repeats the list there).
pub fn parse_models(v: &Value) -> Vec<ModelInfo> {
    let arr = match v
        .get("data")
        .and_then(|d| d.as_arr())
        .or_else(|| v.get("models").and_then(|d| d.as_arr()))
    {
        Some(a) => a,
        None => return Vec::new(),
    };
    arr.iter()
        .filter_map(|m| {
            let id = m.get_str("id")?.to_string();
            let context_length = m
                .get("meta")
                .and_then(|meta| positive_usize(meta, "n_ctx"))
                .or_else(|| positive_usize(m, "context_length"))
                .or_else(|| positive_usize(m, "n_ctx"))
                .unwrap_or(0);
            let slots = m
                .get("basalt")
                .and_then(|b| positive_usize(b, "slots"))
                .or_else(|| m.get("meta").and_then(|meta| positive_usize(meta, "total_slots")))
                .or_else(|| positive_usize(m, "total_slots"))
                .or_else(|| positive_usize(m, "slots"))
                .unwrap_or(0);
            let loaded = m
                .get("status")
                .map(|s| s.get_str("value") == Some("loaded") || s.as_str() == Some("loaded"))
                .unwrap_or(false);
            let asleep = matches!(m.get("asleep"), Some(Value::Bool(true)));
            let reasoning = m.get("reasoning");
            let reasoning_efforts = reasoning
                .and_then(|r| r.get("supported_efforts"))
                .and_then(|e| e.as_arr())
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_str().map(|s| s.to_string()))
                        .collect()
                })
                .unwrap_or_default();
            let default_effort = reasoning
                .and_then(|r| r.get_str("default_effort"))
                .map(|s| s.to_string());
            Some(ModelInfo {
                id,
                context_length,
                slots,
                loaded,
                asleep,
                reasoning_efforts,
                default_effort,
            })
        })
        .collect()
}

/// Prefer the model the server reports as loaded, else the first one listed.
fn pick_loaded(models: &[ModelInfo]) -> Option<&ModelInfo> {
    models.iter().find(|m| m.loaded).or_else(|| models.first())
}

/// Context length from a `/models` payload (uses the loaded/first model).
pub(crate) fn context_length_from_models(v: &Value) -> Option<usize> {
    let models = parse_models(v);
    pick_loaded(&models)
        .map(|m| m.context_length)
        .filter(|n| *n > 0)
}

/// Slot count from a `/models` payload (uses the loaded/first model, e.g. Basalt `basalt.slots`).
pub(crate) fn slots_from_models(v: &Value) -> Option<usize> {
    let models = parse_models(v);
    pick_loaded(&models).map(|m| m.slots).filter(|n| *n > 0)
}

/// Probe live server slot count & occupancy from `/slots` first (llama.cpp / Basalt),
/// falling back to `/props` (`total_slots`, unknown busy count).
pub fn fetch_slot_status_timeout(
    base_url: &str,
    timeout: Duration,
    api_key: Option<&str>,
) -> Option<SlotStatus> {
    let root = root_base_url(base_url);
    let client =
        parse_base_url(&root).ok()?.with_api_key(api_key.map(|s| s.trim().to_string()));
    if let Ok((200, bytes)) = client.get_timeout("/slots", timeout) {
        if let Ok(text) = std::str::from_utf8(&bytes) {
            if let Ok(v) = crate::json::parse(text) {
                if let Some(st) = parse_slot_status(&v) {
                    if st.total > 0 || st.busy.is_some() {
                        return Some(st);
                    }
                }
            }
        }
    }
    if let Ok((200, bytes)) = client.get_timeout("/props", timeout) {
        if let Ok(text) = std::str::from_utf8(&bytes) {
            if let Ok(v) = crate::json::parse(text) {
                if let Some(n) = crate::agent::session::slots_from_props(&v) {
                    return Some(SlotStatus {
                        total: n,
                        busy: None,
                    });
                }
            }
        }
    }
    None
}

/// Probe server slot count from `/props` (`total_slots`) or `/slots` (array length).
pub fn fetch_slots_timeout(
    base_url: &str,
    timeout: Duration,
    api_key: Option<&str>,
) -> Option<usize> {
    fetch_slot_status_timeout(base_url, timeout, api_key)
        .map(|s| s.total)
        .filter(|&n| n > 0)
}

pub fn fetch_models_timeout_with_key(
    base_url: &str,
    timeout: Duration,
    api_key: Option<&str>,
) -> Result<Vec<ModelInfo>, String> {
    let client =
        parse_base_url(base_url)?.with_api_key(api_key.map(|s| s.trim().to_string()));
    let (status, bytes) = client.get_timeout("/models", timeout)?;
    if status != 200 {
        return Err(format!("HTTP {} from /models", status));
    }
    let text = std::str::from_utf8(&bytes).map_err(|e| e.to_string())?;
    let v = crate::json::parse(text)?;
    Ok(parse_models(&v))
}

pub fn fetch_models_timeout(base_url: &str, timeout: Duration) -> Result<Vec<ModelInfo>, String> {
    fetch_models_timeout_with_key(base_url, timeout, None)
}

/// Quick probe (3s cap) of `/models` for UI callers.
pub fn fetch_models(base_url: &str) -> Result<Vec<ModelInfo>, String> {
    fetch_models_timeout_with_key(base_url, Duration::from_secs(3), None)
}

pub fn fetch_models_with_key(
    base_url: &str,
    api_key: Option<&str>,
) -> Result<Vec<ModelInfo>, String> {
    fetch_models_timeout_with_key(base_url, Duration::from_secs(3), api_key)
}

/// Ask `base_url` which model is served right now (loaded one, else the first).
pub fn detect_model(base_url: &str) -> Result<ModelInfo, String> {
    let models = fetch_models(base_url)?;
    pick_loaded(&models)
        .cloned()
        .ok_or_else(|| "server lists no models".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    // Trimmed copy of what the Basalt proxy at 127.0.0.1:8082 returns.
    const BASALT_MODELS: &str = r#"{"object":"list","data":[{"id":"Qwen4-35B-A3B","object":"model","owned_by":"basalt","status":{"value":"loaded"},"asleep":false,"meta":{"n_ctx":262144},"reasoning":{"supported_efforts":["xhigh","high","low","none"],"default_effort":"low"},"context_length":262144}]}"#;
    // llama.cpp /v1/models: only the id is guaranteed.
    const LLAMACPP_MODELS: &str =
        r#"{"object":"list","data":[{"id":"Muse-Glimmer-1.5-30B","object":"model","owned_by":"llamacpp"}]}"#;

    #[test]
    fn parses_basalt_shape() {
        let v = crate::json::parse(BASALT_MODELS).unwrap();
        let models = parse_models(&v);
        assert_eq!(models.len(), 1);
        let m = &models[0];
        assert_eq!(m.id, "Qwen4-35B-A3B");
        assert_eq!(m.context_length, 262144);
        assert!(m.loaded);
        assert_eq!(m.reasoning_efforts, vec!["xhigh", "high", "low", "none"]);
        assert_eq!(m.default_effort.as_deref(), Some("low"));
        assert_eq!(context_length_from_models(&v), Some(262144));
    }

    #[test]
    fn parses_llamacpp_shape_and_prefers_loaded() {
        let v = crate::json::parse(LLAMACPP_MODELS).unwrap();
        let models = parse_models(&v);
        assert_eq!(models.len(), 1);
        assert_eq!(models[0].id, "Muse-Glimmer-1.5-30B");
        assert_eq!(models[0].context_length, 0);
        assert!(!models[0].loaded);
        assert_eq!(context_length_from_models(&v), None);

        let two = crate::json::parse(
            r#"{"data":[{"id":"idle-model"},{"id":"hot-model","status":{"value":"loaded"},"meta":{"n_ctx":8192}}]}"#,
        )
        .unwrap();
        let picked = detect_pick(&parse_models(&two));
        assert_eq!(picked.as_deref(), Some("hot-model"));
        assert_eq!(context_length_from_models(&two), Some(8192));
    }

    fn detect_pick(models: &[ModelInfo]) -> Option<String> {
        pick_loaded(models).map(|m| m.id.clone())
    }

    #[test]
    fn empty_or_garbage_lists_no_models() {
        assert!(parse_models(&crate::json::parse("{}").unwrap()).is_empty());
        assert!(parse_models(&crate::json::parse(r#"{"data":[]}"#).unwrap()).is_empty());
        assert!(parse_models(&crate::json::parse("[]").unwrap()).is_empty());
    }

    #[test]
    fn root_base_url_and_parse_health_handle_basalt_states() {
        assert_eq!(root_base_url("http://127.0.0.1:8082/v1"), "http://127.0.0.1:8082");
        assert_eq!(root_base_url("http://127.0.0.1:8082/v1/"), "http://127.0.0.1:8082");
        assert_eq!(root_base_url("http://127.0.0.1:8082/"), "http://127.0.0.1:8082");

        let loading = crate::json::parse(
            r#"{"status":"ok","service":"basalt","loaded":false,"loading":true,"percent":47,"model":"Qwen4-35B-A3B","max_context":0}"#,
        )
        .unwrap();
        let h = parse_health(&loading);
        assert!(h.is_basalt && h.loading && !h.loaded && !h.starting);
        assert_eq!(h.percent, Some(47));
        assert_eq!(h.model.as_deref(), Some("Qwen4-35B-A3B"));

        let starting =
            crate::json::parse(r#"{"status":"starting","service":"basalt"}"#).unwrap();
        assert!(parse_health(&starting).starting);

        let asleep = crate::json::parse(
            r#"{"status":"ok","service":"basalt","loaded":true,"loading":false,"asleep":true,"max_context":262144}"#,
        )
        .unwrap();
        let ha = parse_health(&asleep);
        assert!(ha.loaded && ha.asleep && ha.max_context == 262144);

        let unloaded = crate::json::parse(
            r#"{"status":"ok","service":"basalt","loaded":false,"loading":false,"model":"Qwen4-35B-A3B","max_context":262144}"#,
        )
        .unwrap();
        let hu = parse_health(&unloaded);
        assert!(hu.is_basalt && !hu.loaded && !hu.loading && !hu.asleep);

        let paused = crate::json::parse(
            r#"{"status":"ok","service":"basalt","loaded":true,"loading":false,"paused":true}"#,
        )
        .unwrap();
        assert!(parse_health(&paused).asleep);
    }

    #[test]
    fn parses_basalt_slots_from_models_payload() {
        let v = crate::json::parse(
            r#"{"data":[{"id":"Qwen4-35B-A3B","status":{"value":"loaded"},"meta":{"n_ctx":262144},"basalt":{"gpus":1,"kv":"nvfp4","slots":4}}]}"#,
        )
        .unwrap();
        let models = parse_models(&v);
        assert_eq!(models.len(), 1);
        assert_eq!(models[0].slots, 4);
        assert_eq!(slots_from_models(&v), Some(4));
    }

    #[test]
    fn parses_live_slot_status_from_llamacpp_and_proxy_shapes() {
        let arr = crate::json::parse(
            r#"[{"id":0,"is_processing":true,"id_task":9},{"id":1,"is_processing":false,"id_task":-1},{"id":2,"state":"processing"},{"id":3,"state":0}]"#,
        )
        .unwrap();
        assert_eq!(
            parse_slot_status(&arr),
            Some(SlotStatus {
                total: 4,
                busy: Some(2),
            })
        );

        let obj_avail = crate::json::parse(r#"{"total_slots":4,"available_slots":3}"#).unwrap();
        assert_eq!(
            parse_slot_status(&obj_avail),
            Some(SlotStatus {
                total: 4,
                busy: Some(1),
            })
        );

        let health_slots = crate::json::parse(
            r#"{"status":"ok","service":"basalt","loaded":true,"slots":4,"active_slots":2,"max_context":262144}"#,
        )
        .unwrap();
        let h = parse_health(&health_slots);
        assert_eq!(h.slots_total, Some(4));
        assert_eq!(h.slots_busy, Some(2));
    }

    #[test]
    fn fetch_slot_status_reads_live_busy_from_http_slots_endpoint() {
        use std::io::{Read, Write};
        use std::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut buf = [0u8; 1024];
                let _ = stream.read(&mut buf);
                let body = r#"[{"id":0,"is_processing":true},{"id":1,"is_processing":false},{"id":2,"is_processing":false},{"id":3,"is_processing":true}]"#;
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = stream.write_all(resp.as_bytes());
            }
        });
        let base = format!("http://127.0.0.1:{port}/v1");
        let st = fetch_slot_status_timeout(&base, Duration::from_secs(2), None);
        let _ = handle.join();
        assert_eq!(
            st,
            Some(SlotStatus {
                total: 4,
                busy: Some(2),
            })
        );
    }
}
