// Git commit modal with selective file staging, AI draft message, and GPG option.
use crate::gui::theme::*;
use crate::gui::ui_kit::{
    button, focus_ring, icon_button_at, modal_dialog, paint_checkbox, text_input_frame,
};
use crate::gui::FolkApp;
use eframe::egui::{
    self, Align, Align2, CornerRadius, Frame, Layout, Margin, RichText, Sense, Vec2,
};

impl FolkApp {
    pub(crate) fn commit_modal(&mut self, ctx: &egui::Context) {
        if !self.commit.open {
            return;
        }
        let branch = self
            .git.status
            .as_ref()
            .filter(|g| g.workdir == self.cfg.workdir)
            .map(|g| g.branch.clone())
            .filter(|b| !b.is_empty())
            .unwrap_or_else(|| "HEAD".to_string());
        let files: Vec<(String, String)> = self
            .git.status
            .as_ref()
            .filter(|g| g.workdir == self.cfg.workdir)
            .map(|g| {
                g.changed
                    .iter()
                    .map(|cf| (cf.rel.clone(), cf.status.clone()))
                    .collect()
            })
            .unwrap_or_default();
        let mut close = false;
        let mut do_commit = false;
        let mut do_draft = false;
        let screen = ctx.viewport_rect();
        let w = 500.0f32.min((screen.width() - 24.0).max(260.0));
        let max_files_h = (screen.height() * 0.24).clamp(72.0, 160.0);
        modal_dialog(ctx, "commit-modal", w, 22, false, |ui, inner_w| {
            // Header: title + quiet branch badge + close X
            let (hrect, _) = ui.allocate_exact_size(Vec2::new(inner_w, 32.0), Sense::hover());
            let cy = hrect.center().y;
            let title_w = measure_text_w(ui, "Commit", fb(T_TITLE));
            ui.painter().text(
                egui::pos2(hrect.min.x, cy),
                Align2::LEFT_CENTER,
                "Commit",
                fb(T_TITLE),
                theme().ink,
            );
            let close_rect = egui::Rect::from_center_size(
                egui::pos2(hrect.max.x - 16.0, cy),
                Vec2::splat(30.0),
            );
            let max_bw =
                (close_rect.min.x - (hrect.min.x + title_w + 12.0) - 10.0).clamp(48.0, 180.0);
            let bw = (measure_text_w(ui, &branch, f(T_CAPTION)) + 28.0).min(max_bw);
            let br = egui::Rect::from_min_size(
                egui::pos2(hrect.min.x + title_w + 10.0, cy - 12.0),
                Vec2::new(bw, 24.0),
            );
            ui.painter().rect_filled(
                br,
                CornerRadius::same(theme().r_chip),
                theme().chip_subtle,
            );
            stroke_icon(
                ui.painter(),
                egui::pos2(br.min.x + 11.0, br.center().y),
                14.0,
                Ico::GitBranch,
                theme().muted,
            );
            ui.painter().text(
                egui::pos2(br.min.x + 22.0, br.center().y),
                Align2::LEFT_CENTER,
                ellipsize(ctx, &branch, f(T_CAPTION), (bw - 28.0).max(20.0)),
                f(T_CAPTION),
                theme().soft,
            );
            if icon_button_at(
                ui,
                close_rect,
                ("modal-close", "commit-close"),
                Ico::X,
                16.0,
                false,
                false,
                true,
                "Close (Esc)",
            ) {
                close = true;
            }

            ui.add_space(14.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!(
                        "Files ({}/{})",
                        self.commit.selected.len(),
                        files.len()
                    ))
                    .font(fm(T_SMALL))
                    .color(theme().soft),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(4.0, 0.0);
                    let mini_link =
                        |ui: &mut egui::Ui, salt: &str, label: &str, accent: bool| -> bool {
                            let font = if accent { fm(T_MICRO) } else { f(T_MICRO) };
                            let tw = measure_text_w(ui, label, font.clone());
                            let (r, _) =
                                ui.allocate_exact_size(Vec2::new(tw + 14.0, 24.0), Sense::hover());
                            let resp = ui
                                .interact(r, ui.make_persistent_id(salt), Sense::click())
                                .on_hover_cursor(egui::CursorIcon::PointingHand);
                            let act = resp.hovered() || resp.has_focus();
                            if act {
                                ui.painter().rect_filled(
                                    r,
                                    CornerRadius::same(theme().r_chip),
                                    theme().hover_side,
                                );
                            }
                            ui.painter().text(
                                r.center(),
                                Align2::CENTER_CENTER,
                                label,
                                font,
                                if accent {
                                    theme().link_prose
                                } else if act {
                                    theme().ink
                                } else {
                                    theme().muted
                                },
                            );
                            if resp.has_focus() {
                                focus_ring(ui, r, theme().r_chip);
                            }
                            resp.clicked()
                        };
                    if mini_link(ui, "commit-sel-none", "None", false) {
                        self.commit.selected.clear();
                    }
                    if mini_link(ui, "commit-sel-all", "All", true) {
                        self.commit.selected = files.iter().map(|(p, _)| p.clone()).collect();
                    }
                });
            });
            ui.add_space(6.0);
            Frame::new()
                .fill(theme().bg)
                .corner_radius(CornerRadius::same(theme().r_ctrl))
                .inner_margin(Margin::same(5))
                .show(ui, |ui| {
                    let list_w = (inner_w - 10.0).max(160.0);
                    ui.set_width(list_w);
                    let rows_h = if files.is_empty() {
                        36.0
                    } else {
                        files.len() as f32 * 30.0 + files.len().saturating_sub(1) as f32 * 2.0
                    };
                    let need_scroll = rows_h > max_files_h;
                    let mut draw_files = |ui: &mut egui::Ui, rw: f32| {
                        ui.spacing_mut().item_spacing = Vec2::new(0.0, 2.0);
                        if files.is_empty() {
                            ui.add_space(8.0);
                            ui.label(
                                RichText::new("No changed files.")
                                    .font(f(T_MICRO))
                                    .color(theme().faint),
                            );
                            ui.add_space(8.0);
                        }
                        for (idx, (path, status)) in files.iter().enumerate() {
                            let checked = self.commit.selected.contains(path);
                            let (r, _) =
                                ui.allocate_exact_size(Vec2::new(rw, 30.0), Sense::hover());
                            let resp = ui
                                .interact(
                                    r,
                                    ui.make_persistent_id(("commit-file", idx)),
                                    Sense::click(),
                                )
                                .on_hover_cursor(egui::CursorIcon::PointingHand);
                            let hovered = resp.hovered() || resp.has_focus();
                            if hovered {
                                ui.painter().rect_filled(
                                    r,
                                    CornerRadius::same(theme().r_chip),
                                    theme().hover_side,
                                );
                            }
                            paint_checkbox(
                                ui.painter(),
                                egui::pos2(r.min.x + 15.0, r.center().y),
                                checked,
                                hovered,
                            );
                            let st_col = match status.as_str() {
                                "A" | "?" | "??" => theme().ok,
                                "D" => theme().red,
                                _ => theme().diff_mod,
                            };
                            ui.painter().text(
                                egui::pos2(r.min.x + 36.0, r.center().y),
                                Align2::CENTER_CENTER,
                                status,
                                fm(T_CAPTION),
                                st_col,
                            );
                            ui.painter().text(
                                egui::pos2(r.min.x + 50.0, r.center().y),
                                Align2::LEFT_CENTER,
                                ellipsize(
                                    ctx,
                                    path,
                                    f(T_MICRO),
                                    (r.width() - 58.0).max(40.0),
                                ),
                                f(T_MICRO),
                                if checked || hovered {
                                    theme().ink
                                } else {
                                    theme().muted
                                },
                            );
                            if resp.has_focus() {
                                focus_ring(ui, r, theme().r_chip);
                            }
                            if resp.clicked() {
                                if checked {
                                    self.commit.selected.remove(path);
                                } else {
                                    self.commit.selected.insert(path.clone());
                                }
                            }
                        }
                    };
                    if need_scroll {
                        egui::ScrollArea::vertical()
                            .id_salt("commit-files-scroll")
                            .auto_shrink([false, false])
                            .min_scrolled_height(max_files_h)
                            .max_height(max_files_h)
                            .scroll_bar_visibility(
                                egui::containers::scroll_area::ScrollBarVisibility::VisibleWhenNeeded,
                            )
                            .show(ui, |ui| draw_files(ui, (list_w - 10.0).max(140.0)));
                    } else {
                        draw_files(ui, list_w);
                    }
                });
            ui.add_space(12.0);
            ui.label(RichText::new("Message").font(fm(T_SMALL)).color(theme().soft));
            ui.add_space(6.0);
            let msg_id = ui.make_persistent_id("commit-msg-input");
            let focused = ui.memory(|m| m.has_focus(msg_id));
            let focus_vis = focused || self.commit.focus;
            let sel_n = self.commit.selected.len();
            let can_commit = sel_n > 0 && !self.commit.message.trim().is_empty();
            if focused
                && can_commit
                && ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Enter))
            {
                do_commit = true;
            }
            let mresp = text_input_frame(focus_vis, false, true)
                .inner_margin(Margin::symmetric(12, 10))
                .show(ui, |ui| {
                    ui.add(
                        egui::TextEdit::multiline(&mut self.commit.message)
                            .id(msg_id)
                            .desired_rows(3)
                            .desired_width((inner_w - 26.0).max(160.0))
                            .font(f(T_SMALL))
                            .text_color(theme().ink)
                            .hint_text(
                                RichText::new("Describe your changes… (Ctrl+Enter to commit)")
                                    .font(f(T_SMALL))
                                    .color(theme().faint),
                            )
                            .frame(Frame::NONE),
                    )
                })
                .inner;
            if self.commit.focus {
                mresp.request_focus();
                self.commit.focus = false;
            }
            ui.add_space(16.0);
            let draft_busy = self.commit.draft_pending;
            let gpg_lbl = "No GPG sign";
            let gpg_w = 24.0 + measure_text_w(ui, gpg_lbl, f(T_MICRO)) + 6.0;
            let d_lbl = if draft_busy { "Drafting…" } else { "Draft" };
            let commit_lbl = format!("Commit ({sel_n})");
            let left_w = gpg_w + 8.0 + (measure_text_w(ui, d_lbl, fm(T_SMALL)) + 28.0).max(64.0);
            let right_w = (measure_text_w(ui, &commit_lbl, fm(T_SMALL)) + 28.0).max(64.0)
                + 8.0
                + (measure_text_w(ui, "Cancel", fm(T_SMALL)) + 28.0).max(64.0);
            let stacked = left_w + right_w + 16.0 > inner_w;

            let paint_left = |ui: &mut egui::Ui,
                              commit_unsigned: &mut bool,
                              do_draft: &mut bool| {
                let (gr, _) = ui.allocate_exact_size(Vec2::new(gpg_w, 34.0), Sense::hover());
                let gresp = ui
                    .interact(gr, ui.make_persistent_id("commit-gpg"), Sense::click())
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                let ghov = gresp.hovered() || gresp.has_focus();
                paint_checkbox(
                    ui.painter(),
                    egui::pos2(gr.min.x + 8.0, gr.center().y),
                    *commit_unsigned,
                    ghov,
                );
                ui.painter().text(
                    egui::pos2(gr.min.x + 24.0, gr.center().y),
                    Align2::LEFT_CENTER,
                    gpg_lbl,
                    f(T_MICRO),
                    if ghov { theme().ink } else { theme().soft },
                );
                if gresp.has_focus() {
                    focus_ring(ui, gr, theme().r_ctrl);
                }
                if gresp.clicked() {
                    *commit_unsigned = !*commit_unsigned;
                }
                ui.add_enabled_ui(!draft_busy && sel_n > 0, |ui| {
                    if button(ui, "commit-draft", d_lbl, None, false) {
                        *do_draft = true;
                    }
                });
            };
            let paint_right = |ui: &mut egui::Ui, do_commit: &mut bool, close: &mut bool| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
                    ui.add_enabled_ui(can_commit, |ui| {
                        if button(ui, "commit-submit", &commit_lbl, None, true) && can_commit {
                            *do_commit = true;
                        }
                    });
                    if button(ui, "commit-cancel", "Cancel", None, false) {
                        *close = true;
                    }
                });
            };

            if stacked {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
                    paint_left(ui, &mut self.commit.unsigned, &mut do_draft);
                });
                ui.add_space(8.0);
                paint_right(ui, &mut do_commit, &mut close);
            } else {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
                    paint_left(ui, &mut self.commit.unsigned, &mut do_draft);
                    paint_right(ui, &mut do_commit, &mut close);
                });
            }
        });
        if close {
            self.commit.open = false;
        } else if do_draft {
            self.draft_commit_message();
        } else if do_commit {
            self.execute_git_commit();
        }
    }
}
