// Per-session background agent runner, steering, queueing, retry, and branching.
use super::sessions::LoadedSessionContext;
use super::*;
use crate::gui::modals::widget_agent::{format_widget_request_display, is_widget_agent_request};
use crate::gui::persistence::*;
use folk::agent::{self, AgentEvent, AgentHooks};
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Instant;

impl FolkApp {
    pub(crate) fn steer_active_run(&mut self, text: String) -> bool {
        let Some(run) = self.cfg.session_dir.as_ref().and_then(|dir| self.runs.get_mut(dir)) else {
            return false;
        };
        let text = text.trim();
        if text.is_empty() || run.steer_tx.send(text.to_owned()).is_err() {
            return false;
        }
        run.pending_steers.push(text.to_owned());
        true
    }

    pub(crate) fn queue_followup(&mut self, task: String) {
        if task.trim().is_empty() && self.composer.pending_attachments.is_empty() {
            return;
        }
        let Some(sd) = self.cfg.session_dir.clone() else {
            return;
        };
        if !self.runs.contains_key(&sd) {
            return;
        }
        if !self.composer.pending_attachments.is_empty() {
            self.migrate_pending_attachments(&sd);
        }
        let atts = std::mem::take(&mut self.composer.pending_attachments);
        self.composer.pending_attachment_sources.clear();
        if let Some(run) = self.runs.get_mut(&sd) {
            run.queued.push((task, atts));
            self.toast("Queued follow-up", false);
        }
    }

    pub(crate) fn branch_current_session(&mut self, up_to_final_ordinal: Option<usize>) {
        let Some(src) = self.cfg.session_dir.clone() else {
            self.toast("Nothing to branch yet.", true);
            return;
        };
        if self.runs.contains_key(&src) {
            self.toast("Wait for the current turn to finish before branching.", true);
            return;
        }
        match branch_session(&src, up_to_final_ordinal, &self.cfg.workdir) {
            Ok(new_dir) => {
                self.sessions = load_sessions(Some(&new_dir));
                self.open_session(&new_dir);
                self.toast("Branched into a new thread", false);
            }
            Err(e) => self.toast(&e, true),
        }
    }

    pub(crate) fn branch_current_session_at_reply(&mut self, reply_id: &str) {
        let Some(src) = self.cfg.session_dir.clone() else {
            self.toast("Nothing to branch yet.", true);
            return;
        };
        if self.runs.contains_key(&src) {
            self.toast("Wait for the current turn to finish before branching.", true);
            return;
        }
        match branch_session_at_reply(&src, reply_id, &self.cfg.workdir) {
            Ok(new_dir) => {
                self.sessions = load_sessions(Some(&new_dir));
                self.open_session(&new_dir);
                self.toast("Branched into a new thread", false);
            }
            Err(e) => self.toast(&e, true),
        }
    }

    pub(crate) fn active_is_running(&self) -> bool {
        self.cfg
            .session_dir
            .as_ref()
            .map(|sd| self.runs.contains_key(sd))
            .unwrap_or(false)
    }

    pub(crate) fn stop_active_run(&self) {
        if let Some(sd) = &self.cfg.session_dir {
            if let Some(run) = self.runs.get(sd) {
                run.cancel.store(true, Ordering::Relaxed);
            }
        }
    }


    pub(crate) fn start_run_for_session(
        &mut self,
        sd: &Path,
        task: String,
        echo_user: bool,
        sync_active_ui: bool,
        queued_attachments: Vec<agent::Attachment>,
    ) {
        self.start_run_for_session_inner(sd, task, echo_user, sync_active_ui, queued_attachments, false);
    }

    fn start_run_for_session_inner(
        &mut self,
        sd: &Path,
        task: String,
        echo_user: bool,
        sync_active_ui: bool,
        queued_attachments: Vec<agent::Attachment>,
        regenerate_last: bool,
    ) {
        let mut cfg = self.cfg.clone();
        if cfg.context_window == 0 && self.server.ctx_window > 0 {
            cfg.context_window = self.server.ctx_window;
        }
        if cfg.server_slots == 0 && self.server.slots > 0 {
            cfg.server_slots = self.server.slots;
        }
        cfg.session_dir = Some(sd.to_path_buf());
        let is_no_proj = session_is_no_project(sd)
            || (self.no_project_active && self.cfg.session_dir.as_deref() == Some(sd));
        if is_no_proj {
            cfg.workdir = ensure_scratch_workdir();
        } else if let Some(cwd) = session_cwd(sd) {
            if let Ok(c) = fs::canonicalize(&cwd) {
                if c.is_dir() {
                    cfg.workdir = c;
                }
            }
        }
        let widget_request = is_widget_agent_request(&task);
        cfg.loop_cfg.mode = if widget_request {
            agent::LoopMode::Off
        } else {
            self.effective_loop_mode_for(&cfg.workdir).0
        };
        cfg.reasoning_effort = self.effective_reasoning_effort_for(&cfg.workdir).0;
        if is_no_proj {
            cfg.loop_cfg.verify_cmd = "off".to_string();
        } else if cfg.loop_cfg.verify_cmd.trim().is_empty() {
            let key = Self::canonical_project_key(&cfg.workdir);
            if let Some(vc) = self
                .project_settings
                .get(&key)
                .and_then(|p| p.verify_cmd.clone())
            {
                cfg.loop_cfg.verify_cmd = vc;
            }
        }
        let (mut lines_cache, initial_reply_ids) = if sync_active_ui {
            (self.lines.clone(), self.final_reply_ids.clone())
        } else {
            let msgs = agent::load_transcript_file(&sd.join("transcript.json"));
            (
                session_lines_from_messages(sd, &msgs),
                session_final_reply_ids_from_messages(&msgs),
            )
        };
        self.run_reply_ids.insert(sd.to_path_buf(), initial_reply_ids);
        // Drain pending composer attachments ONLY for interactive foreground sends
        // so background queued follow-ups never steal attachments from another thread.
        let mut attachments = queued_attachments;
        if sync_active_ui && echo_user && !widget_request {
            self.migrate_pending_attachments(sd);
            self.composer.pending_attachment_sources.clear();
            for a in std::mem::take(&mut self.composer.pending_attachments) {
                if !attachments.iter().any(|x| x.saved_path == a.saved_path) {
                    attachments.push(a);
                }
            }
        }
        if echo_user {
            let (_, mentions) =
                agent::expand_file_mentions(&cfg.workdir, Some(sd), &task);
            for m in mentions {
                if !attachments.iter().any(|a| a.saved_path == m.saved_path) {
                    attachments.push(m);
                }
            }
        }
        if echo_user {
            let user_msg_val = agent::build_user_message(&task, &attachments);
            let display = format_widget_request_display(&task)
                .unwrap_or_else(|| agent::message_display_line(&user_msg_val));
            let line = format!("You: {display}");
            lines_cache.push(line.clone());
            if sync_active_ui {
                self.lines.push(line);
                self.composer.last_prompt = Some(task.clone());
            }
        } else if sync_active_ui {
            self.composer.last_prompt = Some(task.clone());
        }
        // Ensure CLI / `--demo --session` runs always persist canonical `cwd` (or `no_project`)
        // and a clean title in meta.json so the sidebar groups them properly.
        let need_cwd = !regenerate_last && !is_no_proj && session_cwd(sd).is_none();
        let need_title = !regenerate_last && session_title(sd).is_none();
        if need_cwd || need_title {
            let title_seed = if need_title {
                let title_src = format_widget_request_display(&task);
                let first_line = title_src
                    .as_deref()
                    .unwrap_or(&task)
                    .lines()
                    .find(|l| !l.trim().is_empty())
                    .unwrap_or("");
                let cleaned = clean_thread_title(first_line);
                if cleaned == "New thread" && !attachments.is_empty() {
                    format!("Attached {}", attachments[0].name)
                } else {
                    cleaned
                }
            } else {
                session_title(sd).unwrap_or_else(|| "New thread".to_string())
            };
            if is_no_proj {
                write_session_meta_no_project(sd, &title_seed);
                self.side.expanded_projects.insert(NO_PROJECT_KEY.to_string());
            } else {
                let canon_wd =
                    fs::canonicalize(&cfg.workdir).unwrap_or_else(|_| cfg.workdir.clone());
                let wd_str = canon_wd.display().to_string();
                write_session_meta_title(sd, &canon_wd, &title_seed);
                ensure_project(&mut self.projects, &wd_str);
                self.side.expanded_projects.insert(wd_str);
            }
            self.sessions = load_sessions(self.cfg.session_dir.as_deref());
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let (steer_tx, steer_rx) = std::sync::mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let seed_ctx = if sync_active_ui {
            LoadedSessionContext {
                tokens: self.rp.ctx_tokens,
                measured: self.rp.ctx_measured,
                breakdown: self.rp.ctx_breakdown,
                timings: self.last_timings.clone(),
                window: self.server.ctx_window,
            }
        } else {
            self.read_session_context_state(sd)
        };
        let transcript_path = sd.join("transcript.json");
        let run = ActiveRun {
            rx,
            steer_tx,
            pending_steers: Vec::new(),
            is_goal: false,
            cancel: cancel.clone(),
            started: Instant::now(),
            partial: String::new(),
            reasoning: String::new(),
            live_tool_cmd: None,
            live_tool_out: String::new(),
            live_status: None,
            live_subagents: Vec::new(),
            active_delegate_header: None,
            turn_count: 0,
            tok_chars: 0,
            first_tok_at: None,
            last_tok_s: None,
            ctx_tokens: seed_ctx.tokens,
            ctx_measured: seed_ctx.measured,
            last_prompt_tokens: None,
            ctx_breakdown: seed_ctx.breakdown,
            last_timings: seed_ctx.timings,
            lines_cache,
            queued: Vec::new(),
            last_prompt: task.clone(),
            pending_question: None,
            pending_oracle: None,
            pending_bash: None,
        };
        self.runs.insert(sd.to_path_buf(), run);
        self.server.next_auto_probe = Instant::now() + Duration::from_millis(300);
        let tx_sync = Arc::new(Mutex::new(tx));
        let tx_ask = tx_sync.clone();
        let cancel_ask = cancel.clone();
        let wake_ask = self.wake.clone();
        let ask_user_hook: Arc<dyn Fn(UserQuestionRequest) -> Result<String, String> + Send + Sync> =
            Arc::new(move |req| {
                let (rtx, rrx) = std::sync::mpsc::sync_channel(1);
                let _ = tx_ask
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .send(GuiEvent::AskUser { req, reply: rtx });
                wake_ask.notify();
                loop {
                    if cancel_ask.load(Ordering::Relaxed) {
                        return Err("Question cancelled by user.".to_string());
                    }
                    match rrx.recv_timeout(Duration::from_millis(100)) {
                        Ok(res) => return res,
                        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
                        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                            return Err("Question channel closed.".to_string());
                        }
                    }
                }
            });
        let tx_oracle = tx_sync.clone();
        let cancel_oracle = cancel.clone();
        let wake_oracle = self.wake.clone();
        let confirm_oracle_hook: Arc<dyn Fn(OracleRequest) -> bool + Send + Sync> =
            Arc::new(move |req| {
                let (rtx, rrx) = std::sync::mpsc::sync_channel(1);
                let _ = tx_oracle
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .send(GuiEvent::ConfirmOracle { req, reply: rtx });
                wake_oracle.notify();
                loop {
                    if cancel_oracle.load(Ordering::Relaxed) {
                        return false;
                    }
                    match rrx.recv_timeout(Duration::from_millis(100)) {
                        Ok(ok) => return ok,
                        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
                        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return false,
                    }
                }
            });
        let tx_bash = tx_sync.clone();
        let cancel_bash = cancel.clone();
        let wake_bash = self.wake.clone();
        let confirm_bash_hook: Arc<dyn Fn(agent::DestructiveCommand) -> bool + Send + Sync> =
            Arc::new(move |req| {
                let (rtx, rrx) = std::sync::mpsc::sync_channel(1);
                let _ = tx_bash
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .send(GuiEvent::ConfirmBash { req, reply: rtx });
                wake_bash.notify();
                loop {
                    if cancel_bash.load(Ordering::Relaxed) {
                        return false;
                    }
                    match rrx.recv_timeout(Duration::from_millis(100)) {
                        Ok(ok) => return ok,
                        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
                        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return false,
                    }
                }
            });
        let wake_bg = self.wake.clone();
        let run_session_dir = sd.to_path_buf();
        thread::spawn(move || {
            let outcome = agent::session_writer(&cfg).and_then(|guard| {
                let guard = guard.ok_or_else(|| "Cannot lock session for a safe run.".to_string())?;
                let mut cfg = cfg;
                let mut rewind = None;
                let initial = if regenerate_last {
                    let mut prepared = prepare_rewind_transcript_locked(&run_session_dir, &guard)?
                        .ok_or_else(|| "Nothing to regenerate yet.".to_string())?;
                    if is_widget_agent_request(&prepared.prompt) {
                        cfg.loop_cfg.mode = agent::LoopMode::Off;
                    }
                    let mut initial = std::mem::take(&mut prepared.messages);
                    if initial.first().and_then(|m| m.get_str("role")) != Some("system") {
                        initial.insert(
                            0,
                            agent::system_message_with_options(
                                &transcript_path.to_string_lossy(),
                                &cfg.workdir,
                                cfg.oracle.is_enabled(),
                                true,
                            ),
                        );
                    }
                    let tools = agent::active_tool_schema_tokens(0, cfg.oracle.is_enabled(), true);
                    let bd = agent::wire_context_breakdown(&initial, tools);
                    let lines = session_lines_from_messages(&run_session_dir, &initial);
                    let reply_ids = session_final_reply_ids_from_messages(&initial);
                    let _ = tx_sync
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .send(GuiEvent::TranscriptRewound { lines, reply_ids });
                    let _ = tx_sync
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .send(GuiEvent::InitialContext(bd));
                    wake_bg.notify();
                    rewind = Some(prepared);
                    initial
                } else {
                    agent::load_or_init_messages_with_attachments(
                        &transcript_path,
                        &cfg.workdir,
                        task,
                        &attachments,
                        !echo_user,
                        cfg.oracle.is_enabled(),
                        true,
                    )
                };
                let tools = agent::active_tool_schema_tokens(0, cfg.oracle.is_enabled(), true);
                if !regenerate_last {
                    let bd = agent::wire_context_breakdown(&initial, tools);
                    let _ = tx_sync
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .send(GuiEvent::InitialContext(bd));
                    wake_bg.notify();
                }
                let committed_work = AtomicBool::new(false);
                let run_result = agent::run_agent_with_loop(
                    &cfg,
                    initial,
                    &|e: &AgentEvent| {
                        if matches!(
                            e,
                            AgentEvent::ToolCall { .. }
                                | AgentEvent::Steer { .. }
                                | AgentEvent::Final { .. }
                        ) {
                            committed_work.store(true, Ordering::Relaxed);
                        }
                        let _ = tx_sync
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .send(GuiEvent::from_agent(e, &transcript_path, cfg.oracle.is_enabled()));
                        wake_bg.notify();
                    },
                    AgentHooks {
                        cancel: Some(cancel.clone()),
                        steer_rx: Some(steer_rx),
                        confirm_oracle: Some(confirm_oracle_hook),
                        confirm_bash: Some(confirm_bash_hook),
                        ask_user: Some(ask_user_hook),
                    },
                );
                if let Some(prepared) = rewind {
                    if (run_result.is_err() || cancel.load(Ordering::Relaxed))
                        && !committed_work.load(Ordering::Relaxed)
                    {
                        let rollback =
                            restore_prepared_rewind_locked(&run_session_dir, &prepared, &guard);
                        let original_messages = agent::load_transcript_file(&transcript_path);
                        let lines = session_lines_from_messages(&run_session_dir, &original_messages);
                        let reply_ids = session_final_reply_ids_from_messages(&original_messages);
                        let tools = agent::active_tool_schema_tokens(0, cfg.oracle.is_enabled(), true);
                        let bd = agent::wire_context_breakdown(&original_messages, tools);
                        let _ = tx_sync
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .send(GuiEvent::TranscriptRewound { lines, reply_ids });
                        let _ = tx_sync
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .send(GuiEvent::InitialContext(bd));
                        if let Err(error) = rollback {
                            return Err(match run_result {
                                Err(run_err) => {
                                    format!("{run_err}; history restore also failed: {error}")
                                }
                                Ok(()) => {
                                    format!("regeneration stopped and history restore failed: {error}")
                                }
                            });
                        }
                    }
                }
                run_result
            });
            let _ = tx_sync
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .send(outcome.err().map(GuiEvent::Failed).unwrap_or(GuiEvent::Done));
            wake_bg.notify();
        });
    }

    pub(crate) fn start_goal_run(&mut self, mode: agent::GoalRunMode) {
        if self.active_is_running() {
            self.toast("Wait for the current run to finish first.", true);
            return;
        }
        let (title_seed, user_prompt) = match &mode {
            agent::GoalRunMode::Start {
                objective,
                check_cmd,
                use_oracle,
            } => {
                let mut prompt = format!("/goal {}", objective.trim());
                if !check_cmd.trim().is_empty() {
                    prompt.push_str(&format!(" --check \"{}\"", check_cmd.trim()));
                }
                if !use_oracle {
                    prompt.push_str(" --no-oracle");
                }
                (objective.clone(), prompt)
            }
            agent::GoalRunMode::Resume => {
                let Some(sd) = self.cfg.session_dir.as_deref() else {
                    self.toast("No saved goal in this thread to resume.", true);
                    return;
                };
                let Some(saved) = agent::load_goal_state(sd) else {
                    self.toast("No saved goal in this thread to resume.", true);
                    return;
                };
                (
                    saved.objective.clone(),
                    format!("/goal resume ({})", saved.objective),
                )
            }
        };
        if self.cfg.session_dir.is_none() {
            if let Err(e) = self.materialize_active_draft(Some(&title_seed)) {
                self.toast(&e, true);
                return;
            }
        }
        let Some(sd) = self.cfg.session_dir.clone() else {
            return;
        };
        if self.runs.contains_key(&sd) {
            self.toast("Wait for the current run to finish first.", true);
            return;
        }
        let mut cfg = self.cfg.clone();
        if cfg.context_window == 0 && self.server.ctx_window > 0 {
            cfg.context_window = self.server.ctx_window;
        }
        if cfg.server_slots == 0 && self.server.slots > 0 {
            cfg.server_slots = self.server.slots;
        }
        cfg.session_dir = Some(sd.clone());
        let is_no_proj = session_is_no_project(&sd) || self.no_project_active;
        if is_no_proj {
            cfg.workdir = ensure_scratch_workdir();
        } else if let Some(cwd) = session_cwd(&sd) {
            if let Ok(c) = fs::canonicalize(&cwd) {
                if c.is_dir() {
                    cfg.workdir = c;
                }
            }
        }
        cfg.reasoning_effort = self.effective_reasoning_effort_for(&cfg.workdir).0;
        if cfg.loop_cfg.verify_cmd.trim().is_empty() {
            let key = Self::canonical_project_key(&cfg.workdir);
            if let Some(vc) = self
                .project_settings
                .get(&key)
                .and_then(|p| p.verify_cmd.clone())
            {
                cfg.loop_cfg.verify_cmd = vc;
            }
        }
        let line = format!("You: {user_prompt}");
        self.lines.push(line);
        let lines_cache = self.lines.clone();
        self.run_reply_ids
            .insert(sd.clone(), self.final_reply_ids.clone());
        self.composer.last_prompt = Some(user_prompt.clone());
        self.follow = true;
        self.scroll_to_bottom_now = true;

        let need_cwd = !is_no_proj && session_cwd(&sd).is_none();
        let need_title = session_title(&sd).is_none();
        if need_cwd || need_title {
            let title = if need_title {
                clean_thread_title(&title_seed)
            } else {
                session_title(&sd).unwrap_or_else(|| "New thread".to_string())
            };
            if is_no_proj {
                write_session_meta_no_project(&sd, &title);
                self.side.expanded_projects.insert(NO_PROJECT_KEY.to_string());
            } else {
                let canon_wd =
                    fs::canonicalize(&cfg.workdir).unwrap_or_else(|_| cfg.workdir.clone());
                let wd_str = canon_wd.display().to_string();
                write_session_meta_title(&sd, &canon_wd, &title);
                ensure_project(&mut self.projects, &wd_str);
                self.side.expanded_projects.insert(wd_str);
            }
            self.sessions = load_sessions(self.cfg.session_dir.as_deref());
        }

        self.set_rp_tab(RpTab::Overview);
        if !self.rp.open {
            self.rp.open = true;
            self.rp.dirty = true;
        }
        self.rp.goal_collapsed = false;
        self.rp.goal_cache = None;
        self.git.session_artifacts_cache = None;

        let (tx, rx) = std::sync::mpsc::channel();
        let (steer_tx, steer_rx) = std::sync::mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let transcript_path = sd.join("transcript.json");
        let run = ActiveRun {
            rx,
            steer_tx,
            pending_steers: Vec::new(),
            is_goal: true,
            cancel: cancel.clone(),
            started: Instant::now(),
            partial: String::new(),
            reasoning: String::new(),
            live_tool_cmd: None,
            live_tool_out: String::new(),
            live_status: Some("Goal: starting isolated worktree…".to_string()),
            live_subagents: Vec::new(),
            active_delegate_header: None,
            turn_count: 0,
            tok_chars: 0,
            first_tok_at: None,
            last_tok_s: None,
            ctx_tokens: self.rp.ctx_tokens,
            ctx_measured: self.rp.ctx_measured,
            last_prompt_tokens: None,
            ctx_breakdown: self.rp.ctx_breakdown,
            last_timings: self.last_timings.clone(),
            lines_cache,
            queued: Vec::new(),
            last_prompt: user_prompt.clone(),
            pending_question: None,
            pending_oracle: None,
            pending_bash: None,
        };
        self.runs.insert(sd.clone(), run);
        self.server.next_auto_probe = Instant::now() + Duration::from_millis(300);
        let tx_sync = Arc::new(Mutex::new(tx));
        let tx_ask = tx_sync.clone();
        let cancel_ask = cancel.clone();
        let wake_ask = self.wake.clone();
        let ask_user_hook: Arc<dyn Fn(UserQuestionRequest) -> Result<String, String> + Send + Sync> =
            Arc::new(move |req| {
                let (rtx, rrx) = std::sync::mpsc::sync_channel(1);
                let _ = tx_ask
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .send(GuiEvent::AskUser { req, reply: rtx });
                wake_ask.notify();
                loop {
                    if cancel_ask.load(Ordering::Relaxed) {
                        return Err("Question cancelled by user.".to_string());
                    }
                    match rrx.recv_timeout(Duration::from_millis(100)) {
                        Ok(res) => return res,
                        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
                        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                            return Err("Question channel closed.".to_string());
                        }
                    }
                }
            });
        let tx_oracle = tx_sync.clone();
        let cancel_oracle = cancel.clone();
        let wake_oracle = self.wake.clone();
        let confirm_oracle_hook: Arc<dyn Fn(OracleRequest) -> bool + Send + Sync> =
            Arc::new(move |req| {
                let (rtx, rrx) = std::sync::mpsc::sync_channel(1);
                let _ = tx_oracle
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .send(GuiEvent::ConfirmOracle { req, reply: rtx });
                wake_oracle.notify();
                loop {
                    if cancel_oracle.load(Ordering::Relaxed) {
                        return false;
                    }
                    match rrx.recv_timeout(Duration::from_millis(100)) {
                        Ok(ok) => return ok,
                        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
                        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return false,
                    }
                }
            });
        let tx_bash = tx_sync.clone();
        let cancel_bash = cancel.clone();
        let wake_bash = self.wake.clone();
        let confirm_bash_hook: Arc<dyn Fn(agent::DestructiveCommand) -> bool + Send + Sync> =
            Arc::new(move |req| {
                let (rtx, rrx) = std::sync::mpsc::sync_channel(1);
                let _ = tx_bash
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .send(GuiEvent::ConfirmBash { req, reply: rtx });
                wake_bash.notify();
                loop {
                    if cancel_bash.load(Ordering::Relaxed) {
                        return false;
                    }
                    match rrx.recv_timeout(Duration::from_millis(100)) {
                        Ok(ok) => return ok,
                        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
                        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return false,
                    }
                }
            });
        let wake_bg = self.wake.clone();
        thread::spawn(move || {
            let outcome = agent::session_writer(&cfg).and_then(|_guard| {
                let initial = agent::load_or_init_messages_with_attachments(
                    &transcript_path,
                    &cfg.workdir,
                    user_prompt,
                    &[],
                    false,
                    cfg.oracle.is_enabled(),
                    true,
                );
                let tools = agent::active_tool_schema_tokens(0, cfg.oracle.is_enabled(), true);
                let bd = agent::wire_context_breakdown(&initial, tools);
                let _ = tx_sync.lock().unwrap_or_else(|e| e.into_inner()).send(GuiEvent::InitialContext(bd));
                wake_bg.notify();
                agent::run_goal_loop(
                    &cfg,
                    initial,
                    mode,
                    &|e: &AgentEvent| {
                        let _ = tx_sync
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .send(GuiEvent::Agent(e.clone()));
                        wake_bg.notify();
                    },
                    AgentHooks {
                        cancel: Some(cancel),
                        steer_rx: Some(steer_rx),
                        confirm_oracle: Some(confirm_oracle_hook),
                        confirm_bash: Some(confirm_bash_hook),
                        ask_user: Some(ask_user_hook),
                    },
                )
            });
            let _ = tx_sync
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .send(outcome.err().map(GuiEvent::Failed).unwrap_or(GuiEvent::Done));
            wake_bg.notify();
        });
    }

    pub(crate) fn run_task(&mut self, task: String) {
        self.run_task_inner(task, true);
    }

    #[allow(dead_code)]
    pub(crate) fn retry_last_prompt(&mut self) {
        if self.active_is_running() {
            return;
        }
        let Some(prompt) = self.composer.last_prompt.clone() else {
            return;
        };
        while self
            .lines
            .last()
            .map(|l| l.starts_with("ERROR: "))
            .unwrap_or(false)
        {
            self.lines.pop();
        }
        self.run_task_inner(prompt, false);
        self.follow = true;
        self.scroll_to_bottom_now = true;
    }

    pub(crate) fn regenerate_last(&mut self) {
        if self.active_is_running() {
            return;
        }
        let Some(sd) = self.cfg.session_dir.clone() else {
            return;
        };
        let prompt = self.composer.last_prompt.clone().unwrap_or_default();
        self.follow = true;
        self.scroll_to_bottom_now = true;
        self.start_run_for_session_inner(&sd, prompt, false, true, Vec::new(), true);
    }

    pub(crate) fn run_task_inner(&mut self, task: String, echo_user: bool) {
        if task.trim().is_empty() && self.composer.pending_attachments.is_empty() {
            return;
        }
        if self.cfg.session_dir.is_none() {
            let fallback_title = if task.trim().is_empty() && !self.composer.pending_attachments.is_empty() {
                format!("Attached {}", self.composer.pending_attachments[0].name)
            } else {
                task.clone()
            };
            if let Err(e) = self.materialize_active_draft(Some(&fallback_title)) {
                self.toast(&e, true);
                return;
            }
        }
        let Some(sd) = self.cfg.session_dir.clone() else {
            return;
        };
        if self.runs.contains_key(&sd) {
            let atts = if is_widget_agent_request(&task) {
                Vec::new()
            } else {
                if !self.composer.pending_attachments.is_empty() {
                    self.migrate_pending_attachments(&sd);
                }
                std::mem::take(&mut self.composer.pending_attachments)
            };
            if let Some(run) = self.runs.get_mut(&sd) {
                run.queued.push((task, atts));
            }
            return;
        }
        self.start_run_for_session(&sd, task, echo_user, true, Vec::new());
    }


    pub(crate) fn submit(&mut self) {
        if self.composer.input.trim().is_empty() && self.composer.pending_attachments.is_empty() {
            return;
        }
        let task = self.composer.input.trim_end().to_string();
        if task.trim_start().starts_with('/') && self.run_slash_command(&task) {
            self.composer.input.clear();
            self.sync_active_draft_text();
            self.save_current_input();
            self.composer.want_focus = true;
            return;
        }
        self.sync_active_draft_text();
        if self.cfg.session_dir.is_none() {
            let fallback_title = if task.trim().is_empty() && !self.composer.pending_attachments.is_empty() {
                format!("Attached {}", self.composer.pending_attachments[0].name)
            } else {
                task.clone()
            };
            if let Err(e) = self.materialize_active_draft(Some(&fallback_title)) {
                self.toast(&e, true);
                return;
            }
        }
        self.composer.input.clear();
        self.save_current_input();
        if task.trim().is_empty() && self.composer.pending_attachments.is_empty() {
            return;
        }
        self.follow = true;
        self.scroll_to_bottom_now = true;
        self.run_task(task);
        self.composer.want_focus = true;
    }

}
