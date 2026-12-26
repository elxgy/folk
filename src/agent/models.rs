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
    /// True when the server says this model is loaded (Basalt status.value).
    pub loaded: bool,
    /// Reasoning efforts the server accepts (Qwen4: none/low/high/xhigh).
    pub reasoning_efforts: Vec<String>,
    pub default_effort: Option<String>,
}

fn positive_usize(v: &Value, key: &str) -> Option<usize> {
    v.get_num(key)
        .filter(|n| n.is_finite() && *n > 0.0 && *n < 1.0e9)
        .map(|n| n as usize)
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
            let loaded = m
                .get("status")
                .map(|s| s.get_str("value") == Some("loaded") || s.as_str() == Some("loaded"))
                .unwrap_or(false);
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
                loaded,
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
}
