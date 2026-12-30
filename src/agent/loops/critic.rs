use super::LoopMode;
use crate::agent::attachments::content_text_only;
use crate::agent::bash::truncate_middle;
use crate::agent::budget::{ContextBudget, ContextOverflow};
use crate::agent::chat::chat_with_tools;
use crate::agent::{estimate_wire_tokens, run_agent_with_hooks, AgentEvent, AgentHooks, Config};
use crate::http::parse_base_url;
use crate::json::Value;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

pub(super) fn is_cancelled(cancel: &Option<Arc<AtomicBool>>) -> bool {
    cancel
        .as_ref()
        .map(|c| c.load(Ordering::Relaxed))
        .unwrap_or(false)
}

pub(super) fn last_user_goal(messages: &[Value]) -> String {
    messages
        .iter()
        .rev()
        .find(|m| m.get_str("role") == Some("user"))
        .map(content_text_only)
        .unwrap_or_default()
}

pub(super) fn load_latest_messages(cfg: &Config, fallback: &[Value]) -> Vec<Value> {
    cfg.session_dir
        .as_ref()
        .map(|d| crate::agent::load_transcript_file(&d.join("transcript.json")))
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| fallback.to_vec())
}

pub(super) fn run_single_shot_text(
    cfg: &Config,
    messages: &[Value],
    temperature: f64,
    max_tokens: usize,
    cancel: Option<&AtomicBool>,
) -> Result<String, String> {
    let api_key = (!cfg.api_key.trim().is_empty()).then(|| cfg.api_key.trim().to_string());
    let client = parse_base_url(&cfg.base_url)?.with_api_key(api_key);
    let mut sub_cfg = cfg.clone();
    sub_cfg.temperature = temperature;
    sub_cfg.reasoning_effort = if cfg.reasoning_effort.trim().is_empty() {
        String::new()
    } else {
        "low".to_string()
    };
    sub_cfg.depth = 1;
    let (resolved_win, resolved_slots) = crate::agent::session::resolve_server_caps(&client, &sub_cfg);
    let window = resolved_win.max(4096);
    if sub_cfg.server_slots == 0 {
        sub_cfg.server_slots = resolved_slots;
    }

    let budget = ContextBudget::new(&sub_cfg, window);
    let est = estimate_wire_tokens(messages, 0);
    sub_cfg.max_tokens = budget
        .generation_limit(est)
        .min(max_tokens.max(1024));
    if sub_cfg.max_tokens == 0 {
        return Err("Review input exceeds context window".into());
    }
    // Pin single-shot critics/judges/drafts to a worker slot on multi-slot local servers
    // so they never evict the parent thread's warm KV prefix cache on slot 0.
    if crate::agent::is_local_url(&cfg.base_url) && sub_cfg.server_slots >= 2 {
        sub_cfg.slot_id =
            crate::agent::subagent::worker_slot_ids(sub_cfg.server_slots, cfg.slot_id, 1)[0];
    }

    let mut req_msgs = messages.to_vec();
    for attempt in 0..=1usize {
        match chat_with_tools(
            &client,
            &sub_cfg,
            &req_msgs,
            false,
            false,
            false,
            cancel,
            &|_| {},
            &|_| {},
        ) {
            Ok(res) => {
                return Ok(res
                    .message
                    .get_str("content")
                    .unwrap_or("")
                    .trim()
                    .to_string());
            }
            Err(e) if attempt == 0 => {
                if let Some(ov) = ContextOverflow::parse(&e) {
                    if let Some(fitted) = ov.safe_fit_max_tokens(sub_cfg.max_tokens, 512) {
                        sub_cfg.max_tokens = fitted;
                    } else if let Some(last) = req_msgs.last_mut() {
                        if let Value::Obj(ref mut pairs) = last {
                            if let Some((_, val)) =
                                pairs.iter_mut().find(|(k, _)| k == "content")
                            {
                                let orig = val.as_str().unwrap_or("");
                                let target_chars = (orig.chars().count() * 60 / 100).max(512);
                                *val = Value::str(truncate_middle(orig, target_chars, None));
                            }
                        }
                        sub_cfg.max_tokens = sub_cfg.max_tokens.min(1024);
                    } else {
                        return Err(e);
                    }
                    continue;
                }
                return Err(e);
            }
            Err(e) => return Err(e),
        }
    }
    Err("single-shot request failed".to_string())
}

pub(super) fn recent_tool_evidence(messages: &[Value], max_chars: usize) -> String {
    let start = messages
        .iter()
        .rposition(|m| {
            m.get_str("role") == Some("user")
                && !content_text_only(m).starts_with("[Static check]:")
                && !content_text_only(m).starts_with("[Second look]:")
        })
        .unwrap_or(0);
    let mut out = String::new();
    for m in messages[start..].iter().rev() {
        if m.get_str("role") == Some("tool") {
            let txt = content_text_only(m);
            let trimmed = txt.trim();
            if trimmed.is_empty() {
                continue;
            }
            let snippet: String = trimmed.chars().take(900).collect();
            if !out.is_empty() {
                out.push_str("\n---\n");
            }
            out.push_str(&snippet);
            if out.chars().count() >= max_chars {
                break;
            }
        }
    }
    if out.chars().count() > max_chars {
        let kept: String = out.chars().take(max_chars).collect();
        format!("{kept}\n… [truncated]")
    } else {
        out
    }
}

pub(super) fn run_critic_once(
    cfg: &Config,
    goal: &str,
    last_answer: &str,
    diff: &str,
    tool_evidence: &str,
    verify_status: Option<&str>,
    cancel: Option<&AtomicBool>,
) -> Result<String, String> {
    let sys = Value::obj(vec![
        ("role".into(), Value::str("system")),
        (
            "content".into(),
            Value::str(
                "You are a concise, skeptical reviewer seeing a fresh context without prior trial-and-error. The agent ran workspace tools whose excerpts may appear below; do NOT complain that full files are missing or accuse the agent of fabricating facts just because only excerpts are shown. If the user's goal is accurately and completely answered with no concrete bugs, factual contradictions against the provided evidence, or missed requirements, reply with exactly: LGTM. Otherwise list only concrete, actionable defects (max 6 bullets).",
            ),
        ),
    ]);
    let mut body = format!("User goal:\n{goal}\n\nCandidate answer:\n{last_answer}");
    if let Some(vs) = verify_status {
        body.push_str(&format!("\n\nAuto-verify check status: {vs}"));
    }
    if !tool_evidence.trim().is_empty() {
        body.push_str(&format!(
            "\n\nTool output excerpts from this turn:\n{tool_evidence}"
        ));
    }
    if !diff.trim().is_empty() {
        body.push_str(&format!("\n\nGit diff:\n{diff}"));
    }
    let user = Value::obj(vec![
        ("role".into(), Value::str("user")),
        ("content".into(), Value::str(body)),
    ]);
    run_single_shot_text(cfg, &[sys, user], 0.1, 2048, cancel)
}

pub(super) fn emit_loop(
    on_event: &(dyn Fn(&AgentEvent) + Sync),
    mode: LoopMode,
    pass: usize,
    total: usize,
    detail: impl Into<String>,
) {
    on_event(&AgentEvent::LoopProgress {
        mode: mode.label().to_ascii_lowercase(),
        pass,
        total,
        detail: detail.into(),
    });
}

pub(super) fn clone_hooks_without_steer(
    cancel: &Option<Arc<AtomicBool>>,
    confirm_oracle: &Option<Arc<dyn Fn(crate::agent::OracleRequest) -> bool + Send + Sync>>,
    confirm_bash: &Option<Arc<dyn Fn(crate::agent::DestructiveCommand) -> bool + Send + Sync>>,
    ask_user: &Option<
        Arc<dyn Fn(crate::agent::UserQuestionRequest) -> Result<String, String> + Send + Sync>,
    >,
) -> AgentHooks {
    AgentHooks {
        cancel: cancel.clone(),
        steer_rx: None,
        confirm_oracle: confirm_oracle.clone(),
        confirm_bash: confirm_bash.clone(),
        ask_user: ask_user.clone(),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum DeltaPolicy {
    /// Emit all `Delta` and `Final` events immediately.
    StreamAll,
    /// Stream `Delta` live before any tool runs (so pure Q&A stays responsive),
    /// then hold back `Delta` once tools run so candidate prose never flashes before checks/critique.
    /// `Final` is still held until the caller commits it via `emit_deferred_final`.
    DeferAfterTools,
    /// Suppress all `Delta` and `Final` events until the caller commits via `emit_deferred_final`.
    DeferAlways,
}

pub(super) fn run_pass_with_policy(
    cfg: &Config,
    messages: Vec<Value>,
    on_event: &(dyn Fn(&AgentEvent) + Sync),
    hooks: AgentHooks,
    policy: DeltaPolicy,
) -> (Result<(), String>, usize, String) {
    let tool_calls = std::sync::atomic::AtomicUsize::new(0);
    let last_final = std::sync::Mutex::new(String::new());
    let defer_final = policy != DeltaPolicy::StreamAll;
    let wrapped = |ev: &AgentEvent| {
        match ev {
            AgentEvent::ToolCall { .. } => {
                tool_calls.fetch_add(1, Ordering::Relaxed);
            }
            AgentEvent::Delta { .. } => match policy {
                DeltaPolicy::DeferAlways => return,
                DeltaPolicy::DeferAfterTools if tool_calls.load(Ordering::Relaxed) > 0 => return,
                _ => {}
            },
            AgentEvent::Final { text } => {
                if let Ok(mut g) = last_final.lock() {
                    *g = text.clone();
                }
                if defer_final {
                    return;
                }
            }
            _ => {}
        }
        on_event(ev);
    };
    let res = run_agent_with_hooks(cfg, messages, &wrapped, hooks);
    let tools = tool_calls.load(Ordering::Relaxed);
    let final_txt = last_final.lock().map(|g| g.clone()).unwrap_or_default();
    (res, tools, final_txt)
}

pub(super) fn run_pass_with_stats_opts(
    cfg: &Config,
    messages: Vec<Value>,
    on_event: &(dyn Fn(&AgentEvent) + Sync),
    hooks: AgentHooks,
    defer_final: bool,
) -> (Result<(), String>, usize, String) {
    let policy = if defer_final {
        DeltaPolicy::DeferAlways
    } else {
        DeltaPolicy::StreamAll
    };
    run_pass_with_policy(cfg, messages, on_event, hooks, policy)
}

pub(super) fn run_pass_with_stats(
    cfg: &Config,
    messages: Vec<Value>,
    on_event: &(dyn Fn(&AgentEvent) + Sync),
    hooks: AgentHooks,
) -> (Result<(), String>, usize, String) {
    run_pass_with_stats_opts(cfg, messages, on_event, hooks, false)
}

pub(super) fn emit_deferred_final(on_event: &(dyn Fn(&AgentEvent) + Sync), text: &str) {
    if !text.trim().is_empty() {
        on_event(&AgentEvent::Final {
            text: text.to_string(),
        });
    }
}
