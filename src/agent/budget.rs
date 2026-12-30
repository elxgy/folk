//! Centralized adaptive context budgeting, incremental per-message token
//! accounting, server tokenizer probing, and HTTP overflow parsing shared by
//! the main agent, subagents, `/goal` mode, critics, compaction, and the GUI.
use crate::agent::attachments::png_dimensions;
use crate::agent::chat::{self, reasoning_of, WireLayout};
use crate::agent::Config;
use crate::http::Client;
use crate::json::{self, Value};
use std::fs::File;
use std::io::Read;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

const FNV_OFFSET: u64 = 0xcbf29ce484222325;
const FNV_PRIME: u64 = 0x100000001b3;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ContextPressure {
    /// 0–60%: normal operation.
    Normal,
    /// 60–75%: remove redundant file reads, superseded terminal output, and verbose passing logs.
    SoftPrune,
    /// 75–85%: aggressive selective pruning + trim older intra-turn reasoning on wire.
    AggressivePrune,
    /// 85–90%: structured checkpoint compaction.
    Compact,
    /// >90% (or >= input_limit): mandatory budget validation (server tokenizer when available) before inference.
    HardValidate,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ContextBudget {
    pub window: usize,
    pub reserved_output: usize,
    pub safety_margin: usize,
    pub soft_prune_at: usize,
    pub aggressive_prune_at: usize,
    pub compact_at: usize,
    pub hard_validate_at: usize,
    pub input_limit: usize,
}

impl ContextBudget {
    pub fn new(cfg: &Config, window: usize) -> Self {
        Self::adapted(cfg, window, 1.0)
    }

    /// Build a budget adapted to `cfg.max_tokens`, `cfg.compact_threshold`, and
    /// any observed token-underestimation ratio (`> 1.0` widens the safety margin).
    pub fn adapted(cfg: &Config, window: usize, calibration_ratio: f64) -> Self {
        let window = window.max(1);
        let max_reserved = (window / 2).max(1);
        let reserved_output = cfg
            .max_tokens
            .max(1)
            .min(max_reserved);
        let base_margin = (window / 32).clamp(256, 8_192).min(window / 8);
        let error_boost = if calibration_ratio.is_finite() && calibration_ratio > 1.10 {
            let excess = (calibration_ratio - 1.0).clamp(0.0, 0.75);
            ((base_margin as f64) * (1.0 + excess)).round() as usize
        } else {
            base_margin
        };
        let safety_margin = error_boost.min(window / 6).max(base_margin);
        let input_limit = window
            .saturating_sub(reserved_output.saturating_add(safety_margin))
            .max(512.min(window));

        let compact_at = if cfg.compact_threshold == 0 {
            (window * 85 / 100).min(input_limit)
        } else {
            cfg.compact_threshold
                .clamp(512.min(input_limit), input_limit)
        };
        let hard_validate_at = (window * 90 / 100).min(input_limit).max(compact_at);
        let aggressive_prune_at = (window * 75 / 100)
            .min(compact_at.saturating_mul(88) / 100)
            .min(compact_at);
        let soft_prune_at = (window * 60 / 100)
            .min(compact_at.saturating_mul(70) / 100)
            .min(aggressive_prune_at);

        Self {
            window,
            reserved_output,
            safety_margin,
            soft_prune_at,
            aggressive_prune_at,
            compact_at,
            hard_validate_at,
            input_limit,
        }
    }

    pub fn pressure(self, prompt_tokens: usize) -> ContextPressure {
        if prompt_tokens >= self.hard_validate_at || prompt_tokens >= self.input_limit {
            ContextPressure::HardValidate
        } else if prompt_tokens >= self.compact_at {
            ContextPressure::Compact
        } else if prompt_tokens >= self.aggressive_prune_at {
            ContextPressure::AggressivePrune
        } else if prompt_tokens >= self.soft_prune_at {
            ContextPressure::SoftPrune
        } else {
            ContextPressure::Normal
        }
    }

    /// Remaining room before hitting `window - reserved_output` (displayed in UI).
    pub fn available_for_input(self, used: usize) -> usize {
        self.window
            .saturating_sub(used.saturating_add(self.reserved_output))
    }

    /// Raw remaining room inside `window` (`window - prompt`).
    pub fn available_total(self, prompt: usize) -> usize {
        self.window.saturating_sub(prompt)
    }

    /// Safe `max_tokens` for a request with `prompt` input tokens.
    /// Keeps full `reserved_output` whenever there is comfortable room, and
    /// shrinks smoothly near the ceiling so `prompt + max_tokens` stays valid.
    pub fn generation_limit(self, prompt: usize) -> usize {
        let room = self.available_total(prompt);
        if room == 0 {
            return 0;
        }
        // Leave a small tokenizer slack buffer when tight, without starving normal turns.
        let slack = (self.safety_margin / 4).clamp(64, 512).min(room / 4);
        let safe_room = room.saturating_sub(slack).max(1);
        let floor = self.reserved_output.min(256).min(room);
        safe_room.min(self.reserved_output).max(floor).min(room)
    }
}

/// Fast, zero-allocation, content-aware token estimator tuned for modern BPE
/// tokenizers (Qwen / Llama3 / cl100k). Plain English averages ~4.0 chars/tok,
/// code/JSON ~2.6–3.2 chars/tok, digits ~2.0 chars/tok, and multibyte UTF-8
/// ~1.5 bytes/tok.
pub fn estimate_str_tokens(s: &str) -> usize {
    if s.is_empty() {
        return 0;
    }
    let mut weight: usize = 0;
    for b in s.bytes() {
        if b < 0x80 {
            weight += match b {
                b'a'..=b'z' | b'A'..=b'Z' | b'_' => 25,
                b'0'..=b'9' => 50,
                b'\n' => 100,
                b' ' | b'\t' | b'\r' => 15,
                _ => 62, // punctuation / operators / JSON syntax
            };
        } else {
            // Non-ASCII UTF-8 bytes (accents, CJK, Cyrillic, emoji).
            weight += 67;
        }
    }
    weight.div_ceil(100).max(1)
}

/// Estimate tokens for a JSON `Value` directly without allocating a serialized string.
pub fn estimate_value_tokens(v: &Value) -> usize {
    match v {
        Value::Null | Value::Bool(_) => 1,
        Value::Num(n) => {
            let abs = n.abs();
            if abs < 100.0 {
                1
            } else if abs < 100_000.0 {
                2
            } else {
                4
            }
        }
        Value::Str(s) => estimate_str_tokens(s),
        Value::Arr(items) => {
            let mut sum = 1usize; // brackets
            for it in items {
                sum = sum.saturating_add(estimate_value_tokens(it)).saturating_add(1);
            }
            sum
        }
        Value::Obj(pairs) => {
            let mut sum = 2usize; // braces
            for (k, val) in pairs {
                sum = sum
                    .saturating_add(estimate_str_tokens(k))
                    .saturating_add(1) // colon/comma
                    .saturating_add(estimate_value_tokens(val));
            }
            sum
        }
    }
}

/// Estimate vision tokens for an expanded `folk_image` or `image_url` part.
/// Reads the 24-byte PNG header when available (Qwen-VL uses 28×28 patches),
/// falling back to a realistic 768-token estimate.
pub(crate) fn estimate_image_tokens(part: &Value) -> usize {
    if let Some(path_s) = part.get_str("path").filter(|s| !s.is_empty()) {
        if let Ok(mut f) = File::open(path_s) {
            let mut hdr = [0u8; 24];
            if f.read_exact(&mut hdr).is_ok() {
                if let Some((w, h)) = png_dimensions(&hdr) {
                    let patches = ((w as usize).div_ceil(28)) * ((h as usize).div_ceil(28));
                    return patches.clamp(256, 2_048);
                }
            }
        }
    }
    768
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MsgRoleKind {
    System,
    Conversation,
    Tool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct MsgTokenEstimate {
    pub(crate) role_kind: Option<MsgRoleKind>,
    pub(crate) body_tokens: usize,
    pub(crate) reasoning_tokens: usize,
}

impl MsgTokenEstimate {
    pub(crate) fn total(self) -> usize {
        self.body_tokens.saturating_add(self.reasoning_tokens)
    }
}

/// Compute exact wire-projected token estimate for message `idx` under `layout`
/// without serializing the message to JSON.
pub(crate) fn estimate_wire_message_tokens(
    idx: usize,
    msg: &Value,
    layout: WireLayout,
) -> MsgTokenEstimate {
    let role = msg.get_str("role").unwrap_or("");
    let role_kind = match role {
        "system" => MsgRoleKind::System,
        "tool" => MsgRoleKind::Tool,
        _ => MsgRoleKind::Conversation,
    };

    // Per-message chat template framing overhead (<|im_start|>role\n...<|im_end|>\n).
    let mut body_tokens: usize = 4;

    if let Some(content) = msg.get("content") {
        match content {
            Value::Str(s) => {
                body_tokens = body_tokens.saturating_add(estimate_str_tokens(s));
            }
            Value::Arr(parts) => {
                let expand_images = role != "user" || idx >= layout.image_keep_from;
                for p in parts {
                    match p.get_str("type") {
                        Some("text") => {
                            if let Some(t) = p.get_str("text") {
                                body_tokens = body_tokens.saturating_add(estimate_str_tokens(t));
                            }
                        }
                        Some("folk_image") => {
                            if expand_images {
                                body_tokens = body_tokens.saturating_add(estimate_image_tokens(p));
                            } else {
                                // Matches "[Earlier image omitted to preserve KV cache: name (path)]"
                                let name = p.get_str("name").unwrap_or("image");
                                let path_s = p.get_str("path").unwrap_or("");
                                body_tokens = body_tokens
                                    .saturating_add(12)
                                    .saturating_add(estimate_str_tokens(name))
                                    .saturating_add(estimate_str_tokens(path_s));
                            }
                        }
                        Some("image_url") => {
                            body_tokens = body_tokens.saturating_add(768);
                        }
                        _ => {
                            body_tokens = body_tokens.saturating_add(estimate_value_tokens(p));
                        }
                    }
                }
            }
            other => {
                body_tokens = body_tokens.saturating_add(estimate_value_tokens(other));
            }
        }
    }

    if let Some(tc) = msg.get("tool_calls") {
        body_tokens = body_tokens.saturating_add(estimate_value_tokens(tc));
    }
    if let Some(cid) = msg.get_str("tool_call_id").filter(|s| !s.is_empty()) {
        body_tokens = body_tokens.saturating_add(estimate_str_tokens(cid) + 2);
    }

    let keep_reasoning = role != "assistant" || idx >= layout.reasoning_cutoff;
    let reasoning_tokens = if keep_reasoning {
        reasoning_of(msg)
            .map(|r| estimate_str_tokens(r).saturating_add(4))
            .unwrap_or(0)
    } else {
        0
    };

    MsgTokenEstimate {
        role_kind: Some(role_kind),
        body_tokens,
        reasoning_tokens,
    }
}

fn fnv_write(h: &mut u64, bytes: &[u8]) {
    for &b in bytes {
        *h ^= b as u64;
        *h = h.wrapping_mul(FNV_PRIME);
    }
}

fn fnv_value(h: &mut u64, v: &Value) {
    match v {
        Value::Null => fnv_write(h, b"N"),
        Value::Bool(b) => fnv_write(h, if *b { b"T" } else { b"F" }),
        Value::Num(n) => {
            fnv_write(h, b"#");
            fnv_write(h, &n.to_bits().to_le_bytes());
        }
        Value::Str(s) => {
            fnv_write(h, b"S");
            fnv_write(h, &(s.len() as u64).to_le_bytes());
            fnv_write(h, s.as_bytes());
        }
        Value::Arr(arr) => {
            fnv_write(h, b"[");
            fnv_write(h, &(arr.len() as u64).to_le_bytes());
            for item in arr {
                fnv_value(h, item);
            }
            fnv_write(h, b"]");
        }
        Value::Obj(pairs) => {
            fnv_write(h, b"{");
            fnv_write(h, &(pairs.len() as u64).to_le_bytes());
            for (k, val) in pairs {
                fnv_write(h, &(k.len() as u64).to_le_bytes());
                fnv_write(h, k.as_bytes());
                fnv_value(h, val);
            }
            fnv_write(h, b"}");
        }
    }
}

fn message_wire_fingerprint(msg: &Value, keep_reasoning: bool, expand_images: bool) -> u64 {
    let mut h = FNV_OFFSET;
    fnv_write(
        &mut h,
        &[u8::from(keep_reasoning), u8::from(expand_images)],
    );
    fnv_value(&mut h, msg);
    h
}

#[derive(Clone, Copy, Debug)]
struct CachedMsg {
    fingerprint: u64,
    est: MsgTokenEstimate,
}

/// Incremental per-message token cache with real server-usage calibration and
/// optional on-demand local server tokenizer validation.
pub(crate) struct PromptAccounting {
    tool_schema_tokens: usize,
    cached: Vec<CachedMsg>,
    last_layout: WireLayout,
    cached_system: usize,
    cached_chat: usize,
    cached_tool: usize,
    cached_reasoning: usize,
    calibration_ratio: f64,
    last_measured_prompt: usize,
    measured_raw_total: usize,
    measured_prefix_len: usize,
    prefix_mutated: bool,
    tokenizer_supported: Option<bool>,
    cached_prunable_key: (usize, usize),
    cached_prunable: (usize, usize),
}

impl PromptAccounting {
    pub(crate) fn new(tool_schema_tokens: usize) -> Self {
        Self {
            tool_schema_tokens,
            cached: Vec::new(),
            last_layout: WireLayout::default(),
            cached_system: 0,
            cached_chat: 0,
            cached_tool: 0,
            cached_reasoning: 0,
            calibration_ratio: 1.0,
            last_measured_prompt: 0,
            measured_raw_total: 0,
            measured_prefix_len: 0,
            prefix_mutated: false,
            tokenizer_supported: None,
            cached_prunable_key: (0, 0),
            cached_prunable: (0, 0),
        }
    }

    pub(crate) fn calibration_ratio(&self) -> f64 {
        self.calibration_ratio
    }

    /// Notify accounting that existing messages were pruned, compacted, or edited
    /// so we stop anchoring incrementally to the pre-edit server measurement
    /// (preserving learned `calibration_ratio`!).
    pub(crate) fn mark_history_mutated(&mut self) {
        self.last_measured_prompt = 0;
        self.measured_raw_total = 0;
        self.measured_prefix_len = 0;
        self.prefix_mutated = true;
        self.cached_prunable_key = (0, 0);
    }

    /// Mark a specific message index dirty (e.g. turn trailer appended or single
    /// tool output pruned in-place) so only that index is recomputed on next sync.
    pub(crate) fn mark_dirty_at(&mut self, idx: usize) {
        if let Some(entry) = self.cached.get_mut(idx) {
            entry.fingerprint = 0;
        }
        if idx < self.measured_prefix_len {
            self.mark_history_mutated();
        }
    }

    /// Incrementally synchronize cached per-message token counts for `messages`
    /// under `layout`. Unchanged messages are skipped without recomputing token
    /// heuristics; returns the raw (uncalibrated) total wire tokens.
    pub(crate) fn sync(&mut self, messages: &[Value], layout: WireLayout) -> usize {
        let layout_changed = self.last_layout != layout;
        if layout_changed {
            // Only indices whose reasoning or image visibility flipped can change.
            let old_r = self.last_layout.reasoning_cutoff;
            let new_r = layout.reasoning_cutoff;
            let old_i = self.last_layout.image_keep_from;
            let new_i = layout.image_keep_from;
            let r_lo = old_r.min(new_r).min(self.cached.len());
            let r_hi = old_r.max(new_r).min(self.cached.len());
            for entry in &mut self.cached[r_lo..r_hi] {
                entry.fingerprint = 0;
            }
            let i_lo = old_i.min(new_i).min(self.cached.len());
            let i_hi = old_i.max(new_i).min(self.cached.len());
            for entry in &mut self.cached[i_lo..i_hi] {
                entry.fingerprint = 0;
            }
            if r_lo < self.measured_prefix_len || i_lo < self.measured_prefix_len {
                self.mark_history_mutated();
            }
            self.last_layout = layout;
        }

        if messages.len() < self.cached.len() {
            while self.cached.len() > messages.len() {
                if let Some(dropped) = self.cached.pop() {
                    self.sub_est(dropped.est);
                }
            }
            self.mark_history_mutated();
        }

        // Fast path: when prefix was not mutated, only inspect newly appended
        // messages (and any explicitly dirtied slots via `mark_dirty_at`).
        let mut any_prefix_changed = false;
        let check_from = if self.prefix_mutated {
            0
        } else {
            // Still verify any explicitly invalidated slots in O(n) via fingerprint == 0.
            0
        };
        for (i, msg) in messages.iter().enumerate().skip(check_from) {
            let role = msg.get_str("role").unwrap_or("");
            let keep_r = role != "assistant" || i >= layout.reasoning_cutoff;
            let expand_i = role != "user" || i >= layout.image_keep_from;
            if i < self.cached.len() {
                if !self.prefix_mutated && self.cached[i].fingerprint != 0 {
                    continue;
                }
                let fp = message_wire_fingerprint(msg, keep_r, expand_i);
                if self.cached[i].fingerprint == fp && fp != 0 {
                    continue;
                }
                let old_est = self.cached[i].est;
                let new_est = estimate_wire_message_tokens(i, msg, layout);
                self.sub_est(old_est);
                self.add_est(new_est);
                self.cached[i] = CachedMsg {
                    fingerprint: fp,
                    est: new_est,
                };
                if i < self.measured_prefix_len {
                    any_prefix_changed = true;
                }
            } else {
                let fp = message_wire_fingerprint(msg, keep_r, expand_i);
                let new_est = estimate_wire_message_tokens(i, msg, layout);
                self.add_est(new_est);
                self.cached.push(CachedMsg {
                    fingerprint: fp,
                    est: new_est,
                });
            }
        }
        self.prefix_mutated = false;
        if any_prefix_changed {
            self.last_measured_prompt = 0;
            self.measured_raw_total = 0;
            self.measured_prefix_len = 0;
        }
        self.raw_total(messages.is_empty())
    }

    fn add_est(&mut self, est: MsgTokenEstimate) {
        match est.role_kind {
            Some(MsgRoleKind::System) => {
                self.cached_system = self.cached_system.saturating_add(est.body_tokens);
            }
            Some(MsgRoleKind::Tool) => {
                self.cached_tool = self.cached_tool.saturating_add(est.body_tokens);
            }
            _ => {
                self.cached_chat = self.cached_chat.saturating_add(est.body_tokens);
            }
        }
        self.cached_reasoning = self.cached_reasoning.saturating_add(est.reasoning_tokens);
    }

    fn sub_est(&mut self, est: MsgTokenEstimate) {
        match est.role_kind {
            Some(MsgRoleKind::System) => {
                self.cached_system = self.cached_system.saturating_sub(est.body_tokens);
            }
            Some(MsgRoleKind::Tool) => {
                self.cached_tool = self.cached_tool.saturating_sub(est.body_tokens);
            }
            _ => {
                self.cached_chat = self.cached_chat.saturating_sub(est.body_tokens);
            }
        }
        self.cached_reasoning = self.cached_reasoning.saturating_sub(est.reasoning_tokens);
    }

    pub(crate) fn breakdown(&mut self, messages: &[Value]) -> super::ContextBreakdown {
        let (prunable_count, prunable_tokens) = if self.cached_tool > 0 {
            let key = (messages.len(), self.cached_tool);
            if self.cached_prunable_key != key {
                self.cached_prunable = super::tools::prunable_stats(messages, messages.len());
                self.cached_prunable_key = key;
            }
            self.cached_prunable
        } else {
            self.cached_prunable_key = (0, 0);
            self.cached_prunable = (0, 0);
            (0, 0)
        };
        super::ContextBreakdown {
            system_tokens: self.cached_system + self.tool_schema_tokens,
            chat_tokens: self.cached_chat,
            tool_tokens: self.cached_tool,
            reasoning_tokens: self.cached_reasoning,
            prunable_count,
            prunable_tokens,
        }
    }

    fn raw_total(&self, empty: bool) -> usize {
        if empty {
            return 0;
        }
        self.tool_schema_tokens
            .saturating_add(self.cached_system)
            .saturating_add(self.cached_chat)
            .saturating_add(self.cached_tool)
            .saturating_add(self.cached_reasoning)
    }

    /// Return `(estimated_prompt_tokens, anchored_on_server_measurement)`.
    pub(crate) fn prompt_tokens(&mut self, messages: &[Value], layout: WireLayout) -> (usize, bool) {
        let raw = self.sync(messages, layout);
        if raw == 0 {
            return (0, false);
        }
        if self.last_measured_prompt > 0
            && self.measured_prefix_len <= messages.len()
            && raw >= self.measured_raw_total
        {
            let delta_raw = raw - self.measured_raw_total;
            let delta_cal = (delta_raw as f64 * self.calibration_ratio).ceil() as usize;
            return (self.last_measured_prompt.saturating_add(delta_cal), true);
        }
        let cal = (raw as f64 * self.calibration_ratio).ceil() as usize;
        (cal, false)
    }

    /// Record real server-reported `prompt_tokens` for the exact `messages` + `layout`
    /// sent to inference, updating both our anchor and calibration ratio.
    pub(crate) fn observe_measured(
        &mut self,
        messages: &[Value],
        layout: WireLayout,
        measured_prompt: usize,
    ) {
        if measured_prompt == 0 {
            return;
        }
        let raw = self.sync(messages, layout);
        if raw > 0 {
            let sample = (measured_prompt as f64 / raw as f64).clamp(0.5, 4.0);
            // Snap upward rapidly on underestimates; decay smoothly on overestimates.
            self.calibration_ratio = if sample > self.calibration_ratio {
                sample.max(self.calibration_ratio * 0.85 + sample * 0.15)
            } else {
                self.calibration_ratio * 0.70 + sample * 0.30
            };
        }
        self.last_measured_prompt = measured_prompt;
        self.measured_raw_total = raw;
        self.measured_prefix_len = messages.len();
    }

    /// Ask a local llama.cpp / Basalt server to apply its exact chat template
    /// and tokenize the prompt. Only called under high context pressure (`>= 90%`)
    /// and memoizes unsupported endpoints so zero HTTP overhead is wasted.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn probe_exact_prompt_tokens(
        &mut self,
        client: &Client,
        cfg: &Config,
        messages: &[Value],
        layout: WireLayout,
        include_oracle: bool,
        include_ask_user: bool,
        cancel: Option<&AtomicBool>,
    ) -> Option<usize> {
        if self.tokenizer_supported == Some(false) {
            return None;
        }
        match server_prompt_tokens(
            client,
            cfg,
            messages,
            layout,
            include_oracle,
            include_ask_user,
            cancel,
        ) {
            ServerTokenProbe::Exact(tokens) => {
                self.tokenizer_supported = Some(true);
                self.observe_measured(messages, layout, tokens);
                Some(tokens)
            }
            ServerTokenProbe::Unsupported => {
                self.tokenizer_supported = Some(false);
                None
            }
            ServerTokenProbe::SkippedOrTransient => None,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct ContextOverflow {
    pub(crate) prompt: Option<usize>,
    pub(crate) window: Option<usize>,
    pub(crate) requested_max_tokens: Option<usize>,
    pub(crate) available: Option<usize>,
}

impl ContextOverflow {
    /// Parse context-window overflow rejections from Basalt, llama.cpp, OpenAI,
    /// vLLM, and compatible inference servers.
    pub(crate) fn parse(error: &str) -> Option<Self> {
        let (status, body) = error.strip_prefix("HTTP ")?.split_once(": ")?;
        if !matches!(status.trim(), "400" | "413" | "422") {
            return None;
        }
        let parsed = json::parse(body).ok();
        let detail = parsed.as_ref().and_then(|v| v.get("error"));
        let message = detail.and_then(|e| e.get_str("message")).unwrap_or(body);
        let low = message.to_ascii_lowercase();
        let code = detail.and_then(|e| e.get_str("code")).unwrap_or("");
        let err_type = detail.and_then(|e| e.get_str("type")).unwrap_or("");
        let is_overflow = code == "context_length_exceeded"
            || err_type == "exceed_context_size_error"
            || low.contains("exceeds the context")
            || low.contains("maximum context length")
            || low.contains("context window exceeded")
            || low.contains("exceeds the available context")
            || low.contains("context_length_exceeded")
            || (low.contains("context") && low.contains("max_tokens") && low.contains("exceed"));
        if !is_overflow {
            return None;
        }

        let number_after = |prefix: &str| -> Option<usize> {
            let rest = low.split_once(prefix)?.1.trim_start();
            let end = rest
                .find(|c: char| !c.is_ascii_digit())
                .unwrap_or(rest.len());
            (end > 0).then(|| rest[..end].parse::<usize>().ok()).flatten()
        };
        let number_before = |suffix: &str| -> Option<usize> {
            let before = low.split_once(suffix)?.0.trim_end();
            let digits: String = before
                .chars()
                .rev()
                .take_while(|c| c.is_ascii_digit())
                .collect::<String>()
                .chars()
                .rev()
                .collect();
            (!digits.is_empty())
                .then(|| digits.parse::<usize>().ok())
                .flatten()
        };

        let prompt = detail
            .and_then(|e| e.get_num("n_prompt_tokens"))
            .filter(|n| n.is_finite() && *n > 0.0)
            .map(|n| n.round() as usize)
            .or_else(|| number_after("prompt ("))
            .or_else(|| number_after("request ("))
            .or_else(|| number_before(" in the messages"));

        let window = detail
            .and_then(|e| e.get_num("n_ctx"))
            .filter(|n| n.is_finite() && *n > 0.0)
            .map(|n| n.round() as usize)
            .or_else(|| number_after("context ("))
            .or_else(|| number_after("context size ("))
            .or_else(|| number_after("maximum context length is "));

        let requested_max_tokens = number_after("max tokens (")
            .or_else(|| number_after("max_tokens ("))
            .or_else(|| number_before(" in the completion"));

        let available = number_after("at most ").or_else(|| {
            let w = window?;
            let p = prompt?;
            Some(w.saturating_sub(p).saturating_sub(8))
        });

        Some(Self {
            prompt,
            window,
            requested_max_tokens,
            available,
        })
    }

    /// Return a safe generation cap when the server reports usable room >= `min_useful`.
    pub(crate) fn safe_fit_max_tokens(&self, requested: usize, min_useful: usize) -> Option<usize> {
        let avail = self.available?;
        let fitted = avail.saturating_sub(16).min(requested.saturating_sub(1));
        (fitted >= min_useful.min(requested) && fitted > 0).then_some(fitted)
    }
}

enum ServerTokenProbe {
    Exact(usize),
    Unsupported,
    SkippedOrTransient,
}

fn server_prompt_tokens(
    client: &Client,
    cfg: &Config,
    messages: &[Value],
    layout: WireLayout,
    include_oracle: bool,
    include_ask_user: bool,
    cancel: Option<&AtomicBool>,
) -> ServerTokenProbe {
    let has_active_images = messages
        .iter()
        .enumerate()
        .skip(layout.image_keep_from)
        .any(|(_, m)| super::attachments::count_message_images(m) > 0);
    if !super::is_local_url(&cfg.base_url)
        || !matches!(client.prefix.as_str(), "" | "/v1")
        || has_active_images
        || cancel.is_some_and(|f| f.load(Ordering::Relaxed))
    {
        return ServerTokenProbe::SkippedOrTransient;
    }
    let root = Client {
        host: client.host.clone(),
        port: client.port,
        prefix: String::new(),
        api_key: client.api_key.clone(),
    };
    let body = chat::chat_body_with_layout(
        cfg,
        messages,
        layout,
        true,
        false,
        include_oracle,
        include_ask_user,
    );
    let timeout = Duration::from_secs(2);
    let (status, response) = match root.post_timeout_cancelable("/apply-template", &body, timeout, cancel) {
        Ok(res) => res,
        Err(_) => return ServerTokenProbe::SkippedOrTransient,
    };
    if matches!(status, 404 | 405 | 501) {
        return ServerTokenProbe::Unsupported;
    }
    if status != 200 || cancel.is_some_and(|f| f.load(Ordering::Relaxed)) {
        return ServerTokenProbe::SkippedOrTransient;
    }
    let Ok(text) = std::str::from_utf8(&response) else {
        return ServerTokenProbe::SkippedOrTransient;
    };
    let Ok(rendered) = json::parse(text) else {
        return ServerTokenProbe::SkippedOrTransient;
    };
    let Some(prompt_str) = rendered.get_str("prompt") else {
        return ServerTokenProbe::SkippedOrTransient;
    };
    let request = Value::obj(vec![
        ("content".into(), Value::str(prompt_str)),
        ("parse_special".into(), Value::Bool(true)),
        ("add_special".into(), Value::Bool(false)),
        ("model".into(), Value::str(cfg.model.clone())),
    ]);
    let (status, response) = match root.post_timeout_cancelable("/tokenize", &request, timeout, cancel) {
        Ok(res) => res,
        Err(_) => return ServerTokenProbe::SkippedOrTransient,
    };
    if matches!(status, 404 | 405 | 501) {
        return ServerTokenProbe::Unsupported;
    }
    if status != 200 {
        return ServerTokenProbe::SkippedOrTransient;
    }
    let Ok(text) = std::str::from_utf8(&response) else {
        return ServerTokenProbe::SkippedOrTransient;
    };
    let Ok(result) = json::parse(text) else {
        return ServerTokenProbe::SkippedOrTransient;
    };
    let tokens = result
        .get("tokens")
        .and_then(|t| t.as_arr())
        .map(|a| a.len())
        .or_else(|| {
            result
                .get_num("count")
                .filter(|n| n.is_finite() && *n > 0.0)
                .map(|n| n.round() as usize)
        })
        .unwrap_or(0);
    if tokens > 0 {
        ServerTokenProbe::Exact(tokens)
    } else {
        ServerTokenProbe::SkippedOrTransient
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msg(role: &str, content: &str) -> Value {
        Value::obj(vec![
            ("role".into(), Value::str(role)),
            ("content".into(), Value::str(content)),
        ])
    }

    #[test]
    fn budget_thresholds_match_262k_bands_and_adapt_to_error() {
        let cfg = Config::default(); // max_tokens = 16_384, compact_threshold = 0
        let b = ContextBudget::new(&cfg, 262_144);
        assert_eq!(b.reserved_output, 16_384);
        assert_eq!(b.safety_margin, 8_192);
        assert_eq!(b.input_limit, 237_568);
        assert_eq!(b.compact_at, 222_822); // 85%
        assert_eq!(b.hard_validate_at, 235_929); // 90%
        assert!(b.soft_prune_at >= 150_000 && b.soft_prune_at <= 160_000);
        assert!(b.aggressive_prune_at >= 190_000 && b.aggressive_prune_at <= 200_000);

        assert_eq!(b.pressure(100_000), ContextPressure::Normal);
        assert_eq!(b.pressure(160_000), ContextPressure::SoftPrune);
        assert_eq!(b.pressure(200_000), ContextPressure::AggressivePrune);
        assert_eq!(b.pressure(225_000), ContextPressure::Compact);
        assert_eq!(b.pressure(238_000), ContextPressure::HardValidate);

        // High underestimation ratio widens safety margin and lowers input_limit.
        let adapted = ContextBudget::adapted(&cfg, 262_144, 1.40);
        assert!(adapted.safety_margin > b.safety_margin);
        assert!(adapted.input_limit < b.input_limit);
    }

    #[test]
    fn budget_generation_limit_shrinks_safely_near_ceiling() {
        let cfg = Config::default();
        let b = ContextBudget::new(&cfg, 262_144);
        assert_eq!(b.generation_limit(100_000), 16_384);
        assert_eq!(b.generation_limit(262_144), 0);
        let tight = b.generation_limit(249_029);
        assert!(tight < 13_115 && tight >= 12_000, "got {tight}");
        assert!(249_029 + tight < 262_144);
    }

    #[test]
    fn content_aware_estimator_weighs_code_json_and_unicode_above_prose() {
        let prose = "the quick brown fox jumps over the lazy dog again and again ".repeat(4);
        let code = r#"{"tool_calls":[{"id":"c1","function":{"name":"edit_file","arguments":"{\"path\":\"src/lib.rs\"}"}}]}"#.repeat(2);
        let utf8 = "日本語のテスト文字列と絵文字🚀を含むコンテキスト計算".repeat(6);
        // Normalize per-char density.
        let prose_density = estimate_str_tokens(&prose) as f64 / prose.chars().count() as f64;
        let code_density = estimate_str_tokens(&code) as f64 / code.chars().count() as f64;
        let utf8_density = estimate_str_tokens(&utf8) as f64 / utf8.chars().count() as f64;
        assert!(code_density > prose_density * 1.25, "code={code_density} prose={prose_density}");
        assert!(utf8_density > code_density, "utf8={utf8_density} code={code_density}");
    }

    #[test]
    fn accounting_tracks_current_turn_reasoning_and_calibrates_from_server() {
        let mut acc = PromptAccounting::new(500);
        let mut msgs = vec![
            msg("system", "You are helpful."),
            msg("user", "Inspect the codebase."),
            Value::obj(vec![
                ("role".into(), Value::str("assistant")),
                ("reasoning_content".into(), Value::str("deep thought ".repeat(300))),
                ("content".into(), Value::str("Checking files.")),
            ]),
        ];
        let layout1 = WireLayout::for_messages(&msgs);
        let (est1, measured1) = acc.prompt_tokens(&msgs, layout1);
        assert!(!measured1);
        // Reasoning in the active turn MUST be counted!
        assert!(est1 > 1200, "active-turn reasoning must be included, got {est1}");

        // Observe server saying actual tokens were 1.5x our raw estimate.
        let measured_val = (est1 as f64 * 1.5).round() as usize;
        acc.observe_measured(&msgs, layout1, measured_val);
        assert!(acc.calibration_ratio() > 1.3);

        // Append a new tool result -> anchored on server measurement + calibrated delta!
        msgs.push(msg("tool", "output line ".repeat(100).as_str()));
        let (est2, measured2) = acc.prompt_tokens(&msgs, layout1);
        assert!(measured2);
        assert!(est2 > measured_val + 250, "est2={est2} measured={measured_val}");

        // New user turn shifts reasoning_cutoff -> prior reasoning drops out of wire tokens!
        msgs.push(msg("user", "Next question."));
        let layout2 = WireLayout::for_messages(&msgs);
        let (est3, _) = acc.prompt_tokens(&msgs, layout2);
        assert!(est3 < est2, "prior turn reasoning should drop on new user turn: est3={est3} est2={est2}");
    }

    #[test]
    fn overflow_parser_handles_basalt_llamacpp_and_openai_errors() {
        let basalt = r#"HTTP 400: {"error": {"type": "invalid_request_error", "message": "request exceeds the context window: prompt (249029 tokens) + max tokens (16384) exceeds the context (262144); requests are never truncated. Send a smaller max_tokens (at most 13107 here), or start the server with --fit-max-tokens"}}"#;
        let o = ContextOverflow::parse(basalt).unwrap();
        assert_eq!(o.prompt, Some(249_029));
        assert_eq!(o.window, Some(262_144));
        assert_eq!(o.requested_max_tokens, Some(16_384));
        assert_eq!(o.available, Some(13_107));
        assert_eq!(o.safe_fit_max_tokens(16_384, 2_048), Some(13_091));

        let llama = r#"HTTP 400: {"error":{"code":400,"message":"request (250000 tokens) exceeds the available context size (262144 tokens)","type":"exceed_context_size_error","n_prompt_tokens":250000,"n_ctx":262144}}"#;
        let ol = ContextOverflow::parse(llama).unwrap();
        assert_eq!(ol.prompt, Some(250_000));
        assert_eq!(ol.window, Some(262_144));
        assert_eq!(ol.available, Some(12_136));

        let openai = r#"HTTP 400: {"error":{"code":"context_length_exceeded","message":"This model's maximum context length is 131072 tokens. However, you requested 135000 tokens (120000 in the messages, 15000 in the completion)."}}"#;
        let oo = ContextOverflow::parse(openai).unwrap();
        assert_eq!(oo.prompt, Some(120_000));
        assert_eq!(oo.window, Some(131_072));
        assert_eq!(oo.requested_max_tokens, Some(15_000));
        assert_eq!(oo.available, Some(11_064));

        assert!(ContextOverflow::parse("HTTP 400: {\"error\":{\"message\":\"invalid json\"}}").is_none());
        assert!(ContextOverflow::parse("HTTP 500: internal error").is_none());
    }
}
