// Right panel Overview tab: Context & Slots (expanded by default), /goal live card,
// Tasks, Subagents (with slot badges), and rich/GPU Widgets with single `…` menus.
use crate::gui::app::{mtime_of, SubagentState};
use crate::gui::modals::new_widget::{
    GPU_VRAM_COMMAND, GPU_VRAM_LAYOUT, SYSTEM_COMMAND, SYSTEM_LAYOUT,
};
use crate::gui::right_panel::git_data::{read_worktree_diff, run_list_command};
use crate::gui::right_panel::widget_render::{render_list_output, render_text_widget};
use crate::gui::right_panel::widget_ui::{render_native_view, web_url, workspace_file, NativeAction};
use crate::gui::root::FolkRoot;
use crate::gui::theme::{
    fmt_tokens_compact, icon, truncate, with_alpha, Ico, Theme, MONO_FONT, T_CAPTION, T_MICRO,
    T_SMALL,
};
use crate::gui::ui_kit::{arc_spinner, btn_compact, icon_btn, kv_row, popover_card};
use folk::agent::{
    self, CriterionStatus, GoalRunMode, GoalStatus, GOAL_WORKTREE_NAME,
};
use folk::json::{self, Value};
use gpui::{div, prelude::*, px, AnyElement, Context, FontWeight, SharedString};
use std::fs;
use std::path::PathBuf;
use std::thread;

impl FolkRoot {
    pub(crate) fn dispatch_native_widget_action(&mut self, action: NativeAction) {
        match action {
            NativeAction::Refresh => {
                let wd = self.app.cfg.workdir.clone();
                let wake = self.app.wake.clone();
                let widgets = self.app.rp.custom.clone();
                for w in &widgets {
                    if w.get_str("kind") == Some("ui") {
                        self.app.rp.native_widgets.refresh(&wake, &wd, w);
                    }
                }
            }
            NativeAction::Url(url) => {
                if web_url(&url) {
                    let _ = std::process::Command::new("xdg-open").arg(&url).spawn();
                } else {
                    self.app.toast("Use an HTTP or HTTPS link", true);
                }
            }
            NativeAction::File(rel, line) => {
                let wd = self.app.cfg.workdir.clone();
                match workspace_file(&wd, false, &rel).or_else(|_| workspace_file(&wd, true, &rel))
                {
                    Ok(full) => {
                        if let Some(ln) = line {
                            self.app.open_file_view_at_line(&full, &rel, ln);
                        } else {
                            self.app.open_file_view(&full, &rel);
                        }
                    }
                    Err(e) => self.app.toast(&e, true),
                }
            }
            NativeAction::Compose(text) => {
                self.app.composer.input = text;
                self.app.composer.cursor_end = true;
                self.app.composer.want_focus = true;
                self.app.open_file = None;
            }
        }
    }

    pub(crate) fn render_rp_overview(&mut self, t: Theme, cx: &mut Context<Self>) -> AnyElement {
        let mut col = div()
            .w_full()
            .px(px(12.0))
            .pb(px(16.0))
            .flex()
            .flex_col()
            .gap(px(12.0));

        // 1. Context & Slots (expanded by default)
        col = col.child(self.render_rp_context(t, cx));

        // 2. Active `/goal` live progress & criteria card (0px when absent)
        if let Some(goal) = self.app.current_session_goal() {
            col = col.child(self.render_rp_goal(&goal, t, cx));
        }

        // 3. Active Tasks plan (0px when absent)
        if let Some(tasks_el) = self.render_rp_tasks(t, cx) {
            col = col.child(tasks_el);
        }

        // 4. Live Subagents & slot utilization (0px when absent)
        if let Some(sub_el) = self.render_rp_subagents(t, cx) {
            col = col.child(sub_el);
        }

        // 5. Widgets (custom native GPU widgets + list/text widgets)
        col = col.child(self.render_rp_widgets(t, cx));

        col.into_any_element()
    }

    fn render_rp_context(&mut self, t: Theme, cx: &mut Context<Self>) -> AnyElement {
        let win = self.app.server.ctx_window;
        let used = self.app.rp.ctx_tokens;
        let ratio = if win > 0 {
            (used as f32 / win as f32).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let pct = (ratio * 100.0).round() as u32;
        let bar_col = if ratio >= 0.90 {
            t.red
        } else if ratio >= 0.80 {
            t.warn
        } else {
            t.link
        };
        let expanded = self.app.rp.ctx_expanded;
        let summary_txt = if win > 0 {
            format!(
                "{} / {} · {pct}%",
                fmt_tokens_compact(used),
                fmt_tokens_compact(win)
            )
        } else if used > 0 {
            fmt_tokens_compact(used)
        } else {
            "0 tokens".to_string()
        };

        let mut card = div()
            .w_full()
            .rounded(px(t.r_card))
            .bg(t.bg)
            .px(px(11.0))
            .py(px(9.0))
            .flex()
            .flex_col()
            .gap(px(7.0))
            .child(
                div()
                    .id("rp-ctx-toggle")
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(6.0))
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.app.rp.ctx_expanded = !this.app.rp.ctx_expanded;
                            cx.notify();
                        }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(5.0))
                            .child(icon(
                                if expanded { Ico::ChevDown } else { Ico::ChevRight },
                                12.0,
                                t.muted,
                            ))
                            .child(
                                div()
                                    .text_size(px(T_MICRO))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(t.ink)
                                    .child("Context"),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(T_CAPTION))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(if ratio >= 0.80 { bar_col } else { t.muted })
                            .child(SharedString::from(summary_txt)),
                    ),
            )
            // Hairline context gauge bar with auto-compact threshold tick
            .child(
                div()
                    .relative()
                    .w_full()
                    .h(px(4.0))
                    .rounded(px(2.0))
                    .bg(t.track)
                    .overflow_hidden()
                    .child(div().h_full().w(gpui::relative(ratio)).bg(bar_col)),
            );

        if expanded {
            let bd = self.app.rp.ctx_breakdown;
            let slots = self.app.server.slots;
            let active_subs = self
                .app
                .cfg
                .session_dir
                .as_ref()
                .and_then(|sd| self.app.runs.get(sd))
                .map(|r| {
                    r.live_subagents
                        .iter()
                        .filter(|s| s.status == SubagentState::Running)
                        .count()
                })
                .unwrap_or(0);
            let timings = &self.app.last_timings;
            let kv_hit = if timings.cache_n + timings.prompt_n > 0 {
                let pct_kv = (timings.cache_n as f64 * 100.0
                    / (timings.cache_n + timings.prompt_n) as f64)
                    .round() as u32;
                Some(format!("{pct_kv}%"))
            } else {
                None
            };
            let tps = (timings.predicted_per_second > 0.5)
                .then(|| format!("{:.1} tok/s", timings.predicted_per_second));

            let mut details = div()
                .pt(px(2.0))
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(kv_row("System", fmt_tokens_compact(bd.system_tokens), t.soft, t))
                .child(kv_row("Chat", fmt_tokens_compact(bd.chat_tokens), t.soft, t))
                .child(kv_row("Tools", fmt_tokens_compact(bd.tool_tokens), t.soft, t));

            if slots > 0 {
                let slot_txt = if active_subs > 0 {
                    format!("{active_subs} active / {slots} slots")
                } else {
                    format!("{slots} available")
                };
                details = details.child(kv_row(
                    "Server slots",
                    slot_txt,
                    if active_subs > 0 { t.link_prose } else { t.ok },
                    t,
                ));
            }
            if let Some(hit) = kv_hit {
                details = details.child(kv_row("KV cache hit", hit, t.ok, t));
            }
            if let Some(speed) = tps {
                details = details.child(kv_row("Throughput", speed, t.soft, t));
            }

            let can_act = self.app.cfg.session_dir.is_some() && !self.app.active_is_running();
            let mut act_row = div().pt(px(4.0)).flex().items_center().gap(px(6.0));
            if bd.prunable_count > 0 && can_act {
                act_row = act_row.child(
                    btn_compact(
                        "rp-ctx-prune",
                        format!("Prune ({})", fmt_tokens_compact(bd.prunable_tokens)),
                        None,
                        false,
                        t,
                    )
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.app.run_slash_command("/compact prune old tool outputs");
                            cx.notify();
                        }),
                    ),
                );
            }
            if can_act && used > 0 {
                act_row = act_row.child(
                    btn_compact("rp-ctx-compact", "Compact", None, false, t).on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.app.run_slash_command("/compact");
                            cx.notify();
                        }),
                    ),
                );
            }
            card = card.child(details).child(act_row);
        }

        card.into_any_element()
    }

    fn render_rp_goal(
        &self,
        goal: &agent::GoalState,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_running = self.app.active_is_running();
        let passed = goal.passed_criteria_count();
        let total = goal.criteria.len();
        let ratio = if total > 0 {
            passed as f32 / total as f32
        } else {
            0.0
        };
        let collapsed = self.app.rp.goal_collapsed;
        let can_dismiss = !is_running && goal.status != GoalStatus::Running;
        let phase = self.spinner_phase();

        let (status_lbl, status_col) = match goal.status {
            GoalStatus::Running => (format!("Pass {}", goal.iteration.max(1)), t.link),
            GoalStatus::Achieved => ("Achieved".to_string(), t.ok),
            GoalStatus::Applied => ("Applied".to_string(), t.ok),
            GoalStatus::Paused => ("Paused".to_string(), t.warn),
            GoalStatus::Blocked => ("Blocked".to_string(), t.red),
        };

        let wt_path = goal
            .worktree_path
            .as_deref()
            .map(PathBuf::from)
            .filter(|p| p.is_dir())
            .or_else(|| {
                self.app
                    .cfg
                    .session_dir
                    .as_ref()
                    .map(|sd| sd.join(GOAL_WORKTREE_NAME))
                    .filter(|p| p.is_dir())
            });

        let mut card = div()
            .w_full()
            .rounded(px(t.r_card))
            .bg(t.bg)
            .px(px(11.0))
            .py(px(9.0))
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
                                if collapsed { Ico::ChevRight } else { Ico::ChevDown },
                                12.0,
                                t.muted,
                            ))
                            .child(if goal.status == GoalStatus::Running && is_running {
                                arc_spinner(12.0, 1.6, phase, t.link).into_any_element()
                            } else {
                                div()
                                    .size(px(6.5))
                                    .rounded(px(99.0))
                                    .bg(status_col)
                                    .into_any_element()
                            })
                            .child(
                                div()
                                    .text_size(px(T_MICRO))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(t.ink)
                                    .child("Goal"),
                            )
                            .child(
                                div()
                                    .px(px(5.5))
                                    .py(px(1.0))
                                    .rounded(px(t.r_chip))
                                    .bg(with_alpha(status_col, 28))
                                    .text_size(px(10.0))
                                    .font_weight(FontWeight::MEDIUM)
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
                    .when(can_dismiss, |d| {
                        d.child(
                            icon_btn("rp-goal-dismiss", Ico::X, 20.0, 11.0, false, false, t)
                                .on_mouse_down(
                                    gpui::MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        if let Some(sd) = this.app.cfg.session_dir.as_ref() {
                                            agent::remove_goal_state(sd);
                                        }
                                        this.app.rp.goal_cache = None;
                                        cx.notify();
                                    }),
                                ),
                        )
                    }),
            );

        if !collapsed {
            card = card.child(
                div()
                    .text_size(px(T_MICRO))
                    .text_color(t.soft)
                    .child(SharedString::from(truncate(&goal.objective, 160))),
            );
            if total > 0 {
                card = card.child(
                    div()
                        .w_full()
                        .h(px(4.0))
                        .rounded(px(2.0))
                        .bg(t.track)
                        .overflow_hidden()
                        .child(div().h_full().w(gpui::relative(ratio)).bg(status_col)),
                );
                let mut clist = div().flex().flex_col().gap(px(4.0));
                for c in &goal.criteria {
                    let (ico, icol) = match c.status {
                        CriterionStatus::Pass => (Ico::Check, t.ok),
                        CriterionStatus::Fail => (Ico::X, t.red),
                        CriterionStatus::Pending => (Ico::Circle, t.faint),
                    };
                    clist = clist.child(
                        div()
                            .flex()
                            .items_start()
                            .gap(px(6.0))
                            .child(div().mt(px(2.0)).child(icon(ico, 11.5, icol)))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(px(1.0))
                                    .child(
                                        div()
                                            .text_size(px(T_CAPTION))
                                            .text_color(if c.status == CriterionStatus::Pass {
                                                t.muted
                                            } else {
                                                t.ink
                                            })
                                            .child(SharedString::from(c.text.clone())),
                                    )
                                    .when(!c.evidence.trim().is_empty(), |d| {
                                        d.child(
                                            div()
                                                .font_family(MONO_FONT)
                                                .text_size(px(10.0))
                                                .text_color(t.faint)
                                                .truncate()
                                                .child(SharedString::from(c.evidence.clone())),
                                        )
                                    }),
                            ),
                    );
                }
                card = card.child(clist);
            }

            let show_wt = wt_path.is_some()
                && !is_running
                && matches!(
                    goal.status,
                    GoalStatus::Achieved | GoalStatus::Paused | GoalStatus::Blocked
                );
            let show_resume =
                !is_running && matches!(goal.status, GoalStatus::Paused | GoalStatus::Blocked);
            if show_wt || show_resume {
                let mut acts = div().pt(px(2.0)).flex().flex_wrap().gap(px(6.0));
                if let Some(wp) = wt_path.clone().filter(|_| show_wt) {
                    acts = acts.child(
                        btn_compact("rp-goal-diff", "View Diff", Some(Ico::FileDiff), false, t)
                            .on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    let d = read_worktree_diff(&wp);
                                    if d.trim().is_empty() {
                                        this.app.toast("Goal worktree has no diff yet", false);
                                    } else {
                                        this.app.open_patch_view(GOAL_WORKTREE_NAME, d);
                                    }
                                    cx.notify();
                                }),
                            ),
                    );
                    acts = acts.child(
                        btn_compact(
                            "rp-goal-apply",
                            "Apply",
                            Some(Ico::Check),
                            goal.status == GoalStatus::Achieved,
                            t,
                        )
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.app.apply_active_goal_worktree();
                                cx.notify();
                            }),
                        ),
                    );
                }
                if show_resume {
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
                }
                card = card.child(acts);
            }
        }

        card.into_any_element()
    }

    fn render_rp_tasks(&mut self, t: Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let sd = self.app.cfg.session_dir.as_ref()?;
        let raw = fs::read_to_string(sd.join("plan.json")).ok()?;
        let Value::Arr(steps) = json::parse(&raw).ok()? else {
            return None;
        };
        if steps.is_empty() {
            return None;
        }
        let done = steps
            .iter()
            .filter(|s| s.get_str("status") == Some("done"))
            .count();
        let collapsed = self.app.rp.tasks_collapsed;
        let phase = self.spinner_phase();

        let mut card = div()
            .w_full()
            .rounded(px(t.r_card))
            .bg(t.bg)
            .px(px(11.0))
            .py(px(9.0))
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(
                div()
                    .id("rp-tasks-toggle")
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .justify_between()
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.app.rp.tasks_collapsed = !this.app.rp.tasks_collapsed;
                            cx.notify();
                        }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(5.0))
                            .child(icon(
                                if collapsed { Ico::ChevRight } else { Ico::ChevDown },
                                12.0,
                                t.muted,
                            ))
                            .child(
                                div()
                                    .text_size(px(T_MICRO))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(t.ink)
                                    .child("Tasks"),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(T_CAPTION))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(if done == steps.len() { t.ok } else { t.muted })
                            .child(SharedString::from(format!("{done}/{}", steps.len()))),
                    ),
            );

        if !collapsed {
            let mut list = div().flex().flex_col().gap(px(4.0));
            for step in &steps {
                let goal = step.get_str("goal").unwrap_or("").to_string();
                let st = step.get_str("status").unwrap_or("pending");
                let marker: AnyElement = match st {
                    "done" => icon(Ico::Check, 12.0, t.ok).into_any_element(),
                    "in_progress" => arc_spinner(12.0, 1.5, phase, t.link).into_any_element(),
                    _ => icon(Ico::Circle, 11.5, t.faint).into_any_element(),
                };
                list = list.child(
                    div()
                        .flex()
                        .items_start()
                        .gap(px(7.0))
                        .child(div().mt(px(2.0)).child(marker))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(px(T_CAPTION))
                                .text_color(if st == "done" {
                                    t.muted
                                } else if st == "in_progress" {
                                    t.ink
                                } else {
                                    t.soft
                                })
                                .child(SharedString::from(goal)),
                        ),
                );
            }
            card = card.child(list);
        }
        Some(card.into_any_element())
    }

    fn render_rp_subagents(&self, t: Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let sd = self.app.cfg.session_dir.as_ref()?;
        let run = self.app.runs.get(sd)?;
        if run.live_subagents.is_empty() {
            return None;
        }
        let collapsed = self.app.rp.subagents_collapsed;
        let phase = self.spinner_phase();
        let active_n = run
            .live_subagents
            .iter()
            .filter(|s| s.status == SubagentState::Running)
            .count();
        let slots = self.app.server.slots;
        let badge_txt = if slots > 0 {
            format!("{active_n}/{slots} slots")
        } else {
            format!("{} total", run.live_subagents.len())
        };

        let mut card = div()
            .w_full()
            .rounded(px(t.r_card))
            .bg(t.bg)
            .px(px(11.0))
            .py(px(9.0))
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(
                div()
                    .id("rp-sub-toggle")
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .justify_between()
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.app.rp.subagents_collapsed = !this.app.rp.subagents_collapsed;
                            cx.notify();
                        }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(5.0))
                            .child(icon(
                                if collapsed { Ico::ChevRight } else { Ico::ChevDown },
                                12.0,
                                t.muted,
                            ))
                            .child(
                                div()
                                    .text_size(px(T_MICRO))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(t.ink)
                                    .child("Subagents"),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(T_CAPTION))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(if active_n > 0 { t.link_prose } else { t.muted })
                            .child(SharedString::from(badge_txt)),
                    ),
            );

        if !collapsed {
            let mut list = div().flex().flex_col().gap(px(4.0));
            for (si, s) in run.live_subagents.iter().enumerate() {
                let row_id = format!("{si}:{}", s.role);
                let is_open = self.app.rp.expanded_subagent_rows.contains(&row_id);
                let rid_toggle = row_id.clone();
                let secs = s.finished_secs.unwrap_or_else(|| s.started.elapsed().as_secs());
                let marker: AnyElement = match s.status {
                    SubagentState::Running => arc_spinner(12.0, 1.5, phase, t.link).into_any_element(),
                    SubagentState::Queued => div().size(px(6.0)).rounded(px(99.0)).bg(t.warn).into_any_element(),
                    SubagentState::Done => icon(Ico::Check, 12.0, t.ok).into_any_element(),
                    SubagentState::Error => icon(Ico::X, 12.0, t.red).into_any_element(),
                };
                list = list.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(3.0))
                        .child(
                            div()
                                .id(SharedString::from(format!("rp-sub-row-{si}")))
                                .px(px(5.0))
                                .py(px(4.0))
                                .rounded(px(t.r_chip))
                                .cursor_pointer()
                                .hover(|st| st.bg(t.hover_side))
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .on_mouse_down(
                                    gpui::MouseButton::Left,
                                    cx.listener(move |this, _, _, cx| {
                                        if this.app.rp.expanded_subagent_rows.contains(&rid_toggle) {
                                            this.app.rp.expanded_subagent_rows.remove(&rid_toggle);
                                        } else {
                                            this.app.rp.expanded_subagent_rows.insert(rid_toggle.clone());
                                        }
                                        cx.notify();
                                    }),
                                )
                                .child(marker)
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(px(T_MICRO))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(t.ink)
                                        .child(SharedString::from(s.role.clone())),
                                )
                                .when_some(s.slot_id, |d, slot| {
                                    d.child(
                                        div()
                                            .px(px(4.5))
                                            .py(px(0.5))
                                            .rounded(px(3.0))
                                            .bg(t.side)
                                            .text_size(px(10.0))
                                            .text_color(t.muted)
                                            .child(SharedString::from(format!("s{slot}"))),
                                    )
                                })
                                .when(s.worktree, |d| d.child(icon(Ico::GitBranch, 11.0, t.faint)))
                                .child(
                                    div()
                                        .text_size(px(10.5))
                                        .text_color(t.faint)
                                        .child(SharedString::from(format!("{secs}s"))),
                                ),
                        )
                        .when(is_open && !s.detail.trim().is_empty(), |d| {
                            d.child(
                                div()
                                    .ml(px(18.0))
                                    .px(px(8.0))
                                    .py(px(5.0))
                                    .rounded(px(t.r_chip))
                                    .bg(t.side)
                                    .text_size(px(T_CAPTION))
                                    .text_color(t.muted)
                                    .child(SharedString::from(truncate(&s.detail, 240))),
                            )
                        }),
                );
            }
            card = card.child(list);
        }

        Some(card.into_any_element())
    }

    fn render_rp_widgets(&mut self, t: Theme, cx: &mut Context<Self>) -> AnyElement {
        let active_project = crate::gui::app::FolkApp::canonical_project_key(&self.app.cfg.workdir);
        let visible = agent::widgets_for_project(&self.app.rp.custom, &active_project);
        let add_open = self.app.rp.add_widget_menu_open;

        let mut sec = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(
                div()
                    .px(px(2.0))
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(T_CAPTION))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.muted)
                            .child("Widgets"),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(2.0))
                            .child(
                                icon_btn("rp-w-add", Ico::Plus, 22.0, 13.0, add_open, false, t)
                                    .on_mouse_down(
                                        gpui::MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            this.app.rp.add_widget_menu_open =
                                                !this.app.rp.add_widget_menu_open;
                                            this.app.rp.open_widget_menu = None;
                                            cx.notify();
                                        }),
                                    ),
                            ),
                    ),
            );

        if add_open {
            sec = sec.child(
                popover_card(240.0, t)
                    .w_full()
                    .p(px(6.0))
                    .gap(px(2.0))
                    .child(self.add_widget_menu_row(
                        "rp-wa-agent",
                        "Ask agent to build…",
                        Ico::SquarePen,
                        t,
                        cx.listener(|this, _, _, cx| {
                            this.app.rp.add_widget_menu_open = false;
                            this.app.open_widget_agent_request(None);
                            cx.notify();
                        }),
                    ))
                    .child(self.add_widget_menu_row(
                        "rp-wa-editor",
                        "Custom widget editor…",
                        Ico::Sliders,
                        t,
                        cx.listener(|this, _, _, cx| {
                            this.app.rp.add_widget_menu_open = false;
                            this.app.open_new_widget_modal();
                            cx.notify();
                        }),
                    ))
                    .child(self.add_widget_menu_row(
                        "rp-wa-gpu",
                        "Template: GPU & VRAM",
                        Ico::LayoutGrid,
                        t,
                        cx.listener(|this, _, _, cx| {
                            this.app.rp.add_widget_menu_open = false;
                            this.install_quick_widget(
                                "GPU & VRAM",
                                "ui",
                                "global",
                                GPU_VRAM_LAYOUT,
                                GPU_VRAM_COMMAND,
                                5,
                            );
                            cx.notify();
                        }),
                    ))
                    .child(self.add_widget_menu_row(
                        "rp-wa-sys",
                        "Template: System monitor",
                        Ico::Server,
                        t,
                        cx.listener(|this, _, _, cx| {
                            this.app.rp.add_widget_menu_open = false;
                            this.install_quick_widget(
                                "System monitor",
                                "ui",
                                "global",
                                SYSTEM_LAYOUT,
                                SYSTEM_COMMAND,
                                5,
                            );
                            cx.notify();
                        }),
                    ))
                    .child(self.add_widget_menu_row(
                        "rp-wa-git",
                        "Template: Recent commits",
                        Ico::GitBranch,
                        t,
                        cx.listener(|this, _, _, cx| {
                            this.app.rp.add_widget_menu_open = false;
                            this.install_quick_widget(
                                "Recent commits",
                                "list",
                                "project",
                                "git log -n 8 --oneline --decorate",
                                "",
                                0,
                            );
                            cx.notify();
                        }),
                    )),
            );
        }

        if visible.is_empty() {
            sec = sec.child(
                div()
                    .w_full()
                    .rounded(px(t.r_card))
                    .bg(t.bg)
                    .p(px(12.0))
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_size(px(T_MICRO))
                            .text_color(t.muted)
                            .child("Build custom live widgets with the agent or start from a template."),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(px(6.0))
                            .child(
                                btn_compact("w-empty-ask", "Ask agent", Some(Ico::SquarePen), true, t)
                                    .on_mouse_down(
                                        gpui::MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            this.app.open_widget_agent_request(None);
                                            cx.notify();
                                        }),
                                    ),
                            )
                            .child(
                                btn_compact("w-empty-gpu", "GPU & VRAM", None, false, t)
                                    .on_mouse_down(
                                        gpui::MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            this.install_quick_widget(
                                                "GPU & VRAM",
                                                "ui",
                                                "global",
                                                GPU_VRAM_LAYOUT,
                                                GPU_VRAM_COMMAND,
                                                5,
                                            );
                                            cx.notify();
                                        }),
                                    ),
                            )
                            .child(
                                btn_compact("w-empty-git", "Recent commits", None, false, t)
                                    .on_mouse_down(
                                        gpui::MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            this.install_quick_widget(
                                                "Recent commits",
                                                "list",
                                                "project",
                                                "git log -n 8 --oneline --decorate",
                                                "",
                                                0,
                                            );
                                            cx.notify();
                                        }),
                                    ),
                            ),
                    ),
            );
            return sec.into_any_element();
        }

        for widget in visible {
            sec = sec.child(self.render_single_widget_card(&widget, t, cx));
        }

        sec.into_any_element()
    }

    fn add_widget_menu_row(
        &self,
        id: &'static str,
        label: &'static str,
        ico: Ico,
        t: Theme,
        on_click: impl Fn(&gpui::MouseDownEvent, &mut gpui::Window, &mut gpui::App) + 'static,
    ) -> AnyElement {
        div()
            .id(id)
            .h(px(28.0))
            .px(px(8.0))
            .rounded(px(t.r_ctrl))
            .cursor_pointer()
            .hover(|s| s.bg(t.hover_side))
            .flex()
            .items_center()
            .gap(px(7.0))
            .on_mouse_down(gpui::MouseButton::Left, on_click)
            .child(icon(ico, 13.0, t.muted))
            .child(div().text_size(px(T_SMALL)).text_color(t.soft).child(label))
            .into_any_element()
    }

    pub(crate) fn install_quick_widget(
        &mut self,
        name: &str,
        kind: &str,
        scope: &str,
        spec: &str,
        cmd: &str,
        refresh_secs: u32,
    ) {
        let mut args = vec![
            ("action".into(), Value::str("create")),
            ("name".into(), Value::str(name)),
            ("kind".into(), Value::str(kind)),
            ("scope".into(), Value::str(scope)),
        ];
        if kind == "ui" {
            if let Ok(view) = json::parse(spec) {
                args.push(("view".into(), view));
            }
            args.push(("cmd".into(), Value::str(cmd)));
            args.push(("refresh_secs".into(), Value::num(f64::from(refresh_secs))));
        } else if kind == "list" {
            args.push(("cmd".into(), Value::str(spec)));
        }
        let proj = crate::gui::app::FolkApp::canonical_project_key(&self.app.cfg.workdir);
        let res = agent::handle_widget_tool_for_project(&Value::obj(args), Some(&proj));
        if let Some(err) = res.strip_prefix("error: ") {
            self.app.toast(err, true);
        } else {
            self.app.rp.custom = agent::load_custom_widgets();
            self.app.rp.widgets_mtime = mtime_of(&agent::widgets_path());
            self.app.toast(&format!("Added {name}"), false);
        }
    }

    fn render_single_widget_card(
        &mut self,
        widget: &Value,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let wid = widget.get_str("id").unwrap_or("w").to_string();
        let name = widget.get_str("name").unwrap_or(&wid).to_string();
        let kind = widget.get_str("kind").unwrap_or("list").to_string();
        let is_global = agent::is_global_widget(widget);
        let collapsed = self.app.rp.widgets_collapsed.contains(&wid);
        let menu_open = self.app.rp.open_widget_menu.as_deref() == Some(wid.as_str());
        let wd = self.app.cfg.workdir.clone();

        let wid_col = wid.clone();
        let wid_menu = wid.clone();

        let mut card = div()
            .w_full()
            .rounded(px(t.r_card))
            .bg(t.bg)
            .px(px(11.0))
            .py(px(9.0))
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
                            .id(SharedString::from(format!("w-hdr-{wid}")))
                            .flex_1()
                            .min_w_0()
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap(px(5.0))
                            .on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    if this.app.rp.widgets_collapsed.contains(&wid_col) {
                                        this.app.rp.widgets_collapsed.remove(&wid_col);
                                    } else {
                                        this.app.rp.widgets_collapsed.insert(wid_col.clone());
                                    }
                                    cx.notify();
                                }),
                            )
                            .child(icon(
                                if collapsed { Ico::ChevRight } else { Ico::ChevDown },
                                11.5,
                                t.faint,
                            ))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(T_MICRO))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(t.ink)
                                    .child(SharedString::from(name.clone())),
                            )
                            .when(is_global, |d| {
                                d.child(
                                    div()
                                        .px(px(5.0))
                                        .py(px(0.5))
                                        .rounded(px(3.0))
                                        .bg(t.side)
                                        .text_size(px(9.5))
                                        .text_color(t.faint)
                                        .child("Global"),
                                )
                            }),
                    )
                    .child(
                        icon_btn(
                            SharedString::from(format!("w-more-{wid}")),
                            Ico::MoreHorizontal,
                            22.0,
                            13.0,
                            menu_open,
                            false,
                            t,
                        )
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                this.app.rp.add_widget_menu_open = false;
                                if this.app.rp.open_widget_menu.as_deref() == Some(wid_menu.as_str()) {
                                    this.app.rp.open_widget_menu = None;
                                } else {
                                    this.app.rp.open_widget_menu = Some(wid_menu.clone());
                                }
                                cx.notify();
                            }),
                        ),
                    ),
            );

        // Single clean inline action menu for this widget
        if menu_open {
            let w_ref = widget.clone();
            let w_edit = widget.clone();
            let wid_ask = wid.clone();
            let wid_rm = wid.clone();
            let is_ui = kind == "ui";
            let is_live = is_ui && self.app.rp.native_widgets.enabled(&wd, widget);
            let mut mbox = div()
                .w_full()
                .rounded(px(t.r_ctrl))
                .bg(t.side)
                .p(px(4.0))
                .flex()
                .flex_col()
                .gap(px(1.0));
            if is_ui || kind == "list" {
                let w_r = w_ref.clone();
                let wid_r = wid.clone();
                let kind_r = kind.clone();
                mbox = mbox.child(self.add_widget_menu_row(
                    "wm-refresh",
                    "Refresh",
                    Ico::Refresh,
                    t,
                    cx.listener(move |this, _, _, cx| {
                        this.app.rp.open_widget_menu = None;
                        let wd_now = this.app.cfg.workdir.clone();
                        let wake = this.app.wake.clone();
                        if kind_r == "ui" {
                            this.app.rp.native_widgets.enable(&wake, &wd_now, &w_r);
                        } else {
                            this.app.rp.list_cache.remove(&wid_r);
                        }
                        cx.notify();
                    }),
                ));
            }
            if is_live {
                let w_p = widget.clone();
                mbox = mbox.child(self.add_widget_menu_row(
                    "wm-pause",
                    "Pause live data",
                    Ico::Square,
                    t,
                    cx.listener(move |this, _, _, cx| {
                        this.app.rp.open_widget_menu = None;
                        let wd_now = this.app.cfg.workdir.clone();
                        this.app.rp.native_widgets.pause(&wd_now, &w_p);
                        cx.notify();
                    }),
                ));
            }
            mbox = mbox
                .child(self.add_widget_menu_row(
                    "wm-ask",
                    "Ask agent to edit…",
                    Ico::SquarePen,
                    t,
                    cx.listener(move |this, _, _, cx| {
                        this.app.rp.open_widget_menu = None;
                        this.app.open_widget_agent_request(Some(wid_ask.clone()));
                        cx.notify();
                    }),
                ))
                .child(self.add_widget_menu_row(
                    "wm-edit",
                    "Edit widget…",
                    Ico::Pencil,
                    t,
                    cx.listener(move |this, _, _, cx| {
                        this.app.rp.open_widget_menu = None;
                        this.app.open_edit_widget_modal(&w_edit);
                        cx.notify();
                    }),
                ))
                .child(self.add_widget_menu_row(
                    "wm-rm",
                    "Remove",
                    Ico::Trash,
                    t,
                    cx.listener(move |this, _, _, cx| {
                        this.app.rp.open_widget_menu = None;
                        let args = Value::obj(vec![
                            ("action".into(), Value::str("remove")),
                            ("name".into(), Value::str(&wid_rm)),
                        ]);
                        let proj = crate::gui::app::FolkApp::canonical_project_key(&this.app.cfg.workdir);
                        let _ = agent::handle_widget_tool_for_project(&args, Some(&proj));
                        this.app.rp.custom = agent::load_custom_widgets();
                        this.app.rp.widgets_mtime = mtime_of(&agent::widgets_path());
                        cx.notify();
                    }),
                ));
            card = card.child(mbox);
        }

        if !collapsed {
            match kind.as_str() {
                "ui" => {
                    let view_res = self.app.rp.native_widgets.resolve_view(&wd, widget);
                    let data = self.app.rp.native_widgets.data_for(&wd, widget);
                    let status = self.app.rp.native_widgets.status_for(&wd, widget);
                    match view_res {
                        Ok(view) => {
                            let mut svg_cache = Vec::<(String, Option<String>)>::new();
                            // Pre-resolve any referenced SVG files cleanly without double-borrowing cx
                            let mut loader = |rel: &str| {
                                if let Some((_, cached)) = svg_cache.iter().find(|(k, _)| k == rel) {
                                    return cached.clone();
                                }
                                let loaded = self
                                    .app
                                    .rp
                                    .native_widgets
                                    .load_svg_file(&wd, is_global, rel);
                                svg_cache.push((rel.to_string(), loaded.clone()));
                                loaded
                            };
                            let rendered = render_native_view(
                                &wid,
                                &view,
                                &data,
                                true,
                                t,
                                &mut loader,
                                cx,
                                &|this, act, _| this.dispatch_native_widget_action(act),
                            );
                            card = card.child(rendered);
                        }
                        Err(err) => {
                            card = card.child(
                                div()
                                    .text_size(px(T_CAPTION))
                                    .text_color(t.red)
                                    .child(SharedString::from(truncate(&err, 180))),
                            );
                        }
                    }
                    if let Some(st) = status {
                        if !st.enabled {
                            let w_en = widget.clone();
                            let lbl = if st.has_ever_run {
                                "Resume data"
                            } else {
                                "Run data command"
                            };
                            card = card.child(
                                btn_compact(
                                    SharedString::from(format!("w-en-{wid}")),
                                    lbl,
                                    Some(Ico::Refresh),
                                    false,
                                    t,
                                )
                                .on_mouse_down(
                                    gpui::MouseButton::Left,
                                    cx.listener(move |this, _, _, cx| {
                                        let wd_now = this.app.cfg.workdir.clone();
                                        let wake = this.app.wake.clone();
                                        this.app.rp.native_widgets.enable(&wake, &wd_now, &w_en);
                                        cx.notify();
                                    }),
                                ),
                            );
                        } else if let Some(err) = st.error {
                            card = card.child(
                                div()
                                    .text_size(px(T_CAPTION))
                                    .text_color(t.red)
                                    .child(SharedString::from(truncate(&err, 160))),
                            );
                        } else if !st.updated {
                            card = card.child(
                                div()
                                    .text_size(px(T_CAPTION))
                                    .text_color(t.faint)
                                    .child(if st.running {
                                        "Loading data…"
                                    } else {
                                        "Waiting for data…"
                                    }),
                            );
                        }
                    }
                }
                "list" => {
                    let cmd = widget.get_str("cmd").unwrap_or("").trim().to_string();
                    let cached = self.app.rp.list_cache.get(&wid).cloned();
                    if cached.is_none() && !cmd.is_empty() && !self.app.rp.list_pending.contains(&wid)
                    {
                        self.app.rp.list_pending.insert(wid.clone());
                        let tx = self.app.rp.list_tx.clone();
                        let wake = self.app.wake.clone();
                        let id_bg = wid.clone();
                        let run_dir = crate::gui::right_panel::widget_ui::command_workdir(
                            &wd, is_global, &cmd,
                        );
                        thread::spawn(move || {
                            let (ok, out) = run_list_command(&run_dir, &cmd);
                            let _ = tx.send((id_bg, ok, out));
                            wake.notify();
                        });
                    }
                    if let Some((_, ok, out)) = cached {
                        if ok {
                            card = card.child(render_list_output(&wid, &out, t, cx));
                        } else {
                            card = card.child(
                                div()
                                    .text_size(px(T_CAPTION))
                                    .text_color(t.red)
                                    .child(SharedString::from(truncate(&out, 180))),
                            );
                        }
                    } else {
                        card = card.child(
                            div()
                                .text_size(px(T_CAPTION))
                                .text_color(t.faint)
                                .child("Running command…"),
                        );
                    }
                }
                "text" => {
                    let file = widget.get_str("file").filter(|f| !f.is_empty());
                    let body = if let Some(frel) = file {
                        let full = wd.join(frel);
                        fs::read_to_string(&full)
                            .unwrap_or_else(|e| format!("Cannot read {frel}: {e}"))
                    } else {
                        widget.get_str("content").unwrap_or("").to_string()
                    };
                    card = card.child(render_text_widget(&wid, file, &body, t, cx));
                }
                _ => {
                    card = card.child(
                        div()
                            .text_size(px(T_CAPTION))
                            .text_color(t.faint)
                            .child("Legacy widget"),
                    );
                }
            }
        }

        card.into_any_element()
    }
}
