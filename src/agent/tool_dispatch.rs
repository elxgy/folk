use crate::agent::bash::{detect_destructive_bash, run_bash_streaming, DestructiveCommand};
use crate::agent::edit::apply_edit_file;
use crate::agent::oracle::{run_oracle, OracleRequest};
use crate::agent::plan::save_plan;
use crate::agent::repomap::build_repo_map;
use crate::agent::runner::{is_readonly_inspection_cmd, one_line};
use crate::agent::subagent::{
    run_subagent, subagent_concurrency, worker_slot_ids, MAX_DELEGATE_BATCH,
};
use crate::agent::tools::{
    handle_context_prune, handle_web_fetch, handle_web_search, handle_widget_tool_for_project,
    parse_tool_args_lenient_tracked,
};
use crate::agent::{is_local_url, AgentEvent, Config, UserQuestionOption, UserQuestionRequest};
use crate::http::CANCELLED_ERR;
use crate::json::Value;
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

pub(crate) struct ToolDispatchCtx<'a> {
    pub cfg: &'a Config,
    pub turn: usize,
    pub window: usize,
    pub server_slots: usize,
    pub workdir_str: &'a str,
    pub eligible_prune_end: usize,
    pub cancel: &'a Option<Arc<AtomicBool>>,
    pub confirm_oracle: &'a Option<Arc<dyn Fn(OracleRequest) -> bool + Send + Sync>>,
    pub confirm_bash: &'a Option<Arc<dyn Fn(DestructiveCommand) -> bool + Send + Sync>>,
    pub ask_user:
        &'a Option<Arc<dyn Fn(UserQuestionRequest) -> Result<String, String> + Send + Sync>>,
    pub on_event: &'a (dyn Fn(&AgentEvent) + Sync),
}

pub(crate) struct ToolDispatchState<'a> {
    pub messages: &'a mut Vec<Value>,
    pub recent_calls: &'a mut Vec<(String, String, bool)>,
    pub last_tool_msg_idx: &'a mut Option<usize>,
    pub history_mutated: &'a mut bool,
    pub oracle_calls: &'a mut usize,
    pub edits_count: &'a mut usize,
    pub edit_fails: &'a mut usize,
    pub bash_calls: &'a mut usize,
    pub bash_blocked: &'a mut usize,
    pub json_repairs: &'a mut usize,
    pub subagent_in: &'a mut usize,
    pub subagent_out: &'a mut usize,
    pub did_bash: &'a mut bool,
    pub turn_all_readonly: &'a mut bool,
    pub turn_had_error: &'a mut bool,
}

fn push_tool_msg(messages: &mut Vec<Value>, id: String, content: String) -> usize {
    messages.push(Value::obj(vec![
        ("role".into(), Value::str("tool")),
        ("tool_call_id".into(), Value::str(id)),
        ("content".into(), Value::str(content)),
    ]));
    messages.len() - 1
}

pub(crate) fn dispatch_tool_call(
    ctx: &ToolDispatchCtx<'_>,
    state: &mut ToolDispatchState<'_>,
    call_idx: usize,
    call: &Value,
) {
    let is_stopped = ctx
        .cancel
        .as_ref()
        .map(|c| c.load(Ordering::Relaxed))
        .unwrap_or(false);
    let id = call.get_str("id").unwrap_or("").to_string();
    if is_stopped {
        *state.last_tool_msg_idx = Some(push_tool_msg(
            state.messages,
            id,
            "stopped by user".to_string(),
        ));
        return;
    }

    let func = call.get("function");
    let name = func.and_then(|f| f.get_str("name")).unwrap_or("");
    let args_raw = func.and_then(|f| f.get_str("arguments")).unwrap_or("");
    let args = match parse_tool_args_lenient_tracked(args_raw) {
        Ok((v, repaired)) => {
            if repaired {
                *state.json_repairs += 1;
            }
            v
        }
        Err(e) => {
            let snippet = one_line(args_raw, 160);
            let msg = format!(
                "error: invalid JSON arguments for '{name}': {e} (received: {snippet}). Fix JSON escaping and retry."
            );
            (ctx.on_event)(&AgentEvent::ToolCall {
                n: ctx.turn,
                name: name.to_string(),
                command: "invalid JSON arguments".into(),
            });
            (ctx.on_event)(&AgentEvent::ToolResult {
                n: ctx.turn,
                output: msg.clone(),
            });
            *state.last_tool_msg_idx = Some(push_tool_msg(state.messages, id, msg));
            state.recent_calls.push((name.to_string(), snippet, true));
            return;
        }
    };
    let norm_sig = args.to_json();

    match name {
        "edit_file" => handle_edit_file(ctx, state, id, &args, norm_sig),
        "repo_map" => handle_repo_map(ctx, state, id, &args),
        "web_fetch" => handle_web_fetch_call(ctx, state, call_idx, id, &args, norm_sig),
        "web_search" => handle_web_search_call(ctx, state, id, &args, norm_sig),
        "plan" => handle_plan(ctx, state, id, &args, norm_sig),
        "context_prune" => handle_context_prune_call(ctx, state, id, &args, norm_sig),
        "ask_oracle" => handle_ask_oracle(ctx, state, id, &args, norm_sig),
        "ask_user" => handle_ask_user(ctx, state, id, &args, norm_sig),
        "delegate" => handle_delegate(ctx, state, id, &args, norm_sig),
        "widget" => handle_manage_widgets(ctx, state, id, &args, norm_sig),
        "bash" => handle_bash(ctx, state, call_idx, id, &args, norm_sig),
        _ => {
            *state.last_tool_msg_idx = Some(push_tool_msg(
                state.messages,
                id,
                format!("unknown tool: {}", name),
            ));
            state.recent_calls.push((name.to_string(), norm_sig, true));
        }
    }
}

fn handle_edit_file(
    ctx: &ToolDispatchCtx<'_>,
    state: &mut ToolDispatchState<'_>,
    id: String,
    args: &Value,
    norm_sig: String,
) {
    let path_arg = args.get_str("path").unwrap_or("");
    let old_arg = args.get_str("old_str").unwrap_or("");
    let new_arg = args.get_str("new_str").unwrap_or("");
    let replace_all = matches!(args.get("replace_all"), Some(Value::Bool(true)));
    *state.turn_all_readonly = false;
    (ctx.on_event)(&AgentEvent::ToolCall {
        n: ctx.turn,
        name: "edit_file".into(),
        command: format!("edit_file {}", path_arg.trim()),
    });
    let (out, failed) = match apply_edit_file(&ctx.cfg.workdir, path_arg, old_arg, new_arg, replace_all) {
        Ok(diff) => {
            *state.edits_count += 1;
            (diff, false)
        }
        Err(err) => {
            *state.edit_fails += 1;
            *state.turn_had_error = true;
            (err, true)
        }
    };
    (ctx.on_event)(&AgentEvent::ToolResult {
        n: ctx.turn,
        output: out.clone(),
    });
    *state.last_tool_msg_idx = Some(push_tool_msg(state.messages, id, out));
    state
        .recent_calls
        .push(("edit_file".to_string(), norm_sig, failed));
}

fn handle_repo_map(
    ctx: &ToolDispatchCtx<'_>,
    state: &mut ToolDispatchState<'_>,
    id: String,
    args: &Value,
) {
    let path_f = args.get_str("path");
    let query_f = args.get_str("query");
    let max_f = args.get_num("max_files").map(|n| n as usize).unwrap_or(40);
    let label = match (path_f, query_f) {
        (Some(p), Some(q)) => format!("{p} ({q})"),
        (Some(p), None) => p.to_string(),
        (None, Some(q)) => format!("query={q}"),
        (None, None) => "workspace".to_string(),
    };
    (ctx.on_event)(&AgentEvent::ToolCall {
        n: ctx.turn,
        name: "repo_map".into(),
        command: label,
    });
    let out = build_repo_map(&ctx.cfg.workdir, path_f, query_f, max_f);
    (ctx.on_event)(&AgentEvent::ToolResult {
        n: ctx.turn,
        output: out.clone(),
    });
    *state.last_tool_msg_idx = Some(push_tool_msg(state.messages, id, out));
}

fn handle_web_fetch_call(
    ctx: &ToolDispatchCtx<'_>,
    state: &mut ToolDispatchState<'_>,
    call_idx: usize,
    id: String,
    args: &Value,
    norm_sig: String,
) {
    let url = args.get_str("url").unwrap_or("").trim();
    let query = args.get_str("query").unwrap_or("").trim();
    let urls_count = args
        .get("urls")
        .and_then(Value::as_arr)
        .map(|a| a.len())
        .unwrap_or(0);
    let label = if !url.is_empty() && !query.is_empty() {
        format!("web_fetch {url} ({})", one_line(query, 48))
    } else if !url.is_empty() {
        format!("web_fetch {url}")
    } else if urls_count > 0 {
        format!("web_fetch {urls_count} URLs")
    } else {
        format!("web_fetch {}", one_line(query, 80))
    };
    (ctx.on_event)(&AgentEvent::ToolCall {
        n: ctx.turn,
        name: "web_fetch".into(),
        command: label,
    });
    let (out, failed) = handle_web_fetch(ctx.cfg, args, ctx.turn, call_idx, ctx.cancel.as_deref());
    if failed {
        *state.turn_had_error = true;
    }
    (ctx.on_event)(&AgentEvent::ToolResult {
        n: ctx.turn,
        output: out.clone(),
    });
    *state.last_tool_msg_idx = Some(push_tool_msg(state.messages, id, out));
    state
        .recent_calls
        .push(("web_fetch".to_string(), norm_sig, failed));
}

fn handle_web_search_call(
    ctx: &ToolDispatchCtx<'_>,
    state: &mut ToolDispatchState<'_>,
    id: String,
    args: &Value,
    norm_sig: String,
) {
    let query = args.get_str("query").unwrap_or("").trim();
    let domain = args.get_str("domain").unwrap_or("").trim();
    let category = args.get_str("category").unwrap_or("").trim();
    let mut label = format!("web_search {}", one_line(query, 90));
    if !domain.is_empty() {
        label.push_str(&format!(" ({domain})"));
    } else if !category.is_empty() && !category.eq_ignore_ascii_case("general") {
        label.push_str(&format!(" ({category})"));
    }
    (ctx.on_event)(&AgentEvent::ToolCall {
        n: ctx.turn,
        name: "web_search".into(),
        command: label,
    });
    let (out, failed) = handle_web_search(ctx.cfg, args, ctx.cancel.as_deref());
    if failed {
        *state.turn_had_error = true;
    }
    (ctx.on_event)(&AgentEvent::ToolResult {
        n: ctx.turn,
        output: out.clone(),
    });
    *state.last_tool_msg_idx = Some(push_tool_msg(state.messages, id, out));
    state
        .recent_calls
        .push(("web_search".to_string(), norm_sig, failed));
}

fn handle_plan(
    ctx: &ToolDispatchCtx<'_>,
    state: &mut ToolDispatchState<'_>,
    id: String,
    args: &Value,
    norm_sig: String,
) {
    let steps = match args {
        Value::Obj(_) => args
            .get("steps")
            .and_then(|s| s.as_arr())
            .map(|a| Value::Arr(a.to_vec())),
        _ => None,
    };
    let failed = match steps {
        Some(steps) => match save_plan(ctx.cfg, &steps) {
            Ok(()) => {
                let n = steps.as_arr().map(|a| a.len()).unwrap_or(0);
                (ctx.on_event)(&AgentEvent::ToolCall {
                    n: ctx.turn,
                    name: "plan".into(),
                    command: format!("{} steps", n),
                });
                let msg = format!("plan saved: {} steps", n);
                (ctx.on_event)(&AgentEvent::ToolResult {
                    n: ctx.turn,
                    output: msg.clone(),
                });
                *state.last_tool_msg_idx = Some(push_tool_msg(state.messages, id, msg));
                false
            }
            Err(e) => {
                *state.last_tool_msg_idx =
                    Some(push_tool_msg(state.messages, id, format!("error: {}", e)));
                true
            }
        },
        None => {
            let msg = "error: invalid plan arguments: expected a JSON object with a \"steps\" array; existing plan unchanged".to_string();
            (ctx.on_event)(&AgentEvent::ToolCall {
                n: ctx.turn,
                name: "plan".into(),
                command: "invalid arguments".into(),
            });
            (ctx.on_event)(&AgentEvent::ToolResult {
                n: ctx.turn,
                output: msg.clone(),
            });
            *state.last_tool_msg_idx = Some(push_tool_msg(state.messages, id, msg));
            true
        }
    };
    state
        .recent_calls
        .push(("plan".to_string(), norm_sig, failed));
}

fn handle_context_prune_call(
    ctx: &ToolDispatchCtx<'_>,
    state: &mut ToolDispatchState<'_>,
    id: String,
    args: &Value,
    norm_sig: String,
) {
    let is_list = args
        .get("replacements")
        .and_then(|r| r.as_arr())
        .map(|a| a.is_empty())
        .unwrap_or(true);
    (ctx.on_event)(&AgentEvent::ToolCall {
        n: ctx.turn,
        name: "context_prune".into(),
        command: if is_list {
            "context_prune list".into()
        } else {
            "context_prune replace".into()
        },
    });
    let (out, pruned) = handle_context_prune(
        state.messages,
        args,
        ctx.eligible_prune_end,
        ctx.cfg.session_dir.as_deref(),
    );
    if pruned {
        *state.history_mutated = true;
        (ctx.on_event)(&AgentEvent::Compaction {
            ok: true,
            detail: out.clone(),
        });
    }
    let failed = out.starts_with("error:");
    (ctx.on_event)(&AgentEvent::ToolResult {
        n: ctx.turn,
        output: out.clone(),
    });
    *state.last_tool_msg_idx = Some(push_tool_msg(state.messages, id, out));
    state
        .recent_calls
        .push(("context_prune".to_string(), norm_sig, failed));
}

fn handle_ask_oracle(
    ctx: &ToolDispatchCtx<'_>,
    state: &mut ToolDispatchState<'_>,
    id: String,
    args: &Value,
    norm_sig: String,
) {
    let kind = args.get_str("kind").unwrap_or("question").to_string();
    let question = args.get_str("question").unwrap_or("").trim().to_string();
    let files: Vec<String> = args
        .get("files")
        .and_then(|f| f.as_arr())
        .map(|arr| {
            arr.iter()
                .filter_map(|x| x.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default();
    let include_diff = args
        .get("include_diff")
        .and_then(|v| match v {
            Value::Bool(b) => Some(*b),
            _ => None,
        })
        .unwrap_or(false);
    let model_label = ctx.cfg.oracle.model_display();
    (ctx.on_event)(&AgentEvent::ToolCall {
        n: ctx.turn,
        name: "ask_oracle".into(),
        command: format!("{kind} ({model_label}): {}", one_line(&question, 90)),
    });
    let (out, failed) = if !ctx.cfg.oracle.is_enabled() {
        (
            "error: ask_oracle is disabled (configure oracle mode in Settings or FOLK_ORACLE_MODE)."
                .to_string(),
            true,
        )
    } else if question.is_empty() {
        ("error: missing oracle question".to_string(), true)
    } else if *state.oracle_calls >= ctx.cfg.oracle.max_calls {
        (
            format!(
                "error: oracle call budget reached ({}/{}). Finish locally with what you have.",
                *state.oracle_calls, ctx.cfg.oracle.max_calls
            ),
            true,
        )
    } else {
        let req = OracleRequest {
            kind: kind.clone(),
            question,
            files,
            include_diff,
            model_label: model_label.clone(),
        };
        let approved = if ctx.cfg.oracle.mode.eq_ignore_ascii_case("confirm") {
            match ctx.confirm_oracle.as_ref() {
                Some(cb) => cb(req.clone()),
                None => false,
            }
        } else {
            true
        };
        if !approved {
            (
                if ctx.confirm_oracle.is_none() {
                    "error: oracle consultation requires confirmation (set oracle mode to 'auto' for headless runs)."
                        .to_string()
                } else {
                    "oracle consultation declined by user.".to_string()
                },
                true,
            )
        } else {
            let o_start = Instant::now();
            match run_oracle(ctx.cfg, &req, ctx.cancel.as_deref()) {
                Ok(reply) => {
                    *state.oracle_calls += 1;
                    let o_secs = o_start.elapsed().as_secs();
                    (ctx.on_event)(&AgentEvent::Oracle {
                        kind,
                        model: model_label,
                        summary: reply.clone(),
                        elapsed_secs: o_secs,
                    });
                    (reply, false)
                }
                Err(e) if e == CANCELLED_ERR => ("stopped by user".to_string(), true),
                Err(e) => (format!("error: oracle failed: {e}"), true),
            }
        }
    };
    (ctx.on_event)(&AgentEvent::ToolResult {
        n: ctx.turn,
        output: out.clone(),
    });
    *state.last_tool_msg_idx = Some(push_tool_msg(state.messages, id, out));
    state
        .recent_calls
        .push(("ask_oracle".to_string(), norm_sig, failed));
}

fn handle_ask_user(
    ctx: &ToolDispatchCtx<'_>,
    state: &mut ToolDispatchState<'_>,
    id: String,
    args: &Value,
    norm_sig: String,
) {
    let header = args.get_str("header").unwrap_or("Question").to_string();
    let question = args.get_str("question").unwrap_or("").trim().to_string();
    let multi_select = matches!(args.get("multi_select"), Some(Value::Bool(true)));
    let options: Vec<UserQuestionOption> = args
        .get("options")
        .and_then(|o| o.as_arr())
        .map(|arr| {
            arr.iter()
                .filter_map(|item| {
                    let label = item.get_str("label")?.trim().to_string();
                    if label.is_empty() {
                        return None;
                    }
                    Some(UserQuestionOption {
                        label,
                        description: item
                            .get_str("description")
                            .unwrap_or("")
                            .trim()
                            .to_string(),
                    })
                })
                .take(4)
                .collect()
        })
        .unwrap_or_default();
    (ctx.on_event)(&AgentEvent::ToolCall {
        n: ctx.turn,
        name: "ask_user".into(),
        command: one_line(&question, 100),
    });
    let (out, failed) = if question.is_empty() {
        ("error: missing question".to_string(), true)
    } else {
        match ctx.ask_user.as_ref() {
            Some(cb) => {
                let req = UserQuestionRequest {
                    header,
                    question,
                    options,
                    multi_select,
                };
                match cb(req) {
                    Ok(ans) => (format!("User answered: {ans}"), false),
                    Err(msg) => (msg, false),
                }
            }
            None => (
                "User input unavailable in non-interactive mode; make a reasonable assumption and note it."
                    .to_string(),
                true,
            ),
        }
    };
    (ctx.on_event)(&AgentEvent::ToolResult {
        n: ctx.turn,
        output: out.clone(),
    });
    *state.last_tool_msg_idx = Some(push_tool_msg(state.messages, id, out));
    state
        .recent_calls
        .push(("ask_user".to_string(), norm_sig, failed));
}

fn handle_delegate(
    ctx: &ToolDispatchCtx<'_>,
    state: &mut ToolDispatchState<'_>,
    id: String,
    args: &Value,
    norm_sig: String,
) {
    let (out, failed) = if ctx.cfg.depth >= 1 {
        (ctx.on_event)(&AgentEvent::ToolCall {
            n: ctx.turn,
            name: "delegate".into(),
            command: "rejected (depth limit)".into(),
        });
        ("error: subagent depth limit reached".to_string(), true)
    } else if let Some(tasks) = args.get("tasks").and_then(|t| t.as_arr()) {
        if tasks.is_empty() {
            ("error: tasks array is empty".to_string(), true)
        } else if tasks.len() > MAX_DELEGATE_BATCH {
            (
                format!(
                    "error: at most {} delegated subtasks allowed per batch (got {})",
                    MAX_DELEGATE_BATCH,
                    tasks.len()
                ),
                true,
            )
        } else {
            let raw_specs: Vec<(String, String, Option<String>, bool)> = tasks
                .iter()
                .map(|item| {
                    let r = item.get_str("role").unwrap_or("worker").to_string();
                    let t = item.get_str("task").unwrap_or("").to_string();
                    let e = item.get_str("effort").map(|s| s.to_string());
                    let wt = matches!(item.get("worktree"), Some(Value::Bool(true)));
                    (r, t, e, wt)
                })
                .collect();
            // Disambiguate duplicate roles in the same batch (e.g. `scout #1`, `scout #2`)
            // so progress updates and UI rows never collide while distinct roles keep clean names.
            let mut role_totals: HashMap<&str, usize> = HashMap::new();
            for (r, _, _, _) in &raw_specs {
                *role_totals.entry(r.as_str()).or_insert(0) += 1;
            }
            let mut role_seen: HashMap<&str, usize> = HashMap::new();
            let specs: Vec<(String, String, String, Option<String>, bool)> = raw_specs
                .iter()
                .map(|(r, t, e, wt)| {
                    let count = role_totals.get(r.as_str()).copied().unwrap_or(1);
                    let display = if count > 1 {
                        let n = role_seen.entry(r.as_str()).or_insert(0);
                        *n += 1;
                        format!("{r} #{n}")
                    } else {
                        r.clone()
                    };
                    (r.clone(), display, t.clone(), e.clone(), *wt)
                })
                .collect();

            let max_parallel = subagent_concurrency(ctx.server_slots)
                .min(specs.len())
                .max(1);
            let worker_slots = if is_local_url(&ctx.cfg.base_url) {
                worker_slot_ids(ctx.server_slots, ctx.cfg.slot_id, max_parallel)
            } else {
                vec![-1; max_parallel]
            };
            let roles_desc: Vec<&str> = specs.iter().map(|(_, d, _, _, _)| d.as_str()).collect();
            (ctx.on_event)(&AgentEvent::ToolCall {
                n: ctx.turn,
                name: "delegate".into(),
                command: format!("parallel ({}): {}", specs.len(), roles_desc.join(", ")),
            });
            // Announce tasks beyond the initial wave as queued so the UI shows slot scheduling.
            for (_, disp, task_txt, _, wt) in specs.iter().skip(max_parallel) {
                let wt_note = if *wt { " [worktree]" } else { "" };
                (ctx.on_event)(&AgentEvent::SubagentProgress {
                    role: disp.clone(),
                    detail: format!("queued{wt_note}: {}", one_line(task_txt, 80)),
                });
            }

            let queue: Mutex<VecDeque<usize>> = Mutex::new((0..specs.len()).collect());
            let slots_out: Mutex<Vec<Option<(String, String, usize, usize)>>> =
                Mutex::new(vec![None; specs.len()]);
            std::thread::scope(|scope| {
                for &slot_id in &worker_slots {
                    let queue_ref = &queue;
                    let specs_ref = &specs;
                    let out_ref = &slots_out;
                    let cancel_c = ctx.cancel.clone();
                    scope.spawn(move || loop {
                        let next_idx = queue_ref
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .pop_front();
                        let Some(idx) = next_idx else {
                            break;
                        };
                        let (r, disp, t, eff, wt) = &specs_ref[idx];
                        let (out, cin, cout) = if t.trim().is_empty() {
                            ("error: missing task".to_string(), 0, 0)
                        } else if cancel_c
                            .as_ref()
                            .map(|c| c.load(Ordering::Relaxed))
                            .unwrap_or(false)
                        {
                            ("subagent cancelled".to_string(), 0, 0)
                        } else {
                            run_subagent(
                                ctx.cfg,
                                r,
                                disp,
                                t,
                                eff.as_deref(),
                                *wt,
                                ctx.window,
                                slot_id,
                                cancel_c.clone(),
                                ctx.on_event,
                            )
                        };
                        if let Ok(mut g) = out_ref.lock() {
                            g[idx] = Some((disp.clone(), out, cin, cout));
                        }
                    });
                }
            });
            let results: Vec<(String, String, usize, usize)> = slots_out
                .into_inner()
                .unwrap_or_else(|e| e.into_inner())
                .into_iter()
                .enumerate()
                .map(|(i, item)| {
                    item.unwrap_or_else(|| {
                        (
                            specs[i].1.clone(),
                            "subagent thread panicked".into(),
                            0,
                            0,
                        )
                    })
                })
                .collect();
            for (_, _, cin, cout) in &results {
                *state.subagent_in += cin;
                *state.subagent_out += cout;
            }
            (
                results
                    .iter()
                    .enumerate()
                    .map(|(i, (r, text, _, _))| format!("=== [{}] {} ===\n{}", i + 1, r, text))
                    .collect::<Vec<_>>()
                    .join("\n\n"),
                false,
            )
        }
    } else {
        let role = args.get_str("role").unwrap_or("worker").to_string();
        let task = args.get_str("task").unwrap_or("").to_string();
        let eff = args.get_str("effort").map(|s| s.to_string());
        let wt = matches!(args.get("worktree"), Some(Value::Bool(true)));
        (ctx.on_event)(&AgentEvent::ToolCall {
            n: ctx.turn,
            name: "delegate".into(),
            command: format!("{}: {}", role, task),
        });
        if task.trim().is_empty() {
            ("error: missing task".to_string(), true)
        } else {
            let slot_id = if is_local_url(&ctx.cfg.base_url) {
                worker_slot_ids(ctx.server_slots, ctx.cfg.slot_id, 1)[0]
            } else {
                -1
            };
            let (text, cin, cout) = run_subagent(
                ctx.cfg,
                &role,
                &role,
                &task,
                eff.as_deref(),
                wt,
                ctx.window,
                slot_id,
                ctx.cancel.clone(),
                ctx.on_event,
            );
            *state.subagent_in += cin;
            *state.subagent_out += cout;
            (text, false)
        }
    };
    (ctx.on_event)(&AgentEvent::ToolResult {
        n: ctx.turn,
        output: out.clone(),
    });
    *state.last_tool_msg_idx = Some(push_tool_msg(state.messages, id, out));
    state
        .recent_calls
        .push(("delegate".to_string(), norm_sig, failed));
}

fn handle_manage_widgets(
    ctx: &ToolDispatchCtx<'_>,
    state: &mut ToolDispatchState<'_>,
    id: String,
    args: &Value,
    norm_sig: String,
) {
    let out = handle_widget_tool_for_project(args, Some(ctx.workdir_str));
    let action = args.get_str("action").unwrap_or("list");
    let target = args
        .get_str("name")
        .or_else(|| args.get_str("new_name"))
        .unwrap_or("");
    let command = if target.is_empty() {
        format!("widget {}", action)
    } else {
        format!("widget {} {}", action, target)
    };
    (ctx.on_event)(&AgentEvent::ToolCall {
        n: ctx.turn,
        name: "widget".into(),
        command,
    });
    (ctx.on_event)(&AgentEvent::ToolResult {
        n: ctx.turn,
        output: out.clone(),
    });
    let failed = out.starts_with("error:");
    *state.last_tool_msg_idx = Some(push_tool_msg(state.messages, id, out));
    state
        .recent_calls
        .push(("widget".to_string(), norm_sig, failed));
}

fn handle_bash(
    ctx: &ToolDispatchCtx<'_>,
    state: &mut ToolDispatchState<'_>,
    call_idx: usize,
    id: String,
    args: &Value,
    norm_sig: String,
) {
    let command = args.get_str("command").unwrap_or("").to_string();
    let timeout = args
        .get_num("timeout")
        .map(|t| t as u64)
        .unwrap_or(ctx.cfg.tool_timeout_secs);
    if command.is_empty() {
        *state.last_tool_msg_idx = Some(push_tool_msg(
            state.messages,
            id,
            "error: missing command".to_string(),
        ));
        state
            .recent_calls
            .push(("bash".to_string(), norm_sig, true));
        return;
    }
    if !ctx.cfg.allow_destructive {
        if let Some(reason) = detect_destructive_bash(&command, &ctx.cfg.workdir) {
            let req = DestructiveCommand {
                command: command.clone(),
                reason: reason.clone(),
            };
            let approved = match ctx.confirm_bash.as_ref() {
                Some(cb) => cb(req),
                None => false,
            };
            if !approved {
                *state.bash_blocked += 1;
                let msg = if ctx.confirm_bash.is_none() {
                    format!(
                        "error: blocked destructive bash command ({reason}). Re-run with --allow-destructive if intended."
                    )
                } else {
                    format!("command declined by user ({reason}).")
                };
                (ctx.on_event)(&AgentEvent::ToolCall {
                    n: ctx.turn,
                    name: "bash".to_string(),
                    command,
                });
                (ctx.on_event)(&AgentEvent::ToolResult {
                    n: ctx.turn,
                    output: msg.clone(),
                });
                *state.last_tool_msg_idx = Some(push_tool_msg(state.messages, id, msg));
                *state.turn_all_readonly = false;
                *state.turn_had_error = true;
                state
                    .recent_calls
                    .push(("bash".to_string(), norm_sig, true));
                return;
            }
        }
    }
    *state.did_bash = true;
    *state.bash_calls += 1;
    (ctx.on_event)(&AgentEvent::ToolCall {
        n: ctx.turn,
        name: "bash".to_string(),
        command: command.clone(),
    });
    let spill_path = ctx.cfg.session_dir.as_ref().map(|d| {
        d.join("outputs")
            .join(format!("t{:03}_c{:02}.txt", ctx.turn, call_idx + 1))
    });
    let on_chunk = |chunk: &str| {
        (ctx.on_event)(&AgentEvent::ToolOutputChunk {
            n: ctx.turn,
            chunk: chunk.to_string(),
        });
    };
    let (output, is_err) = run_bash_streaming(
        ctx.cfg,
        &command,
        timeout,
        ctx.cancel.as_deref(),
        spill_path.as_deref(),
        Some(&on_chunk),
    );
    if !is_readonly_inspection_cmd(&command) {
        *state.turn_all_readonly = false;
    }
    if is_err {
        *state.turn_had_error = true;
    }
    (ctx.on_event)(&AgentEvent::ToolResult {
        n: ctx.turn,
        output: output.clone(),
    });
    *state.last_tool_msg_idx = Some(push_tool_msg(state.messages, id, output));
    state
        .recent_calls
        .push(("bash".to_string(), norm_sig, is_err));
}
