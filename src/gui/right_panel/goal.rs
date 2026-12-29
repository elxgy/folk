// Overview Goal section: clean T3-inspired borderless live progress & acceptance criteria card.
// Occupies 0px when no goal.json exists in the active thread.
use super::git_data::read_worktree_diff;
use crate::gui::theme::*;
use crate::gui::ui_kit;
use crate::gui::{mtime_of, FolkApp};
use eframe::egui::{self, Align2, CornerRadius, Frame, Margin, Sense, Vec2};
use folk::agent::{
    self, CriterionStatus, GoalRunMode, GoalState, GoalStatus, GOAL_WORKTREE_NAME,
};
use std::path::PathBuf;

impl FolkApp {
    pub(super) fn current_session_goal(&mut self) -> Option<GoalState> {
        let sd = self.cfg.session_dir.clone()?;
        let mt = mtime_of(&agent::goal_state_path(&sd));
        if let Some((cached_sd, cached_mt, cached_goal)) = &self.rp.goal_cache {
            if cached_sd == &sd && *cached_mt == mt {
                return cached_goal.clone();
            }
        }
        let loaded = agent::load_goal_state(&sd);
        self.rp.goal_cache = Some((sd, mt, loaded.clone()));
        loaded
    }

    pub(super) fn rp_goal(&mut self, ui: &mut egui::Ui, goal: &GoalState) {
        let w = ui.available_width();
        let is_running = self.active_is_running();
        let passed = goal.passed_criteria_count();
        let total = goal.criteria.len();
        let all_pass = total > 0 && passed == total && goal.status == GoalStatus::Achieved;
        let can_dismiss = !is_running && goal.status != GoalStatus::Running;
        let wt_path = goal
            .worktree_path
            .as_deref()
            .map(PathBuf::from)
            .filter(|p| p.is_dir())
            .or_else(|| {
                self.cfg
                    .session_dir
                    .as_ref()
                    .map(|sd| sd.join(GOAL_WORKTREE_NAME))
                    .filter(|p| p.is_dir())
            });
        let time = ui.input(|i| i.time);

        let mut toggle_section = false;
        let mut dismiss_clicked = false;
        let mut view_diff = false;
        let mut apply_wt = false;
        let mut resume_goal = false;

        Frame::new()
            .inner_margin(Margin::symmetric(4, 0))
            .show(ui, |ui| {
                let inner_w = (w - 8.0).max(120.0);
                ui.set_width(inner_w);
                ui.spacing_mut().item_spacing = Vec2::ZERO;

                // 26px collapsible header matching Tasks & Subagents.
                let (hrect, _) = ui.allocate_exact_size(Vec2::new(inner_w, 26.0), Sense::hover());
                let hy = hrect.center().y;
                let clear_w = if can_dismiss { 26.0 } else { 0.0 };
                let header_hit = egui::Rect::from_min_max(
                    hrect.min,
                    egui::pos2(hrect.max.x - clear_w, hrect.max.y),
                );
                let hresp = ui
                    .interact(
                        header_hit,
                        ui.make_persistent_id("rp-goal-hdr"),
                        Sense::click(),
                    )
                    .on_hover_text(format!(
                        "{}\nClick to {}",
                        goal.objective,
                        if self.rp.goal_collapsed {
                            "expand"
                        } else {
                            "collapse"
                        }
                    ))
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                let active_h = hresp.hovered() || hresp.has_focus();
                if active_h {
                    ui.painter().rect_filled(
                        header_hit,
                        CornerRadius::same(theme().r_chip),
                        theme().hover_side,
                    );
                }
                if hresp.has_focus() {
                    ui_kit::focus_ring(ui, header_hit, theme().r_chip);
                }
                stroke_icon(
                    ui.painter(),
                    egui::pos2(header_hit.min.x + 8.0, hy),
                    13.0,
                    if self.rp.goal_collapsed {
                        Ico::ChevRight
                    } else {
                        Ico::ChevDown
                    },
                    if active_h {
                        theme().ink
                    } else {
                        theme().muted
                    },
                );
                let title_x = if is_running && goal.status == GoalStatus::Running {
                    ui_kit::paint_spinner(
                        ui.painter(),
                        egui::pos2(header_hit.min.x + 22.0, hy),
                        4.2,
                        1.3,
                        time,
                        theme().link,
                    );
                    header_hit.min.x + 31.0
                } else {
                    header_hit.min.x + 21.0
                };
                ui.painter().text(
                    egui::pos2(title_x, hy),
                    Align2::LEFT_CENTER,
                    "Goal",
                    fm(T_CAPTION),
                    if active_h { theme().ink } else { theme().soft },
                );

                let phase_lbl = match goal.phase.as_str() {
                    "setup" => "Worktree",
                    "planning" => "Planning",
                    "building" => "Building",
                    "checking" => "Checking",
                    "analyzing" => "Analyzing",
                    "oracle_audit" => "Oracle audit",
                    "oracle_unblock" => "Oracle unblock",
                    _ => "",
                };
                let (badge_txt, badge_col) = match goal.status {
                    GoalStatus::Running if is_running => {
                        let p = if goal.iteration > 0 {
                            if phase_lbl.is_empty() {
                                format!("Pass {}", goal.iteration)
                            } else {
                                format!("Pass {} · {phase_lbl}", goal.iteration)
                            }
                        } else if !phase_lbl.is_empty() {
                            phase_lbl.to_string()
                        } else {
                            "Running".to_string()
                        };
                        (p, theme().link)
                    }
                    GoalStatus::Achieved => (format!("Verified · {passed}/{total}"), theme().ok),
                    GoalStatus::Applied => ("Applied".to_string(), theme().ok),
                    GoalStatus::Blocked => (format!("Blocked · {passed}/{total}"), theme().warn),
                    _ => (format!("Paused · {passed}/{total}"), theme().muted),
                };
                ui.painter().text(
                    egui::pos2(header_hit.max.x - 4.0, hy),
                    Align2::RIGHT_CENTER,
                    &badge_txt,
                    f(T_CAPTION),
                    badge_col,
                );
                if hresp.clicked() {
                    toggle_section = true;
                }
                if can_dismiss {
                    let clr_r = egui::Rect::from_center_size(
                        egui::pos2(hrect.max.x - 11.0, hy),
                        Vec2::splat(22.0),
                    );
                    if ui_kit::icon_button_at(
                        ui,
                        clr_r,
                        "rp-goal-clear",
                        Ico::X,
                        13.0,
                        false,
                        false,
                        true,
                        "Dismiss goal summary",
                    ) {
                        dismiss_clicked = true;
                    }
                }

                // Subtle 3px progress bar across inner width.
                if total > 0 {
                    ui.add_space(4.0);
                    let (bar_r, _) =
                        ui.allocate_exact_size(Vec2::new(inner_w, 3.0), Sense::hover());
                    ui.painter()
                        .rect_filled(bar_r, CornerRadius::same(2), theme().track);
                    let frac = (passed as f32 / total as f32).clamp(0.0, 1.0);
                    if frac > 0.0 {
                        let fill_col = if all_pass || goal.status == GoalStatus::Applied {
                            theme().ok
                        } else if goal.status == GoalStatus::Blocked {
                            theme().warn
                        } else {
                            theme().link
                        };
                        let fw = (bar_r.width() * frac).max(3.0);
                        ui.painter().rect_filled(
                            egui::Rect::from_min_size(bar_r.min, Vec2::new(fw, 3.0)),
                            CornerRadius::same(2),
                            fill_col,
                        );
                    }
                }

                if !self.rp.goal_collapsed {
                    ui.add_space(5.0);
                    // Compact objective line
                    let (obj_r, obj_resp) =
                        ui.allocate_exact_size(Vec2::new(inner_w, 18.0), Sense::hover());
                    let obj_shown = ellipsize(
                        ui.ctx(),
                        &collapse_ws(&goal.objective),
                        f(T_CAPTION),
                        (inner_w - 8.0).max(40.0),
                    );
                    ui.painter().text(
                        egui::pos2(obj_r.min.x + 4.0, obj_r.center().y),
                        Align2::LEFT_CENTER,
                        &obj_shown,
                        f(T_CAPTION),
                        theme().muted,
                    );
                    obj_resp.on_hover_text(&goal.objective);

                    if !goal.criteria.is_empty() {
                        ui.add_space(3.0);
                        for crit in &goal.criteria {
                            let has_ev = !crit.evidence.trim().is_empty();
                            let row_h = if has_ev { 35.0 } else { 24.0 };
                            let (rect, resp) =
                                ui.allocate_exact_size(Vec2::new(inner_w, row_h), Sense::hover());
                            let top_cy = if has_ev {
                                rect.min.y + 11.5
                            } else {
                                rect.center().y
                            };
                            let ix = rect.min.x + 9.0;
                            match crit.status {
                                CriterionStatus::Pass => stroke_icon(
                                    ui.painter(),
                                    egui::pos2(ix, top_cy),
                                    13.5,
                                    Ico::Check,
                                    theme().ok,
                                ),
                                CriterionStatus::Fail => stroke_icon(
                                    ui.painter(),
                                    egui::pos2(ix, top_cy),
                                    13.5,
                                    Ico::X,
                                    theme().red,
                                ),
                                CriterionStatus::Pending => stroke_icon(
                                    ui.painter(),
                                    egui::pos2(ix, top_cy),
                                    13.0,
                                    Ico::Circle,
                                    theme().faint,
                                ),
                            }
                            let tx = rect.min.x + 22.0;
                            let tw = (rect.max.x - tx - 4.0).max(40.0);
                            let label_col = match crit.status {
                                CriterionStatus::Pass => theme().soft,
                                CriterionStatus::Fail => theme().ink,
                                CriterionStatus::Pending => theme().muted,
                            };
                            ui.painter().text(
                                egui::pos2(tx, top_cy),
                                Align2::LEFT_CENTER,
                                ellipsize(ui.ctx(), &crit.text, f(T_MICRO), tw),
                                f(T_MICRO),
                                label_col,
                            );
                            if has_ev {
                                ui.painter().text(
                                    egui::pos2(tx, rect.min.y + 26.0),
                                    Align2::LEFT_CENTER,
                                    ellipsize(
                                        ui.ctx(),
                                        &collapse_ws(&crit.evidence),
                                        f(T_CAPTION),
                                        tw,
                                    ),
                                    f(T_CAPTION),
                                    if crit.status == CriterionStatus::Fail {
                                        theme().red
                                    } else {
                                        theme().faint
                                    },
                                );
                            }
                            let tip = if has_ev {
                                format!("{}: {}\n{}", crit.id, crit.text, crit.evidence)
                            } else {
                                format!("{}: {}", crit.id, crit.text)
                            };
                            resp.on_hover_text(tip);
                        }
                    }

                    // Contextual action row when paused/achieved/blocked (never while running).
                    let show_resume = !is_running
                        && matches!(goal.status, GoalStatus::Paused | GoalStatus::Blocked);
                    let show_wt_actions = !is_running && wt_path.is_some();
                    if show_resume || show_wt_actions {
                        ui.add_space(6.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = Vec2::new(6.0, 4.0);
                            let mini_btn = |ui: &mut egui::Ui,
                                            salt: &str,
                                            label: &str,
                                            ico: Ico,
                                            primary: bool|
                             -> bool {
                                let tw = measure_text_w(ui, label, fm(T_CAPTION));
                                let (br, _) = ui.allocate_exact_size(
                                    Vec2::new(tw + 26.0, 24.0),
                                    Sense::hover(),
                                );
                                let bresp = ui
                                    .interact(br, ui.make_persistent_id(salt), Sense::click())
                                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                                let act = bresp.hovered() || bresp.has_focus();
                                let fill = if primary {
                                    if act {
                                        theme().send_hover
                                    } else {
                                        theme().link
                                    }
                                } else if act {
                                    theme().hover_side
                                } else {
                                    theme().chip_subtle
                                };
                                ui.painter().rect_filled(
                                    br,
                                    CornerRadius::same(theme().r_chip),
                                    fill,
                                );
                                let fg = if primary {
                                    theme().primary_fg
                                } else if act {
                                    theme().ink
                                } else {
                                    theme().soft
                                };
                                stroke_icon(
                                    ui.painter(),
                                    egui::pos2(br.min.x + 10.0, br.center().y),
                                    12.5,
                                    ico,
                                    fg,
                                );
                                ui.painter().text(
                                    egui::pos2(br.min.x + 20.0, br.center().y),
                                    Align2::LEFT_CENTER,
                                    label,
                                    fm(T_CAPTION),
                                    fg,
                                );
                                if bresp.has_focus() {
                                    ui_kit::focus_ring(ui, br, theme().r_chip);
                                }
                                bresp.clicked()
                            };
                            if show_wt_actions
                                && mini_btn(ui, "rp-goal-diff", "View Diff", Ico::FileDiff, false)
                            {
                                view_diff = true;
                            }
                            if show_wt_actions
                                && mini_btn(
                                    ui,
                                    "rp-goal-apply",
                                    "Apply",
                                    Ico::Check,
                                    goal.status == GoalStatus::Achieved,
                                )
                            {
                                apply_wt = true;
                            }
                            if show_resume
                                && mini_btn(ui, "rp-goal-resume", "Resume", Ico::Refresh, true)
                            {
                                resume_goal = true;
                            }
                        });
                    }
                }
            });

        if toggle_section {
            self.rp.goal_collapsed = !self.rp.goal_collapsed;
            ui.ctx().request_discard("rp-goal-toggle");
        }
        if dismiss_clicked {
            if let Some(sd) = self.cfg.session_dir.as_ref() {
                agent::remove_goal_state(sd);
            }
            self.rp.goal_cache = None;
        }
        if view_diff {
            if let Some(ref wp) = wt_path {
                let d = read_worktree_diff(wp);
                if d.trim().is_empty() {
                    self.toast("Goal worktree has no diff yet", false);
                } else {
                    self.open_patch_view(GOAL_WORKTREE_NAME, d);
                }
            }
        }
        if apply_wt {
            self.apply_active_goal_worktree();
        }
        if resume_goal {
            self.start_goal_run(GoalRunMode::Resume);
        }
    }

    pub(crate) fn apply_active_goal_worktree(&mut self) {
        let Some(sd) = self.cfg.session_dir.clone() else {
            self.toast("No active session", true);
            return;
        };
        let wt_path = agent::load_goal_state(&sd)
            .and_then(|g| g.worktree_path.map(PathBuf::from))
            .filter(|p| p.is_dir())
            .unwrap_or_else(|| sd.join(GOAL_WORKTREE_NAME));
        match agent::apply_goal_worktree(&self.cfg.workdir, &sd, &wt_path) {
            Ok(msg) => {
                if let Some(mut g) = agent::load_goal_state(&sd) {
                    g.status = GoalStatus::Applied;
                    g.phase = "applied".to_string();
                    g.worktree_path = None;
                    let _ = agent::save_goal_state(&sd, &g);
                }
                self.rp.goal_cache = None;
                self.git.session_artifacts_cache = None;
                self.request_git_refresh(true);
                self.toast(&msg, false);
            }
            Err(err) => self.toast(&err, true),
        }
    }
}
