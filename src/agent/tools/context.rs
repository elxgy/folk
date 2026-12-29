use crate::json::Value;

const PRUNE_MIN_CHARS: usize = 1500;
const PRUNE_MAX_SUMMARY_CHARS: usize = 1200;
pub(super) const PRUNED_PREFIX: &str = "[Pruned earlier tool output]";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ContextBreakdown {
    pub system_tokens: usize,
    pub chat_tokens: usize,
    pub tool_tokens: usize,
    pub prunable_count: usize,
    pub prunable_tokens: usize,
}

impl ContextBreakdown {
    pub fn total(self) -> usize {
        self.system_tokens + self.chat_tokens + self.tool_tokens
    }

    /// Scale `(system, chat, tools)` proportionally to match an authoritative
    /// token total (e.g. server `prompt_tokens`). Falls back to `(0, total, 0)`
    /// when breakdown is empty.
    pub fn scaled_to(self, total: usize) -> (usize, usize, usize) {
        let est = self.total();
        if total == 0 {
            return (0, 0, 0);
        }
        if est == 0 {
            return (0, total, 0);
        }
        let sys = ((self.system_tokens as u128 * total as u128) / est as u128) as usize;
        let tools = ((self.tool_tokens as u128 * total as u128) / est as u128) as usize;
        let chat = total.saturating_sub(sys + tools);
        (sys, chat, tools)
    }
}

/// Partition transcript messages into system prompt, conversation, and tool
/// outputs (plus prunable bulky tool output count and token estimate).
pub fn context_breakdown(messages: &[Value]) -> ContextBreakdown {
    let mut bd = ContextBreakdown::default();
    for m in messages {
        let tok = crate::agent::prompt::text_of(m).chars().count() / 4;
        match m.get_str("role") {
            Some("system") => bd.system_tokens += tok,
            Some("tool") => {
                bd.tool_tokens += tok;
                let content = m.get_str("content").unwrap_or("");
                if !content.starts_with(PRUNED_PREFIX) {
                    let len = content.chars().count();
                    if len >= PRUNE_MIN_CHARS {
                        bd.prunable_count += 1;
                        bd.prunable_tokens += len / 4;
                    }
                }
            }
            _ => bd.chat_tokens += tok,
        }
    }
    bd
}

/// Partition wire-equivalent transcript messages (prior-turn reasoning stripped,
/// old images evicted, tool schema overhead folded into `system_tokens`) so that
/// `bd.total() == estimate_wire_tokens(messages, tool_schema_tokens)`.
pub fn wire_context_breakdown(messages: &[Value], tool_schema_tokens: usize) -> ContextBreakdown {
    if messages.is_empty() {
        return ContextBreakdown::default();
    }
    let wire = crate::agent::chat::prepare_wire_messages(messages);
    let mut bd = ContextBreakdown {
        system_tokens: tool_schema_tokens,
        ..ContextBreakdown::default()
    };
    for m in &wire {
        let imgs = crate::agent::attachments::count_message_images(m);
        let tok = if imgs > 0 {
            crate::agent::attachments::content_text_only(m).chars().count() / 4 + imgs * 300 + 3
        } else {
            m.to_json().chars().count() / 4 + 3
        };
        match m.get_str("role") {
            Some("system") => bd.system_tokens += tok,
            Some("tool") => {
                bd.tool_tokens += tok;
                let content = m.get_str("content").unwrap_or("");
                if !content.starts_with(PRUNED_PREFIX) {
                    let len = content.chars().count();
                    if len >= PRUNE_MIN_CHARS {
                        bd.prunable_count += 1;
                        bd.prunable_tokens += len / 4;
                    }
                }
            }
            _ => bd.chat_tokens += tok,
        }
    }
    bd
}

fn extract_spill_hint(content: &str) -> Option<String> {
    for needle in ["full output saved to ", "saved to "] {
        if let Some(idx) = content.find(needle) {
            if needle == "saved to " && !content[..idx].contains("full extracted content") {
                continue;
            }
            let rest = &content[idx + needle.len()..];
            let end = rest.find(']').unwrap_or(rest.len());
            let path = rest[..end].trim();
            if !path.is_empty() {
                return Some(format!("(full output saved to {path})"));
            }
        }
    }
    None
}

/// Count bulky unpruned `role == "tool"` messages strictly before `eligible_end`
/// and approximate their token footprint so `[harness: ...]` can nudge pruning early.
pub(crate) fn prunable_stats(messages: &[Value], eligible_end: usize) -> (usize, usize) {
    let end = eligible_end.min(messages.len());
    let mut count = 0usize;
    let mut chars = 0usize;
    for m in messages.iter().take(end) {
        if m.get_str("role") != Some("tool") {
            continue;
        }
        let content = m.get_str("content").unwrap_or("");
        if content.starts_with(PRUNED_PREFIX) {
            continue;
        }
        let len = content.chars().count();
        if len >= PRUNE_MIN_CHARS {
            count += 1;
            chars += len;
        }
    }
    (count, chars / 4)
}

/// Auto-prune bulky stale `role == "tool"` messages strictly before the last
/// `keep_recent_turns` turns while keeping head/tail excerpts and spill hints.
pub(crate) fn auto_prune_stale_tool_outputs(
    messages: &mut [Value],
    keep_recent_turns: usize,
    min_chars: usize,
) -> (usize, usize) {
    let mut seen_turns = 0usize;
    let mut cutoff = 0usize;
    for (idx, m) in messages.iter().enumerate().rev() {
        let role = m.get_str("role").unwrap_or("");
        let is_tool_turn = role == "assistant"
            && m.get("tool_calls")
                .and_then(|c| c.as_arr())
                .map(|a| !a.is_empty())
                .unwrap_or(false);
        if is_tool_turn || role == "user" {
            seen_turns += 1;
            if seen_turns >= keep_recent_turns {
                cutoff = idx;
                break;
            }
        }
    }
    let mut pruned = 0usize;
    let mut saved_chars = 0usize;
    for m in messages.iter_mut().take(cutoff) {
        if m.get_str("role") != Some("tool") {
            continue;
        }
        let orig = m.get_str("content").unwrap_or("").to_string();
        if orig.starts_with(PRUNED_PREFIX) {
            continue;
        }
        let total_chars = orig.chars().count();
        if total_chars < min_chars {
            continue;
        }
        let head: String = orig.chars().take(320).collect();
        let tail: String = orig
            .chars()
            .rev()
            .take(240)
            .collect::<String>()
            .chars()
            .rev()
            .collect();
        let omitted = total_chars.saturating_sub(320 + 240);
        let mut replacement = format!(
            "{PRUNED_PREFIX}\n{head}\n... [auto-pruned {omitted} chars] ...\n{tail}"
        );
        if let Some(hint) = extract_spill_hint(&orig) {
            if !replacement.contains(&hint) {
                replacement.push('\n');
                replacement.push_str(&hint);
            }
        }
        let new_chars = replacement.chars().count();
        if new_chars < total_chars {
            if let Value::Obj(ref mut pairs) = m {
                if let Some((_, val)) = pairs.iter_mut().find(|(k, _)| k == "content") {
                    *val = Value::str(replacement);
                    pruned += 1;
                    saved_chars += total_chars - new_chars;
                }
            }
        }
    }
    (pruned, saved_chars)
}

/// Inspect or replace bulky earlier `role == "tool"` messages strictly before
/// `eligible_end` so the model can actively manage context without hand-editing JSONL.
/// Observations are keyed by their stable `tool_call_id` (`obs-<tool_call_id>`) so
/// compaction or history shifts between listing and pruning never target the wrong message.
pub(crate) fn handle_context_prune(
    messages: &mut [Value],
    args: &Value,
    eligible_end: usize,
) -> (String, bool) {
    struct EligibleObs {
        idx: usize,
        obs_id: String,
        raw_call_id: Option<String>,
        content: String,
        chars: usize,
    }
    let end = eligible_end.min(messages.len());
    let mut call_id_counts: std::collections::HashMap<String, usize> =
        std::collections::HashMap::new();
    for m in messages.iter().take(end) {
        if m.get_str("role") == Some("tool") {
            if let Some(cid) = m
                .get_str("tool_call_id")
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                *call_id_counts.entry(cid.to_string()).or_insert(0) += 1;
            }
        }
    }
    let mut eligible: Vec<EligibleObs> = Vec::new();
    for (idx, m) in messages.iter().take(end).enumerate() {
        if m.get_str("role") != Some("tool") {
            continue;
        }
        let content = m.get_str("content").unwrap_or("");
        if content.starts_with(PRUNED_PREFIX) {
            continue;
        }
        let chars = content.chars().count();
        if chars >= PRUNE_MIN_CHARS {
            let raw_call_id = m
                .get_str("tool_call_id")
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            let obs_id = match raw_call_id.as_deref() {
                Some(cid) if call_id_counts.get(cid).copied().unwrap_or(0) == 1 => {
                    format!("obs-{cid}")
                }
                Some(cid) => format!("obs-{cid}-{idx}"),
                None => format!("obs-{idx}"),
            };
            eligible.push(EligibleObs {
                idx,
                obs_id,
                raw_call_id,
                content: content.to_string(),
                chars,
            });
        }
    }

    let replacements = args
        .get("replacements")
        .and_then(|r| r.as_arr())
        .unwrap_or(&[]);
    if replacements.is_empty() {
        if eligible.is_empty() {
            return ("No large tool outputs to prune.".to_string(), false);
        }
        let start = eligible.len().saturating_sub(10);
        let lines: Vec<String> = eligible[start..]
            .iter()
            .map(|e| {
                let preview: String = e
                    .content
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
                    .chars()
                    .take(100)
                    .collect();
                format!("{} · {} chars · {preview}", e.obs_id, e.chars)
            })
            .collect();
        return (lines.join("\n"), false);
    }

    let mut applied = 0usize;
    let mut notes: Vec<String> = Vec::new();
    let mut seen: Vec<usize> = Vec::new();
    for item in replacements {
        let id = item.get_str("id").unwrap_or("").trim();
        let summary_raw = item.get_str("summary").unwrap_or("").trim();
        if id.is_empty() {
            notes.push("ignored empty id".to_string());
            continue;
        }
        if summary_raw.is_empty() {
            notes.push(format!("ignored {id}: empty summary"));
            continue;
        }
        let matched = eligible
            .iter()
            .find(|e| e.obs_id == id)
            .or_else(|| {
                eligible
                    .iter()
                    .find(|e| e.raw_call_id.as_deref() == Some(id))
            });
        let Some(obs) = matched else {
            notes.push(format!("ignored {id}: not an eligible large tool output"));
            continue;
        };
        if seen.contains(&obs.idx) {
            continue;
        }
        let mut summary: String = summary_raw.chars().take(PRUNE_MAX_SUMMARY_CHARS).collect();
        if let Some(hint) = extract_spill_hint(&obs.content) {
            if !summary.contains(&hint) && !summary.contains("full output saved to ") {
                summary.push('\n');
                summary.push_str(&hint);
            }
        }
        let replacement = format!("{PRUNED_PREFIX}\n{summary}");
        if let Value::Obj(ref mut pairs) = messages[obs.idx] {
            if let Some((_, val)) = pairs.iter_mut().find(|(k, _)| k == "content") {
                *val = Value::str(replacement);
            } else {
                pairs.push(("content".into(), Value::str(replacement)));
            }
            seen.push(obs.idx);
            applied += 1;
        }
    }
    if applied == 0 {
        let msg = if notes.is_empty() {
            "error: no eligible observations pruned".to_string()
        } else {
            format!("error: no observations pruned ({})", notes.join("; "))
        };
        return (msg, false);
    }
    let mut out = format!("pruned {applied} tool output(s)");
    if !notes.is_empty() {
        out.push_str(&format!(" ({})", notes.join("; ")));
    }
    (out, true)
}
