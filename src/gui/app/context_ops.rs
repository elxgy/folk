use super::*;
use crate::gui::theme::fmt_tokens_compact;
use folk::http::parse_base_url;
use std::sync::atomic::Ordering;

enum ContextAction {
    Prune,
    Compact(Option<String>),
}

impl GuiEvent {
    pub(crate) fn from_agent(
        event: &AgentEvent,
        transcript: &std::path::Path,
        oracle_enabled: bool,
    ) -> Self {
        if let AgentEvent::Compaction { ok: true, detail } | AgentEvent::Pruned { detail } = event {
            if let Some(dir) = transcript.parent() {
                let messages = agent::load_transcript_file(transcript);
                if !messages.is_empty() {
                    let tools = agent::active_tool_schema_tokens(0, oracle_enabled, true);
                    return Self::ContextUpdated {
                        detail: detail.clone(),
                        breakdown: agent::wire_context_breakdown(&messages, tools),
                        lines: Some(crate::gui::persistence::session_lines_from_messages(
                            dir, &messages,
                        )),
                        reply_ids: Some(
                            crate::gui::persistence::session_final_reply_ids_from_messages(
                                &messages,
                            ),
                        ),
                    };
                }
            }
        }
        Self::Agent(event.clone())
    }
}

impl FolkApp {
    pub(crate) fn compact_session(&mut self, focus: Option<String>) {
        self.update_context(ContextAction::Compact(focus));
    }

    pub(crate) fn prune_session_tool_outputs(&mut self) {
        self.update_context(ContextAction::Prune);
    }

    fn update_context(&mut self, action: ContextAction) {
        let Some(sd) = self.cfg.session_dir.clone() else {
            self.toast("No session yet.", false);
            return;
        };
        if self.runs.contains_key(&sd) {
            self.toast("Wait for the current run to finish first.", true);
            return;
        }
        let status = match action {
            ContextAction::Prune => "Pruning context…",
            ContextAction::Compact(_) => "Compacting context…",
        };
        let (tx, rx) = std::sync::mpsc::channel();
        let (steer_tx, _srx) = std::sync::mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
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
            live_status: Some(status.to_string()),
            live_subagents: Vec::new(),
            active_delegate_header: None,
            turn_count: 0,
            tok_chars: 0,
            first_tok_at: None,
            last_tok_s: None,
            ctx_tokens: self.rp.ctx_tokens,
            ctx_measured: self.rp.ctx_measured,
            last_prompt_tokens: self.rp.last_prompt_tokens,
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
        let wake = self.wake.clone();
        std::thread::spawn(move || {
            let result = agent::session_writer(&cfg).and_then(|_writer| {
                let mut msgs = agent::load_transcript_file(&sd.join("transcript.json"));
                let (detail, changed) = match action {
                    ContextAction::Prune => {
                        let mut report = agent::smart_prune_messages(
                            &mut msgs,
                            agent::PruneLevel::Aggressive,
                            Some(&sd),
                        );
                        if report.pruned_count == 0 {
                            report = agent::smart_prune_messages(
                                &mut msgs,
                                agent::PruneLevel::Emergency,
                                Some(&sd),
                            );
                        }
                        if report.pruned_count == 0 {
                            ("No reclaimable tool outputs to prune".into(), false)
                        } else {
                            (
                                format!(
                                    "Pruned {} tool output{} (~{} freed)",
                                    report.pruned_count,
                                    if report.pruned_count == 1 { "" } else { "s" },
                                    fmt_tokens_compact(report.saved_tokens)
                                ),
                                true,
                            )
                        }
                    }
                    ContextAction::Compact(focus) => {
                        let mut client = parse_base_url(&cfg.base_url)?;
                        if !cfg.api_key.is_empty() {
                            client = client.with_api_key(Some(cfg.api_key.clone()));
                        }
                        let detail = agent::compact_messages_if_needed(
                            &cfg,
                            &client,
                            &mut msgs,
                            window,
                            focus.as_deref(),
                            Some(&cancel),
                        )?;
                        match detail {
                            Some(detail) => (detail, true),
                            None => ("Nothing older to compact".into(), false),
                        }
                    }
                };
                if cancel.load(Ordering::Relaxed) {
                    return Err("Stopped".into());
                }
                if changed {
                    agent::write_transcript(&cfg, &msgs)?;
                }
                let tools = agent::active_tool_schema_tokens(0, cfg.oracle.is_enabled(), true);
                let breakdown = agent::wire_context_breakdown(&msgs, tools);
                Ok(GuiEvent::ContextUpdated {
                    detail,
                    breakdown,
                    lines: changed
                        .then(|| crate::gui::persistence::session_lines_from_messages(&sd, &msgs)),
                    reply_ids: changed.then(|| {
                        crate::gui::persistence::session_final_reply_ids_from_messages(&msgs)
                    }),
                })
            });
            match result {
                Ok(update) => {
                    let _ = tx.send(update);
                    let _ = tx.send(GuiEvent::Done);
                }
                Err(err) => {
                    let _ = tx.send(GuiEvent::Failed(err));
                }
            }
            wake.notify();
        });
    }
}
