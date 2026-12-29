// Compact `/goal` launcher modal: objective, optional check command, Oracle participation toggle,
// and resume action when a paused/blocked goal already exists in the active thread.
use crate::gui::theme::*;
use crate::gui::ui_kit::{button, modal_dialog, modal_header, text_input_frame};
use crate::gui::FolkApp;
use eframe::egui::{self, Frame, RichText, Sense, Vec2};
use folk::agent::{self, GoalRunMode, GoalStatus};

pub(crate) struct GoalModalRequest {
    pub(crate) objective: String,
    pub(crate) check_cmd: String,
    pub(crate) use_oracle: bool,
    pub(crate) focus: bool,
    pub(crate) error: Option<String>,
}

impl FolkApp {
    pub(crate) fn open_goal_modal(&mut self, initial_objective: Option<String>) {
        self.close_all_popups();
        let default_check = self
            .cfg
            .loop_cfg
            .verify_cmd
            .clone();
        self.dialogs.goal_modal = Some(GoalModalRequest {
            objective: initial_objective.unwrap_or_default(),
            check_cmd: default_check,
            use_oracle: self.cfg.oracle.is_enabled(),
            focus: true,
            error: None,
        });
        self.any_modal_open = true;
        if let Some(ctx) = &self.egui_ctx {
            ctx.request_repaint();
        }
    }

    pub(crate) fn close_goal_modal(&mut self) {
        self.dialogs.goal_modal = None;
        self.composer.want_focus = true;
    }

    pub(crate) fn goal_window(&mut self, ctx: &egui::Context) {
        let Some(mut req) = self.dialogs.goal_modal.take() else {
            return;
        };
        let resumable = self
            .cfg
            .session_dir
            .as_deref()
            .and_then(agent::load_goal_state)
            .filter(|g| matches!(g.status, GoalStatus::Paused | GoalStatus::Blocked));
        let oracle_enabled = self.cfg.oracle.is_enabled();
        let oracle_label = self.cfg.oracle.model_display();
        let width = (ctx.viewport_rect().width() - 32.0).clamp(280.0, 500.0);
        let mut close = false;
        let mut start = false;
        let mut resume = false;

        modal_dialog(ctx, "goal-modal", width, 20, false, |ui, inner_w| {
            close = modal_header(ui, "Autonomous goal", "goal-modal-close");
            ui.add_space(6.0);
            ui.add(
                egui::Label::new(
                    RichText::new(
                        "Runs in an isolated git worktree (wt-goal) across fresh-context passes until real implementation analysis verifies every acceptance criterion.",
                    )
                    .font(f(T_CAPTION))
                    .color(theme().muted),
                )
                .wrap(),
            );
            ui.add_space(10.0);

            ui.label(
                RichText::new("Goal objective")
                    .font(f(T_CAPTION))
                    .color(theme().muted),
            );
            ui.add_space(4.0);
            let obj_id = ui.make_persistent_id("goal-modal-objective");
            let focused = ui.memory(|m| m.has_focus(obj_id));
            let shortcut = focused
                && !req.objective.trim().is_empty()
                && ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Enter));
            let need_scroll = req.objective.lines().count() > 5 || req.objective.len() > 260;
            text_input_frame(focused, false, true).show(ui, |ui| {
                let mut draw_edit = |ui: &mut egui::Ui| {
                    let resp = ui.add(
                        egui::TextEdit::multiline(&mut req.objective)
                            .id(obj_id)
                            .desired_rows(4)
                            .desired_width(ui.available_width())
                            .font(f(T_SMALL))
                            .text_color(theme().ink)
                            .hint_text(
                                RichText::new("What should Folk build, refactor, or fix and verify end-to-end?")
                                    .font(f(T_SMALL))
                                    .color(theme().faint),
                            )
                            .frame(Frame::NONE),
                    );
                    if req.focus {
                        resp.request_focus();
                        req.focus = false;
                    }
                    if resp.changed() {
                        req.error = None;
                    }
                };
                if need_scroll {
                    egui::ScrollArea::vertical()
                        .id_salt("goal-modal-obj-scroll")
                        .max_height(150.0)
                        .auto_shrink([false, true])
                        .scroll_bar_visibility(
                            egui::containers::scroll_area::ScrollBarVisibility::VisibleWhenNeeded,
                        )
                        .show(ui, draw_edit);
                } else {
                    draw_edit(ui);
                }
            });

            ui.add_space(10.0);
            ui.label(
                RichText::new("Verification command (optional)")
                    .font(f(T_CAPTION))
                    .color(theme().muted),
            );
            ui.add_space(4.0);
            let chk_id = ui.make_persistent_id("goal-modal-check");
            let chk_focused = ui.memory(|m| m.has_focus(chk_id));
            text_input_frame(chk_focused, false, true).show(ui, |ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut req.check_cmd)
                        .id(chk_id)
                        .desired_width(ui.available_width())
                        .font(mono(T_MONO_MICRO))
                        .text_color(theme().ink)
                        .hint_text(
                            RichText::new("Auto-detected static checks · e.g. cargo test")
                                .font(f(T_CAPTION))
                                .color(theme().faint),
                        )
                        .frame(Frame::NONE),
                );
            });

            ui.add_space(10.0);
            let (or_r, _) = ui.allocate_exact_size(Vec2::new(inner_w, 26.0), Sense::hover());
            let or_resp = ui
                .interact(
                    or_r,
                    ui.make_persistent_id("goal-modal-oracle"),
                    if oracle_enabled {
                        Sense::click()
                    } else {
                        Sense::hover()
                    },
                )
                .on_hover_cursor(if oracle_enabled {
                    egui::CursorIcon::PointingHand
                } else {
                    egui::CursorIcon::Default
                });
            if oracle_enabled && or_resp.clicked() {
                req.use_oracle = !req.use_oracle;
            }
            let box_r = egui::Rect::from_center_size(
                egui::pos2(or_r.min.x + 8.0, or_r.center().y),
                Vec2::splat(15.0),
            );
            let checked = oracle_enabled && req.use_oracle;
            ui.painter().rect_filled(
                box_r,
                egui::CornerRadius::same(4),
                if checked {
                    theme().link
                } else {
                    theme().chip_subtle
                },
            );
            if checked {
                stroke_icon(ui.painter(), box_r.center(), 11.5, Ico::Check, theme().primary_fg);
            }
            let or_text = if oracle_enabled {
                format!("Use Oracle ({oracle_label}) for plan, unblock & audit")
            } else {
                "Oracle disabled (enable in Settings → Model & server)".to_string()
            };
            ui.painter().text(
                egui::pos2(box_r.max.x + 8.0, or_r.center().y),
                egui::Align2::LEFT_CENTER,
                ellipsize(
                    ui.ctx(),
                    &or_text,
                    f(T_CAPTION),
                    (or_r.width() - 28.0).max(40.0),
                ),
                f(T_CAPTION),
                if oracle_enabled {
                    theme().soft
                } else {
                    theme().faint
                },
            );

            if let Some(ref err) = req.error {
                ui.add_space(6.0);
                ui.add(
                    egui::Label::new(RichText::new(err).font(f(T_CAPTION)).color(theme().red))
                        .wrap(),
                );
            }

            ui.add_space(12.0);
            ui.allocate_ui_with_layout(
                Vec2::new(inner_w, 32.0),
                egui::Layout::right_to_left(egui::Align::Center),
                |ui| {
                    let valid = !req.objective.trim().is_empty();
                    start = shortcut
                        || ui
                            .add_enabled_ui(valid, |ui| {
                                button(ui, "goal-modal-start", "Start goal", None, true)
                            })
                            .inner;
                    if resumable.is_some() {
                        resume = button(ui, "goal-modal-resume", "Resume saved", None, false);
                    }
                    close |= button(ui, "goal-modal-cancel", "Cancel", None, false);
                },
            );
        });

        if close {
            self.close_goal_modal();
        } else if resume {
            self.close_goal_modal();
            self.start_goal_run(GoalRunMode::Resume);
        } else if start {
            let objective = req.objective.trim().to_string();
            let check_cmd = req.check_cmd.trim().to_string();
            let use_oracle = req.use_oracle;
            if objective.is_empty() {
                req.error = Some("Enter a goal objective first.".to_string());
                self.dialogs.goal_modal = Some(req);
            } else {
                self.close_goal_modal();
                self.start_goal_run(GoalRunMode::Start {
                    objective,
                    check_cmd,
                    use_oracle,
                });
            }
        } else {
            self.dialogs.goal_modal = Some(req);
        }
    }
}
