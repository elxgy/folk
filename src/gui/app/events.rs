// Background agent event pump (`drain_events`) and live subagent progress tracker.
use super::*;
use crate::gui::persistence::*;
use crate::gui::theme::truncate;
use folk::agent::{self, AgentEvent};
use std::sync::atomic::Ordering;
use std::time::Instant;

fn parse_subagent_start_meta(rest: &str) -> (Option<i32>, bool, String) {
    let mut s = rest.trim_start();
    let mut slot_id = None;
    let mut worktree = false;
    loop {
        if let Some(after) = s.strip_prefix("[slot ") {
            if let Some(end) = after.find(']') {
                slot_id = after[..end].trim().parse::<i32>().ok();
                s = after[end + 1..].trim_start();
                continue;
            }
        }
        if let Some(after) = s.strip_prefix("[worktree]") {
            worktree = true;
            s = after.trim_start();
            continue;
        }
        break;
    }
    let task = s.strip_prefix(':').unwrap_or(s).trim().to_string();
    (slot_id, worktree, task)
}

pub(crate) fn apply_subagent_progress(list: &mut Vec<LiveSubagent>, role: &str, detail: &str) {
    if let Some(rest) = detail.strip_prefix("queued") {
        let (slot_id, worktree, task) = parse_subagent_start_meta(rest);
        list.push(LiveSubagent {
            role: role.to_string(),
            task: task.clone(),
            worktree,
            slot_id,
            status: SubagentState::Queued,
            detail: task,
            steps: 0,
            started: Instant::now(),
            finished_secs: None,
        });
        return;
    }
    if let Some(rest) = detail.strip_prefix("started") {
        let (slot_id, worktree, task) = parse_subagent_start_meta(rest);
        // Transition a matching queued entry in place when its worker slot opens up.
        if let Some(existing) = list
            .iter_mut()
            .find(|s| s.role == role && s.status == SubagentState::Queued)
        {
            existing.status = SubagentState::Running;
            existing.started = Instant::now();
            existing.finished_secs = None;
            existing.slot_id = slot_id.or(existing.slot_id);
            existing.worktree |= worktree;
            if !task.is_empty() {
                existing.task = task.clone();
                existing.detail = task;
            }
            return;
        }
        list.push(LiveSubagent {
            role: role.to_string(),
            task: task.clone(),
            worktree,
            slot_id,
            status: SubagentState::Running,
            detail: task,
            steps: 0,
            started: Instant::now(),
            finished_secs: None,
        });
        return;
    }
    let idx = list
        .iter()
        .rposition(|s| s.role == role && s.status == SubagentState::Running)
        .or_else(|| {
            list.iter()
                .rposition(|s| s.role == role && s.status == SubagentState::Queued)
        })
        .or_else(|| list.iter().rposition(|s| s.role == role));
    let Some(i) = idx else {
        let status = if detail == "done" {
            SubagentState::Done
        } else if detail.starts_with("error:") {
            SubagentState::Error
        } else {
            SubagentState::Running
        };
        list.push(LiveSubagent {
            role: role.to_string(),
            task: String::new(),
            worktree: false,
            slot_id: None,
            status,
            detail: detail.to_string(),
            steps: usize::from(status == SubagentState::Running),
            started: Instant::now(),
            finished_secs: if status == SubagentState::Running { None } else { Some(0) },
        });
        return;
    };
    let s = &mut list[i];
    if detail == "done" {
        s.status = SubagentState::Done;
        s.finished_secs = Some(s.started.elapsed().as_secs());
    } else if let Some(err) = detail.strip_prefix("error:") {
        s.status = SubagentState::Error;
        s.detail = err.trim().to_string();
        s.finished_secs = Some(s.started.elapsed().as_secs());
    } else {
        s.steps += 1;
        s.detail = detail.to_string();
    }
}



impl FolkApp {
    pub(crate) fn drain_events(&mut self) -> bool {
        let mut any = false;
        let mut finished: Vec<(PathBuf, bool, bool, Option<(String, Vec<agent::Attachment>)>)> =
            Vec::new();
        let active_sd = self.cfg.session_dir.clone();
        let mut widgets_dirty = false;
        let mut server_error = false;
        let mut toast_msg: Option<(String, bool)> = None;
        let mut persist_ctx_queue: Vec<(PathBuf, usize, bool, TurnTimings)> = Vec::new();
        let oracle_enabled = self.cfg.oracle.is_enabled();

        let keys: Vec<PathBuf> = self.runs.keys().cloned().collect();
        for sd in keys {
            let is_active = active_sd.as_deref() == Some(sd.as_path());
            let Some(run) = self.runs.get_mut(&sd) else {
                continue;
            };
            while let Ok(ev) = run.rx.try_recv() {
                any = true;
                match ev {
                    GuiEvent::InitialContext(bd) => {
                        let previous = run.ctx_breakdown.total();
                        run.ctx_tokens = if run.ctx_tokens > 0 && previous > 0 {
                            run.ctx_tokens.saturating_add(bd.total()).saturating_sub(previous)
                        } else {
                            bd.total()
                        };
                        run.ctx_breakdown = bd;
                        run.last_prompt_tokens = None;
                        run.ctx_measured = false;
                        if is_active {
                            self.rp.ctx_tokens = run.ctx_tokens;
                            self.rp.ctx_breakdown = bd;
                            self.rp.last_prompt_tokens = None;
                            self.rp.ctx_measured = false;
                        }
                    }
                    GuiEvent::Agent(AgentEvent::Turn {
                        context_tokens,
                        context_measured,
                        last_prompt_tokens,
                        breakdown: bd,
                        completion_tokens,
                        elapsed_secs,
                        timings,
                        ..
                    }) => {
                        run.ctx_tokens = context_tokens;
                        run.ctx_measured = context_measured;
                        run.last_prompt_tokens = last_prompt_tokens;
                        if bd.total() > 0 {
                            run.ctx_breakdown = bd;
                        }
                        if timings.has_data() {
                            run.last_timings = timings.clone();
                        }
                        if timings.predicted_per_second.is_finite()
                            && timings.predicted_per_second > 0.1
                        {
                            run.last_tok_s = Some(timings.predicted_per_second as f32);
                        } else if run.last_tok_s.is_none()
                            && completion_tokens > 0
                            && elapsed_secs > 0
                        {
                            run.last_tok_s = Some(completion_tokens as f32 / elapsed_secs as f32);
                        }
                        if is_active {
                            self.rp.ctx_tokens = run.ctx_tokens;
                            self.rp.ctx_measured = run.ctx_measured;
                            self.rp.last_prompt_tokens = last_prompt_tokens;
                            self.rp.ctx_breakdown = run.ctx_breakdown;
                            if timings.has_data() {
                                self.last_timings = timings;
                            }
                        }
                    }
                    GuiEvent::Agent(AgentEvent::Steer { text }) => {
                        if let Some(pos) = run.pending_steers.iter().position(|s| s == &text) {
                            run.pending_steers.remove(pos);
                        }
                        for draft in [&mut run.reasoning, &mut run.partial] {
                            if !draft.trim().is_empty() {
                                let line = format!("thinking: {}", draft.trim());
                                run.lines_cache.push(line.clone());
                                if is_active {
                                    self.lines.push(line);
                                }
                            }
                            draft.clear();
                        }
                        let line = format!("@steer {text}");
                        run.lines_cache.push(line.clone());
                        if is_active {
                            self.lines.push(line);
                        }
                    }
                    GuiEvent::Agent(AgentEvent::Oracle {
                        kind,
                        model,
                        summary,
                        elapsed_secs,
                    }) => {
                        let line = format!("@oracle {kind} · {model} · {elapsed_secs}s\n{summary}");
                        run.lines_cache.push(line.clone());
                        if is_active {
                            self.lines.push(line);
                        }
                    }
                    GuiEvent::Agent(AgentEvent::LoopProgress {
                        mode,
                        pass,
                        total,
                        detail,
                    }) => {
                        if !run.reasoning.trim().is_empty() {
                            let thought_line = format!("thinking: {}", run.reasoning.trim());
                            run.lines_cache.push(thought_line.clone());
                            if is_active {
                                self.lines.push(thought_line);
                            }
                            run.reasoning.clear();
                        }
                        run.partial.clear();
                        run.live_subagents.clear();
                        if is_active && mode == "goal" {
                            self.rp.goal_cache = None;
                            self.rp.plan_cache = None;
                        }
                        let (status_txt, log_line) = if total == 0 {
                            if pass > 0 {
                                (
                                    format!("Goal pass {pass}: {detail}"),
                                    format!("@loop {mode} · pass {pass} — {detail}"),
                                )
                            } else {
                                (
                                    format!("Goal: {detail}"),
                                    format!("@loop {mode} — {detail}"),
                                )
                            }
                        } else {
                            (
                                format!("Background pass {pass}/{total} ({mode}): {detail}"),
                                format!("@loop {mode} · {pass}/{total} — {detail}"),
                            )
                        };
                        run.live_status = Some(status_txt);
                        run.lines_cache.push(log_line.clone());
                        if is_active {
                            self.lines.push(log_line);
                        }
                    }
                    GuiEvent::AskUser { req, reply } => {
                        let len = req.options.len();
                        run.pending_question = Some((req, reply, vec![false; len], String::new()));
                        if is_active {
                            self.composer.ask_collapsed = false;
                            self.composer.ask_auto_submit_seq =
                                self.composer.ask_auto_submit_seq.wrapping_add(1);
                        } else {
                            self.unread_sessions.insert(sd.clone());
                            let title = session_title(&sd).unwrap_or_else(|| "background thread".to_string());
                            toast_msg = Some((format!("Input needed in {}", truncate(&title, 36)), false));
                        }
                    }
                    GuiEvent::ConfirmOracle { req, reply } => {
                        run.pending_oracle = Some((req, reply));
                        if !is_active {
                            self.unread_sessions.insert(sd.clone());
                            let title = session_title(&sd).unwrap_or_else(|| "background thread".to_string());
                            toast_msg = Some((format!("Approval needed in {}", truncate(&title, 36)), false));
                        }
                    }
                    GuiEvent::ConfirmBash { req, reply } => {
                        run.pending_bash = Some((req, reply));
                        if !is_active {
                            self.unread_sessions.insert(sd.clone());
                            let title = session_title(&sd).unwrap_or_else(|| "background thread".to_string());
                            toast_msg = Some((format!("Command approval in {}", truncate(&title, 36)), false));
                        }
                    }
                    GuiEvent::OracleDirect {
                        kind,
                        model,
                        result,
                        elapsed_secs,
                    } => {
                        match result {
                            Ok(reply) => {
                                let line = format!("@oracle {kind} · {model} · {elapsed_secs}s\n{reply}");
                                run.lines_cache.push(line.clone());
                                let bd = Self::read_session_wire_breakdown(&sd, oracle_enabled);
                                if bd.total() > 0 {
                                    run.ctx_tokens = bd.total();
                                    run.ctx_measured = false;
                                    run.ctx_breakdown = bd;
                                    persist_ctx_queue.push((
                                        sd.clone(),
                                        run.ctx_tokens,
                                        false,
                                        run.last_timings.clone(),
                                    ));
                                }
                                if is_active {
                                    self.lines.push(line);
                                    self.follow = true;
                                    if bd.total() > 0 {
                                        self.rp.ctx_tokens = run.ctx_tokens;
                                        self.rp.ctx_measured = false;
                                        self.rp.ctx_breakdown = run.ctx_breakdown;
                                    }
                                }
                            }
                            Err(e) => {
                                let line = format!("ERROR: Oracle failed: {e}");
                                run.lines_cache.push(line.clone());
                                if is_active {
                                    self.lines.push(line);
                                }
                            }
                        }
                        run.live_status = None;
                    }
                    GuiEvent::OraclePlanReady {
                        model,
                        task,
                        result,
                        elapsed_secs,
                    } => {
                        match result {
                            Ok((reply, step_count)) => {
                                let note = if step_count > 0 {
                                    format!(" · {step_count} steps")
                                } else {
                                    String::new()
                                };
                                let line = format!(
                                    "@oracle plan · {model} · {elapsed_secs}s{note}\n{reply}"
                                );
                                run.lines_cache.push(line.clone());
                                let bd = Self::read_session_wire_breakdown(&sd, oracle_enabled);
                                if bd.total() > 0 {
                                    run.ctx_tokens = bd.total();
                                    run.ctx_measured = false;
                                    run.ctx_breakdown = bd;
                                    persist_ctx_queue.push((
                                        sd.clone(),
                                        run.ctx_tokens,
                                        false,
                                        run.last_timings.clone(),
                                    ));
                                }
                                if is_active {
                                    self.lines.push(line);
                                    self.caches.io.clear();
                                    self.follow = true;
                                    if bd.total() > 0 {
                                        self.rp.ctx_tokens = run.ctx_tokens;
                                        self.rp.ctx_measured = false;
                                        self.rp.ctx_breakdown = run.ctx_breakdown;
                                    }
                                }
                                let exec_prompt = format!(
                                    "Execute the Oracle plan above step by step for: {task}. Update each step with the plan tool (in_progress / completed) and verify your changes."
                                );
                                run.queued.push((exec_prompt, Vec::new()));
                            }
                            Err(e) => {
                                let line = format!("ERROR: Oracle plan failed: {e}");
                                run.lines_cache.push(line.clone());
                                if is_active {
                                    self.lines.push(line);
                                }
                            }
                        }
                        run.live_status = None;
                    }
                    GuiEvent::Agent(AgentEvent::Notice { detail }
                        | AgentEvent::Pruned { detail }
                        | AgentEvent::Compaction { ok: true, detail }) => {
                        let line = format!("@step {detail}");
                        run.lines_cache.push(line.clone());
                        if is_active {
                            self.lines.push(line);
                        }
                    }
                    GuiEvent::Agent(AgentEvent::Compaction { ok: false, detail }) => {
                        let line = format!("@note {detail}");
                        run.lines_cache.push(line.clone());
                        if is_active {
                            self.lines.push(line);
                        }
                    }
                    GuiEvent::Agent(AgentEvent::ToolCall { name, command, .. }) => {
                        if name == "widget" {
                            widgets_dirty = true;
                        }
                        if is_active && name == "plan" {
                            self.rp.plan_cache = None;
                        }
                        if !run.reasoning.trim().is_empty() {
                            let line = format!("thinking: {}", run.reasoning.trim());
                            run.lines_cache.push(line.clone());
                            if is_active {
                                self.lines.push(line);
                            }
                            run.reasoning.clear();
                        }
                        run.turn_count += 1;
                        run.first_tok_at = None;
                        run.partial.clear();
                        if name == "delegate" {
                            run.live_tool_cmd = None;
                            run.live_tool_out.clear();
                            run.live_subagents.clear();
                            run.active_delegate_header = Some(command.clone());
                        } else {
                            run.live_tool_cmd = Some(command.clone());
                            run.live_tool_out.clear();
                            let line = format!("$ {command}");
                            run.lines_cache.push(line.clone());
                            if is_active {
                                self.lines.push(line);
                            }
                        }
                    }
                    GuiEvent::Agent(AgentEvent::ToolOutputChunk { chunk, .. }) => {
                        run.live_tool_out.push_str(&chunk);
                        if run.live_tool_out.len() > 8000 {
                            let mut start = run.live_tool_out.len() - 6000;
                            while start < run.live_tool_out.len()
                                && !run.live_tool_out.is_char_boundary(start)
                            {
                                start += 1;
                            }
                            run.live_tool_out.drain(..start);
                        }
                    }
                    GuiEvent::Agent(AgentEvent::ToolResult { output, .. }) => {
                        if is_active {
                            self.rp.plan_cache = None;
                            self.rp.goal_cache = None;
                        }
                        run.live_tool_cmd = None;
                        run.live_tool_out.clear();
                        let line = if let Some(hdr) = run.active_delegate_header.take() {
                            run.live_subagents.clear();
                            format!("@subagent {hdr}\n{}", truncate(&output, 6000))
                        } else {
                            format!("> {}", crate::gui::theme::tool_preview(&output))
                        };
                        run.lines_cache.push(line.clone());
                        if is_active {
                            self.lines.push(line);
                        }
                    }
                    GuiEvent::Agent(AgentEvent::SubagentProgress { role, detail }) => {
                        apply_subagent_progress(&mut run.live_subagents, &role, &detail);
                    }
                    GuiEvent::Agent(AgentEvent::Final { text }) => {
                        if is_active {
                            self.rp.goal_cache = None;
                            self.rp.plan_cache = None;
                        }
                        if !run.reasoning.trim().is_empty() {
                            let line = format!("thinking: {}", run.reasoning.trim());
                            run.lines_cache.push(line.clone());
                            if is_active {
                                self.lines.push(line);
                            }
                            run.reasoning.clear();
                        }
                        let secs = run.started.elapsed().as_secs();
                        let tok_s = run.last_tok_s.or_else(|| {
                            let decode_secs = run
                                .first_tok_at
                                .map(|t| t.elapsed().as_secs_f32())
                                .filter(|s| *s >= 0.1)
                                .unwrap_or(secs as f32);
                            if decode_secs >= 0.1 && run.tok_chars >= 12 {
                                Some((run.tok_chars as f32 / 4.0) / decode_secs)
                            } else {
                                None
                            }
                        });
                        let tools = run.turn_count;
                        let ans = format!("--- final ---\n{text}");
                        let summary_line = format_turn_summary(tools, secs, tok_s);
                        run.lines_cache.push(ans.clone());
                        run.lines_cache.push(summary_line.clone());
                        if is_active {
                            self.lines.push(ans);
                            self.lines.push(summary_line);
                            self.follow = true;
                        }
                        let reply_id = append_session_turn_summary(
                            &sd,
                            &TurnSummary { tools, secs, tok_s },
                        )
                        .unwrap_or_default();
                        self.run_reply_ids
                            .entry(sd.clone())
                            .or_default()
                            .push(reply_id.clone());
                        if is_active {
                            self.final_reply_ids.push(reply_id);
                        }
                        run.started = Instant::now();
                        run.turn_count = 0;
                        run.tok_chars = 0;
                        run.first_tok_at = None;
                        run.last_tok_s = None;
                        run.partial.clear();
                        run.live_tool_cmd = None;
                        run.live_tool_out.clear();
                        run.live_status = None;
                        run.live_subagents.clear();
                        run.active_delegate_header = None;
                    }
                    GuiEvent::Agent(AgentEvent::Delta { text }) => {
                        run.first_tok_at.get_or_insert_with(Instant::now);
                        run.tok_chars += text.len();
                        run.partial.push_str(&text);
                    }
                    GuiEvent::Agent(AgentEvent::Reasoning { text }) => {
                        run.first_tok_at.get_or_insert_with(Instant::now);
                        run.tok_chars += text.len();
                        run.reasoning.push_str(&text);
                    }
                    GuiEvent::Agent(AgentEvent::Warning { message }) => {
                        toast_msg = Some((message, true));
                    }
                    GuiEvent::Agent(AgentEvent::Error { message }) => {
                        let line = format!("ERROR: {message}");
                        run.lines_cache.push(line.clone());
                        if is_active {
                            self.lines.push(line);
                        }
                        server_error = true;
                    }
                    GuiEvent::TranscriptRewound { lines, reply_ids } => {
                        run.lines_cache = lines;
                        run.partial.clear();
                        run.reasoning.clear();
                        run.ctx_tokens = 0;
                        run.ctx_breakdown = agent::ContextBreakdown::default();
                        self.run_reply_ids.insert(sd.clone(), reply_ids.clone());
                        if is_active {
                            self.lines.clone_from(&run.lines_cache);
                            self.final_reply_ids = reply_ids;
                            self.expanded_tools.clear();
                            self.auto_expanded_tools.clear();
                        }
                    }
                    GuiEvent::ContextUpdated {
                        detail,
                        breakdown,
                        lines,
                        reply_ids,
                    } => {
                        if is_active {
                            toast_msg = Some((detail, false));
                        }
                        let Some(lines) = lines else { continue };
                        run.lines_cache = lines;
                        run.ctx_tokens = breakdown.total();
                        run.ctx_measured = false;
                        run.last_prompt_tokens = None;
                        run.ctx_breakdown = breakdown;
                        run.last_timings = TurnTimings::default();
                        if let Some(ids) = reply_ids {
                            self.run_reply_ids.insert(sd.clone(), ids.clone());
                            if is_active {
                                self.final_reply_ids = ids;
                            }
                        }
                        if is_active {
                            self.lines.clone_from(&run.lines_cache);
                            self.expanded_tools.clear();
                            self.auto_expanded_tools.clear();
                            self.rp.ctx_tokens = run.ctx_tokens;
                            self.rp.ctx_measured = false;
                            self.rp.last_prompt_tokens = None;
                            self.rp.ctx_breakdown = breakdown;
                            self.last_timings = TurnTimings::default();
                        }
                    }
                    GuiEvent::Done | GuiEvent::Failed(_) => {
                        let was_stopped = run.cancel.load(Ordering::Relaxed);
                        let failed = !was_stopped && matches!(&ev, GuiEvent::Failed(_));
                        if was_stopped {
                            if !run.reasoning.trim().is_empty() {
                                let line = format!("thinking: {}", run.reasoning.trim());
                                run.lines_cache.push(line.clone());
                                if is_active {
                                    self.lines.push(line);
                                }
                                run.reasoning.clear();
                            }
                            if !run.partial.trim().is_empty() {
                                let tail = format!("@partial {}", run.partial.trim_end());
                                run.lines_cache.push(tail.clone());
                                if is_active {
                                    self.lines.push(tail);
                                }
                                run.partial.clear();
                            }
                            run.lines_cache.push("@note Stopped.".to_string());
                            if is_active {
                                self.lines.push("@note Stopped.".to_string());
                            }
                        } else if let GuiEvent::Failed(message) = ev {
                            let line = format!("ERROR: {message}");
                            if run.lines_cache.last() != Some(&line) {
                                run.lines_cache.push(line.clone());
                                if is_active {
                                    self.lines.push(line);
                                }
                            }
                            let low = message.to_ascii_lowercase();
                            if low.contains("connection")
                                || low.contains("timed out")
                                || low.contains("http 5")
                                || low.contains("refused")
                            {
                                server_error = true;
                            }
                        }
                        if !run.pending_steers.is_empty() {
                            run.queued.insert(0, (run.pending_steers.join("\n\n"), Vec::new()));
                        }
                        let next_queued = if !failed && !was_stopped && !run.queued.is_empty() {
                            Some(run.queued.remove(0))
                        } else {
                            None
                        };
                        finished.push((sd.clone(), was_stopped, failed, next_queued));
                        break;
                    }
                }
            }
        }
        if widgets_dirty {
            let modified = mtime_of(&agent::widgets_path());
            if modified != self.rp.widgets_mtime {
                self.rp.custom = agent::load_custom_widgets();
                self.rp.widgets_unseen = self.rp.tab != RpTab::Overview;
                self.rp.widgets_mtime = modified;
                self.rp.list_cache.clear();
                self.caches.io.clear();
                self.caches.dir.clear();
            }
        }
        if server_error {
            self.server.next_auto_probe = Instant::now();
        }
        if let Some((msg, is_err)) = toast_msg {
            self.toast(&msg, is_err);
        }
        for (sd, tokens, measured, timings) in persist_ctx_queue {
            self.persist_session_context(&sd, tokens, measured, &timings);
        }
        if !finished.is_empty() {
            for (sd, was_stopped, was_failed, next_prompt) in finished {
                let is_active = self.cfg.session_dir.as_deref() == Some(sd.as_path());
                if is_active {
                    self.rp.goal_cache = None;
                    self.rp.plan_cache = None;
                }
                let removed = self.runs.remove(&sd);
                self.run_reply_ids.remove(&sd);
                if let Some(ref r) = removed {
                    let is_goal_run = r.is_goal;
                    let (bd, final_tokens, final_measured) = if was_stopped || was_failed {
                        let saved = self.read_session_context_state(&sd);
                        if is_active {
                            self.last_timings = saved.timings;
                        }
                        (saved.breakdown, saved.tokens, saved.measured)
                    } else if is_goal_run {
                        // Goal passes run in `goal-pass-N`; recompute root session transcript context
                        // cleanly instead of overwriting root `meta.json` with a pass's token count.
                        let root_bd = Self::read_session_wire_breakdown(&sd, oracle_enabled);
                        (root_bd, root_bd.total(), false)
                    } else {
                        let bd = if r.ctx_breakdown.total() > 0 && r.ctx_tokens > 0 {
                            r.ctx_breakdown
                        } else {
                            Self::read_session_wire_breakdown(&sd, oracle_enabled)
                        };
                        let (tok, meas) = if r.ctx_tokens > 0 {
                            (r.ctx_tokens, r.ctx_measured)
                        } else if bd.total() > 0 {
                            (bd.total(), false)
                        } else {
                            (r.ctx_tokens, false)
                        };
                        (bd, tok, meas)
                    };
                    if final_tokens > 0 && !was_stopped && !was_failed {
                        self.persist_session_context(&sd, final_tokens, final_measured, &r.last_timings);
                    }
                    if is_active {
                        self.rp.ctx_tokens = final_tokens;
                        self.rp.last_prompt_tokens = if is_goal_run || was_stopped || was_failed {
                            None
                        } else {
                            r.last_prompt_tokens
                        };
                        self.rp.ctx_measured = final_measured;
                        if bd.total() > 0 || final_tokens == 0 {
                            self.rp.ctx_breakdown = bd;
                        }
                        if !was_stopped && !was_failed && r.last_timings.has_data() {
                            self.last_timings = r.last_timings.clone();
                        }
                    }
                }
                let remaining_queue = removed.map(|r| r.queued).unwrap_or_default();
                if let Some((prompt, q_atts)) = next_prompt {
                    self.start_run_for_session(&sd, prompt, true, is_active, q_atts);
                    if let Some(r) = self.runs.get_mut(&sd) {
                        r.queued = remaining_queue;
                    }
                } else {
                    if !remaining_queue.is_empty() {
                        for (mut prompt, attachments) in remaining_queue.into_iter().rev() {
                            for attachment in attachments {
                                prompt.push_str(&format!("\nAttached file: {}", attachment.saved_path.display()));
                            }
                            self.composer.stashed_prompts.insert(0, prompt);
                        }
                        self.composer.stashed_prompts.truncate(10);
                        if !self.demo.mode {
                            let _ = save_settings(&self.settings_snapshot());
                        }
                        let msg = if was_failed && !was_stopped {
                            "Run failed. Queued prompts paused and moved to stash."
                        } else {
                            "Run stopped. Queued prompts moved to stash."
                        };
                        self.toast(msg, true);
                    }
                    if !is_active { self.unread_sessions.insert(sd.clone()); }
                }
            }
            if self.runs.is_empty() {
                self.server.slots_busy = None;
            }
            self.server.next_auto_probe = Instant::now();
            self.sessions = load_sessions(self.cfg.session_dir.as_deref());
            self.git.session_artifacts_cache = None;
            self.git.next_refresh = Instant::now();
        }
        any
    }
}
