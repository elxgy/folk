use crate::agent::chat::{active_tool_schema_tokens, chat_with_tools, ChatResult, TurnTimings};
use crate::agent::plan::{clear_completed_plan, plan_summary_line};
use crate::agent::session::{append_run_metric, resolve_server_caps, RunMetric};
use crate::agent::tool_dispatch::{dispatch_tool_call, ToolDispatchCtx, ToolDispatchState};
use crate::agent::tools::{auto_prune_stale_tool_outputs, prunable_stats};
use crate::agent::transcript::{compact, fnv1a64, write_transcript};
use crate::agent::{
    estimate_tokens, estimate_wire_tokens, user_message, AgentEvent, AgentHooks, Config,
};
use crate::http::{parse_base_url, Client, CANCELLED_ERR};
use crate::json::Value;
use std::fs;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub(crate) fn one_line(s: &str, max_chars: usize) -> String {
    let flat = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= max_chars {
        flat
    } else {
        let kept: String = flat.chars().take(max_chars).collect();
        format!("{kept}…")
    }
}

/// Detect external / model edits to `transcript.json`. Returns
/// `Some(Some(new_msgs))` on valid edit, `Some(None)` on unreadable/invalid edit
/// (updates `last_sig` to avoid repeating errors), or `None` if unchanged.
fn check_transcript_edit(
    cfg: &Config,
    last_sig: &mut Option<(u64, usize)>,
) -> Option<Option<Vec<Value>>> {
    let prev = (*last_sig)?;
    let path = cfg.session_dir.as_ref()?.join("transcript.json");
    let raw = fs::read(&path).ok()?;
    let cur_sig = (fnv1a64(&raw), raw.len());
    if cur_sig == prev {
        return None;
    }
    *last_sig = Some(cur_sig);
    let text = std::str::from_utf8(&raw).ok()?;
    let mut parsed = Vec::new();
    for line in text.lines() {
        if line.trim().is_empty() {
            continue;
        }
        let Ok(v) = crate::json::parse(line) else {
            return Some(None);
        };
        let Some(role) = v.get_str("role") else {
            return Some(None);
        };
        if !matches!(role, "system" | "user" | "assistant" | "tool") {
            return Some(None);
        }
        parsed.push(v);
    }
    if parsed.is_empty() {
        return Some(None);
    }
    Some(Some(parsed))
}

/// Drop the oldest complete conversation group (everything from index 1 up to
/// the next `user` message) when compaction failed.
pub(crate) fn drop_oldest_turn_group(messages: &mut Vec<Value>) -> bool {
    if messages.len() <= 2 {
        return false;
    }
    let Some(end) = (2..messages.len()).find(|&i| messages[i].get_str("role") == Some("user"))
    else {
        return false;
    };
    messages.drain(1..end);
    true
}

/// Returns `true` only for clearly read-only shell inspection commands so
/// high-effort sessions can adaptively downshift to `"low"` (never `"none"`)
/// during routine reconnaissance turns.
pub(crate) fn is_readonly_inspection_cmd(cmd: &str) -> bool {
    let trimmed = cmd.trim();
    if trimmed.is_empty() {
        return false;
    }
    let low = trimmed.to_ascii_lowercase();
    for forbidden in [
        ">",
        "$(",
        "`",
        "-delete",
        "xargs",
        "sed -i",
        "rm ",
        " rm",
        ";rm",
        "|rm",
        "dd ",
        "mv ",
        "cp ",
        "mkdir ",
        "touch ",
        "chmod ",
        "chown ",
        "tee ",
        "python",
        "cargo ",
        "npm ",
        "go ",
        "git commit",
        "git checkout",
        "git reset",
        "git apply",
        "git add",
        "git restore",
    ] {
        if low.contains(forbidden) {
            return false;
        }
    }
    let mut parts = trimmed.split_whitespace();
    let Some(head) = parts.next() else {
        return false;
    };
    if head == "git" {
        return matches!(
            parts.next(),
            Some("status" | "diff" | "log" | "show" | "rev-parse" | "ls-files")
        );
    }
    matches!(
        head,
        "ls" | "cat"
            | "head"
            | "tail"
            | "sed"
            | "grep"
            | "rg"
            | "find"
            | "wc"
            | "stat"
            | "file"
            | "sha256sum"
            | "pdftotext"
            | "pwd"
            | "which"
            | "tree"
    )
}

pub(crate) fn is_transient_chat_err(err: &str) -> bool {
    let low = err.to_ascii_lowercase();
    if low.contains("repetition loop") {
        return false;
    }
    if let Some(rest) = err.strip_prefix("HTTP ") {
        if let Some(code_str) = rest.split(':').next() {
            if let Ok(code) = code_str.trim().parse::<u16>() {
                return code == 429 || (500..600).contains(&code);
            }
        }
    }
    low.contains("connection refused")
        || low.contains("connection reset")
        || low.contains("broken pipe")
        || low.contains("timed out")
        || low.contains("unexpected eof")
        || low.contains("server returned no sse events")
}

fn sleep_cancelable(dur: Duration, cancel: Option<&AtomicBool>) -> bool {
    let deadline = Instant::now() + dur;
    while Instant::now() < deadline {
        if cancel.map(|c| c.load(Ordering::Relaxed)).unwrap_or(false) {
            return true;
        }
        let rem = deadline.saturating_duration_since(Instant::now());
        std::thread::sleep(rem.min(Duration::from_millis(100)));
    }
    cancel.map(|c| c.load(Ordering::Relaxed)).unwrap_or(false)
}

/// Adaptive per-turn thinking effort with a hard floor of `"low"` (never `"none"`).
pub(crate) fn effective_turn_effort(
    base_effort: &str,
    turn: usize,
    prev_readonly: bool,
    prev_had_error: bool,
) -> String {
    let eff = base_effort.trim();
    if eff.eq_ignore_ascii_case("none") {
        return "low".to_string();
    }
    if turn >= 2 && prev_readonly && !prev_had_error && matches!(eff, "high" | "xhigh") {
        return "low".to_string();
    }
    eff.to_string()
}

struct RunStats {
    started: Instant,
    total_in: usize,
    total_out: usize,
    subagent_in: usize,
    subagent_out: usize,
    oracle_calls: usize,
    edits_count: usize,
    edit_fails: usize,
    bash_calls: usize,
    bash_blocked: usize,
    json_repairs: usize,
    last_kv_hit_pct: Option<usize>,
    last_decode_tps: f64,
}

impl RunStats {
    fn new() -> Self {
        Self {
            started: Instant::now(),
            total_in: 0,
            total_out: 0,
            subagent_in: 0,
            subagent_out: 0,
            oracle_calls: 0,
            edits_count: 0,
            edit_fails: 0,
            bash_calls: 0,
            bash_blocked: 0,
            json_repairs: 0,
            last_kv_hit_pct: None,
            last_decode_tps: 0.0,
        }
    }

    fn record_timings(&mut self, timings: &TurnTimings) {
        if let Some(r) = timings.cache_hit_ratio() {
            self.last_kv_hit_pct = Some((r * 100.0).round() as usize);
        }
        if timings.predicted_per_second > 0.0 {
            self.last_decode_tps = timings.predicted_per_second;
        }
    }

    fn emit_metric(&self, cfg: &Config, outcome: &str, turns: usize) {
        if cfg.depth == 0 {
            let session_id = cfg
                .session_dir
                .as_ref()
                .and_then(|d| d.file_name())
                .and_then(|n| n.to_str())
                .unwrap_or("")
                .to_string();
            append_run_metric(&RunMetric {
                session_id,
                project: cfg.workdir.to_string_lossy().to_string(),
                outcome: outcome.to_string(),
                model: cfg.model.clone(),
                effort: cfg.reasoning_effort.clone(),
                loop_mode: cfg.loop_cfg.mode.as_str().to_string(),
                turns,
                edits: self.edits_count,
                edit_fails: self.edit_fails,
                bash_calls: self.bash_calls,
                bash_blocked: self.bash_blocked,
                json_repairs: self.json_repairs,
                oracle_calls: self.oracle_calls,
                prompt_tokens: self.total_in,
                completion_tokens: self.total_out,
                subagent_prompt_tokens: self.subagent_in,
                subagent_completion_tokens: self.subagent_out,
                elapsed_secs: self.started.elapsed().as_secs(),
                kv_hit_pct: self.last_kv_hit_pct,
                decode_tps: self.last_decode_tps,
                ok: outcome == "ok",
            });
        }
    }
}

struct RunnerCtx<'a> {
    cfg: &'a Config,
    client: Client,
    window: usize,
    threshold: usize,
    safe_max_tokens: usize,
    max_turns: usize,
    include_oracle: bool,
    include_ask_user: bool,
    tool_schema_tokens: usize,
    cancel: Option<Arc<AtomicBool>>,
    on_event: &'a (dyn Fn(&AgentEvent) + Sync),
}

struct RunnerState {
    messages: Vec<Value>,
    stats: RunStats,
    last_prompt_tokens: usize,
    msgs_at_last_usage: usize,
    last_written_sig: Option<(u64, usize)>,
    last_transcript_err: Option<String>,
    pending_edit_note: Option<String>,
    recent_calls: Vec<(String, String, bool)>,
    prev_turn_readonly: bool,
    prev_turn_had_error: bool,
    retried_repetition: bool,
}

impl RunnerState {
    fn reset_usage(&mut self) {
        self.last_prompt_tokens = 0;
        self.msgs_at_last_usage = 0;
    }
}

impl RunnerCtx<'_> {
    fn persist_transcript(&self, st: &mut RunnerState) {
        match write_transcript(self.cfg, &st.messages) {
            Ok(sig) => {
                st.last_written_sig = sig;
                st.last_transcript_err = None;
            }
            Err(err) => {
                if st.last_transcript_err.as_deref() != Some(err.as_str()) {
                    st.last_transcript_err = Some(err.clone());
                    (self.on_event)(&AgentEvent::Warning { message: err });
                }
            }
        }
    }

    fn stopped(&self) -> bool {
        self.cancel
            .as_ref()
            .map(|c| c.load(Ordering::Relaxed))
            .unwrap_or(false)
    }

    fn effective_context_tokens(&self, st: &RunnerState) -> usize {
        if st.last_prompt_tokens > 0 && st.msgs_at_last_usage <= st.messages.len() {
            // Strip transient reasoning_content from newly appended assistant replies when
            // estimating delta tokens so reasoning-heavy turns don't inflate context above what
            // the next wire request will actually send.
            let delta: Vec<Value> = st.messages[st.msgs_at_last_usage..]
                .iter()
                .map(|m| {
                    if m.get_str("role") == Some("assistant") {
                        if let Value::Obj(pairs) = m {
                            let filtered: Vec<(String, Value)> = pairs
                                .iter()
                                .filter(|(k, _)| k != "reasoning_content" && k != "reasoning")
                                .cloned()
                                .collect();
                            return Value::Obj(filtered);
                        }
                    }
                    m.clone()
                })
                .collect();
            st.last_prompt_tokens + estimate_tokens(&delta)
        } else {
            estimate_wire_tokens(&st.messages, self.tool_schema_tokens)
        }
    }

    /// Auto-prune stale tool outputs and compact history when context exceeds `threshold`.
    /// Returns `true` if cancelled during compaction.
    fn maybe_compact_context(&self, st: &mut RunnerState) -> bool {
        if !self.cfg.compact || self.effective_context_tokens(st) <= self.threshold {
            return false;
        }
        let (auto_n, auto_chars) = auto_prune_stale_tool_outputs(&mut st.messages, 2, 2400);
        if auto_n > 0 {
            st.reset_usage();
            (self.on_event)(&AgentEvent::Compaction {
                ok: true,
                detail: format!(
                    "auto-pruned {auto_n} stale tool output{} (~{} tok saved)",
                    if auto_n == 1 { "" } else { "s" },
                    auto_chars / 4
                ),
            });
        }
        if self.effective_context_tokens(st) <= self.threshold {
            return false;
        }
        match compact(
            self.cfg,
            &self.client,
            &mut st.messages,
            self.window,
            self.cancel.as_deref(),
        ) {
            Ok(detail) => {
                st.reset_usage();
                (self.on_event)(&AgentEvent::Compaction { ok: true, detail });
            }
            Err(e) if e == CANCELLED_ERR => return true,
            Err(e) => {
                (self.on_event)(&AgentEvent::Compaction {
                    ok: false,
                    detail: format!("compaction failed: {}; dropping oldest turns", e),
                });
                while self.effective_context_tokens(st) > self.threshold
                    && drop_oldest_turn_group(&mut st.messages)
                {
                    st.reset_usage();
                }
            }
        }
        false
    }

    fn chat_with_retries(
        &self,
        turn_cfg: &Config,
        messages: &[Value],
        on_delta: &(dyn Fn(&str) + Sync),
        on_reasoning: &(dyn Fn(&str) + Sync),
        streamed_any: &AtomicBool,
    ) -> Result<ChatResult, String> {
        let mut chat_res = None;
        for retry_attempt in 0..=2usize {
            streamed_any.store(false, Ordering::Relaxed);
            let attempt_res = chat_with_tools(
                &self.client,
                turn_cfg,
                messages,
                true,
                self.include_oracle,
                self.include_ask_user,
                self.cancel.as_deref(),
                on_delta,
                on_reasoning,
            );
            match attempt_res {
                Err(ref e)
                    if retry_attempt < 2
                        && !streamed_any.load(Ordering::Relaxed)
                        && is_transient_chat_err(e) =>
                {
                    let delay_secs = if retry_attempt == 0 { 1 } else { 3 };
                    (self.on_event)(&AgentEvent::Compaction {
                        ok: true,
                        detail: format!(
                            "transient server error ({}); retrying in {delay_secs}s…",
                            one_line(e, 80)
                        ),
                    });
                    if sleep_cancelable(Duration::from_secs(delay_secs), self.cancel.as_deref()) {
                        chat_res = Some(Err(CANCELLED_ERR.to_string()));
                        break;
                    }
                }
                other => {
                    chat_res = Some(other);
                    break;
                }
            }
        }
        chat_res.unwrap()
    }

    /// Attempt a low-effort finalize pass when a turn produced only reasoning or hit `max_tokens`.
    /// Returns `Some(result)` when the run is finished (recovered, cancelled, or errored).
    fn try_finalize_empty_reply(
        &self,
        st: &mut RunnerState,
        res: &ChatResult,
        turn: usize,
        on_delta: &(dyn Fn(&str) + Sync),
        on_reasoning: &(dyn Fn(&str) + Sync),
    ) -> Option<Result<(), String>> {
        let reasoning_trace = res
            .message
            .get_str("reasoning_content")
            .or_else(|| res.message.get_str("reasoning"))
            .unwrap_or("")
            .trim()
            .to_string();
        if reasoning_trace.is_empty() && res.finish_reason != "length" {
            return None;
        }
        st.messages.pop();
        (self.on_event)(&AgentEvent::Compaction {
            ok: true,
            detail: "model spent turn thinking; requesting final answer…".into(),
        });
        let mut finalize_cfg = self.cfg.clone();
        finalize_cfg.reasoning_effort = "low".to_string();
        finalize_cfg.max_tokens = self.safe_max_tokens.clamp(1024, 6144);
        let nudge = if reasoning_trace.is_empty() {
            "Your previous turn hit the token limit before writing a visible reply. Write the concise final answer directly."
                .to_string()
        } else {
            let tail: String = reasoning_trace
                .chars()
                .rev()
                .take(4000)
                .collect::<String>()
                .chars()
                .rev()
                .collect();
            format!(
                "Your previous turn hit the thinking limit before writing a visible reply.\n\nDraft reasoning excerpt:\n{tail}\n\nNow write the concise final answer directly."
            )
        };
        let mut finalize_msgs = st.messages.clone();
        finalize_msgs.push(user_message(nudge));
        match chat_with_tools(
            &self.client,
            &finalize_cfg,
            &finalize_msgs,
            false,
            self.include_oracle,
            self.include_ask_user,
            self.cancel.as_deref(),
            on_delta,
            on_reasoning,
        ) {
            Ok(r2) => {
                let recovered = r2.message.get_str("content").unwrap_or("").to_string();
                if !recovered.trim().is_empty() {
                    st.stats.total_in += r2.prompt_tokens;
                    st.stats.total_out += r2.completion_tokens;
                    if r2.prompt_tokens > 0 {
                        st.last_prompt_tokens = r2.prompt_tokens;
                        st.msgs_at_last_usage = finalize_msgs.len();
                    }
                    st.messages.push(r2.message);
                    self.persist_transcript(st);
                    let ctx_now = self.effective_context_tokens(st);
                    (self.on_event)(&AgentEvent::Turn {
                        n: turn,
                        context_tokens: ctx_now,
                        prompt_tokens: st.stats.total_in,
                        completion_tokens: st.stats.total_out,
                        elapsed_secs: st.stats.started.elapsed().as_secs(),
                        timings: r2.timings.clone(),
                    });
                    st.stats.record_timings(&r2.timings);
                    st.stats.emit_metric(self.cfg, "ok", turn);
                    (self.on_event)(&AgentEvent::Final { text: recovered });
                    return Some(Ok(()));
                }
            }
            Err(e) if e == CANCELLED_ERR => {
                st.stats.emit_metric(self.cfg, "cancelled", turn);
                self.persist_transcript(st);
                return Some(Ok(()));
            }
            Err(e) => {
                st.stats.emit_metric(self.cfg, "error", turn);
                self.persist_transcript(st);
                (self.on_event)(&AgentEvent::Error { message: e.clone() });
                return Some(Err(e));
            }
        }
        st.messages.push(res.message.clone());
        None
    }

    /// Attach compact per-turn meter, prunable nudge, plan summary, loop warning,
    /// and any deferred edit note to the final tool result message so `messages[0]`
    /// stays immutable (preserving KV prefix cache) and role alternation holds.
    fn append_turn_trailer(
        &self,
        st: &mut RunnerState,
        last_tool_msg_idx: Option<usize>,
        turn: usize,
        ctx_now: usize,
        elapsed: u64,
        loop_warning: Option<String>,
    ) {
        let pct = if self.window > 0 {
            (ctx_now as f64 * 100.0 / self.window as f64).round() as usize
        } else {
            0
        };
        let (prunable_n, prunable_tok) = prunable_stats(&st.messages, st.messages.len());
        let prune_part = if prunable_n > 0 && prunable_tok >= 4000 {
            format!(" | {prunable_n} prunable (~{prunable_tok} tok; call context_prune)")
        } else if prunable_n > 0 && prunable_tok >= 1500 {
            format!(" | {prunable_n} prunable (~{prunable_tok} tok)")
        } else {
            String::new()
        };
        let wrap_part = if turn + 1 == self.max_turns {
            " | FINAL TURN: do not call tools; write your concise final answer now"
        } else if turn + 2 == self.max_turns {
            " | 2 turns left: finish reading and synthesize your final reply"
        } else {
            ""
        };
        let mut trailer = format!(
            "\n[harness: turn {turn}/{} | ctx ~{ctx_now}/{} ({pct}%) | {elapsed}s{prune_part}{wrap_part}]",
            self.max_turns, self.window
        );
        let plan_line = plan_summary_line(self.cfg);
        if !plan_line.is_empty() {
            trailer.push('\n');
            trailer.push_str(&plan_line);
        }
        if let Some(lw) = loop_warning {
            trailer.push('\n');
            trailer.push_str(&lw);
        }
        if let Some(note) = st.pending_edit_note.take() {
            trailer.push('\n');
            trailer.push_str(&note);
        }
        if let Some(idx) = last_tool_msg_idx {
            if let Some(Value::Obj(ref mut pairs)) = st.messages.get_mut(idx) {
                if let Some((_, val)) = pairs.iter_mut().find(|(k, _)| k == "content") {
                    let prev = val.as_str().unwrap_or("").to_string();
                    *val = Value::str(format!("{prev}{trailer}"));
                }
            }
        }
    }
}

/// Doom-loop guard: detect 3 consecutive identical failures or 4 identical calls in last 5.
fn detect_doom_loop(recent_calls: &mut Vec<(String, String, bool)>) -> Option<String> {
    if recent_calls.len() > 16 {
        let drop_n = recent_calls.len() - 16;
        recent_calls.drain(..drop_n);
    }
    let (last_name, last_sig, _) = recent_calls.last()?;
    let fail_streak = recent_calls
        .iter()
        .rev()
        .take(3)
        .filter(|(n, s, failed)| n == last_name && s == last_sig && *failed)
        .count();
    let recent_repeats = recent_calls
        .iter()
        .rev()
        .take(5)
        .filter(|(n, s, _)| n == last_name && s == last_sig)
        .count();
    if fail_streak >= 3 || recent_repeats >= 4 {
        Some(format!(
            "[harness: loop detected — '{last_name}' repeated identically; change strategy, inspect a different file, or escalate]"
        ))
    } else {
        None
    }
}

/// Mid-run steering: inject queued user nudges right after tool results.
fn drain_steering(
    steer_rx: &Option<Receiver<String>>,
    messages: &mut Vec<Value>,
    on_event: &(dyn Fn(&AgentEvent) + Sync),
) {
    let Some(ref rx) = steer_rx else { return };
    while let Ok(text) = rx.try_recv() {
        let clean = text.trim();
        if clean.is_empty() {
            continue;
        }
        on_event(&AgentEvent::Steer {
            text: clean.to_string(),
        });
        messages.push(Value::obj(vec![
            ("role".into(), Value::str("user")),
            (
                "content".into(),
                Value::str(format!("[User steering]: {clean}")),
            ),
        ]));
    }
}

pub fn run_agent(
    cfg: &Config,
    initial: Vec<Value>,
    on_event: &(dyn Fn(&AgentEvent) + Sync),
) -> Result<(), String> {
    run_agent_with_hooks(cfg, initial, on_event, AgentHooks::default())
}

/// Same loop, but polls `cancel` throughout HTTP streams, bash execution,
/// turn boundaries, and before each tool call.
pub fn run_agent_with_cancel(
    cfg: &Config,
    initial: Vec<Value>,
    on_event: &(dyn Fn(&AgentEvent) + Sync),
    cancel: Option<Arc<AtomicBool>>,
) -> Result<(), String> {
    run_agent_with_hooks(
        cfg,
        initial,
        on_event,
        AgentHooks {
            cancel,
            ..AgentHooks::default()
        },
    )
}

pub fn run_agent_with_hooks(
    cfg: &Config,
    initial: Vec<Value>,
    on_event: &(dyn Fn(&AgentEvent) + Sync),
    hooks: AgentHooks,
) -> Result<(), String> {
    let include_oracle = cfg.depth == 0 && cfg.oracle.is_enabled();
    let include_ask_user = cfg.depth == 0 && hooks.ask_user.is_some();
    let api_key = (!cfg.api_key.trim().is_empty()).then(|| cfg.api_key.trim().to_string());
    let client = parse_base_url(&cfg.base_url)
        .map_err(|e| format!("bad --base-url: {}", e))?
        .with_api_key(api_key);
    if cfg.depth == 0 {
        clear_completed_plan(cfg);
    }
    let max_turns = cfg.max_turns.max(1);
    let (raw_window, detected_slots) = resolve_server_caps(&client, cfg);
    let window = raw_window.max(4096);
    let server_slots = if cfg.depth == 0 {
        detected_slots
    } else {
        cfg.server_slots
    };
    let mut effective_cfg = cfg.clone();
    effective_cfg.server_slots = server_slots;
    // Pin the parent thread to slot 0 on multi-slot local servers (e.g. Basalt 4 slots)
    // so subagents on worker slots never evict the parent's warm KV prefix cache.
    if cfg.depth == 0
        && crate::agent::is_local_url(&cfg.base_url)
        && server_slots >= 2
        && effective_cfg.slot_id < 0
    {
        effective_cfg.slot_id = 0;
    }
    let cfg = &effective_cfg;
    let safe_max_tokens = cfg.max_tokens.clamp(256, (window / 2).max(1024));
    let threshold = if cfg.compact_threshold > 0 {
        cfg.compact_threshold
            .clamp(1024, window.saturating_sub(1024).max(1024))
    } else if window > 20000 {
        window - safe_max_tokens.min(16384)
    } else {
        (window * 3 / 4).max(1024)
    };
    let ctx = RunnerCtx {
        cfg,
        client,
        window,
        threshold,
        safe_max_tokens,
        max_turns,
        include_oracle,
        include_ask_user,
        tool_schema_tokens: active_tool_schema_tokens(cfg.depth, include_oracle, include_ask_user),
        cancel: hooks.cancel,
        on_event,
    };
    let mut st = RunnerState {
        messages: initial,
        stats: RunStats::new(),
        last_prompt_tokens: 0,
        msgs_at_last_usage: 0,
        last_written_sig: None,
        last_transcript_err: None,
        pending_edit_note: None,
        recent_calls: Vec::new(),
        prev_turn_readonly: false,
        prev_turn_had_error: false,
        retried_repetition: false,
    };

    for turn in 1..=max_turns {
        if ctx.stopped() {
            st.stats.emit_metric(cfg, "cancelled", turn.saturating_sub(1));
            ctx.persist_transcript(&mut st);
            return Ok(());
        }
        // Reload transcript.json if edited externally since our last write.
        if turn > 1 {
            match check_transcript_edit(cfg, &mut st.last_written_sig) {
                Some(Some(edited)) => {
                    st.messages = edited;
                    st.reset_usage();
                    on_event(&AgentEvent::Compaction {
                        ok: true,
                        detail: "adopted edited transcript.json".into(),
                    });
                }
                Some(None) => {
                    st.pending_edit_note = Some(
                        "[harness: ignored invalid edit to transcript.json; keeping prior history]"
                            .into(),
                    );
                }
                None => {}
            }
        }
        if ctx.maybe_compact_context(&mut st) {
            st.stats.emit_metric(cfg, "cancelled", turn.saturating_sub(1));
            ctx.persist_transcript(&mut st);
            return Ok(());
        }

        // Keep messages[0] byte-identical across turns so local KV prefix caches
        // stay warm; live plan status rides in the per-turn [harness: ...] trailer.
        let sent_len = st.messages.len();
        let mut turn_cfg = cfg.clone();
        turn_cfg.max_tokens = safe_max_tokens;
        turn_cfg.reasoning_effort = effective_turn_effort(
            &cfg.reasoning_effort,
            turn,
            st.prev_turn_readonly,
            st.prev_turn_had_error,
        );
        let streamed_any = AtomicBool::new(false);
        let on_delta = |t: &str| {
            if !t.is_empty() {
                streamed_any.store(true, Ordering::Relaxed);
            }
            on_event(&AgentEvent::Delta {
                text: t.to_string(),
            });
        };
        let on_reasoning = |t: &str| {
            if !t.is_empty() {
                streamed_any.store(true, Ordering::Relaxed);
            }
            on_event(&AgentEvent::Reasoning {
                text: t.to_string(),
            });
        };
        let res = match ctx.chat_with_retries(
            &turn_cfg,
            &st.messages,
            &on_delta,
            &on_reasoning,
            &streamed_any,
        ) {
            Ok(r) => r,
            Err(e) if e == CANCELLED_ERR => {
                st.stats.emit_metric(cfg, "cancelled", turn);
                ctx.persist_transcript(&mut st);
                return Ok(());
            }
            Err(ref e)
                if e.contains("repetition loop") && !st.retried_repetition && turn < max_turns =>
            {
                st.retried_repetition = true;
                on_event(&AgentEvent::Compaction {
                    ok: true,
                    detail: "repetition loop detected; nudging model to recover…".into(),
                });
                st.messages.push(user_message(
                    "Your previous output started repeating in a loop and was cut short. Stop repeating and either run one specific tool call or write a concise final answer."
                        .to_string(),
                ));
                continue;
            }
            Err(e) => {
                st.stats.emit_metric(cfg, "error", turn);
                ctx.persist_transcript(&mut st);
                on_event(&AgentEvent::Error { message: e.clone() });
                return Err(e);
            }
        };
        st.stats.total_in += res.prompt_tokens;
        st.stats.total_out += res.completion_tokens;
        st.stats.record_timings(&res.timings);
        if res.prompt_tokens > 0 {
            st.last_prompt_tokens = res.prompt_tokens;
            st.msgs_at_last_usage = sent_len;
        }
        st.messages.push(res.message.clone());

        let calls = res
            .message
            .get("tool_calls")
            .and_then(|c| c.as_arr())
            .unwrap_or(&[])
            .to_vec();
        if calls.is_empty() {
            let final_text = res.message.get_str("content").unwrap_or("").to_string();
            if final_text.trim().is_empty() {
                if let Some(done) =
                    ctx.try_finalize_empty_reply(&mut st, &res, turn, &on_delta, &on_reasoning)
                {
                    return done;
                }
                let msg = if res.finish_reason == "length" {
                    format!(
                        "response hit max_tokens ({}) before finishing — raise max_tokens",
                        safe_max_tokens
                    )
                } else {
                    "model returned an empty reply".to_string()
                };
                st.stats.emit_metric(cfg, "error", turn);
                on_event(&AgentEvent::Error {
                    message: msg.clone(),
                });
                ctx.persist_transcript(&mut st);
                return Err(msg);
            }
            ctx.persist_transcript(&mut st);
            let ctx_now = ctx.effective_context_tokens(&st);
            on_event(&AgentEvent::Turn {
                n: turn,
                context_tokens: ctx_now,
                prompt_tokens: st.stats.total_in,
                completion_tokens: st.stats.total_out,
                elapsed_secs: st.stats.started.elapsed().as_secs(),
                timings: res.timings.clone(),
            });
            st.stats.emit_metric(cfg, "ok", turn);
            on_event(&AgentEvent::Final { text: final_text });
            return Ok(());
        }

        let mut last_tool_msg_idx: Option<usize> = None;
        let mut did_bash = false;
        let mut turn_all_readonly = !calls.is_empty();
        let mut turn_had_error = false;
        let workdir_str = cfg.workdir.to_string_lossy().to_string();
        let dispatch_ctx = ToolDispatchCtx {
            cfg,
            turn,
            window,
            server_slots,
            workdir_str: &workdir_str,
            eligible_prune_end: sent_len,
            cancel: &ctx.cancel,
            confirm_oracle: &hooks.confirm_oracle,
            confirm_bash: &hooks.confirm_bash,
            ask_user: &hooks.ask_user,
            on_event,
        };
        let mut dispatch_state = ToolDispatchState {
            messages: &mut st.messages,
            recent_calls: &mut st.recent_calls,
            last_tool_msg_idx: &mut last_tool_msg_idx,
            last_prompt_tokens: &mut st.last_prompt_tokens,
            msgs_at_last_usage: &mut st.msgs_at_last_usage,
            oracle_calls: &mut st.stats.oracle_calls,
            edits_count: &mut st.stats.edits_count,
            edit_fails: &mut st.stats.edit_fails,
            bash_calls: &mut st.stats.bash_calls,
            bash_blocked: &mut st.stats.bash_blocked,
            json_repairs: &mut st.stats.json_repairs,
            subagent_in: &mut st.stats.subagent_in,
            subagent_out: &mut st.stats.subagent_out,
            did_bash: &mut did_bash,
            turn_all_readonly: &mut turn_all_readonly,
            turn_had_error: &mut turn_had_error,
        };
        for (call_idx, call) in calls.iter().enumerate() {
            dispatch_tool_call(&dispatch_ctx, &mut dispatch_state, call_idx, call);
        }

        // Track whether this turn was purely read-only so the next turn can
        // downshift high/xhigh effort to low (never none) during reconnaissance.
        for c in &calls {
            let cname = c
                .get("function")
                .and_then(|f| f.get_str("name"))
                .unwrap_or("");
            if !matches!(
                cname,
                "bash" | "repo_map" | "web_search" | "web_fetch" | "context_prune" | "plan"
            ) {
                turn_all_readonly = false;
            }
        }
        st.prev_turn_readonly = turn_all_readonly;
        st.prev_turn_had_error = turn_had_error;

        let loop_warning = detect_doom_loop(&mut st.recent_calls);

        // Mid-turn transcript edit (e.g. model edited transcript.json via bash):
        // keep the newly executed turn tail appended after the edited history.
        if did_bash {
            match check_transcript_edit(cfg, &mut st.last_written_sig) {
                Some(Some(mut edited)) => {
                    let tail = if sent_len <= st.messages.len() {
                        st.messages[sent_len..].to_vec()
                    } else {
                        Vec::new()
                    };
                    edited.extend(tail);
                    st.messages = edited;
                    last_tool_msg_idx = st
                        .messages
                        .iter()
                        .rposition(|m| m.get_str("role") == Some("tool"));
                    st.reset_usage();
                    on_event(&AgentEvent::Compaction {
                        ok: true,
                        detail: "adopted mid-turn transcript.json edit".into(),
                    });
                }
                Some(None) => {
                    st.pending_edit_note = Some(
                        "[harness: ignored invalid edit to transcript.json; keeping prior history]"
                            .into(),
                    );
                }
                None => {}
            }
        }

        let ctx_now = ctx.effective_context_tokens(&st);
        let elapsed = st.stats.started.elapsed().as_secs();
        ctx.append_turn_trailer(
            &mut st,
            last_tool_msg_idx,
            turn,
            ctx_now,
            elapsed,
            loop_warning,
        );
        drain_steering(&hooks.steer_rx, &mut st.messages, on_event);

        ctx.persist_transcript(&mut st);
        on_event(&AgentEvent::Turn {
            n: turn,
            context_tokens: ctx_now,
            prompt_tokens: st.stats.total_in,
            completion_tokens: st.stats.total_out,
            elapsed_secs: elapsed,
            timings: res.timings,
        });
    }
    let msg = format!("max turns ({max_turns}) exceeded");
    st.stats.emit_metric(cfg, "max_turns", max_turns);
    ctx.persist_transcript(&mut st);
    on_event(&AgentEvent::Error {
        message: msg.clone(),
    });
    Err(msg)
}
