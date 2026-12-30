// Session metadata, transcript replay, rewind, branch, and search text extraction.
use super::{atomic_write, folk_dir, is_scratch_workdir};
use crate::gui::modals::widget_agent::format_widget_request_display;
use crate::gui::theme::{collapse_ws, rel_time, truncate};
use folk::agent;
use folk::json::{self, Value};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static REWIND_ARCHIVE_SEQ: AtomicU64 = AtomicU64::new(0);
const MAX_SESSION_HISTORY_ARCHIVES: usize = 32;
const MAX_SESSION_HISTORY_ARCHIVE_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Clone, Debug)]
pub(crate) struct TurnSummary {
    pub(crate) tools: usize,
    pub(crate) secs: u64,
    pub(crate) tok_s: Option<f32>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SessionContextMeta {
    pub(crate) tokens: usize,
    pub(crate) measured: bool,
    pub(crate) window: usize,
    pub(crate) transcript_sig: String,
    pub(crate) timings: agent::TurnTimings,
}

/// Fast content signature for `transcript.json` so persisted context snapshots
/// automatically invalidate whenever the transcript changes on disk (prune,
/// rewind, CLI edit, or compaction).
pub(crate) fn transcript_signature(raw: &str) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in raw.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}:{}", raw.len())
}

pub(crate) fn read_session_context(dir: &Path) -> Option<SessionContextMeta> {
    let raw = fs::read_to_string(dir.join("meta.json")).ok()?;
    let v = json::parse(&raw).ok()?;
    let ctx = v.get("context")?;
    let tokens = ctx.get_num("tokens").unwrap_or(0.0).max(0.0).round() as usize;
    let measured = matches!(ctx.get("measured"), Some(Value::Bool(true)));
    let window = ctx.get_num("window").unwrap_or(0.0).max(0.0).round() as usize;
    let transcript_sig = ctx
        .get_str("transcript_sig")
        .unwrap_or("")
        .trim()
        .to_string();
    let timings = ctx
        .get("timings")
        .map(|t| agent::TurnTimings {
            cache_n: t.get_num("cache_n").unwrap_or(0.0).max(0.0).round() as usize,
            prompt_n: t.get_num("prompt_n").unwrap_or(0.0).max(0.0).round() as usize,
            predicted_n: t.get_num("predicted_n").unwrap_or(0.0).max(0.0).round() as usize,
            prompt_per_second: t.get_num("prompt_per_second").unwrap_or(0.0).max(0.0),
            predicted_per_second: t.get_num("predicted_per_second").unwrap_or(0.0).max(0.0),
        })
        .unwrap_or_default();
    Some(SessionContextMeta {
        tokens,
        measured,
        window,
        transcript_sig,
        timings,
    })
}

pub(crate) fn write_session_context(dir: &Path, ctx: &SessionContextMeta) {
    let mut pairs = read_meta_obj(dir);
    let mut fields = vec![
        ("tokens".into(), Value::Num(ctx.tokens as f64)),
        ("measured".into(), Value::Bool(ctx.measured)),
        ("window".into(), Value::Num(ctx.window as f64)),
        ("transcript_sig".into(), Value::str(ctx.transcript_sig.clone())),
    ];
    if ctx.timings.has_data() {
        fields.push((
            "timings".into(),
            Value::obj(vec![
                ("cache_n".into(), Value::Num(ctx.timings.cache_n as f64)),
                ("prompt_n".into(), Value::Num(ctx.timings.prompt_n as f64)),
                (
                    "predicted_n".into(),
                    Value::Num(ctx.timings.predicted_n as f64),
                ),
                (
                    "prompt_per_second".into(),
                    Value::Num(ctx.timings.prompt_per_second),
                ),
                (
                    "predicted_per_second".into(),
                    Value::Num(ctx.timings.predicted_per_second),
                ),
            ]),
        ));
    }
    let val = Value::obj(fields);
    if let Some((_, existing)) = pairs.iter_mut().find(|(k, _)| k == "context") {
        *existing = val;
    } else {
        pairs.push(("context".into(), val));
    }
    write_meta_obj(dir, pairs);
}

pub(crate) fn clear_session_context(dir: &Path) {
    let mut pairs = read_meta_obj(dir);
    let before = pairs.len();
    pairs.retain(|(k, _)| k != "context");
    if pairs.len() != before {
        write_meta_obj(dir, pairs);
    }
}

pub(crate) fn read_session_draft(dir: &Path) -> String {
    fs::read_to_string(dir.join("composer-draft.txt")).unwrap_or_default()
}

pub(crate) fn write_session_draft(dir: &Path, draft: &str) -> Result<(), String> {
    if !dir.is_dir() {
        return if draft.is_empty() {
            Ok(())
        } else {
            Err(format!("session directory does not exist: {}", dir.display()))
        };
    }
    let path = dir.join("composer-draft.txt");
    if draft.is_empty() {
        return match fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(err) => Err(err.to_string()),
        };
    }
    atomic_write(&path, draft.as_bytes(), true)
}

pub(crate) fn format_turn_summary(tools: usize, secs: u64, tok_s: Option<f32>) -> String {
    let mut parts = vec!["Done".to_string()];
    if tools > 0 {
        parts.push(format!("{} tool{}", tools, if tools == 1 { "" } else { "s" }));
    }
    parts.push(format!("{secs}s"));
    if let Some(tps) = tok_s.filter(|v| v.is_finite() && *v > 0.1) {
        parts.push(format!("{tps:.1} tok/s"));
    }
    format!("@turn {}", parts.join(" · "))
}

#[derive(Clone, Debug)]
struct TurnSummaryRecord {
    summary: TurnSummary,
    reply_id: Option<String>,
    content_hash: Option<String>,
}

#[derive(Clone, Debug)]
struct VisibleFinal {
    msg_index: usize,
    reply_id: String,
    content_hash: String,
    has_prompt: bool,
}

fn hash_bytes(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

fn reply_content_hash(message: &Value) -> String {
    let content = message.get_str("content").unwrap_or("");
    format!("h-{:016x}", hash_bytes(content.as_bytes()))
}

fn turn_prompt_for_final(messages: &[Value], final_index: usize) -> Option<String> {
    let mut idx = final_index;
    while idx > 0 {
        idx -= 1;
        let msg = &messages[idx];
        match msg.get_str("role") {
            Some("user") => {
                let raw = agent::content_text_only(msg);
                if raw.starts_with("<context_summary>") {
                    return None;
                }
                if raw.starts_with("[User steering]: ") || is_internal_loop_message(&raw) {
                    continue;
                }
                return Some(agent::message_display_line(msg));
            }
            Some("assistant") => {
                if msg.get_str("content") == Some(agent::COMPACTION_BRIDGE_ACK) {
                    return None;
                }
                if is_visible_final(msg, messages.get(idx + 1)) {
                    return None;
                }
            }
            Some("system") => return None,
            _ => {}
        }
    }
    None
}

/// Deterministic reply ID for a visible final assistant message that stays stable
/// across tool-output pruning and compaction of earlier turns.
pub(crate) fn reply_id_for_final(messages: &[Value], final_index: usize) -> String {
    if let Some(explicit) = messages
        .get(final_index)
        .and_then(|m| m.get_str("reply_id").or_else(|| m.get_str("id")))
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return explicit.to_string();
    }
    let content = messages
        .get(final_index)
        .and_then(|m| m.get_str("content"))
        .unwrap_or("");
    let mut h: u64 = 0xcbf29ce484222325;
    let mut feed = |bytes: &[u8]| {
        for &b in bytes {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x100000001b3);
        }
    };
    if let Some(prompt) = turn_prompt_for_final(messages, final_index) {
        feed(b"u:");
        feed(prompt.as_bytes());
        feed(b"\0");
    }
    feed(b"a:");
    feed(content.as_bytes());
    format!("reply-{h:016x}")
}

fn collect_visible_finals(messages: &[Value]) -> Vec<VisibleFinal> {
    messages
        .iter()
        .enumerate()
        .filter(|(index, message)| is_visible_final(message, messages.get(index + 1)))
        .map(|(index, message)| VisibleFinal {
            msg_index: index,
            reply_id: reply_id_for_final(messages, index),
            content_hash: reply_content_hash(message),
            has_prompt: turn_prompt_for_final(messages, index).is_some(),
        })
        .collect()
}

pub(crate) fn session_final_reply_ids_from_messages(messages: &[Value]) -> Vec<String> {
    collect_visible_finals(messages)
        .into_iter()
        .map(|entry| entry.reply_id)
        .collect()
}

pub(crate) fn session_final_reply_ids(dir: &Path) -> Vec<String> {
    let msgs = agent::load_transcript_file(&dir.join("transcript.json"));
    session_final_reply_ids_from_messages(&msgs)
}

fn parse_turn_summary_records(arr: &[Value]) -> Vec<TurnSummaryRecord> {
    arr.iter()
        .map(|item| TurnSummaryRecord {
            summary: TurnSummary {
                tools: item.get_num("tools").unwrap_or(0.0) as usize,
                secs: item.get_num("secs").unwrap_or(0.0) as u64,
                tok_s: item.get_num("tok_s").map(|x| x as f32),
            },
            reply_id: item
                .get_str("reply_id")
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string),
            content_hash: item
                .get_str("content_hash")
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string),
        })
        .collect()
}

fn read_turn_summary_records(dir: &Path) -> Vec<TurnSummaryRecord> {
    let Ok(raw) = fs::read_to_string(dir.join("meta.json")) else {
        return Vec::new();
    };
    let Ok(v) = json::parse(&raw) else {
        return Vec::new();
    };
    v.get("turns")
        .and_then(|t| t.as_arr())
        .map(parse_turn_summary_records)
        .unwrap_or_default()
}

fn turn_record_to_value(
    summary: &TurnSummary,
    reply_id: Option<&str>,
    content_hash: Option<&str>,
) -> Value {
    let mut entry = vec![
        ("tools".into(), Value::Num(summary.tools as f64)),
        ("secs".into(), Value::Num(summary.secs as f64)),
    ];
    if let Some(tps) = summary.tok_s.filter(|v| v.is_finite() && *v > 0.1) {
        entry.push(("tok_s".into(), Value::Num(tps as f64)));
    }
    if let Some(id) = reply_id.map(str::trim).filter(|s| !s.is_empty()) {
        entry.push(("reply_id".into(), Value::str(id.to_string())));
    }
    if let Some(hash) = content_hash.map(str::trim).filter(|s| !s.is_empty()) {
        entry.push(("content_hash".into(), Value::str(hash.to_string())));
    }
    Value::obj(entry)
}

/// Align saved turn summaries to visible final replies in chronological order.
/// Uses stable `reply_id` matching first, falls back to `content_hash` only when
/// mid-turn compaction dropped a reply's initiating user prompt, and safely
/// suffix-aligns legacy untagged turn arrays without misattributing stats.
fn match_turn_summaries(
    finals: &[VisibleFinal],
    turns: &[TurnSummaryRecord],
) -> Vec<Option<usize>> {
    let mut matched = vec![None; finals.len()];
    if finals.is_empty() || turns.is_empty() {
        return matched;
    }

    let any_tagged = turns
        .iter()
        .any(|t| t.reply_id.is_some() || t.content_hash.is_some());
    if !any_tagged {
        if turns.len() >= finals.len() {
            let offset = turns.len() - finals.len();
            for (fi, slot) in matched.iter_mut().enumerate() {
                *slot = Some(offset + fi);
            }
        }
        return matched;
    }

    let mut turn_upper = turns.len();
    for fi in (0..finals.len()).rev() {
        let target_id = finals[fi].reply_id.as_str();
        if let Some(ti) = (0..turn_upper)
            .rev()
            .find(|&i| turns[i].reply_id.as_deref() == Some(target_id))
        {
            matched[fi] = Some(ti);
            turn_upper = ti;
        }
    }

    for fi in (0..finals.len()).rev() {
        if matched[fi].is_some() || finals[fi].has_prompt {
            continue;
        }
        let lo = (0..fi)
            .rev()
            .find_map(|prev| matched[prev].map(|ti| ti + 1))
            .unwrap_or(0);
        let hi = (fi + 1..finals.len())
            .find_map(|next| matched[next])
            .unwrap_or(turns.len());
        if lo >= hi {
            continue;
        }
        let target_hash = finals[fi].content_hash.as_str();
        if let Some(ti) = (lo..hi)
            .rev()
            .find(|&i| turns[i].content_hash.as_deref() == Some(target_hash))
        {
            matched[fi] = Some(ti);
        }
    }

    let mut fi = 0usize;
    while fi < finals.len() {
        if matched[fi].is_some() {
            fi += 1;
            continue;
        }
        let start_f = fi;
        while fi < finals.len() && matched[fi].is_none() {
            fi += 1;
        }
        let end_f = fi;
        let is_leading = start_f == 0;
        let t_lo = if start_f == 0 {
            0
        } else {
            matched[start_f - 1].map(|ti| ti + 1).unwrap_or(0)
        };
        let t_hi = if end_f < finals.len() {
            matched[end_f].unwrap_or(turns.len())
        } else {
            turns.len()
        };
        if t_lo >= t_hi {
            continue;
        }
        let window_turns = &turns[t_lo..t_hi];
        let all_legacy = window_turns
            .iter()
            .all(|t| t.reply_id.is_none() && t.content_hash.is_none());
        if !all_legacy {
            continue;
        }
        let need = end_f - start_f;
        if is_leading && window_turns.len() >= need {
            let offset = t_hi - need;
            for (k, slot) in matched[start_f..end_f].iter_mut().enumerate() {
                *slot = Some(offset + k);
            }
        } else if window_turns.len() == need {
            for (k, slot) in matched[start_f..end_f].iter_mut().enumerate() {
                *slot = Some(t_lo + k);
            }
        }
    }

    matched
}

pub(crate) fn session_turn_summaries(dir: &Path) -> Vec<TurnSummary> {
    read_turn_summary_records(dir)
        .into_iter()
        .map(|rec| rec.summary)
        .collect()
}

fn read_meta_obj(dir: &Path) -> Vec<(String, Value)> {
    let Ok(raw) = fs::read_to_string(dir.join("meta.json")) else {
        return Vec::new();
    };
    match json::parse(&raw) {
        Ok(Value::Obj(pairs)) => pairs,
        _ => Vec::new(),
    }
}

pub(crate) fn write_meta_obj(dir: &Path, pairs: Vec<(String, Value)>) {
    let _ = atomic_write(&dir.join("meta.json"), Value::Obj(pairs).to_json().as_bytes(), false);
}

pub(crate) fn append_session_turn_summary(dir: &Path, summary: &TurnSummary) -> Option<String> {
    let mut pairs = read_meta_obj(dir);
    let mut turns = pairs
        .iter()
        .find(|(k, _)| k == "turns")
        .and_then(|(_, v)| v.as_arr().map(|a| a.to_vec()))
        .unwrap_or_default();
    let any_tagged = turns
        .iter()
        .any(|t| t.get_str("reply_id").is_some() || t.get_str("content_hash").is_some());
    let msgs = agent::load_transcript_file(&dir.join("transcript.json"));
    let finals = collect_visible_finals(&msgs);
    let last_reply_id = finals.last().map(|f| f.reply_id.clone());
    let (reply_id, content_hash) = if let Some(last_final) = finals.last() {
        if turns.len() + 1 >= finals.len() || any_tagged {
            (
                Some(last_final.reply_id.as_str()),
                Some(last_final.content_hash.as_str()),
            )
        } else {
            (None, None)
        }
    } else {
        (None, None)
    };
    turns.push(turn_record_to_value(summary, reply_id, content_hash));
    if let Some((_, v)) = pairs.iter_mut().find(|(k, _)| k == "turns") {
        *v = Value::Arr(turns);
    } else {
        pairs.push(("turns".into(), Value::Arr(turns)));
    }
    write_meta_obj(dir, pairs);
    last_reply_id
}

pub(crate) fn append_session_turn_summary_for_reply(
    dir: &Path,
    reply_id: &str,
    summary: &TurnSummary,
) {
    let mut pairs = read_meta_obj(dir);
    let mut turns = pairs
        .iter()
        .find(|(k, _)| k == "turns")
        .and_then(|(_, v)| v.as_arr().map(|a| a.to_vec()))
        .unwrap_or_default();
    let msgs = agent::load_transcript_file(&dir.join("transcript.json"));
    let finals = collect_visible_finals(&msgs);
    let content_hash = finals
        .iter()
        .rev()
        .find(|f| f.reply_id == reply_id)
        .map(|f| f.content_hash.as_str());
    turns.push(turn_record_to_value(summary, Some(reply_id), content_hash));
    if let Some((_, v)) = pairs.iter_mut().find(|(k, _)| k == "turns") {
        *v = Value::Arr(turns);
    } else {
        pairs.push(("turns".into(), Value::Arr(turns)));
    }
    write_meta_obj(dir, pairs);
}

pub(crate) fn clean_thread_title(raw: &str) -> String {
    let mut scan = raw.trim();
    let mut first_att_name: Option<String> = None;
    loop {
        let trimmed = scan.trim_start();
        let Some(after) = trimmed.strip_prefix('[') else {
            scan = trimmed;
            break;
        };
        let Some(end) = after.find(']') else {
            scan = trimmed;
            break;
        };
        let inner = &after[..end];
        if let Some((k, name)) = inner.split_once(' ') {
            if matches!(k, "IMG" | "PDF" | "DOC" | "FILE") && !name.trim().is_empty() {
                if first_att_name.is_none() {
                    let clean_name = name.trim();
                    let base = Path::new(clean_name)
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| clean_name.to_string());
                    first_att_name = Some(base);
                }
                scan = &after[end + 1..];
                continue;
            }
        }
        scan = trimmed;
        break;
    }
    let body = collapse_ws(scan);
    if !body.is_empty() {
        body
    } else if let Some(name) = first_att_name {
        format!("Attached {name}")
    } else {
        "New thread".to_string()
    }
}

pub(crate) fn session_lines(dir: &Path) -> Vec<String> {
    let Ok(raw) = fs::read_to_string(dir.join("transcript.json")) else {
        return Vec::new();
    };
    let parsed: Vec<Value> = raw
        .lines()
        .filter(|l| !l.trim().is_empty())
        .filter_map(|l| json::parse(l).ok())
        .collect();
    session_lines_from_values(dir, &parsed)
}

pub(crate) fn session_lines_from_messages(dir: &Path, messages: &[Value]) -> Vec<String> {
    session_lines_from_values(dir, messages)
}

fn session_lines_from_values(dir: &Path, parsed: &[Value]) -> Vec<String> {
    let mut out = Vec::new();
    let turn_records = read_turn_summary_records(dir);
    let visible_finals = collect_visible_finals(parsed);
    let matched_turns = match_turn_summaries(&visible_finals, &turn_records);
    let mut visible_turn_idx = 0usize;
    let mut oracle_calls: HashMap<String, String> = HashMap::new();
    let mut delegate_calls: HashMap<String, String> = HashMap::new();
    for (msg_i, message) in parsed.iter().enumerate() {
        let role = message.get_str("role").unwrap_or("");
        let content = message.get_str("content").unwrap_or("");
        match role {
            "user" => {
                let raw_text = agent::content_text_only(message);
                if raw_text.starts_with("<context_summary>") {
                    out.push("[compacted: prior context summarized]".to_string());
                } else if let Some(steer) = raw_text.strip_prefix("[User steering]: ") {
                    out.push(format!("@steer {steer}"));
                } else if is_internal_loop_message(&raw_text) {
                    let first = raw_text.lines().next().unwrap_or(raw_text.as_str()).trim();
                    out.push(format!("@loop {}", truncate(first, 140)));
                } else if let Some(clean_widget_req) = format_widget_request_display(&raw_text) {
                    out.push(format!("You: {clean_widget_req}"));
                } else {
                    out.push(format!("You: {}", agent::message_display_line(message)));
                }
            }
            "assistant" => {
                if content == agent::COMPACTION_BRIDGE_ACK {
                    continue;
                }
                let has_tool_calls = message
                    .get("tool_calls")
                    .and_then(Value::as_arr)
                    .map(|a| !a.is_empty())
                    .unwrap_or(false);
                // If an internal loop pass ([Second look], [Static check], ...) immediately follows
                // this assistant message (before the next real user message), it was an intermediate
                // draft superseded by the loop — keep it collapsed inside the work group instead of
                // showing two separate agent replies.
                let followed_by_loop = !has_tool_calls
                    && parsed.get(msg_i + 1).is_some_and(|next| {
                        if next.get_str("role") != Some("user") {
                            return false;
                        }
                        let txt = agent::content_text_only(next);
                        is_internal_loop_message(&txt)
                            || txt.starts_with("[User steering]: ")
                    });
                if let Some(r) = message
                    .get_str("reasoning_content")
                    .or_else(|| message.get_str("reasoning"))
                {
                    if !r.trim().is_empty() {
                        out.push(format!("thinking: {}", r));
                    }
                }
                if !content.trim().is_empty() {
                    if has_tool_calls || followed_by_loop {
                        out.push(format!("thinking: {}", content.trim()));
                    } else {
                        out.push(format!("--- final ---\n{}", content));
                        if let Some(turn_idx) = matched_turns.get(visible_turn_idx).copied().flatten() {
                            if let Some(rec) = turn_records.get(turn_idx) {
                                out.push(format_turn_summary(
                                    rec.summary.tools,
                                    rec.summary.secs,
                                    rec.summary.tok_s,
                                ));
                            }
                        }
                        visible_turn_idx += 1;
                    }
                }
            }
            "tool" => {
                let cleaned = match content.rfind("\n[harness: ") {
                    Some(i) => &content[..i],
                    None => content,
                };
                if let Some(kind) = message.get_str("tool_call_id")
                    .and_then(|cid| oracle_calls.remove(cid))
                {
                    out.push(format!("@oracle {kind} · Oracle\n{cleaned}"));
                } else if let Some(hdr) = message.get_str("tool_call_id")
                    .and_then(|cid| delegate_calls.remove(cid))
                {
                    out.push(format!("@subagent {hdr}\n{}", truncate(cleaned, 6000)));
                } else {
                    out.push(format!("> {}", crate::gui::theme::tool_preview(cleaned)));
                }
            }
            _ => {}
        }
        if let Some(calls) = message.get("tool_calls").and_then(Value::as_arr) {
            for call in calls {
                let name = call
                    .get("function")
                    .and_then(|f| f.get_str("name"))
                    .unwrap_or("");
                let args = call
                    .get("function")
                    .and_then(|f| f.get_str("arguments"))
                    .unwrap_or("");
                if name == "ask_oracle" {
                    let kind = match json::parse(args) {
                        Ok(value @ Value::Obj(_)) => value.get_str("kind")
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .unwrap_or("question")
                            .to_string(),
                        _ => "question".to_string(),
                    };
                    if let Some(cid) = call.get_str("id").filter(|s| !s.is_empty()) {
                        oracle_calls.insert(cid.to_string(), kind);
                    }
                } else if name == "delegate" {
                    let hdr = match json::parse(args) {
                        Ok(value @ Value::Obj(_)) => {
                            if let Some(tasks) = value.get("tasks").and_then(Value::as_arr) {
                                let roles: Vec<&str> = tasks
                                    .iter()
                                    .map(|item| item.get_str("role").unwrap_or("worker"))
                                    .collect();
                                format!("parallel ({}): {}", roles.len(), roles.join(", "))
                            } else {
                                let role = value.get_str("role")
                                    .map(str::trim)
                                    .filter(|s| !s.is_empty())
                                    .unwrap_or("worker");
                                let task = value.get_str("task").unwrap_or("");
                                format!("{role}: {}", truncate(&collapse_ws(task), 100))
                            }
                        }
                        _ => "worker".to_string(),
                    };
                    if let Some(cid) = call.get_str("id").filter(|s| !s.is_empty()) {
                        delegate_calls.insert(cid.to_string(), hdr);
                    } else {
                        out.push(format!("@subagent {hdr}"));
                    }
                } else if name == "edit_file" {
                    let path = match json::parse(args) {
                        Ok(value @ Value::Obj(_)) => value.get_str("path")
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .unwrap_or("file")
                            .to_string(),
                        _ => "file".to_string(),
                    };
                    out.push(format!("$ edit_file {path}"));
                } else if name == "web_fetch" {
                    let summary = match json::parse(args) {
                        Ok(value @ Value::Obj(_)) => {
                            let url = value.get_str("url").map(str::trim).unwrap_or("");
                            let q = value.get_str("query").map(str::trim).unwrap_or("");
                            if !url.is_empty() && !q.is_empty() {
                                format!("{url} ({})", truncate(&collapse_ws(q), 48))
                            } else if !url.is_empty() {
                                url.to_string()
                            } else {
                                truncate(&collapse_ws(q), 80)
                            }
                        }
                        _ => truncate(args, 120),
                    };
                    out.push(format!("$ web_fetch {summary}"));
                } else if name == "web_search" {
                    let summary = match json::parse(args) {
                        Ok(value @ Value::Obj(_)) => {
                            let q = value.get_str("query").map(str::trim).unwrap_or("");
                            let dom = value.get_str("domain").map(str::trim).unwrap_or("");
                            if !dom.is_empty() {
                                format!("{} ({dom})", truncate(&collapse_ws(q), 80))
                            } else {
                                truncate(&collapse_ws(q), 90)
                            }
                        }
                        _ => truncate(args, 120),
                    };
                    out.push(format!("$ web_search {summary}"));
                } else if name == "bash" {
                    let cmd = match json::parse(args) {
                        Ok(value @ Value::Obj(_)) => value
                            .get_str("command")
                            .map(|s| s.to_string()),
                        _ => None,
                    };
                    out.push(format!(
                        "$ {}",
                        truncate(&cmd.unwrap_or_else(|| args.to_string()), 300)
                    ));
                } else if !name.is_empty() {
                    out.push(format!("$ {} {}", name, truncate(args, 160)));
                }
            }
        }
    }
    out
}

fn is_visible_final(message: &Value, next: Option<&Value>) -> bool {
    if message.get_str("role") != Some("assistant") {
        return false;
    }
    let has_tool_calls = message
        .get("tool_calls")
        .and_then(Value::as_arr)
        .is_some_and(|calls| !calls.is_empty());
    let content = message.get_str("content").unwrap_or("");
    if has_tool_calls || content.trim().is_empty() || content == agent::COMPACTION_BRIDGE_ACK {
        return false;
    }
    !next.is_some_and(|next| {
        if next.get_str("role") != Some("user") {
            return false;
        }
        let text = agent::content_text_only(next);
        is_internal_loop_message(&text) || text.starts_with("[User steering]: ")
    })
}

fn is_internal_loop_message(text: &str) -> bool {
    text.starts_with("[Static check]:")
        || text.starts_with("[Second look]:")
        || text.starts_with("[Loop verify]:")
        || text.starts_with("[Loop review]:")
        || text.starts_with("[Fresh-context review")
        || text.starts_with("[Verify gate failed")
}

/// Remove the last assistant answer (and any tool calls following the last
/// user message) from `transcript.json` so Regenerate can re-run cleanly.
pub(crate) struct PreparedRewind {
    pub(crate) prompt: String,
    pub(crate) messages: Vec<Value>,
    pub(crate) archived_transcript: PathBuf,
    pub(crate) previous_meta: Option<String>,
}

pub(crate) fn prepare_rewind_transcript(dir: &Path) -> Result<Option<PreparedRewind>, String> {
    let cfg = agent::Config {
        session_dir: Some(dir.to_path_buf()),
        ..agent::Config::default()
    };
    let guard = agent::session_writer(&cfg)?
        .ok_or_else(|| "cannot acquire session writer lock".to_string())?;
    prepare_rewind_transcript_locked(dir, &guard)
}

pub(crate) fn prepare_rewind_transcript_locked(
    dir: &Path,
    _guard: &agent::SessionWriterGuard,
) -> Result<Option<PreparedRewind>, String> {
    let tx = dir.join("transcript.json");
    let previous_transcript = fs::read_to_string(&tx)
        .map_err(|error| format!("cannot read session transcript: {error}"))?;
    let meta_path = dir.join("meta.json");
    let previous_meta = match fs::read_to_string(&meta_path) {
        Ok(raw) => Some(raw),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => return Err(format!("cannot read session metadata: {error}")),
    };
    let mut meta_pairs = match &previous_meta {
        Some(raw) => match json::parse(raw) {
            Ok(Value::Obj(pairs)) => Some(pairs),
            Ok(_) => return Err("cannot safely update non-object session metadata".to_string()),
            Err(error) => return Err(format!("cannot safely update session metadata: {error}")),
        },
        None => None,
    };
    let mut msgs = Vec::new();
    for (line_no, line) in previous_transcript.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let message = json::parse(line)
            .map_err(|error| format!("cannot safely regenerate from transcript line {}: {error}", line_no + 1))?;
        if message.get_str("role").is_none() {
            return Err(format!(
                "cannot safely regenerate from transcript line {} without a role",
                line_no + 1
            ));
        }
        msgs.push(message);
    }
    let last_user_idx = msgs.iter().rposition(|m| {
        if m.get_str("role") != Some("user") {
            return false;
        }
        let text = agent::content_text_only(m);
        !text.starts_with("<context_summary>")
            && !text.starts_with("[User steering]: ")
            && !is_internal_loop_message(&text)
    });
    let Some(last_user_idx) = last_user_idx else {
        return Ok(None);
    };
    let prompt = agent::content_text_only(&msgs[last_user_idx]);
    let original_finals = collect_visible_finals(&msgs);
    msgs.truncate(last_user_idx + 1);
    let retained_finals = visible_final_count(&msgs);
    let archived_transcript = archive_rewind_transcript(dir, &previous_transcript)?;
    let body = transcript_body(&msgs);
    atomic_write(&tx, body.as_bytes(), false)
        .map_err(|error| format!("cannot rewind session transcript: {error}"))?;
    if let Some(mut pairs) = meta_pairs.take() {
        pairs.retain(|(k, _)| k != "context");
        if retained_finals < original_finals.len() {
            if let Some((_, Value::Arr(turns))) = pairs.iter_mut().find(|(k, _)| k == "turns") {
                let records = parse_turn_summary_records(turns);
                let matched = match_turn_summaries(&original_finals, &records);
                let mut kept = Vec::new();
                for maybe_idx in matched.into_iter().take(retained_finals) {
                    if let Some(turn_idx) = maybe_idx {
                        if let Some(raw_entry) = turns.get(turn_idx) {
                            kept.push(raw_entry.clone());
                        }
                    }
                }
                *turns = kept;
            }
        }
        if let Err(error) = atomic_write(
            &meta_path,
            Value::Obj(pairs).to_json().as_bytes(),
            false,
        ) {
            if let Err(restore_error) = atomic_write(&tx, previous_transcript.as_bytes(), false) {
                return Err(format!(
                    "cannot update session metadata: {error}; transcript rollback failed: {restore_error}"
                ));
            }
            return Err(format!("cannot update session metadata: {error}"));
        }
    }
    Ok(Some(PreparedRewind {
        prompt,
        messages: msgs,
        archived_transcript,
        previous_meta,
    }))
}

pub(crate) fn restore_prepared_rewind(dir: &Path, previous: &PreparedRewind) -> Result<(), String> {
    let cfg = agent::Config {
        session_dir: Some(dir.to_path_buf()),
        ..agent::Config::default()
    };
    let guard = agent::session_writer(&cfg)?
        .ok_or_else(|| "cannot acquire session writer lock".to_string())?;
    restore_prepared_rewind_locked(dir, previous, &guard)
}

pub(crate) fn restore_prepared_rewind_locked(
    dir: &Path,
    previous: &PreparedRewind,
    _guard: &agent::SessionWriterGuard,
) -> Result<(), String> {
    let previous_transcript = fs::read(&previous.archived_transcript)
        .map_err(|error| format!("cannot read archived session transcript: {error}"))?;
    atomic_write(
        &dir.join("transcript.json"),
        &previous_transcript,
        false,
    )?;
    match &previous.previous_meta {
        Some(raw) => atomic_write(&dir.join("meta.json"), raw.as_bytes(), false),
        None => match fs::remove_file(dir.join("meta.json")) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(format!("cannot remove temporary session metadata: {error}")),
        },
    }
}

fn archive_rewind_transcript(dir: &Path, transcript: &str) -> Result<PathBuf, String> {
    use std::io::Write;

    let archive_dir = dir.join("history");
    fs::create_dir_all(&archive_dir)
        .map_err(|error| format!("cannot create transcript history archive: {error}"))?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let seq = REWIND_ARCHIVE_SEQ.fetch_add(1, Ordering::Relaxed);
    let filename = format!("before-regenerate-{stamp}-{}-{seq}.jsonl", std::process::id());
    let target = archive_dir.join(filename);
    let tmp = archive_dir.join(format!(".{}.tmp", target.file_name().unwrap().to_string_lossy()));
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp)
        .map_err(|error| format!("cannot create transcript archive: {error}"))?;
    if let Err(error) = file.write_all(transcript.as_bytes()).and_then(|_| file.sync_all()) {
        drop(file);
        let _ = fs::remove_file(&tmp);
        return Err(format!("cannot save transcript archive: {error}"));
    }
    drop(file);
    fs::rename(&tmp, &target).map_err(|error| {
        let _ = fs::remove_file(&tmp);
        format!("cannot finalize transcript archive: {error}")
    })?;
    if let Ok(dir_file) = fs::File::open(&archive_dir) {
        let _ = dir_file.sync_all();
    }
    prune_session_history_archives(&archive_dir, &target);
    Ok(target)
}

fn prune_session_history_archives(dir: &Path, keep: &Path) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut files = Vec::new();
    let mut bytes = 0u64;
    for entry in entries.flatten() {
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let modified = meta.modified().unwrap_or(std::time::UNIX_EPOCH);
        bytes = bytes.saturating_add(meta.len());
        files.push((modified, meta.len(), entry.path()));
    }
    if files.len() <= MAX_SESSION_HISTORY_ARCHIVES
        && bytes <= MAX_SESSION_HISTORY_ARCHIVE_BYTES
    {
        return;
    }
    files.sort_by(|(mod_a, _, path_a), (mod_b, _, path_b)| {
        mod_a.cmp(mod_b).then_with(|| path_a.cmp(path_b))
    });
    let mut remaining = files.len();
    for (_, len, path) in files {
        if remaining <= MAX_SESSION_HISTORY_ARCHIVES
            && bytes <= MAX_SESSION_HISTORY_ARCHIVE_BYTES
        {
            break;
        }
        if remaining <= 1 || path == keep {
            continue;
        }
        if fs::remove_file(path).is_ok() {
            remaining -= 1;
            bytes = bytes.saturating_sub(len);
        }
    }
}

pub(crate) fn rewind_transcript_to_last_user(dir: &Path) -> Result<Option<String>, String> {
    Ok(prepare_rewind_transcript(dir)?.map(|rewind| rewind.prompt))
}

fn transcript_body(messages: &[Value]) -> String {
    messages
        .iter()
        .map(Value::to_json)
        .collect::<Vec<_>>()
        .join("\n")
}

fn visible_final_count(messages: &[Value]) -> usize {
    messages
        .iter()
        .enumerate()
        .filter(|(index, message)| is_visible_final(message, messages.get(index + 1)))
        .count()
}

/// Fork a session's `transcript.json` into a new sibling session dir without
/// modifying the original. When `up_to_final_ordinal` is `Some(k)`, stops right
/// after the `k`-th visible assistant final message (0-based).
pub(crate) fn branch_session(
    src_dir: &Path,
    up_to_final_ordinal: Option<usize>,
    workdir: &Path,
) -> Result<PathBuf, String> {
    let tx_path = src_dir.join("transcript.json");
    let msgs = agent::load_transcript_file(&tx_path);
    if msgs.is_empty() {
        return Err("Cannot branch an empty session".to_string());
    }
    let finals = collect_visible_finals(&msgs);
    let cutoff = match up_to_final_ordinal {
        Some(target_ord) => {
            let Some(final_entry) = finals.get(target_ord) else {
                return Err("That reply is no longer available in this thread.".into());
            };
            Some(final_entry.msg_index + 1)
        }
        None => None,
    };
    branch_session_slice(src_dir, &msgs, &finals, cutoff, workdir)
}

/// Fork a session up to the visible assistant reply identified by its stable
/// `reply_id`, rejecting cleanly if that historical boundary cannot be recovered
/// (for example after compaction removed the reply) or cannot be uniquely located.
pub(crate) fn branch_session_at_reply(
    src_dir: &Path,
    reply_id: &str,
    workdir: &Path,
) -> Result<PathBuf, String> {
    let target = reply_id.trim();
    if target.is_empty() {
        return Err("That reply is no longer available in this thread.".into());
    }
    let tx_path = src_dir.join("transcript.json");
    let msgs = agent::load_transcript_file(&tx_path);
    if msgs.is_empty() {
        return Err("Cannot branch an empty session".to_string());
    }
    let finals = collect_visible_finals(&msgs);
    let matching: Vec<&VisibleFinal> = finals.iter().filter(|f| f.reply_id == target).collect();
    match matching.as_slice() {
        [only] => branch_session_slice(src_dir, &msgs, &finals, Some(only.msg_index + 1), workdir),
        [] => Err("That reply is no longer available in this thread.".into()),
        _ => Err("Cannot uniquely locate that reply boundary in this thread.".into()),
    }
}

fn branch_session_slice(
    src_dir: &Path,
    msgs: &[Value],
    all_finals: &[VisibleFinal],
    cutoff: Option<usize>,
    workdir: &Path,
) -> Result<PathBuf, String> {
    let slice: &[Value] = match cutoff {
        Some(end) => &msgs[..end],
        None => msgs,
    };
    let kept_finals = visible_final_count(slice);
    let dst = agent::new_session_dir(None);
    fs::create_dir_all(&dst).map_err(|e| format!("cannot create branch dir: {e}"))?;
    let body = slice
        .iter()
        .map(|m| m.to_json())
        .collect::<Vec<_>>()
        .join("\n");
    atomic_write(&dst.join("transcript.json"), body.as_bytes(), false)
        .map_err(|e| format!("cannot write branch transcript: {e}"))?;
    let src_attach = src_dir.join("attachments");
    if src_attach.is_dir() {
        let dst_attach = dst.join("attachments");
        let _ = fs::create_dir_all(&dst_attach);
        if let Ok(rd) = fs::read_dir(&src_attach) {
            for e in rd.flatten() {
                if e.path().is_file() {
                    let _ = fs::copy(e.path(), dst_attach.join(e.file_name()));
                }
            }
        }
    }
    let orig_title = session_title(src_dir).unwrap_or_else(|| "Thread".to_string());
    let branch_title = if orig_title.starts_with("Branch · ") {
        orig_title
    } else {
        format!("Branch · {orig_title}")
    };
    let src_no_proj = session_is_no_project(src_dir);
    let effective_cwd = if src_no_proj {
        None
    } else {
        Some(
            session_cwd(src_dir)
                .map(PathBuf::from)
                .filter(|p| p.is_dir())
                .unwrap_or_else(|| workdir.to_path_buf()),
        )
    };
    let src_turn_records = read_turn_summary_records(src_dir);
    let matched_turns = match_turn_summaries(all_finals, &src_turn_records);
    let kept_turns: Vec<Value> = matched_turns
        .into_iter()
        .take(kept_finals)
        .enumerate()
        .filter_map(|(fi, maybe_ti)| {
            let rec = src_turn_records.get(maybe_ti?)?;
            let final_info = all_finals.get(fi)?;
            Some(turn_record_to_value(
                &rec.summary,
                Some(rec.reply_id.as_deref().unwrap_or(&final_info.reply_id)),
                Some(
                    rec.content_hash
                        .as_deref()
                        .unwrap_or(&final_info.content_hash),
                ),
            ))
        })
        .collect();
    let mut meta_fields = vec![
        ("title".into(), Value::str(branch_title)),
        (
            "cwd".into(),
            Value::str(
                effective_cwd
                    .as_ref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_default(),
            ),
        ),
        ("turns".into(), Value::Arr(kept_turns)),
    ];
    if src_no_proj {
        meta_fields.push(("no_project".into(), Value::Bool(true)));
    }
    write_meta_obj(&dst, meta_fields);
    if cutoff.is_none() {
        if let Some(mut ctx) = read_session_context(src_dir) {
            ctx.transcript_sig = transcript_signature(&body);
            write_session_context(&dst, &ctx);
        }
    }
    Ok(dst)
}

/// True when `meta.json` explicitly marks this session as a standalone ("No project") thread.
pub(crate) fn session_is_no_project(dir: &Path) -> bool {
    let Ok(raw) = fs::read_to_string(dir.join("meta.json")) else {
        return false;
    };
    let Ok(Value::Obj(fields)) = json::parse(&raw) else {
        return false;
    };
    if fields
        .iter()
        .any(|(k, v)| k == "no_project" && matches!(v, Value::Bool(true)))
    {
        return true;
    }
    if let Some((_, Value::Str(cwd))) = fields.iter().find(|(k, _)| k == "cwd") {
        let trimmed = cwd.trim();
        return trimmed.is_empty() || is_scratch_workdir(Path::new(trimmed));
    }
    false
}

pub(crate) fn session_cwd(dir: &Path) -> Option<String> {
    if session_is_no_project(dir) {
        return None;
    }
    let raw = fs::read_to_string(dir.join("meta.json")).ok()?;
    let Value::Obj(fields) = json::parse(&raw).ok()? else {
        return None;
    };
    fields
        .iter()
        .find(|(k, _)| k == "cwd")
        .and_then(|(_, v)| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .map(|s| {
            fs::canonicalize(&s)
                .map(|p| p.display().to_string())
                .unwrap_or(s)
        })
}

pub(crate) fn session_activity(dir: &Path) -> std::time::SystemTime {
    let dir_t = fs::metadata(dir)
        .and_then(|m| m.modified())
        .unwrap_or(std::time::UNIX_EPOCH);
    let tx_t = fs::metadata(dir.join("transcript.json"))
        .and_then(|m| m.modified())
        .unwrap_or(std::time::UNIX_EPOCH);
    if tx_t > dir_t {
        tx_t
    } else {
        dir_t
    }
}

pub(crate) fn session_title(dir: &Path) -> Option<String> {
    let raw = fs::read_to_string(dir.join("meta.json")).ok()?;
    let Value::Obj(fields) = json::parse(&raw).ok()? else {
        return None;
    };
    fields
        .iter()
        .find(|(k, _)| k == "title")
        .and_then(|(_, v)| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

pub(crate) fn write_session_meta_title(dir: &Path, cwd: &Path, title: &str) {
    let mut pairs = read_meta_obj(dir);
    pairs.retain(|(k, _)| k != "no_project");
    let set = |pairs: &mut Vec<(String, Value)>, key: &str, val: Value| {
        if let Some((_, existing)) = pairs.iter_mut().find(|(k, _)| k == key) {
            *existing = val;
        } else {
            pairs.push((key.to_string(), val));
        }
    };
    set(
        &mut pairs,
        "cwd",
        Value::str(cwd.to_string_lossy().as_ref()),
    );
    set(&mut pairs, "title", Value::str(title.trim().to_string()));
    write_meta_obj(dir, pairs);
}

pub(crate) fn write_session_meta_no_project(dir: &Path, title: &str) {
    let mut pairs = read_meta_obj(dir);
    let set = |pairs: &mut Vec<(String, Value)>, key: &str, val: Value| {
        if let Some((_, existing)) = pairs.iter_mut().find(|(k, _)| k == key) {
            *existing = val;
        } else {
            pairs.push((key.to_string(), val));
        }
    };
    set(&mut pairs, "cwd", Value::str(""));
    set(&mut pairs, "no_project", Value::Bool(true));
    set(&mut pairs, "title", Value::str(title.trim().to_string()));
    write_meta_obj(dir, pairs);
}

pub(crate) fn load_sessions(active: Option<&Path>) -> Vec<(PathBuf, String, String)> {
    let root = folk_dir().join("sessions");
    let mut entries: Vec<(PathBuf, std::time::SystemTime)> = Vec::new();
    let mut seen_names: std::collections::HashSet<std::ffi::OsString> =
        std::collections::HashSet::new();
    if let Ok(rd) = fs::read_dir(&root) {
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                if let Some(name) = p.file_name() {
                    seen_names.insert(name.to_os_string());
                }
                entries.push((p.clone(), session_activity(&p)));
            }
        }
    }
    entries.retain(|(p, _)| p.join("transcript.json").exists() || Some(p.as_path()) == active);
    entries.sort_by(|a, b| b.1.cmp(&a.1));
    entries
        .into_iter()
        .map(|(p, t)| {
            let label = session_title(&p).unwrap_or_else(|| {
                session_lines(&p)
                    .into_iter()
                    .find_map(|l| l.strip_prefix("You: ").map(clean_thread_title))
                    .unwrap_or_else(|| {
                        let name = p
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_else(|| p.display().to_string());
                        if !name.is_empty() && name.chars().all(|c| c.is_ascii_digit() || c == '-')
                        {
                            "New thread".to_string()
                        } else {
                            name
                        }
                    })
            });
            (p, truncate(&label, 80), rel_time(t))
        })
        .collect()
}

/// Extract searchable plain text from a session's transcript (user + assistant
/// content only, ignoring system prompt and tool blobs) for sidebar search.
pub(crate) fn load_session_search_text(dir: &Path) -> String {
    let tx = dir.join("transcript.json");
    let Ok(raw) = fs::read_to_string(&tx) else {
        return String::new();
    };
    let mut parts: Vec<String> = Vec::new();
    for line in raw.lines() {
        if line.trim().is_empty() {
            continue;
        }
        let Ok(v) = json::parse(line) else {
            continue;
        };
        let role = v.get_str("role").unwrap_or("");
        if role == "user" || role == "assistant" {
            let c = agent::content_text_only(&v);
            if !c.starts_with("<context_summary>") && c != agent::COMPACTION_BRIDGE_ACK {
                let flat = collapse_ws(&c);
                if !flat.is_empty() {
                    parts.push(flat);
                }
            }
        }
    }
    parts.join(" · ")
}
