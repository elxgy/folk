use crate::agent::bash::{
    check_large_bash_read, detect_destructive_bash, run_bash_streaming, DestructiveCommand,
};
use crate::agent::edit::apply_edit_file_checked;
use crate::agent::oracle::{run_oracle, validate_workspace_files, OracleRequest};
use crate::agent::plan::save_plan;
use crate::agent::repomap::{
    build_repo_map, read_workspace_range_with_session, search_workspace_literal,
};
use crate::agent::runner::{is_readonly_inspection_cmd, one_line};
use crate::agent::subagent::{
    run_subagent, subagent_concurrency, worker_slot_ids, MAX_DELEGATE_BATCH,
};
use crate::agent::tools::{
    handle_context_prune, handle_web_fetch, handle_web_search, handle_widget_tool_for_project,
    parse_tool_args_lenient_tracked, tool_catalog,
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
    pub checkpoint_focus: &'a mut Option<String>,
}

fn push_tool_msg(messages: &mut Vec<Value>, id: String, content: String) -> usize {
    messages.push(Value::obj(vec![
        ("role".into(), Value::str("tool")),
        ("tool_call_id".into(), Value::str(id)),
        ("content".into(), Value::str(content)),
    ]));
    messages.len() - 1
}

pub(crate) fn prevalidate_tool_calls(
    ctx: &ToolDispatchCtx<'_>,
    state: &mut ToolDispatchState<'_>,
    calls: &[Value],
) -> bool {
    if calls.is_empty() {
        return true;
    }
    let mut errors: Vec<Option<String>> = Vec::with_capacity(calls.len());
    let mut any_invalid = false;
    for call in calls {
        let func = call.get("function");
        let name = func.and_then(|f| f.get_str("name")).unwrap_or("");
        if !super::chat::tool_allowed(
            ctx.cfg,
            name,
            ctx.cfg.oracle.is_enabled(),
            ctx.ask_user.is_some(),
        ) {
            errors.push(Some(format!(
                "error: tool '{name}' is unavailable for this role"
            )));
            any_invalid = true;
            continue;
        }
        let args_raw = func.and_then(|f| f.get_str("arguments")).unwrap_or("");
        let parsed = match parse_tool_args_lenient_tracked(args_raw) {
            Ok((Value::Obj(pairs), _)) => Value::Obj(pairs),
            Ok(_) => {
                errors.push(Some(format!(
                    "error: arguments for '{name}' must be a JSON object"
                )));
                any_invalid = true;
                continue;
            }
            Err(e) => {
                errors.push(Some(format!(
                    "error: invalid JSON arguments for '{name}': {e} (received: {}). Fix JSON escaping and retry.",
                    one_line(args_raw, 160)
                )));
                any_invalid = true;
                continue;
            }
        };
        let schema_err = validate_tool_args(name, &parsed);
        if schema_err.is_some() {
            any_invalid = true;
        }
        errors.push(schema_err);
    }
    if !any_invalid {
        return true;
    }
    *state.turn_had_error = true;
    for (call, err) in calls.iter().zip(errors) {
        let id = call.get_str("id").unwrap_or("").to_string();
        let name = call
            .get("function")
            .and_then(|f| f.get_str("name"))
            .unwrap_or("unknown");
        let msg = err.unwrap_or_else(|| {
            "error: skipped because another tool call in the same turn had invalid arguments; no tools were executed. Fix and retry."
                .to_string()
        });
        (ctx.on_event)(&AgentEvent::ToolCall {
            n: ctx.turn,
            name: name.to_string(),
            command: "rejected (invalid turn batch)".into(),
        });
        (ctx.on_event)(&AgentEvent::ToolResult {
            n: ctx.turn,
            output: msg.clone(),
        });
        *state.last_tool_msg_idx = Some(push_tool_msg(state.messages, id, msg));
        state
            .recent_calls
            .push((name.to_string(), "invalid_batch".to_string(), true));
    }
    false
}

fn validate_tool_args(name: &str, args: &Value) -> Option<String> {
    let Some((_, def)) = tool_catalog().iter().find(|(id, _)| *id == name) else {
        return Some(format!("error: unknown tool '{name}'"));
    };
    let parameters = def.get("function")?.get("parameters")?;
    if let Err(error) = validate_schema_value(args, parameters, name) {
        return Some(error);
    }
    let required_text = |field: &str| {
        args.get_str(field)
            .filter(|text| !text.trim().is_empty())
            .map(|_| ())
            .ok_or_else(|| format!("error: {name} requires a non-empty '{field}'"))
    };
    match name {
        "bash" => parse_bash_args(args, 1).err(),
        "edit_file" => parse_edit_file_args(args).err().or_else(|| required_text("path").err()),
        "web_fetch" if required_text("url").is_err()
            && !args.get("urls").and_then(Value::as_arr).is_some_and(|urls|
                urls.iter().any(|u| u.as_str().is_some_and(|u| !u.trim().is_empty()))) =>
            Some("error: web_fetch requires a URL".into()),
        "repo_map" => match args.get_str("mode").unwrap_or("map") {
            "read" => args
                .get_str("path")
                .filter(|p| !p.trim().is_empty())
                .map(|_| ())
                .ok_or_else(|| "error: repo_map read requires path".into())
                .err(),
            "search" => required_text("query").err(),
            _ => None,
        },
        "web_search" => required_text("query").err(),
        "ask_user" => required_text("question").err(),
        "ask_oracle" => required_text("question").err(),
        "context_prune"
            if args.get_str("action") == Some("list")
                && args
                    .get("replacements")
                    .and_then(Value::as_arr)
                    .is_some_and(|items| !items.is_empty()) =>
        {
            Some(
                "error: context_prune list does not accept replacements; use action 'replace'"
                    .into(),
            )
        }
        "delegate" => {
            let roles: std::collections::HashSet<String> = crate::agent::plan::load_roles()
                .into_iter()
                .map(|(role, _)| role.to_ascii_lowercase())
                .chain(
                    [
                        "scout",
                        "researcher",
                        "reviewer",
                        "planner",
                        "worker",
                        "oracle",
                    ]
                    .map(str::to_string),
                )
                .collect();
            let valid_role = |role: &str| {
                if roles.contains(&role.to_ascii_lowercase()) {
                    Ok(())
                } else {
                    Err(format!("error: unknown subagent role '{role}'"))
                }
            };
            if let Some(tasks) = args.get("tasks").and_then(Value::as_arr) {
                if tasks.is_empty() {
                    return Some("error: delegate requires at least one task".into());
                }
                for (index, task) in tasks.iter().enumerate() {
                    let role = task.get_str("role").unwrap_or("worker");
                    if let Err(error) = valid_role(role) {
                        return Some(format!("{error} in tasks[{index}]"));
                    }
                    if task
                        .get_str("task")
                        .map_or(true, |text| text.trim().is_empty())
                    {
                        return Some(format!(
                            "error: delegate tasks[{index}] requires a non-empty 'task'"
                        ));
                    }
                }
                None
            } else if let Some(role) = args.get_str("role") {
                valid_role(role).and_then(|_| required_text("task")).err()
            } else {
                required_text("task").err()
            }
        }
        _ => None,
    }
}

fn validate_schema_value(value: &Value, schema: &Value, path: &str) -> Result<(), String> {
    let kind = schema.get_str("type").unwrap_or("");
    let valid = match kind {
        "object" => matches!(value, Value::Obj(_)),
        "array" => value.as_arr().is_some(),
        "string" => value.as_str().is_some(),
        "boolean" => matches!(value, Value::Bool(_)),
        "integer" => matches!(value, Value::Num(n) if n.is_finite() && n.fract() == 0.0),
        "number" => matches!(value, Value::Num(n) if n.is_finite()),
        _ => true,
    };
    if !valid {
        return Err(format!("error: {path} must be {kind}"));
    }
    if let Some(enums) = schema.get("enum").and_then(Value::as_arr) {
        if !enums.iter().any(|item| item == value) {
            return Err(format!("error: {path} has an unsupported value"));
        }
    }
    if let Some(items) = value.as_arr() {
        if let Some(item_schema) = schema.get("items") {
            for (i, item) in items.iter().enumerate() {
                validate_schema_value(item, item_schema, &format!("{path}[{i}]"))?;
            }
        }
    }
    if let Some(properties) = schema.get("properties").and_then(|v| match v {
        Value::Obj(p) => Some(p),
        _ => None,
    }) {
        for required in schema
            .get("required")
            .and_then(Value::as_arr)
            .unwrap_or(&[])
        {
            if let Some(key) = required.as_str() {
                if value.get(key).is_none() {
                    return Err(format!(
                        "error: {path} is missing required argument '{key}'"
                    ));
                }
            }
        }
        for (key, child) in properties {
            if let Some(child_value) = value.get(key) {
                validate_schema_value(child_value, child, &format!("{path}.{key}"))?;
            }
        }
    }
    Ok(())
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
    if !super::chat::tool_allowed(
        ctx.cfg,
        name,
        ctx.cfg.oracle.is_enabled(),
        ctx.ask_user.is_some(),
    ) {
        let message = format!("error: tool '{name}' is unavailable for this role");
        *state.turn_had_error = true;
        (ctx.on_event)(&AgentEvent::ToolCall {
            n: ctx.turn,
            name: name.to_string(),
            command: "disallowed for role".into(),
        });
        *state.last_tool_msg_idx = Some(push_tool_msg(state.messages, id, message.clone()));
        (ctx.on_event)(&AgentEvent::ToolResult {
            n: ctx.turn,
            output: message,
        });
        state
            .recent_calls
            .push((name.to_string(), "disallowed".to_string(), true));
        return;
    }
    let args_raw = func.and_then(|f| f.get_str("arguments")).unwrap_or("");
    let args = match parse_tool_args_lenient_tracked(args_raw) {
        Ok((Value::Obj(pairs), repaired)) => {
            if repaired {
                *state.json_repairs += 1;
            }
            Value::Obj(pairs)
        }
        Ok(_) => {
            let msg = format!("error: arguments for '{name}' must be a JSON object");
            *state.turn_had_error = true;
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
            state
                .recent_calls
                .push((name.to_string(), one_line(args_raw, 120), true));
            return;
        }
        Err(e) => {
            let snippet = one_line(args_raw, 160);
            let msg = format!(
                "error: invalid JSON arguments for '{name}': {e} (received: {snippet}). Fix JSON escaping and retry."
            );
            *state.turn_had_error = true;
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
        "repo_map" => handle_repo_map(ctx, state, id, &args, norm_sig),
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
            *state.turn_had_error = true;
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
    let path_arg = args.get_str("path").unwrap_or("<invalid arguments>");
    *state.turn_all_readonly = false;
    (ctx.on_event)(&AgentEvent::ToolCall {
        n: ctx.turn,
        name: "edit_file".into(),
        command: format!("edit_file {}", path_arg.trim()),
    });
    let result = parse_edit_file_args(args).and_then(
        |(path, old, new, replace_all, overwrite, expected_rev)| {
            apply_edit_file_checked(
                &ctx.cfg.workdir,
                path,
                old,
                new,
                replace_all,
                overwrite,
                expected_rev,
            )
        },
    );
    let (out, failed) = match result {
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

fn parse_edit_file_args(
    args: &Value,
) -> Result<(&str, &str, &str, bool, bool, Option<&str>), String> {
    let required = |name: &str| match args.get(name) {
        Some(Value::Str(value)) => Ok(value.as_str()),
        Some(_) => Err(format!(
            "error: edit_file argument '{name}' must be a string"
        )),
        None => Err(format!(
            "error: edit_file is missing required argument '{name}'"
        )),
    };
    let path = required("path")?;
    let old = required("old_str")?;
    let new = required("new_str")?;
    let replace_all = match args.get("replace_all") {
        None => false,
        Some(Value::Bool(value)) => *value,
        Some(_) => return Err("error: edit_file argument 'replace_all' must be a boolean".into()),
    };
    let overwrite = match args.get("overwrite") {
        None => false,
        Some(Value::Bool(value)) => *value,
        Some(_) => return Err("error: edit_file argument 'overwrite' must be a boolean".into()),
    };
    let expected_rev = match args.get("expected_rev") {
        None | Some(Value::Null) => None,
        Some(Value::Str(value)) => Some(value.as_str()),
        Some(_) => return Err("error: edit_file argument 'expected_rev' must be a string".into()),
    };
    Ok((path, old, new, replace_all, overwrite, expected_rev))
}

fn parse_bash_args(args: &Value, default_timeout: u64) -> Result<(String, u64), String> {
    let command = match args.get("command") {
        Some(Value::Str(s)) if !s.trim().is_empty() => s.clone(),
        Some(Value::Str(_)) => return Err("error: missing command".into()),
        Some(_) => return Err("error: bash argument 'command' must be a string".into()),
        None => return Err("error: missing command".into()),
    };
    let timeout = match args.get("timeout") {
        None | Some(Value::Null) => default_timeout,
        Some(Value::Num(t)) if t.is_finite() && *t >= 1.0 => (*t as u64).clamp(1, 3600),
        Some(_) => {
            return Err(
                "error: bash argument 'timeout' must be a positive number of seconds".into(),
            )
        }
    };
    Ok((command, timeout))
}

fn handle_repo_map(
    ctx: &ToolDispatchCtx<'_>,
    state: &mut ToolDispatchState<'_>,
    id: String,
    args: &Value,
    norm_sig: String,
) {
    let mode = args.get_str("mode").unwrap_or("map");
    let path_f = args.get_str("path");
    let query_f = args.get_str("query");
    let default_max_files = if mode == "search" { 256 } else { 40 };
    let max_f = args
        .get_num("max_files")
        .filter(|n| n.is_finite() && *n >= 1.0)
        .map(|n| n as usize)
        .unwrap_or(default_max_files);
    let start_line = args
        .get_num("start_line")
        .filter(|n| n.is_finite() && *n >= 1.0)
        .map(|n| n as usize)
        .unwrap_or(1);
    let max_lines = args
        .get_num("max_lines")
        .filter(|n| n.is_finite() && *n >= 1.0)
        .map(|n| n as usize)
        .unwrap_or(80);
    let cursor = args.get_str("cursor");
    let label = match mode {
        "read" => format!("read {}:{start_line}", path_f.unwrap_or("<missing path>")),
        "search" => format!("search {}", query_f.unwrap_or("<missing query>")),
        _ => match (path_f, query_f) {
            (Some(p), Some(q)) => format!("{p} ({q})"),
            (Some(p), None) => p.to_string(),
            (None, Some(q)) => format!("query={q}"),
            (None, None) => "workspace".to_string(),
        },
    };
    (ctx.on_event)(&AgentEvent::ToolCall {
        n: ctx.turn,
        name: "repo_map".into(),
        command: label,
    });
    let out = match mode {
        "read" => match path_f {
            Some(path) => read_workspace_range_with_session(
                &ctx.cfg.workdir,
                ctx.cfg.session_dir.as_deref(),
                path,
                start_line,
                max_lines,
            ),
            None => "error: repo_map read requires path".to_string(),
        },
        "search" => search_workspace_literal(
            &ctx.cfg.workdir,
            path_f,
            query_f.unwrap_or(""),
            cursor,
            max_f,
        ),
        "map" | "" => build_repo_map(&ctx.cfg.workdir, path_f, query_f, max_f),
        other => format!("error: unknown repo_map mode '{other}' (expected map, read, or search)"),
    };
    let failed = out.starts_with("error:");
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
        .push(("repo_map".to_string(), norm_sig, failed));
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
    if out.contains("saved to ") {
        if let Some(sd) = ctx.cfg.session_dir.as_deref() {
            if crate::agent::transcript::mark_expired_session_outputs(state.messages, sd) > 0 {
                *state.history_mutated = true;
            }
        }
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
    let action = args.get_str("action").unwrap_or("").trim();
    if action == "checkpoint" {
        let focus = args.get_str("focus").unwrap_or("").trim().to_string();
        let label = if focus.is_empty() {
            "context_prune checkpoint".to_string()
        } else {
            format!("context_prune checkpoint ({})", one_line(&focus, 60))
        };
        (ctx.on_event)(&AgentEvent::ToolCall {
            n: ctx.turn,
            name: "context_prune".into(),
            command: label,
        });
        let (out, failed) = if !ctx.cfg.compact {
            (
                "error: checkpoint compaction is disabled for this session".to_string(),
                true,
            )
        } else {
            *state.checkpoint_focus = Some(focus);
            (
                "checkpoint scheduled: earlier turns will be compacted into a structured checkpoint before the next turn."
                    .to_string(),
                false,
            )
        };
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
            .push(("context_prune".to_string(), norm_sig, failed));
        return;
    }
    if !action.is_empty() && !matches!(action, "list" | "replace") {
        let out = format!(
            "error: unknown context_prune action '{action}' (expected list, replace, or checkpoint)"
        );
        *state.turn_had_error = true;
        (ctx.on_event)(&AgentEvent::ToolCall {
            n: ctx.turn,
            name: "context_prune".into(),
            command: format!("context_prune {action}"),
        });
        (ctx.on_event)(&AgentEvent::ToolResult {
            n: ctx.turn,
            output: out.clone(),
        });
        *state.last_tool_msg_idx = Some(push_tool_msg(state.messages, id, out));
        state
            .recent_calls
            .push(("context_prune".to_string(), norm_sig, true));
        return;
    }
    let is_list = action == "list"
        || args
            .get("replacements")
            .and_then(|r| r.as_arr())
            .map(|a| a.is_empty())
            .unwrap_or(true);
    if action == "list" && !is_list {
        let out = "error: context_prune list does not accept replacements; use action 'replace'";
        *state.turn_had_error = true;
        (ctx.on_event)(&AgentEvent::ToolCall {
            n: ctx.turn,
            name: "context_prune".into(),
            command: "context_prune list".into(),
        });
        (ctx.on_event)(&AgentEvent::ToolResult {
            n: ctx.turn,
            output: out.into(),
        });
        *state.last_tool_msg_idx = Some(push_tool_msg(state.messages, id, out.into()));
        state
            .recent_calls
            .push(("context_prune".to_string(), norm_sig, true));
        return;
    }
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
    }
    let failed = out.starts_with("error:");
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
    } else if let Err(e) = validate_workspace_files(&ctx.cfg.workdir, &files) {
        (format!("error: oracle failed: {e}"), true)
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
                        description: item.get_str("description").unwrap_or("").trim().to_string(),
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
                        (specs[i].1.clone(), "subagent thread panicked".into(), 0, 0)
                    })
                })
                .collect();
            for (_, _, cin, cout) in &results {
                *state.subagent_in += cin;
                *state.subagent_out += cout;
            }
            let any_failed = results.iter().any(|(_, text, _, _)| {
                text.starts_with("error:")
                    || text.starts_with("subagent failed")
                    || text.starts_with("subagent thread panicked")
            });
            (
                results
                    .iter()
                    .enumerate()
                    .map(|(i, (r, text, _, _))| format!("=== [{}] {} ===\n{}", i + 1, r, text))
                    .collect::<Vec<_>>()
                    .join("\n\n"),
                any_failed,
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
            let failed = text.starts_with("error:")
                || text.starts_with("subagent failed")
                || text.starts_with("subagent thread panicked");
            (text, failed)
        }
    };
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
    let (command, timeout) = match parse_bash_args(args, ctx.cfg.tool_timeout_secs) {
        Ok(pair) => pair,
        Err(msg) => {
            *state.turn_had_error = true;
            (ctx.on_event)(&AgentEvent::ToolCall {
                n: ctx.turn,
                name: "bash".to_string(),
                command: "invalid arguments".into(),
            });
            (ctx.on_event)(&AgentEvent::ToolResult {
                n: ctx.turn,
                output: msg.clone(),
            });
            *state.last_tool_msg_idx = Some(push_tool_msg(state.messages, id, msg));
            state
                .recent_calls
                .push(("bash".to_string(), norm_sig, true));
            return;
        }
    };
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
    if let Some(redirect) =
        check_large_bash_read(&command, &ctx.cfg.workdir, ctx.cfg.session_dir.as_deref())
    {
        (ctx.on_event)(&AgentEvent::ToolCall {
            n: ctx.turn,
            name: "bash".to_string(),
            command,
        });
        (ctx.on_event)(&AgentEvent::ToolResult {
            n: ctx.turn,
            output: redirect.clone(),
        });
        *state.last_tool_msg_idx = Some(push_tool_msg(state.messages, id, redirect));
        state
            .recent_calls
            .push(("bash".to_string(), norm_sig, true));
        return;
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
    if output.contains("saved to ") {
        if let Some(sd) = ctx.cfg.session_dir.as_deref() {
            if crate::agent::transcript::mark_expired_session_outputs(state.messages, sd) > 0 {
                *state.history_mutated = true;
            }
        }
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

#[cfg(test)]
mod edit_argument_tests {
    use super::{
        dispatch_tool_call, parse_edit_file_args, prevalidate_tool_calls, ToolDispatchCtx,
        ToolDispatchState,
    };
    use crate::agent::edit::{apply_edit_file_checked, file_revision_token};
    use crate::agent::Config;
    use crate::json::Value;
    use std::fs;

    #[test]
    fn missing_old_str_and_unguarded_empty_old_str_never_overwrite_existing_file() {
        let dir = std::env::temp_dir().join(format!("folk-edit-dispatch-{}-1", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("existing.txt");
        fs::write(&file, "existing content\n").unwrap();

        let cfg = Config {
            workdir: dir.clone(),
            ..Config::default()
        };
        let workdir_str = dir.to_string_lossy().to_string();
        let on_event = |_: &crate::agent::AgentEvent| {};
        let ctx = ToolDispatchCtx {
            cfg: &cfg,
            turn: 1,
            window: 32_768,
            server_slots: 1,
            workdir_str: &workdir_str,
            eligible_prune_end: 0,
            cancel: &None,
            confirm_oracle: &None,
            confirm_bash: &None,
            ask_user: &None,
            on_event: &on_event,
        };
        let mut messages = Vec::new();
        let mut recent_calls = Vec::new();
        let mut last_tool_msg_idx = None;
        let mut history_mutated = false;
        let (mut oc, mut ec, mut ef, mut bc, mut bb, mut jr, mut si, mut so) =
            (0, 0, 0, 0, 0, 0, 0, 0);
        let (mut db, mut ro, mut err) = (false, true, false);
        let mut checkpoint_focus = None;
        let mut state = ToolDispatchState {
            messages: &mut messages,
            recent_calls: &mut recent_calls,
            last_tool_msg_idx: &mut last_tool_msg_idx,
            history_mutated: &mut history_mutated,
            oracle_calls: &mut oc,
            edits_count: &mut ec,
            edit_fails: &mut ef,
            bash_calls: &mut bc,
            bash_blocked: &mut bb,
            json_repairs: &mut jr,
            subagent_in: &mut si,
            subagent_out: &mut so,
            did_bash: &mut db,
            turn_all_readonly: &mut ro,
            turn_had_error: &mut err,
            checkpoint_focus: &mut checkpoint_focus,
        };

        // 1. Missing old_str must fail and leave file untouched.
        let missing_call = Value::obj(vec![
            ("id".into(), Value::str("c1")),
            (
                "function".into(),
                Value::obj(vec![
                    ("name".into(), Value::str("edit_file")),
                    (
                        "arguments".into(),
                        Value::str(r#"{"path":"existing.txt","new_str":"replacement"}"#),
                    ),
                ]),
            ),
        ]);
        dispatch_tool_call(&ctx, &mut state, 0, &missing_call);
        assert_eq!(fs::read_to_string(&file).unwrap(), "existing content\n");
        assert!(state.messages[0]
            .get_str("content")
            .unwrap()
            .contains("missing required argument 'old_str'"));

        // 2. Empty old_str on an existing file without overwrite:true must fail.
        let empty_call = Value::obj(vec![
            ("id".into(), Value::str("c2")),
            (
                "function".into(),
                Value::obj(vec![
                    ("name".into(), Value::str("edit_file")),
                    (
                        "arguments".into(),
                        Value::str(
                            r#"{"path":"existing.txt","old_str":"","new_str":"replacement"}"#,
                        ),
                    ),
                ]),
            ),
        ]);
        dispatch_tool_call(&ctx, &mut state, 1, &empty_call);
        assert_eq!(fs::read_to_string(&file).unwrap(), "existing content\n");
        assert!(state.messages[1]
            .get_str("content")
            .unwrap()
            .contains("overwrite: true"));

        // 3. Stale expected_rev fails; matching expected_rev + overwrite:true succeeds.
        assert!(apply_edit_file_checked(
            &dir,
            "existing.txt",
            "",
            "replacement\n",
            false,
            true,
            Some("rev:0:0"),
        )
        .unwrap_err()
        .contains("changed on disk"));
        let rev = file_revision_token(&file).unwrap();
        assert!(apply_edit_file_checked(
            &dir,
            "existing.txt",
            "",
            "replacement\n",
            false,
            true,
            Some(&rev),
        )
        .is_ok());
        assert_eq!(fs::read_to_string(&file).unwrap(), "replacement\n");

        // 4. Multi-call batch with invalid call #2 aborts whole turn with zero disk edits.
        let good_edit = Value::obj(vec![
            ("id".into(), Value::str("b1")),
            (
                "function".into(),
                Value::obj(vec![
                    ("name".into(), Value::str("edit_file")),
                    (
                        "arguments".into(),
                        Value::str(
                            r#"{"path":"existing.txt","old_str":"replacement","new_str":"mutated"}"#,
                        ),
                    ),
                ]),
            ),
        ]);
        let bad_second = Value::obj(vec![
            ("id".into(), Value::str("b2")),
            (
                "function".into(),
                Value::obj(vec![
                    ("name".into(), Value::str("repo_map")),
                    ("arguments".into(), Value::str(r#"{"mode":"read"}"#)),
                ]),
            ),
        ]);
        assert!(!prevalidate_tool_calls(
            &ctx,
            &mut state,
            &[good_edit, bad_second]
        ));
        assert_eq!(fs::read_to_string(&file).unwrap(), "replacement\n");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn empty_old_str_is_accepted_only_when_explicitly_present() {
        let args = Value::obj(vec![
            ("path".into(), Value::str("new.txt")),
            ("old_str".into(), Value::str("")),
            ("new_str".into(), Value::str("new file")),
        ]);
        assert_eq!(parse_edit_file_args(&args).unwrap().1, "");
    }

    #[test]
    fn validates_every_tool_schema_and_preserves_custom_role_allowlist() {
        assert!(super::validate_tool_args(
            "repo_map",
            &Value::obj(vec![("mode".into(), Value::str("read"))])
        )
        .is_some());
        assert!(super::validate_tool_args(
            "context_prune",
            &Value::obj(vec![
                ("action".into(), Value::str("list")),
                (
                    "replacements".into(),
                    Value::arr(vec![Value::obj(vec![
                        ("id".into(), Value::str("obs-old")),
                        ("summary".into(), Value::str("short")),
                    ])])
                ),
            ])
        )
        .is_some());
        assert!(super::validate_tool_args(
            "delegate",
            &Value::obj(vec![
                ("role".into(), Value::str("reviewr")),
                ("task".into(), Value::str("inspect code")),
            ])
        )
        .unwrap()
        .contains("unknown subagent role"));
        let configured_role = crate::agent::plan::load_roles().remove(0).0;
        let custom = Value::obj(vec![
            ("role".into(), Value::str(configured_role)),
            ("task".into(), Value::str("inspect code")),
        ]);
        assert!(super::validate_tool_args("delegate", &custom).is_none());
        for role in [
            "scout",
            "researcher",
            "reviewer",
            "planner",
            "worker",
            "oracle",
        ] {
            assert!(super::validate_tool_args(
                "delegate",
                &Value::obj(vec![
                    ("role".into(), Value::str(role)),
                    ("task".into(), Value::str("inspect code")),
                ])
            )
            .is_none());
        }
    }

    #[test]
    fn handle_bash_redirects_large_read_with_outline_and_oracle_blocks_secrets_before_confirm() {
        let dir = std::env::temp_dir().join(format!(
            "folk-dispatch-guards-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("src")).unwrap();
        let mut big = String::from("pub struct GuardDemo;\npub fn target_symbol() {}\n");
        for i in 0..340 {
            big.push_str(&format!("// padding line {i}\n"));
        }
        fs::write(dir.join("src/big.rs"), &big).unwrap();
        fs::write(dir.join(".env"), "API_KEY=super-secret\n").unwrap();

        let mut cfg = Config {
            workdir: dir.clone(),
            ..Config::default()
        };
        cfg.oracle.mode = "confirm".into();
        let workdir_str = dir.to_string_lossy().to_string();
        let on_event = |_: &crate::agent::AgentEvent| {};
        let confirm_called = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let confirm_flag = confirm_called.clone();
        let confirm_oracle: Option<
            std::sync::Arc<dyn Fn(crate::agent::oracle::OracleRequest) -> bool + Send + Sync>,
        > = Some(std::sync::Arc::new(move |_| {
            confirm_flag.store(true, std::sync::atomic::Ordering::Relaxed);
            true
        }));
        let ctx = ToolDispatchCtx {
            cfg: &cfg,
            turn: 1,
            window: 32_768,
            server_slots: 1,
            workdir_str: &workdir_str,
            eligible_prune_end: 0,
            cancel: &None,
            confirm_oracle: &confirm_oracle,
            confirm_bash: &None,
            ask_user: &None,
            on_event: &on_event,
        };
        let mut messages = Vec::new();
        let mut recent_calls = Vec::new();
        let mut last_tool_msg_idx = None;
        let mut history_mutated = false;
        let (mut oc, mut ec, mut ef, mut bc, mut bb, mut jr, mut si, mut so) =
            (0, 0, 0, 0, 0, 0, 0, 0);
        let (mut db, mut ro, mut err) = (false, true, false);
        let mut checkpoint_focus = None;
        let mut state = ToolDispatchState {
            messages: &mut messages,
            recent_calls: &mut recent_calls,
            last_tool_msg_idx: &mut last_tool_msg_idx,
            history_mutated: &mut history_mutated,
            oracle_calls: &mut oc,
            edits_count: &mut ec,
            edit_fails: &mut ef,
            bash_calls: &mut bc,
            bash_blocked: &mut bb,
            json_repairs: &mut jr,
            subagent_in: &mut si,
            subagent_out: &mut so,
            did_bash: &mut db,
            turn_all_readonly: &mut ro,
            turn_had_error: &mut err,
            checkpoint_focus: &mut checkpoint_focus,
        };

        // 1. Large `cat` is redirected without spawning bash, preserving inline symbol outline.
        let cat_call = Value::obj(vec![
            ("id".into(), Value::str("b-cat")),
            (
                "function".into(),
                Value::obj(vec![
                    ("name".into(), Value::str("bash")),
                    (
                        "arguments".into(),
                        Value::str(r#"{"command":"cat src/big.rs"}"#),
                    ),
                ]),
            ),
        ]);
        dispatch_tool_call(&ctx, &mut state, 0, &cat_call);
        assert_eq!(*state.bash_calls, 0, "guard should intercept before spawning bash");
        assert!(!*state.did_bash);
        assert!(*state.turn_all_readonly);
        assert!(!*state.turn_had_error);
        let cat_msg = state.messages[0].get_str("content").unwrap();
        assert!(cat_msg.contains("Large file read redirected"), "{cat_msg}");
        assert!(cat_msg.contains("342 lines"), "{cat_msg}");
        assert!(cat_msg.contains("target_symbol"), "{cat_msg}");
        assert!(cat_msg.contains("repo_map"), "{cat_msg}");
        assert_eq!(state.recent_calls.last().unwrap().2, true);

        // 2. Targeted `head -n 20` on the same large file executes normally.
        let head_call = Value::obj(vec![
            ("id".into(), Value::str("b-head")),
            (
                "function".into(),
                Value::obj(vec![
                    ("name".into(), Value::str("bash")),
                    (
                        "arguments".into(),
                        Value::str(r#"{"command":"head -n 20 src/big.rs"}"#),
                    ),
                ]),
            ),
        ]);
        dispatch_tool_call(&ctx, &mut state, 1, &head_call);
        assert_eq!(*state.bash_calls, 1);
        let head_msg = state.messages[1].get_str("content").unwrap();
        assert!(head_msg.contains("pub struct GuardDemo;"), "{head_msg}");

        // 3. `ask_oracle` rejects `.env` before even invoking confirmation callback.
        let oracle_call = Value::obj(vec![
            ("id".into(), Value::str("o-env")),
            (
                "function".into(),
                Value::obj(vec![
                    ("name".into(), Value::str("ask_oracle")),
                    (
                        "arguments".into(),
                        Value::str(r#"{"kind":"debug","question":"check config","files":[".env"]}"#),
                    ),
                ]),
            ),
        ]);
        dispatch_tool_call(&ctx, &mut state, 2, &oracle_call);
        assert!(
            !confirm_called.load(std::sync::atomic::Ordering::Relaxed),
            "secret files must be rejected before asking user confirmation"
        );
        let oracle_msg = state.messages[2].get_str("content").unwrap();
        assert!(oracle_msg.contains("oracle blocked sensitive file"), "{oracle_msg}");

        let _ = fs::remove_dir_all(&dir);
    }
}
