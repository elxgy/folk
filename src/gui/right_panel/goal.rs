use super::tasks::step_row;
use crate::gui::app::FolkApp;
use crate::gui::right_panel::git_data::read_worktree_diff;
use crate::gui::root::FolkRoot;
use crate::gui::theme::{icon, spx as px, Ico, Theme, T_CAPTION, T_MICRO};
use crate::gui::ui_kit::{btn_compact, folk_tooltip, icon_btn};
use folk::agent::{self, GoalState, GoalStatus, GOAL_WORKTREE_NAME};
use folk::agent::{CriterionStatus, GoalRunMode};
use gpui::{div, prelude::*, AnyElement, Context, FontWeight, SharedString};
use std::path::PathBuf;
use std::sync::Arc;

impl FolkApp {
    pub(crate) fn current_session_goal(&mut self) -> Option<Arc<GoalState>> {
        let sd = self.cfg.session_dir.as_deref()?;
        super::SessionFile::read(&mut self.rp.goal_cache, sd, "goal.json", |_| {
            agent::load_goal_state(sd)
                .filter(|g| !matches!(g.status, GoalStatus::Applied | GoalStatus::Achieved))
                .map(Arc::new)
        })
        .clone()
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

    pub(crate) fn discard_active_goal(&mut self) {
        let Some(sd) = self.cfg.session_dir.clone() else {
            return;
        };
        agent::discard_goal(&self.cfg.workdir, &sd);
        self.rp.goal_cache = None;
        self.git.session_artifacts_cache = None;
        self.request_git_refresh(true);
        self.toast("Discarded goal & worktree", false);
    }

    pub(crate) fn dismiss_active_goal(&mut self) {
        let Some(sd) = self.cfg.session_dir.clone() else {
            return;
        };
        // Dismissing the sidebar must not discard edits in Changes → Worktrees.
        agent::remove_goal_state(&sd);
        self.rp.goal_cache = None;
    }
}

impl FolkRoot {
    pub(super) fn render_rp_goal(
        &self,
        goal: &agent::GoalState,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_running = self.app.active_is_running();
        let passed = goal.passed_criteria_count();
        let total = goal.criteria.len();
        let collapsed = self.app.rp.goal_collapsed;

        let (status_lbl, status_col) = match goal.status {
            GoalStatus::Running if is_running => {
                (format!("Pass {}", goal.iteration.max(1)), t.muted)
            }
            GoalStatus::Running | GoalStatus::Paused => ("Paused".to_string(), t.warn),
            GoalStatus::Blocked => ("Blocked".to_string(), t.red),
            GoalStatus::Applied | GoalStatus::Achieved => return div().into_any_element(),
        };

        let mut card = div()
            .w_full()
            .px(px(2.0))
            .py(px(2.0))
            .flex()
            .flex_col()
            .gap(px(7.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(6.0))
                    .child(
                        div()
                            .id("rp-goal-toggle")
                            .flex_1()
                            .min_w_0()
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap(px(5.0))
                            .on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.app.rp.goal_collapsed = !this.app.rp.goal_collapsed;
                                    cx.notify();
                                }),
                            )
                            .child(icon(
                                if collapsed {
                                    Ico::ChevRight
                                } else {
                                    Ico::ChevDown
                                },
                                12.0,
                                t.muted,
                            ))
                            .child(
                                div()
                                    .text_size(px(T_MICRO))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(t.ink)
                                    .child("Goal"),
                            )
                            .child(
                                div()
                                    .text_size(px(T_CAPTION))
                                    .text_color(status_col)
                                    .child(SharedString::from(status_lbl)),
                            ),
                    )
                    .when(total > 0, |d| {
                        d.child(
                            div()
                                .text_size(px(T_CAPTION))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(t.muted)
                                .child(SharedString::from(format!("{passed}/{total}"))),
                        )
                    })
                    .when(!is_running, |d| {
                        d.child(
                            icon_btn("rp-goal-dismiss", Ico::X, 20.0, 11.0, false, false, t)
                                .tooltip(folk_tooltip("Dismiss goal card"))
                                .on_mouse_down(
                                    gpui::MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.app.dismiss_active_goal();
                                        cx.notify();
                                    }),
                                ),
                        )
                    }),
            );

        if !collapsed {
            card = card.child(
                div()
                    .w_full()
                    .min_w_0()
                    .whitespace_normal()
                    .text_size(px(T_MICRO))
                    .line_height(px(17.0))
                    .text_color(t.ink)
                    .child(SharedString::from(goal.objective.trim().to_owned())),
            );
            for criterion in &goal.criteria {
                let (ico, color, label) = match criterion.status {
                    CriterionStatus::Pass => (Ico::Check, t.ok, t.muted),
                    CriterionStatus::Fail => (Ico::X, t.red, t.ink),
                    CriterionStatus::Pending => (Ico::Circle, t.faint, t.soft),
                };
                card = card.child(step_row(
                    icon(ico, 13.0, color).into_any_element(),
                    SharedString::from(criterion.text.trim().to_owned()),
                    label,
                    &criterion.evidence,
                    t,
                ));
            }

            if !is_running {
                let wt_path = goal
                    .worktree_path
                    .as_ref()
                    .map(PathBuf::from)
                    .or_else(|| {
                        self.app
                            .cfg
                            .session_dir
                            .as_ref()
                            .map(|sd| sd.join(GOAL_WORKTREE_NAME))
                    })
                    .filter(|p| p.is_dir());
                let show_wt = wt_path.is_some();
                let mut acts = div().pt(px(4.0)).flex().flex_wrap().gap(px(8.0));
                if let Some(wp) = wt_path {
                    acts = acts.child(
                        btn_compact("rp-goal-diff", "View Diff", Some(Ico::FileDiff), false, t)
                            .on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    match read_worktree_diff(&wp) {
                                        Ok(d) if d.trim().is_empty() => {
                                            this.app.toast("Goal worktree has no diff yet", false);
                                        }
                                        Ok(d) => {
                                            this.app.open_patch_view(GOAL_WORKTREE_NAME, d);
                                        }
                                        Err(e) => {
                                            this.app
                                                .toast(&format!("Cannot read goal diff: {e}"), true);
                                        }
                                    }
                                    cx.notify();
                                }),
                            ),
                    );
                    acts = acts.child(
                        btn_compact("rp-goal-apply", "Apply", Some(Ico::Check), false, t)
                            .on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.app.apply_active_goal_worktree();
                                    cx.notify();
                                }),
                            ),
                    );
                }
                acts = acts.child(
                    btn_compact("rp-goal-resume", "Resume", Some(Ico::Refresh), true, t)
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.app.start_goal_run(GoalRunMode::Resume);
                                cx.notify();
                            }),
                        ),
                );
                if show_wt {
                    acts = acts.child(
                        btn_compact("rp-goal-discard", "Discard", Some(Ico::Trash), false, t)
                            .on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.app.discard_active_goal();
                                    cx.notify();
                                }),
                            ),
                    );
                }
                card = card.child(acts);
            }
        }

        card.into_any_element()
    }
}
