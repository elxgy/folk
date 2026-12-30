// Background polling, Escape cascade, window title derivation, and top-level state transitions.
use super::*;
use crate::gui::chat;
use crate::gui::persistence::*;
use crate::gui::theme::*;
use folk::agent;
use std::time::{Duration, Instant};

impl FolkApp {
    /// Drain all background mpsc channels, poll periodic timers, and flush debounced writes.
    /// Returns `true` if any visible state changed.
    pub(crate) fn poll_background(&mut self) -> bool {
        let mut changed = false;
        set_active_theme(self.theme_ui.active_theme);

        while let Ok(d) = self.server.probe_rx.try_recv() {
            self.apply_probe(d);
            changed = true;
        }
        while let Ok(res) = self.server.basalt_action_rx.try_recv() {
            self.server.basalt_action_pending = false;
            match res {
                Ok(msg) => {
                    self.toast(&msg, false);
                    let base = self.cfg.base_url.clone();
                    self.start_probe(&base, false, "");
                }
                Err(e) => self.toast(&format!("Basalt: {e}"), true),
            }
            changed = true;
        }
        while let Ok(res) = self.commit.draft_rx.try_recv() {
            self.commit.draft_pending = false;
            match res {
                Ok(msg) => self.commit.message = msg,
                Err(e) => self.toast(&format!("Draft failed: {e}"), true),
            }
            changed = true;
        }
        while let Ok(res) = self.oracle.probe_rx.try_recv() {
            self.apply_oracle_probe(res);
            changed = true;
        }
        while let Ok(st) = self.searxng.probe_rx.try_recv() {
            self.searxng.probe_pending = false;
            if st.url != agent::normalized_searxng_url(&self.cfg.search_url) {
                self.start_searxng_probe();
                continue;
            }
            self.searxng.probed_once = true;
            self.searxng.status = Some(st);
            changed = true;
        }
        while let Ok(res) = self.searxng.action_rx.try_recv() {
            self.searxng.action_pending = None;
            match res {
                Ok(msg) => self.toast(&msg, false),
                Err(e) => self.toast(&format!("SearXNG: {e}"), true),
            }
            self.start_searxng_probe();
            changed = true;
        }
        while let Ok((id, ok, out)) = self.rp.list_rx.try_recv() {
            self.rp.list_pending.remove(&id);
            self.rp.list_cache.insert(id, (Instant::now(), ok, out));
            changed = true;
        }
        while let Ok((epoch, ok, output)) = self.widget_editor.test_rx.try_recv() {
            if self.widget_editor.open && epoch == self.widget_editor.test_epoch {
                self.widget_editor.test_pending = false;
                self.widget_editor.test_output = Some((ok, output));
                changed = true;
            }
        }
        while let Ok(snap) = self.git.rx.try_recv() {
            self.git.pending = false;
            self.git.status = Some(snap);
            self.git.next_refresh = Instant::now() + Duration::from_secs(4);
            changed = true;
        }
        while let Ok((sd, wts, rcs)) = self.git.worktree_rx.try_recv() {
            self.git.worktree_pending = false;
            self.git.session_artifacts_cache = Some((sd, Instant::now(), wts, rcs));
            changed = true;
        }
        while let Ok((root, files)) = self.rp.file_index_rx.try_recv() {
            self.rp.file_index_pending = false;
            if root == self.cfg.workdir {
                self.rp.file_index = files;
                self.rp.file_index_root = Some(root);
                self.rp.file_index_at = Some(Instant::now());
                changed = true;
            }
        }
        while let Ok(paths) = self.composer.attach_rx.try_recv() {
            for p in paths {
                self.attach_path(&p);
            }
            changed = true;
        }
        while let Ok((src_opt, res)) = self.composer.attach_ready_rx.try_recv() {
            match res {
                Ok(att) => {
                    let label = if att.name.starts_with("clipboard-") {
                        format!("Pasted {} ({})", att.name, att.meta_label())
                    } else {
                        format!("Attached {} ({})", att.name, att.meta_label())
                    };
                    if let Some(src) = src_opt {
                        self.composer
                            .pending_attachment_sources
                            .insert(att.saved_path.clone(), src);
                    }
                    if !self
                        .composer
                        .pending_attachments
                        .iter()
                        .any(|a| a.saved_path == att.saved_path)
                    {
                        self.composer.pending_attachments.push(att);
                    }
                    self.toast(&label, false);
                }
                Err(e) => self.toast(&e, true),
            }
            changed = true;
        }
        if self.rp.native_widgets.drain(&self.rp.custom) {
            changed = true;
        }
        let has_floating_widgets = !self.rp.floating_widgets.is_empty() && !self.settings.open;
        if (self.rp.open && self.rp.tab == RpTab::Overview) || has_floating_widgets {
            let wd = self.cfg.workdir.clone();
            let wake = self.wake.clone();
            if self.rp.native_widgets.poll_due(&wake, &wd, &self.rp.custom) {
                changed = true;
            }
        }
        if self.drain_events() {
            changed = true;
        }
        let poll_bg = self.was_focused || !self.runs.is_empty();
        if poll_bg {
            self.request_git_refresh(false);
            if !self.server.probe_pending && Instant::now() >= self.server.next_auto_probe {
                let base = self.cfg.base_url.clone();
                self.start_probe(&base, false, "");
                changed = true;
            }
        }
        if self.rp.last_widgets_poll.elapsed() >= Duration::from_millis(1500) {
            self.rp.last_widgets_poll = Instant::now();
            let mt = mtime_of(&agent::widgets_path());
            if mt != self.rp.widgets_mtime {
                self.rp.widgets_mtime = mt;
                self.rp.custom = agent::load_custom_widgets();
                changed = true;
            }
        }
        if let Some(task) = self.demo.task.take() {
            self.run_task(task);
            changed = true;
        }
        if !self.active_is_running() && !self.demo.script.is_empty() {
            let now = Instant::now();
            match self.demo.next_run_at {
                None => self.demo.next_run_at = Some(now + Duration::from_millis(2500)),
                Some(at) if now >= at => {
                    self.demo.next_run_at = None;
                    let task = self.demo.script.remove(0);
                    self.run_task(task);
                    changed = true;
                }
                _ => {}
            }
        }
        let before_toasts = self.toasts.len();
        self.toasts.retain(|t| t.at.elapsed() < Duration::from_secs(4));
        if self.toasts.len() != before_toasts {
            changed = true;
        }
        if self.rp.dirty || self.side.dirty {
            self.save_settings_live();
            self.rp.dirty = false;
            self.side.dirty = false;
        }
        if self.composer.drafts_dirty {
            let due = self
                .composer
                .drafts_dirty_at
                .map(|t| t.elapsed() >= Duration::from_millis(800))
                .unwrap_or(false);
            if due {
                self.persist_drafts();
            }
        }
        self.any_modal_open = self.has_any_modal();
        changed
    }

    pub(crate) fn composer_popup_active(&self) -> bool {
        if self.has_pending_question() {
            return false;
        }
        let dismissed =
            self.composer.popup_dismissed_for.as_deref() == Some(self.composer.input.as_str());
        let slash_open = self.composer.input.starts_with('/')
            && !self.composer.input.contains('\n')
            && !self.composer.input.contains(' ');
        let mention_open = chat::active_mention_prefix(&self.composer.input).is_some();
        !dismissed && (slash_open || mention_open)
    }

    /// Layered Escape dismissal cascade matching folk's precedence.
    pub(crate) fn handle_escape(&mut self) -> bool {
        if self.composer.loop_menu_open
            || self.composer.model_menu_open
            || self.picker.open
            || self.composer.stash_popup_open
            || self.rp.add_widget_menu_open
            || self.rp.open_widget_menu.is_some()
        {
            self.close_all_popups();
            self.rp.add_widget_menu_open = false;
            self.rp.open_widget_menu = None;
        } else if self.add_project.open {
            self.add_project.open = false;
        } else if self.attach_picker.open {
            self.close_attach_picker();
        } else if self.dialogs.rename_target.is_some() {
            self.dialogs.rename_target = None;
        } else if self.dialogs.confirm_delete.is_some() {
            self.dialogs.confirm_delete = None;
        } else if self.dialogs.confirm_undo.is_some() {
            self.dialogs.confirm_undo = None;
        } else if self.dialogs.confirm_revert.is_some() {
            self.dialogs.confirm_revert = None;
        } else if self.commit.open {
            self.commit.open = false;
        } else if self.lightbox_image.is_some() {
            self.lightbox_image = None;
        } else if self.dialogs.goal_modal.is_some() {
            self.close_goal_modal();
        } else if self.dialogs.widget_agent_request.is_some() {
            self.close_widget_agent_request();
        } else if self.widget_editor.open {
            self.close_widget_modal();
        } else if self.palette.open {
            self.palette.open = false;
            self.composer.want_focus = true;
        } else if self.settings.open {
            if self.oracle.picker_open {
                self.oracle.picker_open = false;
                self.oracle.filter.clear();
            } else if !self.settings.search.is_empty() {
                self.settings.search.clear();
            } else if self.settings.tab == 1 && self.settings.project.is_some() {
                self.select_settings_project(None);
            } else {
                self.close_settings();
            }
        } else if self
            .open_file
            .as_ref()
            .map(|fv| fv.search_open)
            .unwrap_or(false)
        {
            if let Some(fv) = self.open_file.as_mut() {
                fv.search_open = false;
                fv.search_query.clear();
            }
        } else if self.thread_find.open {
            self.thread_find.open = false;
            self.thread_find.query.clear();
        } else if !self.side.find_text.is_empty() {
            self.side.find_text.clear();
        } else if !self.rp.files_filter.is_empty() {
            self.rp.files_filter.clear();
        } else if self.composer_popup_active() {
            self.composer.popup_dismissed_for = Some(self.composer.input.clone());
        } else if self.open_file.is_some() {
            self.open_file = None;
        } else if self.active_is_running() {
            self.stop_active_run();
        } else {
            return false;
        }
        self.any_modal_open = self.has_any_modal();
        true
    }

    /// Compute the desired OS window title, returning `Some(new_title)` only when changed.
    pub(crate) fn desired_window_title(&mut self) -> Option<String> {
        let proj_name = self
            .cfg
            .workdir
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "folk".to_string());
        let thr_name = match self.cfg.session_dir.clone() {
            Some(sd) => {
                let t = self.cached(format!("title:{sd:?}"), || {
                    session_title(&sd).unwrap_or_default()
                });
                if t.is_empty() {
                    "New thread".to_string()
                } else {
                    t
                }
            }
            None => "New thread".to_string(),
        };
        let run_prefix = if self.active_is_running() { "● " } else { "" };
        let desired = if self.no_project_active || proj_name.eq_ignore_ascii_case("folk") {
            format!("{run_prefix}{thr_name} — folk")
        } else {
            format!("{run_prefix}{thr_name} · {proj_name} — folk")
        };
        if desired != self.last_window_title {
            self.last_window_title = desired.clone();
            Some(desired)
        } else {
            None
        }
    }

    pub(crate) fn adjust_ui_scale(&mut self, delta: Option<f32>) {
        let next = match delta {
            Some(d) => (self.theme_ui.ui_scale + d).clamp(0.85, 1.5),
            None => 1.0,
        };
        self.theme_ui.ui_scale = (next * 20.0).round() / 20.0;
        set_ui_scale(self.theme_ui.ui_scale);
        self.save_settings_live();
    }

    pub(crate) fn set_ui_scale_exact(&mut self, scale: f32) {
        let clamped = scale.clamp(0.85, 1.5);
        if (clamped - self.theme_ui.ui_scale).abs() > 0.001 {
            self.theme_ui.ui_scale = clamped;
            set_ui_scale(self.theme_ui.ui_scale);
            self.save_settings_live();
        }
    }
}
