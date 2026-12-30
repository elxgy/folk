use crate::agent::attachments::{base64_encode, content_text_only};
use crate::agent::tools::tool_catalog;
use crate::agent::Config;
use crate::http::{stream_idle_timeout, Client, CANCELLED_ERR, STREAM_ABORTED_ERR};
use crate::json::Value;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::{Duration, UNIX_EPOCH};

const MAX_IMAGE_B64_CACHE_BYTES: usize = 16 * 1024 * 1024;

fn cached_image_data_url(path_s: &str, mime: &str) -> Result<String, std::io::Error> {
    static CACHE: OnceLock<Mutex<Vec<(PathBuf, u64, u128, String, String)>>> = OnceLock::new();
    let meta = std::fs::metadata(path_s)?;
    let len = meta.len();
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let path = PathBuf::from(path_s);
    let cache = CACHE.get_or_init(|| Mutex::new(Vec::new()));
    if let Ok(mut guard) = cache.lock() {
        if let Some(pos) = guard
            .iter()
            .position(|(p, l, m, mi, _)| p == &path && *l == len && *m == mtime && mi == mime)
        {
            let entry = guard.remove(pos);
            let url = entry.4.clone();
            guard.push(entry);
            return Ok(url);
        }
    }
    if len > super::attachments::MAX_IMAGE_BYTES as u64 {
        return Err(std::io::Error::other("image exceeds attachment size limit"));
    }
    let bytes = std::fs::read(path_s)?;
    let url = format!("data:{mime};base64,{}", base64_encode(&bytes));
    drop(bytes);
    if url.len() > MAX_IMAGE_B64_CACHE_BYTES { return Ok(url); }
    if let Ok(mut guard) = cache.lock() {
        let mut used: usize = guard.iter().map(|e| e.4.len()).sum();
        while guard.len() >= 8 || used + url.len() > MAX_IMAGE_B64_CACHE_BYTES {
            used -= guard.remove(0).4.len();
        }
        guard.push((path, len, mtime, mime.to_string(), url.clone()));
    }
    Ok(url)
}

/// Attempts per transport (stream / non-stream). Kept small on purpose: local
/// servers fail fast (connection refused) and the fallback path doubles the
/// budget, so 2 + 2 keeps a dead server error under ~2s instead of ~6s.
const ATTEMPTS: usize = 2;
pub(crate) const INCOMPLETE_STREAM_PREFIX: &str = "incomplete streamed response:";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StreamTerminal {
    CompleteText,
    CompleteToolCalls,
    Truncated,
    Interrupted,
    Cancelled,
    ProtocolError,
}

impl StreamTerminal {
    pub(crate) fn from_error(err: &str) -> Self {
        if err == CANCELLED_ERR {
            Self::Cancelled
        } else if err.contains("hit max_tokens before finishing") {
            Self::Truncated
        } else if err.contains("malformed SSE JSON frame") {
            Self::ProtocolError
        } else {
            Self::Interrupted
        }
    }
}

fn backoff(attempt: usize) {
    thread::sleep(Duration::from_millis(300 * (attempt + 1) as u64));
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TurnTimings {
    pub cache_n: usize,
    pub prompt_n: usize,
    pub predicted_n: usize,
    pub prompt_per_second: f64,
    pub predicted_per_second: f64,
}

impl TurnTimings {
    pub fn cache_hit_ratio(&self) -> Option<f32> {
        let denom = self.cache_n + self.prompt_n;
        if denom == 0 {
            None
        } else {
            Some(self.cache_n as f32 / denom as f32)
        }
    }

    pub fn has_data(&self) -> bool {
        self.cache_n > 0
            || self.prompt_n > 0
            || self.predicted_n > 0
            || self.prompt_per_second > 0.1
            || self.predicted_per_second > 0.1
    }
}

pub(crate) struct ChatResult {
    pub(crate) message: Value,
    pub(crate) prompt_tokens: usize,
    pub(crate) completion_tokens: usize,
    /// "stop", "tool_calls", "length", ... ("" when the server omitted it).
    pub(crate) finish_reason: String,
    pub(crate) timings: TurnTimings,
    #[allow(dead_code)]
    pub(crate) terminal: StreamTerminal,
}

pub fn is_local_url(base_url: &str) -> bool {
    let rest = base_url
        .trim()
        .strip_prefix("http://")
        .or_else(|| base_url.trim().strip_prefix("https://"))
        .unwrap_or(base_url.trim());
    let authority = rest.split('/').next().unwrap_or("");
    let host = if authority.starts_with('[') {
        authority
            .split(']')
            .next()
            .unwrap_or("")
            .trim_start_matches('[')
    } else {
        authority.rsplit_once(':').map(|(h, _)| h).unwrap_or(authority)
    };
    matches!(
        host.to_ascii_lowercase().as_str(),
        "127.0.0.1" | "localhost" | "::1"
    )
}

fn parse_timings(root: &Value, dst: &mut TurnTimings) {
    if let Some(t) = root.get("timings") {
        if let Some(n) = t.get_num("cache_n") {
            dst.cache_n = n.max(0.0) as usize;
        }
        if let Some(n) = t.get_num("prompt_n") {
            dst.prompt_n = n.max(0.0) as usize;
        }
        if let Some(n) = t.get_num("predicted_n") {
            dst.predicted_n = n.max(0.0) as usize;
        }
        if let Some(n) = t.get_num("prompt_per_second") {
            if n.is_finite() && n >= 0.0 {
                dst.prompt_per_second = n;
            }
        }
        if let Some(n) = t.get_num("predicted_per_second") {
            if n.is_finite() && n >= 0.0 {
                dst.predicted_per_second = n;
            }
        }
    }
    if dst.cache_n == 0 {
        if let Some(u) = root.get("usage") {
            if let Some(cached) = u
                .get("prompt_tokens_details")
                .and_then(|d| d.get_num("cached_tokens"))
            {
                dst.cache_n = cached.max(0.0) as usize;
                let total_pt = u.get_num("prompt_tokens").unwrap_or(0.0).max(0.0) as usize;
                if dst.prompt_n == 0 && total_pt >= dst.cache_n {
                    dst.prompt_n = total_pt - dst.cache_n;
                }
            }
        }
    }
}

/// Detect degenerate tail repetition loops (period 24..=96 chars repeated >= 8x
/// immediately at the end with >= 4 distinct non-whitespace chars). ASCII digits
/// are normalized to `'0'` so counting/drift loops ("line 41... line 42...")
/// are caught alongside exact repeats.
pub(crate) fn detect_repetition_tail(text: &str) -> bool {
    let tail_chars: Vec<char> = text
        .chars()
        .rev()
        .take(900)
        .map(|c| if c.is_ascii_digit() { '0' } else { c })
        .collect();
    let n = tail_chars.len();
    if n < 24 * 8 {
        return false;
    }
    for period in 24..=96 {
        let span = period * 8;
        if span > n {
            break;
        }
        let mut all_match = true;
        for i in 0..period {
            let expected = tail_chars[i];
            for rep in 1..8 {
                if tail_chars[i + rep * period] != expected {
                    all_match = false;
                    break;
                }
            }
            if !all_match {
                break;
            }
        }
        if all_match {
            let mut distinct = Vec::new();
            for &c in &tail_chars[..period] {
                if !c.is_whitespace() && !distinct.contains(&c) {
                    distinct.push(c);
                    if distinct.len() >= 4 {
                        return true;
                    }
                }
            }
        }
    }
    false
}

/// Reasoning text for a message/delta: Qwen4 on Basalt and llama.cpp send
/// `reasoning_content`; some OpenAI-compatible servers call it `reasoning`.
pub(crate) fn reasoning_of(v: &Value) -> Option<&str> {
    v.get_str("reasoning_content")
        .or_else(|| v.get_str("reasoning"))
        .filter(|r| !r.is_empty())
}

/// Wire projection cutoffs shared identically between `prepare_wire_messages`
/// and incremental token accounting (`PromptAccounting` / `ContextBreakdown`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct WireLayout {
    /// Assistant messages strictly before this index have `reasoning_content` /
    /// `reasoning` omitted on the wire.
    pub(crate) reasoning_cutoff: usize,
    /// User messages at or after this index expand `folk_image` parts to base64
    /// `image_url`; earlier images become lightweight text placeholders.
    pub(crate) image_keep_from: usize,
}

impl WireLayout {
    pub(crate) fn for_messages(messages: &[Value]) -> Self {
        Self::with_reasoning_tail(messages, None)
    }

    /// Compute wire cutoffs, optionally limiting intra-turn assistant reasoning
    /// to only the last `keep_recent_reasoning` reasoning-bearing assistant
    /// messages in the active user turn (e.g. under high context pressure).
    pub(crate) fn with_reasoning_tail(
        messages: &[Value],
        keep_recent_reasoning: Option<usize>,
    ) -> Self {
        let mut last_user: Option<usize> = None;
        let mut prev_user: Option<usize> = None;
        for (i, m) in messages.iter().enumerate() {
            if m.get_str("role") == Some("user")
                && !content_text_only(m).starts_with("<context_summary>")
            {
                prev_user = last_user;
                last_user = Some(i);
            }
        }
        let mut reasoning_cutoff = last_user.unwrap_or(0);
        let image_keep_from = prev_user.unwrap_or(0);
        if let Some(keep) = keep_recent_reasoning {
            if keep == 0 {
                reasoning_cutoff = messages.len();
            } else {
                let mut kept_seen = 0usize;
                for i in (reasoning_cutoff..messages.len()).rev() {
                    if messages[i].get_str("role") == Some("assistant")
                        && reasoning_of(&messages[i]).is_some()
                    {
                        kept_seen += 1;
                        if kept_seen == keep {
                            reasoning_cutoff = i;
                            break;
                        }
                    }
                }
            }
        }
        Self {
            reasoning_cutoff,
            image_keep_from,
        }
    }
}

/// Strip persisted `reasoning_content` / `reasoning` from assistant messages
/// belonging to earlier completed user turns, and keep `folk_image` parts
/// base64-expanded only for the 2 most recent real user turns (protecting
/// local 30–40B KV cache from screenshot bloat).
#[cfg(test)]
pub(crate) fn prepare_wire_messages(messages: &[Value]) -> Vec<Value> {
    prepare_wire_messages_with_layout(messages, WireLayout::for_messages(messages))
}

pub(crate) fn prepare_wire_messages_with_layout(
    messages: &[Value],
    layout: WireLayout,
) -> Vec<Value> {
    let cutoff = layout.reasoning_cutoff;
    let img_keep_from = layout.image_keep_from;
    messages
        .iter()
        .enumerate()
        .map(|(i, m)| {
            if i < cutoff && m.get_str("role") == Some("assistant") {
                if let Value::Obj(pairs) = m {
                    let filtered: Vec<(String, Value)> = pairs
                        .iter()
                        .filter(|(k, _)| k != "reasoning_content" && k != "reasoning")
                        .cloned()
                        .collect();
                    return Value::Obj(filtered);
                }
            }
            if m.get_str("role") == Some("user") {
                if let Some(Value::Arr(parts)) = m.get("content") {
                    let expand_images = i >= img_keep_from;
                    let wire_parts: Vec<Value> = parts
                        .iter()
                        .map(|p| {
                            if p.get_str("type") != Some("folk_image") {
                                return p.clone();
                            }
                            let name = p.get_str("name").unwrap_or("image");
                            let path_s = p.get_str("path").unwrap_or("");
                            let mime = p.get_str("mime").unwrap_or("image/png");
                            if !expand_images {
                                return Value::obj(vec![
                                    ("type".into(), Value::str("text")),
                                    (
                                        "text".into(),
                                        Value::str(format!(
                                            "[Earlier image omitted to preserve KV cache: {name} ({path_s})]"
                                        )),
                                    ),
                                ]);
                            }
                            match cached_image_data_url(path_s, mime) {
                                Ok(url) => Value::obj(vec![
                                    ("type".into(), Value::str("image_url")),
                                    (
                                        "image_url".into(),
                                        Value::obj(vec![("url".into(), Value::str(url))]),
                                    ),
                                ]),
                                Err(_) => Value::obj(vec![
                                    ("type".into(), Value::str("text")),
                                    (
                                        "text".into(),
                                        Value::str(format!("[Missing image attachment: {name} ({path_s})]")),
                                    ),
                                ]),
                            }
                        })
                        .collect();
                    if let Value::Obj(pairs) = m {
                        let replaced: Vec<(String, Value)> = pairs
                            .iter()
                            .map(|(k, v)| {
                                if k == "content" {
                                    (k.clone(), Value::Arr(wire_parts.clone()))
                                } else {
                                    (k.clone(), v.clone())
                                }
                            })
                            .collect();
                        return Value::Obj(replaced);
                    }
                }
            }
            m.clone()
        })
        .collect()
}

pub(crate) fn tool_allowed(
    cfg: &Config, name: &str, include_oracle: bool, include_ask_user: bool,
) -> bool {
    match name {
        "repo_map" | "context_prune" => true,
        "web_search" | "web_fetch" => !cfg.no_web,
        "bash" | "edit_file" => !cfg.inspection_only,
        "plan" | "delegate" | "widget" => cfg.depth == 0 && !cfg.inspection_only,
        "ask_oracle" => cfg.depth == 0 && include_oracle && !cfg.inspection_only,
        "ask_user" => cfg.depth == 0 && include_ask_user && !cfg.inspection_only,
        _ => false,
    }
}

fn active_tool_defs(cfg: &Config, oracle: bool, questions: bool) -> Vec<Value> {
    tool_catalog().iter()
        .filter(|(name, _)| tool_allowed(cfg, name, oracle, questions))
        .map(|(_, schema)| schema.clone()).collect()
}

pub(crate) fn schema_tokens(cfg: &Config, oracle: bool, questions: bool) -> usize {
    let arr = Value::arr(active_tool_defs(cfg, oracle, questions));
    crate::agent::budget::estimate_value_tokens(&arr)
}

pub fn active_tool_schema_tokens(
    depth: usize,
    include_oracle: bool,
    include_ask_user: bool,
) -> usize {
    schema_tokens(&Config { depth, ..Config::default() }, include_oracle, include_ask_user)
}

#[cfg(test)]
pub(crate) fn chat_body_with_tools(
    cfg: &Config,
    messages: &[Value],
    tools: bool,
    stream: bool,
    include_oracle: bool,
    include_ask_user: bool,
) -> Value {
    chat_body_with_layout(
        cfg,
        messages,
        WireLayout::for_messages(messages),
        tools,
        stream,
        include_oracle,
        include_ask_user,
    )
}

pub(crate) fn chat_body_with_layout(
    cfg: &Config,
    messages: &[Value],
    layout: WireLayout,
    tools: bool,
    stream: bool,
    include_oracle: bool,
    include_ask_user: bool,
) -> Value {
    let wire_msgs = prepare_wire_messages_with_layout(messages, layout);
    let mut body_pairs: Vec<(String, Value)> = vec![
        ("model".into(), Value::str(cfg.model.clone())),
        ("messages".into(), Value::arr(wire_msgs)),
        ("temperature".into(), Value::num(cfg.temperature)),
        ("max_tokens".into(), Value::num(cfg.max_tokens as f64)),
    ];
    if tools {
        body_pairs.push(("tools".into(), Value::arr(active_tool_defs(cfg, include_oracle, include_ask_user))));
        body_pairs.push(("tool_choice".into(), Value::str("auto")));
    }
    if stream {
        body_pairs.push(("stream".into(), Value::Bool(true)));
        body_pairs.push((
            "stream_options".into(),
            Value::obj(vec![("include_usage".into(), Value::Bool(true))]),
        ));
    }
    if is_local_url(&cfg.base_url) {
        body_pairs.push(("cache_prompt".into(), Value::Bool(true)));
        if cfg.slot_id >= 0 {
            body_pairs.push(("id_slot".into(), Value::num(cfg.slot_id as f64)));
        }
    }
    // Qwen4 accepts reasoning_effort (none/low/high/xhigh). Only sent when the
    // user configured one, so servers without the knob keep their default.
    if !cfg.reasoning_effort.trim().is_empty() {
        body_pairs.push((
            "reasoning_effort".into(),
            Value::str(cfg.reasoning_effort.trim().to_string()),
        ));
    }
    Value::obj(body_pairs)
}

#[cfg(test)]
pub(crate) fn chat_body(cfg: &Config, messages: &[Value], tools: bool, stream: bool) -> Value {
    chat_body_with_tools(cfg, messages, tools, stream, cfg.oracle.is_enabled(), false)
}

pub(crate) fn chat(
    client: &Client,
    cfg: &Config,
    messages: &[Value],
    tools: bool,
    cancel: Option<&AtomicBool>,
    on_delta: &dyn Fn(&str),
    on_reasoning: &dyn Fn(&str),
) -> Result<ChatResult, String> {
    chat_with_tools(
        client,
        cfg,
        messages,
        tools,
        cfg.oracle.is_enabled(),
        false,
        cancel,
        on_delta,
        on_reasoning,
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn chat_with_tools(
    client: &Client,
    cfg: &Config,
    messages: &[Value],
    tools: bool,
    include_oracle: bool,
    include_ask_user: bool,
    cancel: Option<&AtomicBool>,
    on_delta: &dyn Fn(&str),
    on_reasoning: &dyn Fn(&str),
) -> Result<ChatResult, String> {
    chat_with_layout(
        client,
        cfg,
        messages,
        WireLayout::for_messages(messages),
        tools,
        include_oracle,
        include_ask_user,
        cancel,
        on_delta,
        on_reasoning,
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn chat_with_layout(
    client: &Client,
    cfg: &Config,
    messages: &[Value],
    layout: WireLayout,
    tools: bool,
    include_oracle: bool,
    include_ask_user: bool,
    cancel: Option<&AtomicBool>,
    on_delta: &dyn Fn(&str),
    on_reasoning: &dyn Fn(&str),
) -> Result<ChatResult, String> {
    let lease = super::leases::inference_slot(cfg, client, cancel)?;
    let mut assigned;
    let cfg = match lease.as_ref() {
        Some((_, id)) if cfg.server_slots > 1 && *id != cfg.slot_id => {
            assigned = cfg.clone();
            assigned.slot_id = *id;
            &assigned
        }
        _ => cfg,
    };
    let mut stream_err: Option<String> = None;
    let emitted_any = AtomicBool::new(false);
    if cfg.stream {
        let tracked_delta = |t: &str| {
            if !t.is_empty() {
                emitted_any.store(true, Ordering::Relaxed);
            }
            on_delta(t);
        };
        let tracked_reasoning = |t: &str| {
            if !t.is_empty() {
                emitted_any.store(true, Ordering::Relaxed);
            }
            on_reasoning(t);
        };
        match chat_stream(
            client,
            cfg,
            messages,
            layout,
            tools,
            include_oracle,
            include_ask_user,
            cancel,
            &tracked_delta,
            &tracked_reasoning,
        ) {
            Ok(r) => return Ok(r),
            Err(e) if e == CANCELLED_ERR => return Err(CANCELLED_ERR.to_string()),
            Err(e) if e.contains("repetition loop") => return Err(e),
            Err(e) if is_client_http_err(&e) => return Err(e),
            Err(e) if e.starts_with(INCOMPLETE_STREAM_PREFIX) => return Err(e),
            Err(e) if emitted_any.load(Ordering::Relaxed) => return Err(e),
            Err(e) => stream_err = Some(e),
        }
    }
    match chat_nonstreaming(
        client,
        cfg,
        messages,
        layout,
        tools,
        include_oracle,
        include_ask_user,
        cancel,
        on_reasoning,
    ) {
        Ok(r) => Ok(r),
        Err(e) if e == CANCELLED_ERR => Err(CANCELLED_ERR.to_string()),
        Err(e) => match stream_err {
            Some(se) if !e.contains(&se) && err_cause(&e) != err_cause(&se) => {
                Err(format!("{} (stream: {})", e, se))
            }
            _ => Err(e),
        },
    }
}

fn validate_stream_completion(
    finish_reason: &str,
    saw_done: bool,
    has_tool_calls: bool,
    content: &str,
) -> Result<StreamTerminal, String> {
    if has_tool_calls && !matches!(finish_reason, "tool_calls" | "function_call") {
        return Err(format!(
            "{INCOMPLETE_STREAM_PREFIX} tool calls lacked a tool-call finish reason"
        ));
    }
    if finish_reason == "length" && !content.trim().is_empty() {
        return Err("response hit max_tokens before finishing".into());
    }
    if finish_reason.is_empty() && !saw_done {
        return Err(format!(
            "{INCOMPLETE_STREAM_PREFIX} server ended without a completion marker"
        ));
    }
    Ok(if has_tool_calls {
        StreamTerminal::CompleteToolCalls
    } else if finish_reason == "length" {
        StreamTerminal::Truncated
    } else {
        StreamTerminal::CompleteText
    })
}

/// Compute post-TTFT decode throughput when the server did not report
/// `timings.predicted_per_second`, preserving any server-reported rate.
fn apply_decode_rate_fallback(
    timings: &mut TurnTimings,
    completion_tokens: usize,
    first_token_at: Option<std::time::Instant>,
) {
    if timings.predicted_per_second <= 0.1 && completion_tokens > 0 {
        if let Some(t0) = first_token_at {
            let decode_secs = t0.elapsed().as_secs_f64();
            if decode_secs >= 0.05 {
                timings.predicted_per_second = completion_tokens as f64 / decode_secs;
                if timings.predicted_n == 0 {
                    timings.predicted_n = completion_tokens;
                }
            }
        }
    }
}

fn is_client_http_err(e: &str) -> bool {
    if let Some(rest) = e.strip_prefix("HTTP ") {
        if let Some(code_str) = rest.split(':').next() {
            if let Ok(code) = code_str.trim().parse::<u16>() {
                return (400..500).contains(&code);
            }
        }
    }
    false
}

/// The underlying cause of a chat error (text after the last "attempts: ").
fn err_cause(e: &str) -> &str {
    e.rsplit("attempts: ").next().unwrap_or(e).trim()
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn chat_nonstreaming(
    client: &Client,
    cfg: &Config,
    messages: &[Value],
    layout: WireLayout,
    tools: bool,
    include_oracle: bool,
    include_ask_user: bool,
    cancel: Option<&AtomicBool>,
    on_reasoning: &dyn Fn(&str),
) -> Result<ChatResult, String> {
    let body = chat_body_with_layout(
        cfg,
        messages,
        layout,
        tools,
        false,
        include_oracle,
        include_ask_user,
    );
    let mut last_err = String::new();
    for attempt in 0..ATTEMPTS {
        match client.post_cancelable("/chat/completions", &body, cancel) {
            Ok((200, bytes)) => {
                let text = String::from_utf8_lossy(&bytes);
                let v = crate::json::parse(&text)
                    .map_err(|e| format!("invalid JSON from server: {}", e))?;
                let choice = v
                    .get("choices")
                    .and_then(|c| c.as_arr())
                    .and_then(|a| a.first())
                    .ok_or("no choices in response")?;
                let message = choice
                    .get("message")
                    .cloned()
                    .ok_or("no message in choice")?;
                if let Some(r) = reasoning_of(&message) {
                    on_reasoning(r);
                }
                let finish_reason = choice.get_str("finish_reason").unwrap_or("").to_string();
                let content_str = message.get_str("content").unwrap_or("");
                let has_tool_calls = message
                    .get("tool_calls")
                    .and_then(Value::as_arr)
                    .is_some_and(|calls| !calls.is_empty());
                let terminal =
                    validate_stream_completion(&finish_reason, true, has_tool_calls, content_str)?;
                let usage = v.get("usage");
                let mut timings = TurnTimings::default();
                parse_timings(&v, &mut timings);
                return Ok(ChatResult {
                    message,
                    prompt_tokens: usage
                        .and_then(|u| u.get_num("prompt_tokens"))
                        .unwrap_or(0.0) as usize,
                    completion_tokens: usage
                        .and_then(|u| u.get_num("completion_tokens"))
                        .unwrap_or(0.0) as usize,
                    finish_reason,
                    timings,
                    terminal,
                });
            }
            Ok((status, bytes)) if status >= 500 => {
                last_err = format!(
                    "HTTP {}: {}",
                    status,
                    String::from_utf8_lossy(&bytes).into_owned()
                );
                if attempt + 1 < ATTEMPTS {
                    backoff(attempt);
                }
            }
            Ok((status, bytes)) => {
                return Err(format!(
                    "HTTP {}: {}",
                    status,
                    String::from_utf8_lossy(&bytes).into_owned()
                ));
            }
            Err(e) if e == CANCELLED_ERR => return Err(CANCELLED_ERR.to_string()),
            Err(e) => {
                last_err = e;
                if attempt + 1 < ATTEMPTS {
                    backoff(attempt);
                }
            }
        }
    }
    Err(format!(
        "chat request failed after {} attempts: {}",
        ATTEMPTS, last_err
    ))
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn chat_stream(
    client: &Client,
    cfg: &Config,
    messages: &[Value],
    layout: WireLayout,
    tools: bool,
    include_oracle: bool,
    include_ask_user: bool,
    cancel: Option<&AtomicBool>,
    on_delta: &dyn Fn(&str),
    on_reasoning: &dyn Fn(&str),
) -> Result<ChatResult, String> {
    let body = chat_body_with_layout(
        cfg,
        messages,
        layout,
        tools,
        true,
        include_oracle,
        include_ask_user,
    );
    let idle = stream_idle_timeout();
    let mut last_err = String::new();
    for attempt in 0..ATTEMPTS {
        let mut content = String::new();
        // (index, id, name, arguments) in arrival order; sorted by index later.
        let mut calls: Vec<(usize, String, String, String)> = Vec::new();
        let mut prompt_tokens = 0usize;
        let mut completion_tokens = 0usize;
        let mut timings = TurnTimings::default();
        let mut finish_reason = String::new();
        let mut saw_choice = false;
        let mut saw_done = false;
        let mut streamed_any = false;
        // accumulated reasoning is persisted on the assistant message
        // (reasoning_content) so reloaded sessions keep their Thinking chip
        let mut reasoning = String::new();
        let mut first_token_at: Option<std::time::Instant> = None;
        let repeat_abort = AtomicBool::new(false);
        let mut protocol_err: Option<String> = None;
        let mut last_content_check = 0usize;
        let mut last_reasoning_check = 0usize;
        let mut last_args_check = 0usize;
        let mut total_args_bytes = 0usize;
        let mut on_data = |payload: &[u8]| {
            if payload == b"[DONE]" {
                saw_done = true;
                return;
            }
            if saw_done || protocol_err.is_some() {
                return;
            }
            let text = match std::str::from_utf8(payload) {
                Ok(s) => s.trim(),
                Err(e) => {
                    protocol_err = Some(format!("malformed SSE JSON frame (invalid UTF-8): {e}"));
                    repeat_abort.store(true, Ordering::Relaxed);
                    return;
                }
            };
            if text.is_empty() {
                return;
            }
            let v = match crate::json::parse(text) {
                Ok(v) => v,
                Err(e) => {
                    protocol_err = Some(format!("malformed SSE JSON frame: {e}"));
                    repeat_abort.store(true, Ordering::Relaxed);
                    return;
                }
            };
            // Usage and llama.cpp/Basalt timings may arrive in a final chunk
            // with `choices: []` (include_usage) or alongside the final delta.
            if let Some(u) = v.get("usage") {
                if let Some(pt) = u.get_num("prompt_tokens") {
                    prompt_tokens = pt.max(0.0) as usize;
                }
                if let Some(ct) = u.get_num("completion_tokens") {
                    completion_tokens = ct.max(0.0) as usize;
                }
            }
            parse_timings(&v, &mut timings);
            let Some(choice) = v
                .get("choices")
                .and_then(|c| c.as_arr())
                .and_then(|a| a.first())
            else {
                return;
            };
            saw_choice = true;
            if let Some(fr) = choice.get_str("finish_reason") {
                if !fr.is_empty() {
                    finish_reason = fr.to_string();
                }
            }
            let Some(delta) = choice.get("delta") else {
                return;
            };
            if let Some(text) = delta.get_str("content") {
                if !text.is_empty() {
                    first_token_at.get_or_insert_with(std::time::Instant::now);
                    streamed_any = true;
                    content.push_str(text);
                    on_delta(text);
                    if content.len().saturating_sub(last_content_check) >= 512 {
                        last_content_check = content.len();
                        if detect_repetition_tail(&content) {
                            repeat_abort.store(true, Ordering::Relaxed);
                        }
                    }
                }
            }
            if let Some(r) = reasoning_of(delta) {
                first_token_at.get_or_insert_with(std::time::Instant::now);
                streamed_any = true;
                reasoning.push_str(r);
                on_reasoning(r);
                if reasoning.len().saturating_sub(last_reasoning_check) >= 512 {
                    last_reasoning_check = reasoning.len();
                    if detect_repetition_tail(&reasoning) {
                        repeat_abort.store(true, Ordering::Relaxed);
                    }
                }
            }
            if let Some(tc) = delta.get("tool_calls").and_then(|t| t.as_arr()) {
                if !tc.is_empty() {
                    first_token_at.get_or_insert_with(std::time::Instant::now);
                    streamed_any = true;
                }
                for part in tc {
                    let idx = part.get_num("index").unwrap_or(0.0) as usize;
                    let entry = calls
                        .iter_mut()
                        .find(|(i, ..)| *i == idx)
                        .map(|e| (&mut e.1, &mut e.2, &mut e.3));
                    let (id, name, args) = match entry {
                        Some(e) => e,
                        None => {
                            calls.push((idx, String::new(), String::new(), String::new()));
                            let e = calls.last_mut().unwrap();
                            (&mut e.1, &mut e.2, &mut e.3)
                        }
                    };
                    if let Some(s) = part.get_str("id") {
                        if !s.is_empty() && id.is_empty() {
                            *id = s.to_string();
                        }
                    }
                    if let Some(f) = part.get("function") {
                        if let Some(n) = f.get_str("name") {
                            if !n.is_empty() && name.as_str() != n {
                                if name.is_empty() {
                                    *name = n.to_string();
                                } else if !name.ends_with(n) {
                                    name.push_str(n);
                                }
                            }
                        }
                        if let Some(a) = f.get_str("arguments") {
                            args.push_str(a);
                            total_args_bytes += a.len();
                            if total_args_bytes.saturating_sub(last_args_check) >= 512 {
                                last_args_check = total_args_bytes;
                                if detect_repetition_tail(args) {
                                    repeat_abort.store(true, Ordering::Relaxed);
                                }
                            }
                        }
                    }
                }
            }
        };
        let res = client.post_stream_with_options(
            "/chat/completions",
            &body,
            cancel,
            Some(&repeat_abort),
            idle,
            &mut on_data,
        );
        match res {
            Ok((200, _)) => {
                if let Some(perr) = protocol_err {
                    return Err(format!("{INCOMPLETE_STREAM_PREFIX} {perr}"));
                }
                if !saw_choice && !saw_done {
                    return Err(format!(
                        "{INCOMPLETE_STREAM_PREFIX} server ended without a completion marker"
                    ));
                }
                let terminal = match validate_stream_completion(
                    &finish_reason,
                    saw_done,
                    !calls.is_empty(),
                    &content,
                ) {
                    Ok(t) => t,
                    Err(err) => return Err(err),
                };
                if finish_reason.is_empty() && saw_done {
                    finish_reason = "stop".to_string();
                }
                let mut pairs: Vec<(String, Value)> = vec![
                    ("role".into(), Value::str("assistant")),
                    ("content".into(), Value::str(content.clone())),
                ];
                if !reasoning.is_empty() {
                    pairs.push((
                        "reasoning_content".into(),
                        Value::str(std::mem::take(&mut reasoning)),
                    ));
                }
                if !calls.is_empty() {
                    calls.sort_by(|a, b| a.0.cmp(&b.0));
                    let arr = calls
                        .iter()
                        .map(|(_, id, name, args)| {
                            Value::obj(vec![
                                ("id".into(), Value::str(id.clone())),
                                ("type".into(), Value::str("function")),
                                (
                                    "function".into(),
                                    Value::obj(vec![
                                        ("name".into(), Value::str(name.clone())),
                                        ("arguments".into(), Value::str(args.clone())),
                                    ]),
                                ),
                            ])
                        })
                        .collect();
                    pairs.push(("tool_calls".into(), Value::arr(arr)));
                }
                apply_decode_rate_fallback(&mut timings, completion_tokens, first_token_at);
                return Ok(ChatResult {
                    message: Value::obj(pairs),
                    prompt_tokens,
                    completion_tokens,
                    finish_reason: std::mem::take(&mut finish_reason),
                    timings,
                    terminal,
                });
            }
            Err(e) if e == STREAM_ABORTED_ERR => {
                if let Some(perr) = protocol_err {
                    return Err(format!("{INCOMPLETE_STREAM_PREFIX} {perr}"));
                }
                return Err("model entered a degenerate repetition loop (aborted early)".into());
            }
            Ok((status, bytes)) if status >= 500 => {
                last_err = format!(
                    "HTTP {}: {}",
                    status,
                    String::from_utf8_lossy(&bytes).into_owned()
                );
                if attempt + 1 < ATTEMPTS {
                    backoff(attempt);
                }
            }
            Ok((status, bytes)) => {
                return Err(format!(
                    "HTTP {}: {}",
                    status,
                    String::from_utf8_lossy(&bytes).into_owned()
                ));
            }
            Err(e) if e == CANCELLED_ERR => return Err(CANCELLED_ERR.to_string()),
            Err(e) => {
                if streamed_any {
                    return Err(format!("{INCOMPLETE_STREAM_PREFIX} {e}"));
                }
                last_err = e;
                if attempt + 1 < ATTEMPTS {
                    backoff(attempt);
                }
            }
        }
    }
    Err(format!(
        "streaming chat request failed after {} attempts: {}",
        ATTEMPTS, last_err
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msgs() -> Vec<Value> {
        vec![Value::obj(vec![
            ("role".into(), Value::str("user")),
            ("content".into(), Value::str("hi")),
        ])]
    }

    #[test]
    fn stream_completion_requires_terminal_reason_and_complete_tool_calls() {
        assert!(validate_stream_completion("stop", false, false, "answer").is_ok());
        assert!(validate_stream_completion("", true, false, "answer").is_ok());
        assert!(validate_stream_completion("tool_calls", false, true, "").is_ok());
        assert!(validate_stream_completion("length", false, false, "").is_ok());
        assert!(validate_stream_completion("", false, false, "partial")
            .unwrap_err()
            .starts_with(INCOMPLETE_STREAM_PREFIX));
        assert!(validate_stream_completion("", true, true, "")
            .unwrap_err()
            .starts_with(INCOMPLETE_STREAM_PREFIX));
        assert!(validate_stream_completion("stop", true, true, "")
            .unwrap_err()
            .starts_with(INCOMPLETE_STREAM_PREFIX));
        assert!(validate_stream_completion("length", true, false, "partial")
            .unwrap_err()
            .contains("max_tokens"));
        assert!(validate_stream_completion("length", true, true, "")
            .unwrap_err()
            .starts_with(INCOMPLETE_STREAM_PREFIX));
    }

    #[test]
    fn chat_body_omits_reasoning_effort_unless_set() {
        let cfg = Config::default();
        let body = chat_body(&cfg, &msgs(), true, true);
        assert_eq!(body.get_str("model"), Some("Qwen4-35B-A3B"));
        assert!(body.get("reasoning_effort").is_none());
        assert_eq!(body.get_str("tool_choice"), Some("auto"));
        assert_eq!(body.get("stream"), Some(&Value::Bool(true)));
        let tools = body.get("tools").and_then(|t| t.as_arr()).unwrap();
        let names: Vec<&str> = tools
            .iter()
            .filter_map(|t| t.get("function").and_then(|f| f.get_str("name")))
            .collect();
        assert_eq!(
            names,
            vec![
                "bash",
                "edit_file",
                "repo_map",
                "web_search",
                "web_fetch",
                "plan",
                "delegate",
                "widget",
                "context_prune"
            ]
        );
    }

    #[test]
    fn subagent_chat_body_scopes_tools_to_bash_and_prune() {
        let mut cfg = Config::default();
        cfg.depth = 1;
        let body = chat_body(&cfg, &msgs(), true, true);
        let tools = body.get("tools").and_then(|t| t.as_arr()).unwrap();
        let names: Vec<&str> = tools
            .iter()
            .filter_map(|t| t.get("function").and_then(|f| f.get_str("name")))
            .collect();
        assert_eq!(
            names,
            vec!["bash", "edit_file", "repo_map", "web_search", "web_fetch", "context_prune"]
        );
    }

    #[test]
    fn chat_body_sends_reasoning_effort_for_qwen() {
        let mut cfg = Config::default();
        cfg.reasoning_effort = "none".into();
        let body = chat_body(&cfg, &msgs(), false, false);
        assert_eq!(body.get_str("reasoning_effort"), Some("none"));
        assert!(body.get("tools").is_none());
        assert!(body.get("tool_choice").is_none());
        assert!(body.get("stream").is_none());
        cfg.reasoning_effort = "  high  ".into();
        let body = chat_body(&cfg, &msgs(), true, true);
        assert_eq!(body.get_str("reasoning_effort"), Some("high"));
        assert_eq!(body.get_str("tool_choice"), Some("auto"));
    }

    #[test]
    fn no_web_inspection_role_restricts_tools_to_local_readonly() {
        let cfg = Config {
            depth: 1,
            inspection_only: true,
            no_web: true,
            ..Config::default()
        };
        let body = chat_body(&cfg, &msgs(), true, true);
        let tools = body.get("tools").and_then(|t| t.as_arr()).unwrap();
        let names: Vec<&str> = tools
            .iter()
            .filter_map(|t| t.get("function").and_then(|f| f.get_str("name")))
            .collect();
        assert_eq!(names, vec!["repo_map", "context_prune"]);
    }

    #[test]
    fn prepare_wire_messages_strips_only_prior_turn_reasoning() {
        let messages = vec![
            Value::obj(vec![
                ("role".into(), Value::str("system")),
                ("content".into(), Value::str("sys")),
            ]),
            Value::obj(vec![
                ("role".into(), Value::str("user")),
                ("content".into(), Value::str("turn 1")),
            ]),
            Value::obj(vec![
                ("role".into(), Value::str("assistant")),
                ("reasoning_content".into(), Value::str("old secret thought")),
                ("content".into(), Value::str("answer 1")),
            ]),
            Value::obj(vec![
                ("role".into(), Value::str("user")),
                ("content".into(), Value::str("turn 2")),
            ]),
            Value::obj(vec![
                ("role".into(), Value::str("assistant")),
                ("reasoning_content".into(), Value::str("fresh thought")),
                ("reasoning".into(), Value::str("fresh thought alt")),
                ("content".into(), Value::str("calling tool")),
            ]),
        ];
        let wire = prepare_wire_messages(&messages);
        assert!(wire[2].get("reasoning_content").is_none());
        assert_eq!(wire[2].get_str("content"), Some("answer 1"));
        assert_eq!(wire[4].get_str("reasoning_content"), Some("fresh thought"));
        assert_eq!(wire[4].get_str("reasoning"), Some("fresh thought alt"));
    }

    #[test]
    fn prepare_wire_messages_evicts_older_images_for_kv_cache() {
        let img_path = std::env::temp_dir().join(format!("folk-wire-img-{}.png", std::process::id()));
        let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
        png.extend_from_slice(&[0u8; 24]);
        std::fs::write(&img_path, &png).unwrap();
        let att = crate::agent::Attachment {
            name: "s.png".into(),
            saved_path: img_path.clone(),
            bytes: png.len(),
            kind: crate::agent::AttachmentKind::Image {
                mime: "image/png".into(),
                width: Some(1),
                height: Some(1),
            },
            inline_text: None,
        };
        let msgs = vec![
            Value::obj(vec![
                ("role".into(), Value::str("system")),
                ("content".into(), Value::str("sys")),
            ]),
            crate::agent::build_user_message("turn 1", &[att.clone()]),
            crate::agent::build_user_message("turn 2", &[att.clone()]),
            crate::agent::build_user_message("turn 3", &[att]),
        ];
        let wire = prepare_wire_messages(&msgs);
        let _ = std::fs::remove_file(&img_path);
        let t1 = wire[1].get("content").unwrap().as_arr().unwrap();
        assert_eq!(t1[1].get_str("type"), Some("text"));
        assert!(t1[1].get_str("text").unwrap().contains("omitted to preserve KV cache"));
        let t2 = wire[2].get("content").unwrap().as_arr().unwrap();
        assert_eq!(t2[1].get_str("type"), Some("image_url"));
        let t3 = wire[3].get("content").unwrap().as_arr().unwrap();
        assert_eq!(t3[1].get_str("type"), Some("image_url"));
    }

    #[test]
    fn chat_body_adds_stream_options_and_local_cache_prompt_only() {
        let mut cfg = Config::default();
        cfg.slot_id = 2;
        let body = chat_body(&cfg, &msgs(), true, true);
        assert_eq!(
            body.get("stream_options")
                .and_then(|o| o.get("include_usage")),
            Some(&Value::Bool(true))
        );
        assert_eq!(body.get("cache_prompt"), Some(&Value::Bool(true)));
        assert_eq!(body.get_num("id_slot"), Some(2.0));

        cfg.base_url = "http://10.0.0.5:8082/v1".into();
        let remote = chat_body(&cfg, &msgs(), true, false);
        assert!(remote.get("stream_options").is_none());
        assert!(remote.get("cache_prompt").is_none());
        assert!(remote.get("id_slot").is_none());
        assert!(is_local_url("http://localhost:8082/v1"));
        assert!(is_local_url("http://[::1]:8082/v1"));
        assert!(!is_local_url("http://192.168.1.2:8082/v1"));
    }

    #[test]
    fn parse_timings_supports_llama_and_openai_cached_tokens() {
        let llama = crate::json::parse(
            r#"{"timings":{"cache_n":4200,"prompt_n":800,"predicted_n":120,"prompt_per_second":390.5,"predicted_per_second":55.2}}"#,
        )
        .unwrap();
        let mut t = TurnTimings::default();
        parse_timings(&llama, &mut t);
        assert_eq!(t.cache_n, 4200);
        assert_eq!(t.prompt_n, 800);
        assert!((t.cache_hit_ratio().unwrap() - 0.84).abs() < 0.001);

        let openai = crate::json::parse(
            r#"{"usage":{"prompt_tokens":1000,"prompt_tokens_details":{"cached_tokens":750}}}"#,
        )
        .unwrap();
        let mut t2 = TurnTimings::default();
        parse_timings(&openai, &mut t2);
        assert_eq!(t2.cache_n, 750);
        assert_eq!(t2.prompt_n, 250);
        assert!((t2.cache_hit_ratio().unwrap() - 0.75).abs() < 0.001);
    }

    #[test]
    fn detect_repetition_tail_flags_loops_not_tables() {
        let unit = "Checking file foo.rs line 42 again. ";
        let loop_text = format!("intro {}\n{}", "a", unit.repeat(9));
        assert!(detect_repetition_tail(&loop_text));
        let utf8_unit = "Analisando módulo café.rs linha 12. ";
        assert!(detect_repetition_tail(&utf8_unit.repeat(9)));
        // Drift / counting loops with incrementing digits are also caught.
        let drift: String = (10..22)
            .map(|i| format!("Checking src/module.rs line {i} again. "))
            .collect();
        assert!(detect_repetition_tail(&drift));

        let table = "| col | val |\n|-----|-----|\n".repeat(12);
        let dashes = "----------------------------------------".repeat(8);
        assert!(!detect_repetition_tail(&dashes));
        // Distinct short non-loop text must not trigger
        assert!(!detect_repetition_tail("normal reply with unique words."));
        let _ = table;
    }

    #[test]
    fn decode_rate_fallback_uses_first_token_and_respects_server_timings() {
        let mut t = TurnTimings::default();
        let t0 = std::time::Instant::now() - Duration::from_millis(500);
        apply_decode_rate_fallback(&mut t, 50, Some(t0));
        assert!(t.predicted_per_second > 50.0 && t.predicted_per_second < 120.0);
        assert_eq!(t.predicted_n, 50);

        // Server-reported rate must win over local fallback.
        let mut srv_t = TurnTimings {
            predicted_per_second: 93.1,
            predicted_n: 161,
            ..TurnTimings::default()
        };
        apply_decode_rate_fallback(&mut srv_t, 161, Some(t0));
        assert!((srv_t.predicted_per_second - 93.1).abs() < 0.01);
        assert_eq!(srv_t.predicted_n, 161);
    }
}
