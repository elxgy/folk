// Main eframe::App frame loop: keyboard shortcuts, channel polling, layout, and modal scrims.
use super::*;
use crate::gui::chat;
use crate::gui::persistence::*;
use crate::gui::theme::*;
use eframe::egui::{self, CornerRadius, Sense};
use folk::agent;
use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

impl eframe::App for FolkApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.update_ui(ui);
    }
}

impl FolkApp {
    pub(crate) fn update_ui(&mut self, ui: &mut egui::Ui) {
        set_active_theme(self.theme_ui.active_theme);
        if self.egui_ctx.is_none() {
            self.egui_ctx = Some(ui.ctx().clone());
        }
        let esc_pressed = ui.input(|i| i.key_pressed(egui::Key::Escape));
        if esc_pressed {
            let mut handled = true;
            let composer_popup_active = {
                let dismissed = self.composer.popup_dismissed_for.as_deref() == Some(self.composer.input.as_str());
                let slash_open = self.composer.input.starts_with('/')
                    && !self.composer.input.contains('\n')
                    && !self.composer.input.contains(' ');
                let mention_open = chat::active_mention_prefix(&self.composer.input).is_some();
                !dismissed && (slash_open || mention_open)
            };
            if self.composer.loop_menu_open
                || self.composer.model_menu_open
                || self.picker.open
                || self.composer.stash_popup_open
            {
                self.close_all_popups();
            } else if self.add_project.open {
                self.add_project.open = false;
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
            } else if composer_popup_active {
                self.composer.popup_dismissed_for = Some(self.composer.input.clone());
            } else if ui.ctx().text_edit_focused() {
                if let Some(fid) = ui.ctx().memory(|m| m.focused()) {
                    ui.ctx().memory_mut(|m| m.surrender_focus(fid));
                }
            } else if self.open_file.is_some() {
                self.open_file = None;
            } else if self.active_is_running() {
                self.stop_active_run();
            } else {
                handled = false;
            }
            if handled {
                ui.ctx()
                    .input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
            }
        }
        let modal_open = self.settings.open
            || self.add_project.open
            || self.widget_editor.open
            || self.dialogs.widget_agent_request.is_some()
            || self.dialogs.goal_modal.is_some()
            || self.dialogs.rename_target.is_some()
            || self.dialogs.confirm_delete.is_some()
            || self.dialogs.confirm_undo.is_some()
            || self.dialogs.confirm_revert.is_some()
            || self.commit.open
            || self.lightbox_image.is_some();
        let any_modal = modal_open || self.palette.open;
        self.any_modal_open = any_modal;
        if !modal_open
            && ui
                .ctx()
                .input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::K))
        {
            self.close_all_popups();
            self.palette.open = !self.palette.open;
            self.palette.query.clear();
            self.palette.sel = 0;
            if self.palette.open {
                self.palette.focus = true;
            } else {
                self.composer.want_focus = true;
            }
        }
        if !modal_open
            && !self.palette.open
            && ui
                .ctx()
                .input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Comma))
        {
            self.open_settings();
        }
        if ui
            .ctx()
            .input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::F))
        {
            if self.settings.open && !self.add_project.open {
                self.settings.focus_search = true;
            } else if !any_modal {
                if let Some(fv) = self.open_file.as_mut() {
                    fv.search_open = true;
                    fv.search_focus = true;
                } else if !self.lines.is_empty() {
                    self.thread_find.open = true;
                    self.thread_find.focus = true;
                }
            }
        }
        if !any_modal {
            let mut next_scale: Option<f32> = None;
            if ui
                .ctx()
                .input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Equals))
                || ui
                    .ctx()
                    .input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Plus))
            {
                next_scale = Some((self.theme_ui.ui_scale + 0.05).clamp(0.85, 1.5));
            } else if ui
                .ctx()
                .input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Minus))
            {
                next_scale = Some((self.theme_ui.ui_scale - 0.05).clamp(0.85, 1.5));
            } else if ui
                .ctx()
                .input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Num0))
            {
                next_scale = Some(1.0);
            }
            if let Some(sc) = next_scale {
                self.theme_ui.ui_scale = (sc * 20.0).round() / 20.0;
                ui.ctx().set_zoom_factor(self.theme_ui.ui_scale);
                self.save_settings_live();
            }
        }
        if !any_modal
            && ui
                .ctx()
                .input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::N))
        {
            if self.projects.is_empty() {
                self.open_add_project(AddProjectOrigin::Sidebar);
            } else {
                let p = fs::canonicalize(&self.cfg.workdir)
                    .unwrap_or_else(|_| self.cfg.workdir.clone())
                    .display()
                    .to_string();
                let _ = self.open_new_thread(&p);
            }
        }
        let vw = ui.ctx().viewport_rect().width();
        if !any_modal
            && ui.ctx().input_mut(|i| {
                i.consume_key(
                    egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
                    egui::Key::B,
                )
            })
        {
            self.toggle_workspace_panel(vw);
        } else if !any_modal
            && ui
                .ctx()
                .input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::B))
        {
            self.side.open = !self.side.open;
            self.side.dirty = true;
        }

        while let Ok(d) = self.server.probe_rx.try_recv() {
            self.apply_probe(d);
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
            ui.ctx().request_repaint();
        }
        while let Ok(res) = self.commit.draft_rx.try_recv() {
            self.commit.draft_pending = false;
            match res {
                Ok(msg) => self.commit.message = msg,
                Err(e) => self.toast(&format!("Draft failed: {e}"), true),
            }
            ui.ctx().request_repaint();
        }
        while let Ok(res) = self.oracle.probe_rx.try_recv() {
            self.apply_oracle_probe(res);
            ui.ctx().request_repaint();
        }
        while let Ok((id, ok, out)) = self.rp.list_rx.try_recv() {
            self.rp.list_pending.remove(&id);
            self.rp.list_cache.insert(id, (Instant::now(), ok, out));
            ui.ctx().request_repaint();
        }
        while let Ok((epoch, ok, output)) = self.widget_editor.test_rx.try_recv() {
            if self.widget_editor.open && epoch == self.widget_editor.test_epoch {
                self.widget_editor.test_pending = false;
                self.widget_editor.test_output = Some((ok, output));
                ui.ctx().request_repaint();
            }
        }
        while let Ok(snap) = self.git.rx.try_recv() {
            self.git.pending = false;
            self.git.status = Some(snap);
            self.git.next_refresh = Instant::now() + Duration::from_secs(4);
            ui.ctx().request_repaint();
        }
        while let Ok((sd, wts, rcs)) = self.git.worktree_rx.try_recv() {
            self.git.worktree_pending = false;
            self.git.session_artifacts_cache = Some((sd, Instant::now(), wts, rcs));
            ui.ctx().request_repaint();
        }
        while let Ok(paths) = self.composer.attach_rx.try_recv() {
            for p in paths {
                self.attach_path(&p);
            }
            ui.ctx().request_repaint();
        }
        while let Ok(res) = self.composer.attach_ready_rx.try_recv() {
            match res {
                Ok(att) => {
                    let label = if att.name.starts_with("clipboard-") {
                        format!("Pasted {} ({})", att.name, att.meta_label())
                    } else {
                        format!("Attached {} ({})", att.name, att.meta_label())
                    };
                    if !self
                        .composer.pending_attachments
                        .iter()
                        .any(|a| a.saved_path == att.saved_path)
                    {
                        self.composer.pending_attachments.push(att);
                    }
                    self.toast(&label, false);
                }
                Err(e) => self.toast(&e, true),
            }
            ui.ctx().request_repaint();
        }
        let dropped: Vec<PathBuf> = ui.ctx().input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .collect()
        });
        for p in dropped {
            self.attach_path(&p);
        }
        // Clipboard image paste:
        // 1. Primary path (egui-winit 0.38+ on Wayland/X11/macOS/Windows): Ctrl+V translates into
        //    `Event::PasteImage(Arc<ColorImage>)` when the clipboard holds an image and no text,
        //    consuming the `Key::V` press event so it never reaches TextEdit.
        // 2. Fallback path: handles direct `Ctrl+V` Key events (headless/tests) and `Key::V`
        //    release after a swallowed `Ctrl+V` press that yielded neither `Paste` nor
        //    `PasteImage` (e.g. non-PNG Wayland formats like JPEG/WebP/GIF where arboard only
        //    asks for `image/png`, or compositors where `wl-paste`/`xclip` succeeds).
        let (pasted_images, had_text_paste, had_v_press_cmd, had_v_press_other, had_v_release) =
            ui.ctx().input(|i| {
                let mut imgs = Vec::new();
                let mut text_paste = false;
                let mut v_press_cmd = false;
                let mut v_press_other = false;
                let mut v_release = false;
                for ev in &i.events {
                    match ev {
                        egui::Event::PasteImage(img) => imgs.push(img.clone()),
                        egui::Event::Paste(_) => text_paste = true,
                        egui::Event::Key {
                            key: egui::Key::V,
                            pressed: true,
                            repeat,
                            modifiers,
                            ..
                        } => {
                            if !*repeat && modifiers.command && !modifiers.shift {
                                v_press_cmd = true;
                            } else {
                                v_press_other = true;
                            }
                        }
                        egui::Event::Key {
                            key: egui::Key::V,
                            pressed: false,
                            ..
                        } => {
                            v_release = true;
                        }
                        _ => {}
                    }
                }
                (imgs, text_paste, v_press_cmd, v_press_other, v_release)
            });
        if !pasted_images.is_empty() || had_text_paste {
            self.composer.last_paste_event = Some(Instant::now());
        }
        let allow_composer_paste = !any_modal && self.open_file.is_none();
        let composer_or_idle = self.composer.focused || !ui.ctx().egui_wants_keyboard_input();
        if !pasted_images.is_empty() && allow_composer_paste {
            for img in pasted_images {
                self.paste_color_image(img);
            }
            self.composer.want_focus = true;
        } else if had_v_press_cmd && !had_text_paste && allow_composer_paste && composer_or_idle {
            self.paste_clipboard_image();
            self.composer.want_focus = true;
            self.composer.v_key_pressed_seen = true;
        } else if had_v_press_cmd {
            self.composer.v_key_pressed_seen = true;
        }
        if had_v_press_other {
            self.composer.v_key_pressed_seen = true;
        }
        if had_v_release {
            let recent_paste = self
                .composer.last_paste_event
                .map(|t| t.elapsed() < Duration::from_secs(3))
                .unwrap_or(false);
            let swallowed_ctrl_v = !self.composer.v_key_pressed_seen && !recent_paste;
            self.composer.v_key_pressed_seen = false;
            self.composer.last_paste_event = None;
            if swallowed_ctrl_v && self.was_focused && allow_composer_paste && composer_or_idle {
                self.paste_clipboard_image();
                self.composer.want_focus = true;
            }
        }
        let focused = ui.ctx().input(|i| i.viewport().focused.unwrap_or(true));
        if focused && !self.was_focused {
            self.git.next_refresh = Instant::now();
            self.server.next_auto_probe = Instant::now();
        }
        self.was_focused = focused;
        let poll_bg = focused || !self.runs.is_empty();
        if poll_bg {
            self.request_git_refresh(false);
            if !self.server.probe_pending && Instant::now() >= self.server.next_auto_probe {
                let base = self.cfg.base_url.clone();
                self.start_probe(&base, false, "");
            }
        }
        if self.server.probe_pending
            || self.oracle.probe_pending
            || self.commit.draft_pending
            || self.git.worktree_pending
        {
            ui.ctx().request_repaint_after(Duration::from_millis(120));
        } else if poll_bg {
            if let Some(wait) = self.server.next_auto_probe.checked_duration_since(Instant::now()) {
                if !wait.is_zero() {
                    ui.ctx().request_repaint_after(wait);
                }
            }
        }
        if self.rp.last_widgets_poll.elapsed() >= Duration::from_millis(1500) {
            self.rp.last_widgets_poll = Instant::now();
            let mt = mtime_of(&agent::widgets_path());
            if mt != self.rp.widgets_mtime {
                self.rp.widgets_mtime = mt;
                self.rp.custom = agent::load_custom_widgets();
            }
        }
        // Update dynamic OS window title only when changed.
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
        let desired_title = if proj_name.eq_ignore_ascii_case("folk") {
            format!("{run_prefix}{thr_name} — folk")
        } else {
            format!("{run_prefix}{thr_name} · {proj_name} — folk")
        };
        if desired_title != self.last_window_title {
            self.last_window_title = desired_title.clone();
            ui.ctx()
                .send_viewport_cmd(egui::ViewportCommand::Title(desired_title));
        }
        if let Some(task) = self.demo.task.take() {
            self.run_task(task);
        }
        if !self.active_is_running() && !self.demo.script.is_empty() {
            let now = Instant::now();
            match self.demo.next_run_at {
                None => self.demo.next_run_at = Some(now + Duration::from_millis(2500)),
                Some(at) if now >= at => {
                    self.demo.next_run_at = None;
                    let task = self.demo.script.remove(0);
                    self.run_task(task);
                }
                _ => {}
            }
        }
        if !self.theme_ui.fonts_ready {
            ensure_fonts(ui.ctx());
            self.theme_ui.fonts_ready = true;
        }
        let had_events = self.drain_events();
        let active_streaming = self
            .cfg
            .session_dir
            .as_ref()
            .and_then(|sd| self.runs.get(sd))
            .map(|r| {
                r.pending_question.is_none()
                    && r.pending_oracle.is_none()
                    && r.pending_bash.is_none()
            })
            .unwrap_or(false);
        let any_active_run = self.runs.values().any(|r| {
            r.pending_question.is_none()
                && r.pending_oracle.is_none()
                && r.pending_bash.is_none()
        });
        if had_events {
            ui.ctx().request_repaint();
        } else if active_streaming || (self.side.open && any_active_run) {
            // Smooth ~25fps cadence for T3-style arc spinner & shimmer while actively running;
            // drops back to quiet idle polling when waiting on approvals or inactive.
            ui.ctx().request_repaint_after(Duration::from_millis(40));
        } else if !self.runs.is_empty() {
            ui.ctx().request_repaint_after(Duration::from_millis(250));
        } else if self.demo.next_run_at.is_some()
            || self.server.probe_pending
            || self.widget_editor.test_pending
            || self.commit.draft_pending
            || self.git.worktree_pending
        {
            ui.ctx().request_repaint_after(Duration::from_millis(50));
        }
        if !self.theme_ui.styles_done {
            self.style(ui.ctx());
            ui.ctx().set_zoom_factor(self.theme_ui.ui_scale);
            self.theme_ui.styles_done = true;
        }
        if self.side.open {
            self.sidebar(ui);
        }
        let vw = ui.ctx().viewport_rect().width();
        let (rp_shown, rp_lo, rp_hi, rp_want) = self.rp_layout(vw);
        if rp_shown {
            self.right_panel(ui, rp_lo, rp_hi, rp_want);
        } else {
            self.rp.left = f32::INFINITY;
        }
        self.header(ui, rp_shown);
        if self.open_file.is_some() {
            self.composer.focused = false;
            self.file_view_page(ui);
        } else {
            self.dock(ui);
            self.transcript(ui);
        }
        if !any_modal {
            let any_popover =
                self.picker.open || self.composer.model_menu_open || self.composer.loop_menu_open;
            if any_popover {
                let screen = ui.ctx().viewport_rect();
                let clicked_bg = egui::Area::new(egui::Id::unique("popover-backdrop"))
                    .order(egui::Order::Middle)
                    .constrain(false)
                    .fade_in(false)
                    .fixed_pos(screen.min)
                    .show(ui.ctx(), |ui| {
                        let (_rect, resp) =
                            ui.allocate_exact_size(screen.size(), Sense::click_and_drag());
                        let clicked = resp.clicked();
                        resp.surrender_focus();
                        clicked
                    })
                    .inner;
                if clicked_bg {
                    self.close_all_popups();
                }
            }
            if self.picker.open {
                self.project_picker_popup(ui.ctx());
            }
            if self.composer.model_menu_open {
                self.model_menu_popup(ui.ctx());
            }
            if self.composer.loop_menu_open {
                self.loop_menu_popup(ui.ctx());
            }
        }
        // Single centralized modal scrim dismissing only the topmost modal.
        if any_modal {
            let screen = ui.ctx().viewport_rect();
            let clicked_out = egui::Area::new(egui::Id::unique("modal-scrim"))
                .order(egui::Order::Middle)
                .constrain(false)
                .fade_in(false)
                .fixed_pos(screen.min)
                .show(ui.ctx(), |ui| {
                    let (rect, resp) =
                        ui.allocate_exact_size(screen.size(), Sense::click_and_drag());
                    ui.painter().rect_filled(rect, CornerRadius::ZERO, theme().scrim);
                    let clicked = resp.clicked();
                    resp.surrender_focus();
                    clicked
                })
                .inner;
            if clicked_out {
                if self.add_project.open {
                    self.add_project.open = false;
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
                } else if self.dialogs.rename_target.is_some() {
                    self.dialogs.rename_target = None;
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
                    } else {
                        self.close_settings();
                    }
                }
            }
        }
        self.settings_modal(ui.ctx());
        if self.settings.open && self.oracle.picker_open {
            let screen = ui.ctx().viewport_rect();
            let bg_area = egui::Area::new(egui::Id::unique("oracle-picker-backdrop"))
                .order(egui::Order::Foreground)
                .constrain(false)
                .fade_in(false)
                .fixed_pos(screen.min)
                .show(ui.ctx(), |ui| {
                    let (_rect, resp) =
                        ui.allocate_exact_size(screen.size(), Sense::click_and_drag());
                    let clicked = resp.clicked();
                    resp.surrender_focus();
                    clicked
                });
            ui.ctx().move_to_top(bg_area.response.layer_id);
            if bg_area.inner {
                self.oracle.picker_open = false;
                self.oracle.filter.clear();
            } else {
                self.oracle_model_picker_popup(ui.ctx());
            }
        }
        // Secondary scrim when Add Project stacks above Settings so Settings stays dimmed and blocked.
        if self.settings.open && self.add_project.open {
            let screen = ui.ctx().viewport_rect();
            let sub_area = egui::Area::new(egui::Id::unique("modal-scrim-top"))
                .order(egui::Order::Foreground)
                .constrain(false)
                .fade_in(false)
                .fixed_pos(screen.min)
                .show(ui.ctx(), |ui| {
                    let (rect, resp) =
                        ui.allocate_exact_size(screen.size(), Sense::click_and_drag());
                    ui.painter().rect_filled(rect, CornerRadius::ZERO, theme().scrim);
                    let clicked = resp.clicked();
                    resp.surrender_focus();
                    clicked
                });
            ui.ctx().move_to_top(sub_area.response.layer_id);
            if sub_area.inner {
                self.add_project.open = false;
            }
        }
        self.add_project_modal(ui.ctx());
        self.palette_window(ui.ctx());
        self.thread_dialogs(ui.ctx());
        self.commit_modal(ui.ctx());
        self.image_lightbox_modal(ui.ctx());
        self.new_widget_window(ui.ctx());
        self.widget_agent_window(ui.ctx());
        self.goal_window(ui.ctx());
        self.toast_overlay(ui.ctx());
        let pointer_down = ui.ctx().input(|i| i.pointer.primary_down());
        if !pointer_down && (self.rp.dirty || self.side.dirty) {
            self.save_settings_live();
            self.rp.dirty = false;
            self.side.dirty = false;
        }
        if self.composer.drafts_dirty {
            let due = self
                .composer.drafts_dirty_at
                .map(|t| t.elapsed() >= Duration::from_millis(800))
                .unwrap_or(false);
            if due {
                self.persist_drafts();
            } else {
                ui.ctx().request_repaint_after(Duration::from_millis(850));
            }
        }
    }
}
