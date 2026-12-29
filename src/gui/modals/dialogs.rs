// Thread confirmation/rename dialogs and image lightbox modal.
use crate::gui::persistence::{load_sessions, session_cwd, write_session_meta_title};
use crate::gui::theme::*;
use crate::gui::ui_kit::{
    button, button_destructive, modal_dialog, modal_header, set_text_edit_cursor_end,
    text_input_frame,
};
use crate::gui::{load_png_texture, FolkApp};
use eframe::egui::{self, Align, Align2, CornerRadius, Layout, Margin, RichText, Sense, Vec2};
use folk::snapshots;
use std::fs;
use std::path::PathBuf;

impl FolkApp {
    pub(crate) fn thread_dialogs(&mut self, ctx: &egui::Context) {
        // Rename thread
        if let Some(target) = self.dialogs.rename_target.clone() {
            let mut save = false;
            let mut cancel = false;
            let can_save = !self.dialogs.rename_text.trim().is_empty();
            let w = 440.0f32.min((ctx.viewport_rect().width() - 24.0).max(240.0));
            modal_dialog(ctx, "rename-thread", w, 22, false, |ui, inner_w| {
                if modal_header(ui, "Rename thread", "ren-close") {
                    cancel = true;
                }
                ui.add_space(12.0);
                let rid = ui.make_persistent_id("rename-thread-input");
                let focused = ui.memory(|m| m.has_focus(rid));
                let focus_vis = focused || self.dialogs.rename_focus;
                if focused
                    && can_save
                    && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter))
                {
                    save = true;
                }
                let resp = ui.add(
                    egui::TextEdit::singleline(&mut self.dialogs.rename_text)
                        .id(rid)
                        .desired_width(inner_w.max(120.0))
                        .font(f(T_UI))
                        .text_color(theme().ink)
                        .align(Align2::LEFT_CENTER)
                        .frame(
                            text_input_frame(focus_vis, false, true)
                                .inner_margin(Margin::symmetric(12, 9)),
                        ),
                );
                if self.dialogs.rename_focus {
                    resp.request_focus();
                    set_text_edit_cursor_end(ui.ctx(), rid, &self.dialogs.rename_text);
                    self.dialogs.rename_focus = false;
                }
                ui.add_space(14.0);
                ui.allocate_ui_with_layout(
                    Vec2::new(inner_w, 32.0),
                    Layout::right_to_left(Align::Center),
                    |ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
                        ui.add_enabled_ui(can_save, |ui| {
                            if button(ui, "ren-save", "Save", None, true) && can_save {
                                save = true;
                            }
                        });
                        if button(ui, "ren-cancel", "Cancel", None, false) {
                            cancel = true;
                        }
                    },
                );
            });
            if save {
                let title = self.dialogs.rename_text.trim().to_string();
                if !title.is_empty() {
                    let cwd = session_cwd(&target)
                        .map(PathBuf::from)
                        .unwrap_or_else(|| self.cfg.workdir.clone());
                    write_session_meta_title(&target, &cwd, &title);
                    self.caches.io.remove(&format!("title:{target:?}"));
                    self.sessions = load_sessions(self.cfg.session_dir.as_deref());
                    self.toast("Renamed", false);
                }
                self.dialogs.rename_target = None;
            } else if cancel {
                self.dialogs.rename_target = None;
            }
        }

        // Delete thread confirmation (never consumes bare Enter unconditionally so Tab->Cancel+Enter is safe)
        if let Some(target) = self.dialogs.confirm_delete.clone() {
            let mut del = false;
            let mut cancel = false;
            let is_running = self.runs.contains_key(&target);
            let w = 440.0f32.min((ctx.viewport_rect().width() - 24.0).max(240.0));
            modal_dialog(ctx, "delete-thread", w, 22, false, |ui, _inner_w| {
                if modal_header(ui, "Delete thread?", "del-close") {
                    cancel = true;
                }
                ui.add_space(6.0);
                let msg = if is_running {
                    "This thread is still running. Stop it before deleting."
                } else {
                    "This removes the thread transcript from ~/.folk/sessions/."
                };
                ui.add(
                    egui::Label::new(
                        RichText::new(msg)
                            .font(f(T_SMALL))
                            .color(if is_running {
                                theme().red
                            } else {
                                theme().muted
                            }),
                    )
                    .wrap(),
                );
                ui.add_space(16.0);
                let rw = ui.available_width();
                ui.allocate_ui_with_layout(
                    Vec2::new(rw, 32.0),
                    Layout::right_to_left(Align::Center),
                    |ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
                        if !is_running && button_destructive(ui, "del-ok", "Delete") {
                            del = true;
                        }
                        if button(ui, "del-cancel", "Cancel", None, false) {
                            cancel = true;
                        }
                    },
                );
            });
            if del {
                if self.runs.contains_key(&target) {
                    self.toast("Stop this thread before deleting it.", true);
                } else {
                    let was_active = self.cfg.session_dir.as_deref() == Some(target.as_path());
                    let snap_cwd = session_cwd(&target)
                        .map(PathBuf::from)
                        .unwrap_or_else(|| self.cfg.workdir.clone());
                    snapshots::delete_session_refs(&snap_cwd, &target);
                    let _ = fs::remove_dir_all(&target);
                    self.caches.search.remove(&target);
                    self.sessions = load_sessions(None);
                    if was_active {
                        self.cfg.session_dir = None;
                        self.lines.clear();
                        let p = fs::canonicalize(&self.cfg.workdir)
                            .unwrap_or_else(|_| self.cfg.workdir.clone())
                            .display()
                            .to_string();
                        let _ = self.open_new_thread(&p);
                    }
                    self.toast("Thread deleted", false);
                }
                self.dialogs.confirm_delete = None;
            } else if cancel {
                self.dialogs.confirm_delete = None;
            }
        }

        // Undo snapshot confirmation (never consumes bare Enter unconditionally)
        if let Some((sd, snap)) = self.dialogs.confirm_undo.clone() {
            let mut restore = false;
            let mut cancel = false;
            let w = 440.0f32.min((ctx.viewport_rect().width() - 24.0).max(240.0));
            modal_dialog(ctx, "undo-snapshot", w, 22, false, |ui, _inner_w| {
                if modal_header(ui, "Restore checkpoint?", "undo-close") {
                    cancel = true;
                }
                ui.add_space(6.0);
                ui.add(
                    egui::Label::new(
                        RichText::new(format!(
                            "This runs git checkout -f {} ({}) in {}. Uncommitted changes will be lost.",
                            &snap.commit[..snap.commit.len().min(8)],
                            snap.label,
                            self.cfg.workdir.display()
                        ))
                        .font(f(T_SMALL))
                        .color(theme().muted),
                    )
                    .wrap(),
                );
                ui.add_space(16.0);
                let rw = ui.available_width();
                ui.allocate_ui_with_layout(
                    Vec2::new(rw, 32.0),
                    Layout::right_to_left(Align::Center),
                    |ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
                        if button_destructive(ui, "undo-ok", "Restore") {
                            restore = true;
                        }
                        if button(ui, "undo-cancel", "Cancel", None, false) {
                            cancel = true;
                        }
                    },
                );
            });
            if restore {
                match snapshots::restore(&self.cfg.workdir, &sd, &snap.id) {
                    Ok(msg) => {
                        self.caches.dir.clear();
                        self.caches.io.clear();
                        self.lines.push(format!("@note {msg}"));
                        self.toast("Checkpoint restored", false);
                    }
                    Err(e) => self.toast(&e, true),
                }
                self.dialogs.confirm_undo = None;
            } else if cancel {
                self.dialogs.confirm_undo = None;
            }
        }

        // Per-file revert confirmation (saves a safety checkpoint first; never consumes bare Enter)
        if let Some((rel, status)) = self.dialogs.confirm_revert.clone() {
            let mut revert = false;
            let mut cancel = false;
            let w = 440.0f32.min((ctx.viewport_rect().width() - 24.0).max(240.0));
            modal_dialog(ctx, "revert-file", w, 22, false, |ui, _inner_w| {
                if modal_header(ui, "Revert file changes?", "rev-close") {
                    cancel = true;
                }
                ui.add_space(6.0);
                ui.add(
                    egui::Label::new(
                        RichText::new(format!(
                            "Discard changes in {rel}? A safety snapshot will be saved first when in a git session."
                        ))
                        .font(f(T_SMALL))
                        .color(theme().muted),
                    )
                    .wrap(),
                );
                ui.add_space(16.0);
                let rw = ui.available_width();
                ui.allocate_ui_with_layout(
                    Vec2::new(rw, 32.0),
                    Layout::right_to_left(Align::Center),
                    |ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
                        if button_destructive(ui, "rev-ok", "Revert") {
                            revert = true;
                        }
                        if button(ui, "rev-cancel", "Cancel", None, false) {
                            cancel = true;
                        }
                    },
                );
            });
            if revert {
                self.revert_changed_file(&rel, &status);
                self.dialogs.confirm_revert = None;
            } else if cancel {
                self.dialogs.confirm_revert = None;
            }
        }
    }

    pub(crate) fn image_lightbox_modal(&mut self, ctx: &egui::Context) {
        let Some((path, title)) = self.lightbox_image.clone() else {
            return;
        };
        let tex_info = load_png_texture(ctx, &mut self.caches.lightbox, &path, 1600);
        let screen = ctx.viewport_rect();
        let max_w = (screen.width() * 0.85 - 44.0).max(200.0);
        let max_h = (screen.height() * 0.82 - 72.0).max(160.0);
        let img_dims = tex_info.map(|(tid, [iw, ih])| {
            let aspect = if ih > 0 { iw as f32 / ih as f32 } else { 1.0 };
            let (dw, dh) = if aspect >= max_w / max_h {
                (
                    max_w.min(iw as f32),
                    (max_w.min(iw as f32) / aspect).max(40.0),
                )
            } else {
                (
                    (max_h.min(ih as f32) * aspect).max(40.0),
                    max_h.min(ih as f32),
                )
            };
            (tid, iw, ih, dw, dh)
        });
        let card_w = match img_dims {
            Some((_, _, _, dw, _)) => (dw + 34.0).clamp(280.0, screen.width() - 48.0),
            None => 380.0f32.min(screen.width() - 48.0),
        };
        let mut close = false;
        modal_dialog(ctx, "image-lightbox", card_w, 16, false, |ui, _inner_w| {
            let hdr = if let Some((_, iw, ih, _, _)) = img_dims {
                format!("{title}  ({iw}×{ih})")
            } else {
                title.clone()
            };
            if modal_header(ui, &hdr, "lightbox-close") {
                close = true;
            }
            ui.add_space(10.0);
            if let Some((tid, _, _, dw, dh)) = img_dims {
                ui.vertical_centered(|ui| {
                    let (ir, _) = ui.allocate_exact_size(Vec2::new(dw, dh), Sense::hover());
                    egui::Image::from_texture((tid, Vec2::new(dw, dh)))
                        .corner_radius(CornerRadius::same(theme().r_ctrl))
                        .paint_at(ui, ir);
                });
            } else {
                ui.label(
                    RichText::new("Preview unavailable for this image format.")
                        .font(f(T_SMALL))
                        .color(theme().muted),
                );
            }
        });
        if close {
            self.lightbox_image = None;
        }
    }
}
