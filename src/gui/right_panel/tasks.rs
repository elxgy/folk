use crate::gui::root::FolkRoot;
use crate::gui::theme::{icon, spx as px, Ico, Theme, T_CAPTION, T_MICRO};
use crate::gui::ui_kit::arc_spinner;
use folk::json::{self, Value};
use gpui::{div, prelude::*, AnyElement, Context, FontWeight, Hsla, SharedString};
use std::fs;

pub(super) fn step_row(
    marker: AnyElement,
    text: SharedString,
    color: Hsla,
    evidence: &str,
    t: Theme,
) -> impl IntoElement {
    let evidence = evidence.trim();
    div()
        .w_full()
        .min_w_0()
        .flex()
        .items_start()
        .gap(px(7.0))
        .child(
            div()
                .flex_shrink_0()
                .w(px(14.0))
                .h(px(17.0))
                .flex()
                .items_center()
                .justify_center()
                .child(marker),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .whitespace_normal()
                        .text_size(px(T_MICRO))
                        .line_height(px(17.0))
                        .text_color(color)
                        .child(text),
                )
                .when(!evidence.is_empty(), |d| {
                    d.child(
                        div()
                            .w_full()
                            .min_w_0()
                            .whitespace_normal()
                            .text_size(px(T_CAPTION))
                            .line_height(px(16.0))
                            .text_color(t.muted)
                            .child(SharedString::from(evidence.to_owned())),
                    )
                }),
        )
}

fn visible_steps(
    len: usize,
    current: Option<usize>,
    collapsed: bool,
    show_all: bool,
) -> std::ops::Range<usize> {
    if collapsed {
        return current.map_or(0..0, |i| i..i + 1);
    }
    if show_all {
        return 0..len;
    }
    let start = current
        .unwrap_or(len)
        .saturating_sub(4)
        .min(len.saturating_sub(5));
    start..(start + 5).min(len)
}

impl FolkRoot {
    pub(super) fn render_rp_tasks(
        &mut self,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let phase = self.spinner_phase();
        let sd = self.app.cfg.session_dir.as_ref()?;
        let steps =
            super::SessionFile::read(&mut self.app.rp.plan_cache, sd, "plan.json", |path| {
                let Some(Value::Arr(items)) = fs::read_to_string(path)
                    .ok()
                    .and_then(|s| json::parse(&s).ok())
                else {
                    return Vec::new();
                };
                items
                    .iter()
                    .filter_map(|item| {
                        let text = item.get_str("goal")?.trim();
                        let status = item.get_str("status").unwrap_or("pending");
                        (!text.is_empty())
                            .then(|| (SharedString::from(text.to_owned()), status.to_owned()))
                    })
                    .collect()
            });
        if steps.is_empty() {
            return None;
        }
        let done = steps
            .iter()
            .filter(|(_, st)| matches!(st.as_str(), "completed" | "done"))
            .count();
        let collapsed = self.app.rp.tasks_collapsed;
        let show_all = self.app.rp.tasks_show_all_for.as_ref() == Some(sd);
        let current = steps
            .iter()
            .position(|(_, st)| st == "in_progress" || st == "running")
            .or_else(|| {
                steps
                    .iter()
                    .position(|(_, st)| !matches!(st.as_str(), "completed" | "done"))
            });
        let mut card = div()
            .w_full()
            .px(px(2.0))
            .py(px(2.0))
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

        let range = visible_steps(steps.len(), current, collapsed, show_all);
        for (goal, status) in &steps[range] {
            let (marker, color) = match status.as_str() {
                "completed" | "done" => (icon(Ico::Check, 13.0, t.ok).into_any_element(), t.muted),
                "in_progress" | "running" => (
                    arc_spinner(12.0, 1.5, phase, t.link).into_any_element(),
                    t.ink,
                ),
                _ => (icon(Ico::Circle, 13.0, t.faint).into_any_element(), t.soft),
            };
            card = card.child(step_row(marker, goal.clone(), color, "", t));
        }
        if !collapsed && steps.len() > 5 {
            let show_all_for = sd.clone();
            let label = if show_all {
                "Show less".to_string()
            } else {
                format!("Show all {} steps", steps.len())
            };
            card = card.child(
                div()
                    .id("rp-tasks-show-all")
                    .h(px(22.0))
                    .pl(px(21.0))
                    .cursor_pointer()
                    .hover(|s| s.text_color(t.ink))
                    .flex()
                    .items_center()
                    .text_size(px(T_CAPTION))
                    .text_color(t.muted)
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            this.app.rp.tasks_show_all_for = if show_all {
                                None
                            } else {
                                Some(show_all_for.clone())
                            };
                            cx.notify();
                        }),
                    )
                    .child(SharedString::from(label)),
            );
        }
        if collapsed && current.is_none() {
            card = card.child(
                div()
                    .text_size(px(T_CAPTION))
                    .text_color(t.muted)
                    .child("All done"),
            );
        }
        Some(card.into_any_element())
    }
}

#[test]
fn short_plans_keep_the_current_step_in_view() {
    assert_eq!(visible_steps(9, Some(7), false, false), 3..8);
    assert_eq!(visible_steps(9, Some(7), true, false), 7..8);
    assert_eq!(visible_steps(9, None, true, true), 0..0);
    assert_eq!(visible_steps(9, None, false, false), 4..9);
    assert_eq!(visible_steps(9, Some(7), false, true), 0..9);
}
