// Slash command dispatch and custom command discovery cache.
use super::*;
use crate::gui::persistence::*;
use folk::agent;
use folk::http::parse_base_url;
use folk::snapshots;
use std::fs;
use std::thread;
use std::time::{Duration, Instant};

impl FolkApp {
    pub(crate) fn run_slash_command(&mut self, raw: &str) -> bool {
        let trimmed = raw.trim();
        let (cmd, rest) = match trimmed.split_once(char::is_whitespace) {
            Some((c, r)) => (c, r.trim()),
            None => (trimmed, ""),
        };
        match cmd {
            "/help" => {
                self.lines.push(
                    "@note Commands: /goal [task|resume|apply|status] · /passes [single|auto|critique|parallel] · /refine · /verify [cmd] · /compact [focus] · /effort low|high|xhigh|default · /oracle <question> · /oracle-plan <task> · /branch · /stash · /widget [new|edit] · /checkpoint [label] · /undo · /clear"
                        .to_string(),
                );
                true
            }
            "/goal" => {
                match agent::parse_goal_command(rest) {
                    Ok(agent::GoalCommand::OpenModal) => self.open_goal_modal(None),
                    Ok(agent::GoalCommand::Start {
                        objective,
                        check_cmd,
                        use_oracle,
                    }) => self.start_goal_run(agent::GoalRunMode::Start {
                        objective,
                        check_cmd,
                        use_oracle,
                    }),
                    Ok(agent::GoalCommand::Resume) => self.start_goal_run(agent::GoalRunMode::Resume),
                    Ok(agent::GoalCommand::Apply) => self.apply_active_goal_worktree(),
                    Ok(agent::GoalCommand::Status) => {
                        if let Some(goal) = self
                            .cfg
                            .session_dir
                            .as_deref()
                            .and_then(agent::load_goal_state)
                        {
                            let passed = goal.passed_criteria_count();
                            let total = goal.criteria.len();
                            self.lines.push(format!(
                                "@note Goal [{}] · pass {} · {}/{} criteria verified — {}",
                                goal.status.as_str(),
                                goal.iteration,
                                passed,
                                total,
                                goal.objective
                            ));
                        } else {
                            self.toast("No saved goal in this thread.", false);
                        }
                    }
                    Err(e) => self.toast(&e, true),
                }
                true
            }
            "/widget" => {
                self.run_widget_command(rest);
                true
            }
            "/branch" => {
                self.branch_current_session(None);
                true
            }
            "/stash" => {
                let to_stash = if !rest.is_empty() {
                    rest.to_string()
                } else {
                    self.composer.input.trim().to_string()
                };
                if to_stash.is_empty() || to_stash.starts_with('/') {
                    self.composer.stash_popup_open = !self.composer.stash_popup_open;
                } else {
                    self.composer.stashed_prompts.insert(0, to_stash);
                    self.composer.stashed_prompts.truncate(10);
                    self.composer.input.clear();
                    self.sync_active_draft_text();
                    let _ = save_settings(&self.settings_snapshot());
                    self.toast("Draft stashed", false);
                }
                true
            }
            "/oracle" => {
                if rest.is_empty() {
                    self.toast("Usage: /oracle <question>", true);
                    return true;
                }
                if self.cfg.session_dir.is_none() {
                    if let Err(e) = self.materialize_active_draft(Some(rest)) {
                        self.toast(&e, true);
                        return true;
                    }
                }
                let Some(sd) = self.cfg.session_dir.clone() else {
                    return true;
                };
                if self.runs.contains_key(&sd) {
                    self.toast("Wait for the current run to finish first.", true);
                    return true;
                }
                let (tx, rx) = std::sync::mpsc::channel();
                let (steer_tx, _srx) = std::sync::mpsc::channel();
                let cancel = Arc::new(AtomicBool::new(false));
                let model_label = self.cfg.oracle.model_display();
                self.runs.insert(
                    sd.clone(),
                    ActiveRun {
                        rx,
                        steer_tx,
                        cancel: cancel.clone(),
                        started: Instant::now(),
                        partial: String::new(),
                        reasoning: String::new(),
                        live_tool_cmd: None,
                        live_tool_out: String::new(),
                        live_status: Some(format!("Consulting oracle ({model_label})…")),
                        live_subagents: Vec::new(),
                        active_delegate_header: None,
                        turn_count: 0,
                        tok_chars: 0,
                        first_tok_at: None,
                        last_tok_s: None,
                        ctx_tokens: self.rp.ctx_tokens,
                        ctx_measured: self.rp.ctx_measured,
                        ctx_breakdown: self.rp.ctx_breakdown,
                        last_timings: self.last_timings.clone(),
                        lines_cache: self.lines.clone(),
                        queued: Vec::new(),
                        last_prompt: String::new(),
                        pending_question: None,
                        pending_oracle: None,
                        pending_bash: None,
                    },
                );
                let cfg = self.cfg.clone();
                let sd_bg = sd.clone();
                let question = rest.to_string();
                let req = OracleRequest {
                    kind: "question".to_string(),
                    question: question.clone(),
                    files: Vec::new(),
                    include_diff: false,
                    model_label: model_label.clone(),
                };
                let wake = self.wake.clone();
                thread::spawn(move || {
                    let t0 = Instant::now();
                    let result = agent::run_oracle(&cfg, &req, Some(&cancel));
                    if let Ok(ref reply) = result {
                        agent::append_oracle_exchange(
                            &cfg,
                            &sd_bg,
                            "question",
                            &model_label,
                            &question,
                            reply,
                        );
                    }
                    let _ = tx.send(GuiEvent::OracleDirect {
                        kind: "question".to_string(),
                        model: model_label,
                        result,
                        elapsed_secs: t0.elapsed().as_secs(),
                    });
                    let _ = tx.send(GuiEvent::Done);
                    wake.notify();
                });
                true
            }
            "/oracle-plan" | "/plan-oracle" => {
                if rest.is_empty() {
                    self.toast("Usage: /oracle-plan <task>", true);
                    return true;
                }
                if self.cfg.session_dir.is_none() {
                    if let Err(e) = self.materialize_active_draft(Some(rest)) {
                        self.toast(&e, true);
                        return true;
                    }
                }
                let Some(sd) = self.cfg.session_dir.clone() else {
                    return true;
                };
                if self.runs.contains_key(&sd) {
                    self.toast("Wait for the current run to finish first.", true);
                    return true;
                }
                let (tx, rx) = std::sync::mpsc::channel();
                let (steer_tx, _srx) = std::sync::mpsc::channel();
                let cancel = Arc::new(AtomicBool::new(false));
                let model_label = self.cfg.oracle.model_display();
                self.runs.insert(
                    sd.clone(),
                    ActiveRun {
                        rx,
                        steer_tx,
                        cancel: cancel.clone(),
                        started: Instant::now(),
                        partial: String::new(),
                        reasoning: String::new(),
                        live_tool_cmd: None,
                        live_tool_out: String::new(),
                        live_status: Some(format!("Planning with oracle ({model_label})…")),
                        live_subagents: Vec::new(),
                        active_delegate_header: None,
                        turn_count: 0,
                        tok_chars: 0,
                        first_tok_at: None,
                        last_tok_s: None,
                        ctx_tokens: self.rp.ctx_tokens,
                        ctx_measured: self.rp.ctx_measured,
                        ctx_breakdown: self.rp.ctx_breakdown,
                        last_timings: self.last_timings.clone(),
                        lines_cache: self.lines.clone(),
                        queued: Vec::new(),
                        last_prompt: rest.to_string(),
                        pending_question: None,
                        pending_oracle: None,
                        pending_bash: None,
                    },
                );
                let mut cfg = self.cfg.clone();
                cfg.session_dir = Some(sd.clone());
                let task = rest.to_string();
                let sd_bg = sd.clone();
                let wake = self.wake.clone();
                thread::spawn(move || {
                    let t0 = Instant::now();
                    let map = agent::build_repo_map(&cfg.workdir, None, None, 35);
                    let req = OracleRequest {
                        kind: "plan".to_string(),
                        question: agent::build_oracle_plan_question(&task, &map),
                        files: Vec::new(),
                        include_diff: false,
                        model_label: model_label.clone(),
                    };
                    let result = agent::run_oracle(&cfg, &req, Some(&cancel)).map(|reply| {
                        let steps = agent::parse_oracle_plan_steps(&reply);
                        let n_steps = steps.len();
                        if !steps.is_empty() {
                            let arr = Value::arr(
                                steps
                                    .into_iter()
                                    .map(|g| {
                                        Value::obj(vec![
                                            ("goal".into(), Value::str(g)),
                                            ("status".into(), Value::str("pending")),
                                        ])
                                    })
                                    .collect(),
                            );
                            let _ = agent::save_plan(&cfg, &arr);
                        }
                        agent::append_oracle_exchange(
                            &cfg,
                            &sd_bg,
                            "plan",
                            &model_label,
                            &task,
                            &reply,
                        );
                        (reply, n_steps)
                    });
                    let _ = tx.send(GuiEvent::OraclePlanReady {
                        model: model_label,
                        task,
                        result,
                        elapsed_secs: t0.elapsed().as_secs(),
                    });
                    let _ = tx.send(GuiEvent::Done);
                    wake.notify();
                });
                true
            }
            "/clear" => {
                let p = fs::canonicalize(&self.cfg.workdir)
                    .unwrap_or_else(|_| self.cfg.workdir.clone())
                    .display()
                    .to_string();
                let _ = self.open_new_thread(&p);
                true
            }
            "/passes" | "/loop" => {
                let mut parts = rest.split_whitespace();
                let Some(mode_str) = parts.next() else {
                    let wd_cur = self.cfg.workdir.clone();
                    let (cur, _) = self.effective_loop_mode_for(&wd_cur);
                    let next = cur.next();
                    self.set_active_loop_mode(next);
                    self.toast(&format!("Multi-pass: {}", next.label()), false);
                    return true;
                };
                let Some(m) = agent::LoopMode::parse_opt(mode_str) else {
                    self.toast(
                        "Pass mode must be single, auto, critique, or parallel",
                        true,
                    );
                    return true;
                };
                self.set_active_loop_mode(m);
                if let Some(p) = parts.next().and_then(|s| s.parse::<usize>().ok()) {
                    self.cfg.loop_cfg.max_passes = p.clamp(2, 4);
                    self.save_settings_live();
                }
                self.toast(&format!("Multi-pass: {}", m.label()), false);
                true
            }
            "/refine" => {
                self.set_active_loop_mode(agent::LoopMode::Auto);
                self.toast("Multi-pass: Auto (static checks + second look)", false);
                true
            }
            "/verify" => {
                self.set_active_loop_mode(agent::LoopMode::Auto);
                if !rest.is_empty() {
                    self.set_active_verify_cmd(Some(rest.to_string()));
                    self.toast(&format!("Project static check: {rest}"), false);
                } else {
                    let wd = self.cfg.workdir.clone();
                    let has_file_override = self
                        .cached_project_file(&wd)
                        .and_then(|p| p.verify_cmd)
                        .map(|v| !v.trim().is_empty())
                        .unwrap_or(false);
                    if has_file_override {
                        self.set_active_verify_cmd(Some("auto".to_string()));
                    } else {
                        self.set_active_verify_cmd(None);
                    }
                    let lbl = agent::detect_project_check_label(&wd)
                        .unwrap_or_else(|| "auto-detect".to_string());
                    self.toast(&format!("Multi-pass: Auto ({lbl})"), false);
                }
                true
            }
            "/effort" => {
                let val = if rest.eq_ignore_ascii_case("default") || rest.is_empty() {
                    ""
                } else {
                    rest
                };
                if val.eq_ignore_ascii_case("none") {
                    self.toast(
                        "Thinking effort 'none' is disabled — use low, high, xhigh, or default",
                        true,
                    );
                    return true;
                }
                if !val.is_empty() && !matches!(val, "low" | "high" | "xhigh") {
                    self.toast("Effort must be low, high, xhigh, or default", true);
                    return true;
                }
                self.set_active_reasoning_effort(val.to_string());
                self.toast(
                    &format!(
                        "Reasoning effort: {}",
                        if val.is_empty() { "server default" } else { val }
                    ),
                    false,
                );
                true
            }
            "/checkpoint" => {
                if self.cfg.session_dir.is_none() {
                    if let Err(e) = self.materialize_active_draft(None) {
                        self.toast(&e, true);
                        return true;
                    }
                }
                let Some(sd) = self.cfg.session_dir.clone() else {
                    return true;
                };
                let label = if rest.is_empty() { "manual" } else { rest };
                match snapshots::checkpoint(&self.cfg.workdir, &sd, label) {
                    Ok(snap) => {
                        let msg = format!(
                            "Saved checkpoint {} ({})",
                            &snap.commit[..snap.commit.len().min(8)],
                            snap.label
                        );
                        self.lines.push(format!("@note {msg}"));
                        self.toast(&msg, false);
                    }
                    Err(e) => self.toast(&e, true),
                }
                true
            }
            "/undo" => {
                let Some(sd) = self.cfg.session_dir.clone() else {
                    self.toast("No session checkpoints yet.", true);
                    return true;
                };
                let snaps = snapshots::list(&sd);
                if let Some(latest) = snaps.last().cloned() {
                    self.dialogs.confirm_undo = Some((sd, latest));
                } else {
                    self.toast("No checkpoints saved for this thread.", true);
                }
                true
            }
            "/compact" => {
                let Some(sd) = self.cfg.session_dir.clone() else {
                    self.toast("Nothing to compact yet.", true);
                    return true;
                };
                if self.runs.contains_key(&sd) {
                    self.toast("Wait for the current run to finish before compacting.", true);
                    return true;
                }
                let tx_path = sd.join("transcript.json");
                let mut msgs = agent::load_transcript_file(&tx_path);
                if msgs.len() <= 2 {
                    self.toast("Nothing older to compact yet.", false);
                    return true;
                }
                let (tx, rx) = std::sync::mpsc::channel();
                let (steer_tx, _srx) = std::sync::mpsc::channel();
                let cancel = Arc::new(AtomicBool::new(false));
                let run = ActiveRun {
                    rx,
                    steer_tx,
                    cancel: cancel.clone(),
                    started: Instant::now(),
                    partial: String::new(),
                    reasoning: String::new(),
                    live_tool_cmd: None,
                    live_tool_out: String::new(),
                    live_status: Some("Compacting context…".to_string()),
                    live_subagents: Vec::new(),
                    active_delegate_header: None,
                    turn_count: 0,
                    tok_chars: 0,
                    first_tok_at: None,
                    last_tok_s: None,
                    ctx_tokens: self.rp.ctx_tokens,
                    ctx_measured: self.rp.ctx_measured,
                    ctx_breakdown: self.rp.ctx_breakdown,
                    last_timings: self.last_timings.clone(),
                    lines_cache: self.lines.clone(),
                    queued: Vec::new(),
                    last_prompt: String::new(),
                    pending_question: None,
                    pending_oracle: None,
                    pending_bash: None,
                };
                self.runs.insert(sd.clone(), run);
                let cfg = self.cfg.clone();
                let window = if self.server.ctx_window > 0 {
                    self.server.ctx_window
                } else {
                    131_072
                };
                let focus = if rest.is_empty() {
                    None
                } else {
                    Some(rest.to_string())
                };
                let wake = self.wake.clone();
                thread::spawn(move || {
                    let res = match parse_base_url(&cfg.base_url) {
                        Ok(mut client) => {
                            if !cfg.api_key.is_empty() {
                                client = client.with_api_key(Some(cfg.api_key.clone()));
                            }
                            match agent::compact_messages(
                                &cfg,
                                &client,
                                &mut msgs,
                                window,
                                focus.as_deref(),
                                Some(&cancel),
                            ) {
                                Ok(detail) => {
                                    let tmp = sd.join("transcript.json.tmp");
                                    let body = msgs
                                        .iter()
                                        .map(|m| m.to_json())
                                        .collect::<Vec<_>>()
                                        .join("\n");
                                    let _ = fs::write(&tmp, body)
                                        .and_then(|_| fs::rename(&tmp, &tx_path));
                                    let tool_tok = agent::active_tool_schema_tokens(
                                        0,
                                        cfg.oracle.is_enabled(),
                                        true,
                                    );
                                    Ok((detail, agent::estimate_wire_tokens(&msgs, tool_tok)))
                                }
                                Err(e) => Err(e),
                            }
                        }
                        Err(e) => Err(e),
                    };
                    let _ = tx.send(GuiEvent::Compacted(res));
                    let _ = tx.send(GuiEvent::Done);
                    wake.notify();
                });
                true
            }
            _ => {
                let low = cmd.to_lowercase();
                if let Some(custom) = agent::load_custom_commands(&self.cfg.workdir)
                    .into_iter()
                    .find(|c| c.name == low)
                {
                    let expanded = agent::expand_custom_command(&custom, rest);
                    self.run_task(expanded);
                    true
                } else {
                    false
                }
            }
        }
    }

    pub(crate) fn cached_custom_commands(&mut self) -> Vec<agent::CustomCommand> {
        let wd = self.cfg.workdir.clone();
        let stale = match &self.caches.custom_commands {
            Some((cached_wd, at, _)) => {
                cached_wd != &wd || at.elapsed() >= Duration::from_secs(2)
            }
            None => true,
        };
        if stale {
            let cmds = agent::load_custom_commands(&wd);
            self.caches.custom_commands = Some((wd, Instant::now(), cmds));
        }
        self.caches.custom_commands
            .as_ref()
            .map(|(_, _, c)| c.clone())
            .unwrap_or_default()
    }
}
