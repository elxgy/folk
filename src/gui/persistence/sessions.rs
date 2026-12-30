// Session metadata, transcript replay, rewind, branch, and search text extraction.
use super::{atomic_write, field_str, folk_dir, is_scratch_workdir};
use crate::gui::modals::widget_agent::format_widget_request_display;
use crate::gui::theme::{collapse_ws, rel_time, truncate};
use folk::agent;
use folk::json::{self, Value};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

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

pub(crate) fn session_turn_summaries(dir: &Path) -> Vec<TurnSummary> {
    let Ok(raw) = fs::read_to_string(dir.join("meta.json")) else {
        return Vec::new();
    };
    let Ok(v) = json::parse(&raw) else {
        return Vec::new();
    };
    v.get("turns")
        .and_then(|t| t.as_arr())
        .map(|arr| {
            arr.iter()
                .map(|item| TurnSummary {
                    tools: item.get_num("tools").unwrap_or(0.0) as usize,
                    secs: item.get_num("secs").unwrap_or(0.0) as u64,
                    tok_s: item.get_num("tok_s").map(|x| x as f32),
                })
                .collect()
        })
        .unwrap_or_default()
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

pub(crate) fn append_session_turn_summary(dir: &Path, summary: &TurnSummary) {
    let mut pairs = read_meta_obj(dir);
    let mut turns = pairs
        .iter()
        .find(|(k, _)| k == "turns")
        .and_then(|(_, v)| v.as_arr().map(|a| a.to_vec()))
        .unwrap_or_default();
    let mut entry = vec![
        ("tools".into(), Value::Num(summary.tools as f64)),
        ("secs".into(), Value::Num(summary.secs as f64)),
    ];
    if let Some(tps) = summary.tok_s.filter(|v| v.is_finite() && *v > 0.1) {
        entry.push(("tok_s".into(), Value::Num(tps as f64)));
    }
    turns.push(Value::obj(entry));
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
    let mut out = Vec::new();
    let Ok(raw) = fs::read_to_string(dir.join("transcript.json")) else {
        return out;
    };
    let parsed: Vec<Vec<(String, Value)>> = raw
        .lines()
        .filter(|l| !l.trim().is_empty())
        .filter_map(|l| match json::parse(l) {
            Ok(Value::Obj(fields)) => Some(fields),
            _ => None,
        })
        .collect();
    let turns = session_turn_summaries(dir);
    let mut turn_idx = 0usize;
    let mut oracle_calls: HashMap<String, String> = HashMap::new();
    let mut delegate_calls: HashMap<String, String> = HashMap::new();
    for (msg_i, fields) in parsed.iter().enumerate() {
        let role = field_str(fields, "role").unwrap_or("");
        let content = field_str(fields, "content").unwrap_or("");
        match role {
            "user" => {
                let msg_val = Value::Obj(fields.clone());
                let raw_text = agent::content_text_only(&msg_val);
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
                    out.push(format!("You: {}", agent::message_display_line(&msg_val)));
                }
            }
            "assistant" => {
                if content == agent::COMPACTION_BRIDGE_ACK {
                    continue;
                }
                let has_tool_calls = fields
                    .iter()
                    .find(|(k, _)| k == "tool_calls")
                    .and_then(|(_, v)| v.as_arr())
                    .map(|a| !a.is_empty())
                    .unwrap_or(false);
                // If an internal loop pass ([Second look], [Static check], ...) immediately follows
                // this assistant message (before the next real user message), it was an intermediate
                // draft superseded by the loop — keep it collapsed inside the work group instead of
                // showing two separate agent replies.
                let followed_by_loop = !has_tool_calls
                    && parsed
                        .get(msg_i + 1)
                        .and_then(|next| {
                            if field_str(next, "role") != Some("user") {
                                return None;
                            }
                            let txt = agent::content_text_only(&Value::Obj(next.clone()));
                            Some(is_internal_loop_message(&txt))
                        })
                        .unwrap_or(false);
                if let Some(r) = field_str(fields, "reasoning_content")
                    .or_else(|| field_str(fields, "reasoning"))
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
                        if let Some(ts) = turns.get(turn_idx) {
                            out.push(format_turn_summary(ts.tools, ts.secs, ts.tok_s));
                        }
                        turn_idx += 1;
                    }
                }
            }
            "tool" => {
                let cleaned = match content.rfind("\n[harness: ") {
                    Some(i) => &content[..i],
                    None => content,
                };
                if let Some(kind) = field_str(fields, "tool_call_id")
                    .and_then(|cid| oracle_calls.remove(cid))
                {
                    out.push(format!("@oracle {kind} · Oracle\n{cleaned}"));
                } else if let Some(hdr) = field_str(fields, "tool_call_id")
                    .and_then(|cid| delegate_calls.remove(cid))
                {
                    out.push(format!("@subagent {hdr}\n{}", truncate(cleaned, 6000)));
                } else {
                    out.push(format!("> {}", truncate(cleaned, 2000)));
                }
            }
            _ => {}
        }
        if let Some((_, Value::Arr(calls))) = fields.iter().find(|(k, _)| k == "tool_calls") {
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
                        Ok(Value::Obj(fs)) => field_str(&fs, "kind")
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
                        Ok(Value::Obj(fs)) => {
                            if let Some((_, Value::Arr(tasks))) =
                                fs.iter().find(|(k, _)| k == "tasks")
                            {
                                let roles: Vec<&str> = tasks
                                    .iter()
                                    .map(|item| item.get_str("role").unwrap_or("worker"))
                                    .collect();
                                format!("parallel ({}): {}", roles.len(), roles.join(", "))
                            } else {
                                let role = field_str(&fs, "role")
                                    .map(str::trim)
                                    .filter(|s| !s.is_empty())
                                    .unwrap_or("worker");
                                let task = field_str(&fs, "task").unwrap_or("");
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
                        Ok(Value::Obj(fs)) => field_str(&fs, "path")
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .unwrap_or("file")
                            .to_string(),
                        _ => "file".to_string(),
                    };
                    out.push(format!("$ edit_file {path}"));
                } else if name == "web_fetch" {
                    let summary = match json::parse(args) {
                        Ok(Value::Obj(fs)) => {
                            let url = field_str(&fs, "url").map(str::trim).unwrap_or("");
                            let q = field_str(&fs, "query").map(str::trim).unwrap_or("");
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
                        Ok(Value::Obj(fs)) => {
                            let q = field_str(&fs, "query").map(str::trim).unwrap_or("");
                            let dom = field_str(&fs, "domain").map(str::trim).unwrap_or("");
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
                        Ok(Value::Obj(fs)) => fs
                            .iter()
                            .find(|(k, _)| k == "command")
                            .and_then(|(_, v)| v.as_str())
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
pub(crate) fn rewind_transcript_to_last_user(dir: &Path) -> Option<String> {
    let tx = dir.join("transcript.json");
    let mut msgs = agent::load_transcript_file(&tx);
    let last_user_idx = msgs.iter().rposition(|m| {
        if m.get_str("role") != Some("user") {
            return false;
        }
        let text = agent::content_text_only(m);
        !text.starts_with("<context_summary>")
            && !text.starts_with("[User steering]: ")
            && !is_internal_loop_message(&text)
    })?;
    let prompt = agent::content_text_only(&msgs[last_user_idx]);
    let removed_had_final = msgs[last_user_idx + 1..].iter().any(|m| {
        if m.get_str("role") != Some("assistant") {
            return false;
        }
        let has_tools = m
            .get("tool_calls")
            .and_then(|v| v.as_arr())
            .map(|a| !a.is_empty())
            .unwrap_or(false);
        let c = m.get_str("content").unwrap_or("");
        !has_tools && !c.trim().is_empty() && c != agent::COMPACTION_BRIDGE_ACK
    });
    msgs.truncate(last_user_idx + 1);
    let body = msgs
        .iter()
        .map(|m| m.to_json())
        .collect::<Vec<_>>()
        .join("\n");
    let _ = atomic_write(&tx, body.as_bytes(), false);
    let mut pairs = read_meta_obj(dir);
    let mut meta_changed = false;
    let before_len = pairs.len();
    pairs.retain(|(k, _)| k != "context");
    if pairs.len() != before_len {
        meta_changed = true;
    }
    if removed_had_final {
        if let Some((_, Value::Arr(ref mut turns))) = pairs.iter_mut().find(|(k, _)| k == "turns")
        {
            if !turns.is_empty() {
                turns.pop();
                meta_changed = true;
            }
        }
    }
    if meta_changed {
        write_meta_obj(dir, pairs);
    }
    Some(prompt)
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
    let is_final = |m: &Value| -> bool {
        if m.get_str("role") != Some("assistant") {
            return false;
        }
        let has_tools = m
            .get("tool_calls")
            .and_then(|v| v.as_arr())
            .map(|a| !a.is_empty())
            .unwrap_or(false);
        let c = m.get_str("content").unwrap_or("");
        !has_tools && !c.trim().is_empty() && c != agent::COMPACTION_BRIDGE_ACK
    };
    let slice: &[Value] = if let Some(target_ord) = up_to_final_ordinal {
        let mut ord = 0usize;
        let mut cut = msgs.len();
        for (i, m) in msgs.iter().enumerate() {
            if is_final(m) {
                if ord == target_ord {
                    cut = i + 1;
                    break;
                }
                ord += 1;
            }
        }
        &msgs[..cut]
    } else {
        &msgs
    };
    let kept_finals = slice.iter().filter(|m| is_final(m)).count();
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
    let src_turns = session_turn_summaries(src_dir);
    let kept_turns: Vec<Value> = src_turns
        .into_iter()
        .take(kept_finals)
        .map(|ts| {
            let mut entry = vec![
                ("tools".into(), Value::Num(ts.tools as f64)),
                ("secs".into(), Value::Num(ts.secs as f64)),
            ];
            if let Some(tps) = ts.tok_s.filter(|v| v.is_finite() && *v > 0.1) {
                entry.push(("tok_s".into(), Value::Num(tps as f64)));
            }
            Value::obj(entry)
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
    if up_to_final_ordinal.is_none() {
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
