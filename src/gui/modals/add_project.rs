// Add Project modal with filesystem path validation and Tab directory completion.
use crate::gui::theme::*;
use crate::gui::ui_kit::{
    button, focus_ring, modal_dialog, modal_header, set_text_edit_cursor_end, text_input_frame,
};
use crate::gui::{FolkApp, ProjectPathState};
use eframe::egui::{
    self, Align, Align2, CornerRadius, Frame, Layout, Margin, RichText, Sense, Vec2,
};

impl FolkApp {
    pub(crate) fn add_project_modal(&mut self, ctx: &egui::Context) {
        if !self.add_project.open {
            return;
        }
        self.refresh_add_project_suggestions();
        let screen = ctx.viewport_rect();
        let mut close = false;
        let mut submit = false;
        let mut complete: Option<String> = None;
        let w = 520.0f32.min((screen.width() - 24.0).max(240.0));
        let state = Self::check_project_path(
            &self.add_project.field,
            &self.projects,
            &self.default_project,
        );
        let (cta_label, can_submit) = match &state {
            ProjectPathState::Existing { .. } => ("Open", true),
            ProjectPathState::New { .. } => ("Add project", true),
            _ => ("Add project", false),
        };
        let sugs = self.add_project.suggestions.clone();
        modal_dialog(
            ctx,
            "add-project-modal",
            w,
            22,
            self.settings.open,
            |ui, inner_w| {
                if modal_header(ui, "Add project", "ap-close") {
                    close = true;
                }
                ui.add_space(4.0);
                ui.label(
                    RichText::new(
                        "Enter an absolute path or relative path from your default project.",
                    )
                    .font(f(T_SMALL))
                    .color(theme().muted),
                );
                ui.add_space(12.0);
                let tid = ui.make_persistent_id("add-project-input");
                let focused = ui.memory(|m| m.has_focus(tid));
                let focus_vis = focused || self.add_project.focus;

                // Lock Tab inside the input when focused so Tab path-completion never flickers focus away.
                if focused && !sugs.is_empty() {
                    ui.memory_mut(|m| {
                        m.set_focus_lock_filter(
                            tid,
                            egui::EventFilter {
                                tab: true,
                                ..Default::default()
                            },
                        );
                    });
                }
                // Consume keyboard nav & Enter BEFORE TextEdit so Enter/Tab never blur the input.
                if focused {
                    let (up, down, tab, enter) = ui.input_mut(|i| {
                        let up = !sugs.is_empty()
                            && i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp);
                        let down = !sugs.is_empty()
                            && i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown);
                        let tab = !sugs.is_empty()
                            && i.consume_key(egui::Modifiers::NONE, egui::Key::Tab);
                        let enter = i.consume_key(egui::Modifiers::NONE, egui::Key::Enter);
                        (up, down, tab, enter)
                    });
                    if !sugs.is_empty() {
                        if down {
                            self.add_project.sel = Some(match self.add_project.sel {
                                None => 0,
                                Some(i) => (i + 1) % sugs.len(),
                            });
                        } else if up {
                            self.add_project.sel = Some(match self.add_project.sel {
                                None | Some(0) => sugs.len() - 1,
                                Some(i) => i - 1,
                            });
                        } else if tab {
                            let i = self.add_project.sel.unwrap_or(0).min(sugs.len() - 1);
                            complete = Some(sugs[i].complete.clone());
                        }
                    }
                    if enter {
                        if let Some(i) = self.add_project.sel {
                            if let Some(s) = sugs.get(i) {
                                complete = Some(s.complete.clone());
                            }
                        } else if can_submit {
                            submit = true;
                        } else {
                            self.add_project.tried_submit = true;
                        }
                    }
                }

                let is_err = !self.add_project.error.is_empty()
                    || matches!(
                        state,
                        ProjectPathState::File { .. } | ProjectPathState::Error { .. }
                    )
                    || (self.add_project.tried_submit
                        && matches!(state, ProjectPathState::NotFound { .. }));
                let resp = ui.add(
                    egui::TextEdit::singleline(&mut self.add_project.field)
                        .id(tid)
                        .hint_text(
                            RichText::new("/path/to/repo or ~/code/app")
                                .font(f(T_UI))
                                .color(theme().muted),
                        )
                        .desired_width(inner_w.max(120.0))
                        .font(f(T_UI))
                        .text_color(theme().ink)
                        .align(Align2::LEFT_CENTER)
                        .frame(
                            text_input_frame(focus_vis, is_err, true)
                                .inner_margin(Margin::symmetric(12, 10)),
                        ),
                );
                if self.add_project.focus {
                    resp.request_focus();
                    self.add_project.focus = false;
                }
                if self.add_project.cursor_end {
                    set_text_edit_cursor_end(ui.ctx(), tid, &self.add_project.field);
                    self.add_project.cursor_end = false;
                }
                if resp.changed() {
                    self.add_project.error.clear();
                    self.add_project.tried_submit = false;
                }

                let (status_txt, status_col) = if !self.add_project.error.is_empty() {
                    (self.add_project.error.clone(), theme().red)
                } else {
                    match &state {
                        ProjectPathState::Empty => (String::new(), theme().faint),
                        ProjectPathState::Existing { path } => {
                            (format!("Already in library: {path}"), theme().warn)
                        }
                        ProjectPathState::New { path } => (format!("Ready: {path}"), theme().ok),
                        ProjectPathState::NotFound { raw } => {
                            if self.add_project.tried_submit {
                                (format!("Folder not found: {raw}"), theme().red)
                            } else {
                                (format!("Folder not found: {raw}"), theme().muted)
                            }
                        }
                        ProjectPathState::File { raw } => {
                            (format!("That's a file, not a folder: {raw}"), theme().red)
                        }
                        ProjectPathState::Error { msg } => (msg.clone(), theme().red),
                    }
                };
                ui.add_space(6.0);
                // Fixed single-line status slot so long paths never wrap and jitter the modal vertically.
                let (st_rect, _) =
                    ui.allocate_exact_size(Vec2::new(inner_w, 20.0), Sense::hover());
                if !status_txt.is_empty() {
                    let shown = ellipsize(ui.ctx(), &status_txt, f(T_MICRO), inner_w);
                    ui.painter().text(
                        egui::pos2(st_rect.min.x, st_rect.center().y),
                        Align2::LEFT_CENTER,
                        &shown,
                        f(T_MICRO),
                        status_col,
                    );
                    if shown != status_txt {
                        ui.interact(
                            st_rect,
                            ui.make_persistent_id("ap-status-tip"),
                            Sense::hover(),
                        )
                        .on_hover_text(&status_txt);
                    }
                }

                // Suggestions list
                if !sugs.is_empty() {
                    ui.add_space(6.0);
                    Frame::new()
                        .fill(theme().bg)
                        .corner_radius(CornerRadius::same(theme().r_ctrl))
                        .inner_margin(Margin::same(5))
                        .show(ui, |ui| {
                            ui.set_width((inner_w - 10.0).max(120.0));
                            ui.spacing_mut().item_spacing = Vec2::new(0.0, 2.0);
                            for (idx, s) in sugs.iter().enumerate() {
                                let selected = self.add_project.sel == Some(idx);
                                let (r, _) = ui.allocate_exact_size(
                                    Vec2::new(ui.available_width(), 34.0),
                                    Sense::hover(),
                                );
                                let sresp = ui
                                    .interact(
                                        r,
                                        ui.make_persistent_id(("ap-sug", idx)),
                                        Sense::click(),
                                    )
                                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                                let active = selected || sresp.hovered() || sresp.has_focus();
                                if active {
                                    ui.painter().rect_filled(
                                        r,
                                        CornerRadius::same(theme().r_ctrl),
                                        if selected {
                                            theme().sel_side
                                        } else {
                                            theme().hover_side
                                        },
                                    );
                                }
                                stroke_icon(
                                    ui.painter(),
                                    egui::pos2(r.min.x + 15.0, r.center().y),
                                    17.0,
                                    if s.is_parent {
                                        Ico::ChevUp
                                    } else {
                                        Ico::Folder
                                    },
                                    if active { theme().ink } else { theme().muted },
                                );
                                let right_reserve = if s.existing { 62.0 } else { 14.0 };
                                ui.painter().text(
                                    egui::pos2(r.min.x + 32.0, r.center().y),
                                    Align2::LEFT_CENTER,
                                    ellipsize(
                                        ui.ctx(),
                                        &s.label,
                                        f(T_SMALL),
                                        (r.width() - 32.0 - right_reserve).max(40.0),
                                    ),
                                    f(T_SMALL),
                                    if active { theme().ink } else { theme().soft },
                                );
                                if s.existing {
                                    ui.painter().text(
                                        egui::pos2(r.max.x - 10.0, r.center().y),
                                        Align2::RIGHT_CENTER,
                                        "added",
                                        f(T_MICRO),
                                        theme().muted,
                                    );
                                }
                                if sresp.has_focus() {
                                    focus_ring(ui, r, theme().r_ctrl);
                                }
                                if sresp.clicked() {
                                    complete = Some(s.complete.clone());
                                }
                            }
                        });
                }

                ui.add_space(16.0);
                ui.allocate_ui_with_layout(
                    Vec2::new(inner_w, 32.0),
                    Layout::right_to_left(Align::Center),
                    |ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
                        ui.add_enabled_ui(can_submit, |ui| {
                            if button(ui, "ap-add", cta_label, None, true) && can_submit {
                                submit = true;
                            }
                        });
                        if button(ui, "ap-cancel", "Cancel", None, false) {
                            close = true;
                        }
                    },
                );
            },
        );

        if let Some(c) = complete {
            self.complete_add_project_path(&c);
        } else if submit {
            self.submit_add_project();
        } else if close {
            self.add_project.open = false;
        }
    }
}
