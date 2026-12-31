// Overview Subagents section: clean T3-inspired view of live, queued, and historical
// completed subagents with inline click-to-inspect selectable findings, Copy / View Changes,
// and server slot budget awareness.
use crate::gui::app::{FolkApp, LiveSubagent, RpTab, SubagentState};
use crate::gui::render::{hash_str, parse_subagent_sections};
use crate::gui::root::FolkRoot;
use crate::gui::theme::{
    collapse_ws, icon, spx as px, truncate, with_alpha, Ico, Theme, T_CAPTION, T_MICRO,
};
use crate::gui::ui_kit::{folk_tooltip, working_indicator, SelectableText};
use folk::agent::subagent_concurrency;
use gpui::{
    div, prelude::*, AnyElement, ClipboardItem, Context, FontWeight, SharedString, StyledText,
};

const MAX_OVERVIEW_SUBAGENTS: usize = 18;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct OverviewSubagent {
    pub(crate) key: String,
    pub(crate) role: String,
    pub(crate) task: String,
    pub(crate) detail: String,
    pub(crate) reply: String,
    pub(crate) status: SubagentState,
    pub(crate) worktree: bool,
    pub(crate) slot_id: Option<i32>,
    pub(crate) steps: usize,
    pub(crate) elapsed_secs: Option<u64>,
}

fn live_to_overview(idx: usize, s: &LiveSubagent) -> OverviewSubagent {
    let elapsed_secs = match s.status {
        SubagentState::Queued => None,
        SubagentState::Running => Some(s.started.elapsed().as_secs()),
        SubagentState::Done | SubagentState::Error => {
            Some(s.finished_secs.unwrap_or_else(|| s.started.elapsed().as_secs()))
        }
    };
    let detail = if !s.detail.trim().is_empty() {
        collapse_ws(&s.detail)
    } else {
        collapse_ws(&s.task)
    };
    OverviewSubagent {
        key: format!("live:{idx}:{}", s.role),
        role: s.role.clone(),
        task: s.task.clone(),
        detail,
        reply: String::new(),
        status: s.status,
        worktree: s.worktree,
        slot_id: s.slot_id,
        steps: s.steps,
        elapsed_secs,
    }
}

impl FolkApp {
    /// Collect both live subagents from the active run and historical completed `@subagent`
    /// records from the active thread (newest batch first, capped to keep Overview compact).
    pub(crate) fn collect_overview_subagents(&self) -> Vec<OverviewSubagent> {
        let mut out: Vec<OverviewSubagent> = Vec::new();
        if let Some(sd) = self.cfg.session_dir.as_ref() {
            if let Some(run) = self.runs.get(sd) {
                if !run.live_subagents.is_empty() {
                    let mut live: Vec<OverviewSubagent> = run
                        .live_subagents
                        .iter()
                        .enumerate()
                        .map(|(idx, s)| live_to_overview(idx, s))
                        .collect();
                    live.sort_by_key(|item| match item.status {
                        SubagentState::Running => 0u8,
                        SubagentState::Queued => 1u8,
                        SubagentState::Error => 2u8,
                        SubagentState::Done => 3u8,
                    });
                    out.extend(live);
                }
            }
        }

        // Historical subagents from completed `@subagent` entries in the active thread
        // (newest batch first so Overview stays relevant across turns and app restarts).
        for (line_idx, line) in self.lines.iter().enumerate().rev() {
            let Some(rest) = line.strip_prefix("@subagent ") else {
                continue;
            };
            let (hdr, body) = match rest.split_once('\n') {
                Some((h, b)) => (h.trim(), b),
                None => (rest.trim(), ""),
            };
            let sections = parse_subagent_sections(hdr, body);
            let is_parallel_hdr = hdr.to_ascii_lowercase().starts_with("parallel");
            let single_task = if sections.len() == 1 && !is_parallel_hdr {
                hdr.split_once(':')
                    .map(|(_, t)| collapse_ws(t))
                    .unwrap_or_default()
            } else {
                String::new()
            };
            for (si, (role, reply, failed)) in sections.into_iter().enumerate() {
                let task = if single_task.eq_ignore_ascii_case(&role) {
                    String::new()
                } else {
                    single_task.clone()
                };
                let worktree = reply.contains("[worktree kept:");
                let preview = collapse_ws(&reply);
                let detail = if !preview.is_empty() {
                    preview
                } else {
                    task.clone()
                };
                out.push(OverviewSubagent {
                    key: format!("hist:{line_idx}:{si}:{role}"),
                    role,
                    task,
                    detail,
                    reply,
                    status: if failed {
                        SubagentState::Error
                    } else {
                        SubagentState::Done
                    },
                    worktree,
                    slot_id: None,
                    steps: 0,
                    elapsed_secs: None,
                });
                if out.len() >= MAX_OVERVIEW_SUBAGENTS {
                    break;
                }
            }
            if out.len() >= MAX_OVERVIEW_SUBAGENTS {
                break;
            }
        }
        out
    }
}

impl FolkRoot {
    pub(crate) fn render_rp_subagents(&self, t: Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let items = self.app.collect_overview_subagents();
        if items.is_empty() {
            return None;
        }

        let running = items
            .iter()
            .filter(|i| i.status == SubagentState::Running)
            .count();
        let queued = items
            .iter()
            .filter(|i| i.status == SubagentState::Queued)
            .count();
        let done = items
            .iter()
            .filter(|i| i.status == SubagentState::Done)
            .count();
        let failed = items
            .iter()
            .filter(|i| i.status == SubagentState::Error)
            .count();
        let total = items.len();
        let all_done = running == 0 && queued == 0 && failed == 0 && done == total;
        let collapsed = self.app.rp.subagents_collapsed;

        let (badge_txt, badge_col) = if running > 0 && queued > 0 {
            (format!("{running} running · {queued} queued"), t.link_prose)
        } else if running > 0 {
            (format!("{running} running"), t.link_prose)
        } else if queued > 0 {
            (format!("{queued} queued"), t.muted)
        } else if failed > 0 {
            (format!("{done}/{total} · {failed} failed"), t.red)
        } else {
            (
                format!("{done}/{total}"),
                if all_done { t.ok } else { t.muted },
            )
        };

        let slot_tip = if self.app.server.slots > 0 {
            let conc = subagent_concurrency(self.app.server.slots);
            let extra = if self.app.server.slots >= 2 {
                format!(
                    " · {} server slots (up to {} parallel; slot 0 reserved for main KV)",
                    self.app.server.slots, conc
                )
            } else {
                " · 1 server slot (sequential isolated contexts)".to_string()
            };
            format!(
                "{}{}",
                if collapsed {
                    "Expand subagents"
                } else {
                    "Collapse subagents"
                },
                extra
            )
        } else if collapsed {
            "Expand subagents".to_string()
        } else {
            "Collapse subagents".to_string()
        };

        let mut card = div()
            .w_full()
            .px(px(2.0))
            .py(px(2.0))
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
                    .gap(px(6.0))
                    .tooltip(folk_tooltip(slot_tip))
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
                                    .child("Subagents"),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(T_CAPTION))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(badge_col)
                            .child(SharedString::from(badge_txt)),
                    ),
            );

        let sel_ctx = self.text_selection_ctx_scoped(1, t, cx);

        let render_row = |idx: usize,
                          item: &OverviewSubagent,
                          expandable: bool,
                          cx: &mut Context<Self>|
         -> AnyElement {
            let is_open =
                expandable && self.app.rp.expanded_subagent_rows.contains(&item.key);
            let has_sub = !is_open && !item.detail.is_empty();
            let marker: AnyElement = match item.status {
                SubagentState::Running => working_indicator(
                    SharedString::from(format!("rp-sub-work-{idx}")),
                    12.5,
                    t.link_prose,
                )
                .into_any_element(),
                SubagentState::Queued => icon(Ico::Circle, 11.5, t.faint).into_any_element(),
                SubagentState::Done => icon(Ico::Check, 12.0, t.ok).into_any_element(),
                SubagentState::Error => icon(Ico::X, 12.0, t.red).into_any_element(),
            };
            let (trail_txt, trail_col) = match item.status {
                SubagentState::Running => {
                    let secs = item.elapsed_secs.unwrap_or(0);
                    let txt = if item.steps > 0 {
                        format!(
                            "{} step{} · {secs}s",
                            item.steps,
                            if item.steps == 1 { "" } else { "s" }
                        )
                    } else {
                        format!("{secs}s")
                    };
                    (txt, t.muted)
                }
                SubagentState::Queued => ("Queued".to_string(), t.faint),
                SubagentState::Done => {
                    let txt = match item.elapsed_secs {
                        Some(s) => format!("{s}s"),
                        None => "Done".to_string(),
                    };
                    (txt, t.faint)
                }
                SubagentState::Error => ("Failed".to_string(), t.red),
            };
            let role_col = match item.status {
                SubagentState::Running => t.ink,
                SubagentState::Queued => t.muted,
                SubagentState::Error => t.red,
                SubagentState::Done => {
                    if is_open {
                        t.ink
                    } else {
                        t.soft
                    }
                }
            };

            let mut tip_parts = vec![item.role.clone()];
            if let Some(slot) = item.slot_id {
                tip_parts.push(format!("slot {slot}"));
            }
            if item.worktree {
                tip_parts.push("isolated worktree".to_string());
            }
            let mut tip = tip_parts.join(" · ");
            if !item.task.is_empty() {
                tip.push('\n');
                tip.push_str(&truncate(&item.task, 160));
            } else if !item.detail.is_empty() {
                tip.push('\n');
                tip.push_str(&truncate(&item.detail, 160));
            }
            if expandable {
                tip.push_str(if is_open {
                    "\nClick to collapse"
                } else {
                    "\nClick to inspect output"
                });
            }

            let key_toggle = item.key.clone();
            let grp = SharedString::from(format!("rp-sub-g-{idx}"));
            let mut header_row = div()
                .id(SharedString::from(format!("rp-sub-row-{idx}")))
                .group(grp.clone())
                .w_full()
                .px(px(6.0))
                .py(px(if has_sub { 5.0 } else { 4.0 }))
                .rounded(px(t.r_ctrl))
                .bg(if is_open {
                    with_alpha(t.hover_side, 145)
                } else {
                    gpui::transparent_black()
                })
                .hover(|s| s.bg(t.hover_side))
                .tooltip(folk_tooltip(tip))
                .flex()
                .flex_col()
                .gap(px(2.0));

            if expandable {
                header_row = header_row.cursor_pointer().on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        if !this.app.rp.expanded_subagent_rows.remove(&key_toggle) {
                            this.app.rp.expanded_subagent_rows.insert(key_toggle.clone());
                        }
                        cx.notify();
                    }),
                );
            }

            header_row = header_row.child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(marker)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap(px(5.0))
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(T_MICRO))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(role_col)
                                    .child(SharedString::from(item.role.clone())),
                            )
                            .when_some(item.slot_id, |d, slot| {
                                d.child(
                                    div()
                                        .flex_shrink_0()
                                        .px(px(4.5))
                                        .py(px(0.5))
                                        .rounded(px(3.0))
                                        .bg(t.chip_subtle)
                                        .text_size(px(10.0))
                                        .text_color(t.muted)
                                        .child(SharedString::from(format!("s{slot}"))),
                                )
                            })
                            .when(item.worktree, |d| {
                                d.child(icon(Ico::GitBranch, 11.5, t.muted))
                            }),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .text_size(px(T_CAPTION))
                                    .text_color(trail_col)
                                    .child(SharedString::from(trail_txt)),
                            )
                            .when(expandable, |d| {
                                d.child(
                                    div()
                                        .opacity(if is_open { 1.0 } else { 0.0 })
                                        .group_hover(grp, |s| s.opacity(1.0))
                                        .child(icon(
                                            if is_open {
                                                Ico::ChevDown
                                            } else {
                                                Ico::ChevRight
                                            },
                                            11.5,
                                            t.faint,
                                        )),
                                )
                            }),
                    ),
            );

            if has_sub {
                header_row = header_row.child(
                    div()
                        .pl(px(18.0))
                        .truncate()
                        .text_size(px(T_CAPTION))
                        .text_color(if item.status == SubagentState::Error {
                            t.red
                        } else {
                            t.muted
                        })
                        .child(SharedString::from(truncate(&item.detail, 120))),
                );
            }

            let mut wrap = div().flex().flex_col().gap(px(3.0)).child(header_row);

            if is_open {
                let shown_body = if !item.reply.is_empty() {
                    truncate(item.reply.trim(), 1600)
                } else {
                    truncate(&item.detail, 600)
                };
                let copy_src = if !item.reply.is_empty() {
                    item.reply.clone()
                } else {
                    item.detail.clone()
                };
                let show_task = !item.task.is_empty()
                    && item.task != item.reply
                    && !item.task.eq_ignore_ascii_case(&item.role);
                let body_id = hash_str("rp-sub-body", &item.key);

                let mut drawer = div()
                    .min_w_0()
                    .ml(px(11.0))
                    .pl(px(11.0))
                    .pr(px(4.0))
                    .py(px(4.0))
                    .border_l_1()
                    .border_color(t.hair)
                    .flex()
                    .flex_col()
                    .gap(px(6.0));

                if show_task {
                    drawer = drawer.child(
                        div()
                            .w_full()
                            .min_w_0()
                            .whitespace_normal()
                            .text_size(px(T_CAPTION))
                            .text_color(t.faint)
                            .child(SharedString::from(truncate(&item.task, 240))),
                    );
                }

                if !shown_body.is_empty() {
                    let body_shared = SharedString::from(shown_body);
                    drawer = drawer.child(
                        div()
                            .w_full()
                            .min_w_0()
                            .overflow_hidden()
                            .text_size(px(T_CAPTION))
                            .line_height(px(17.0))
                            .text_color(if item.status == SubagentState::Error {
                                t.red
                            } else {
                                t.soft
                            })
                            .child(SelectableText::new(
                                body_id,
                                body_shared.clone(),
                                StyledText::new(body_shared),
                                sel_ctx.clone(),
                            )),
                    );
                }

                let mut actions = div().flex().items_center().gap(px(8.0));
                if !copy_src.is_empty() {
                    actions = actions.child(
                        div()
                            .id(SharedString::from(format!("rp-sub-copy-{idx}")))
                            .h(px(22.0))
                            .px(px(6.0))
                            .rounded(px(t.r_chip))
                            .cursor_pointer()
                            .hover(|s| s.bg(t.hover_side))
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    cx.write_to_clipboard(ClipboardItem::new_string(
                                        copy_src.clone(),
                                    ));
                                    this.app.toast("Copied subagent output", false);
                                    cx.notify();
                                }),
                            )
                            .child(icon(Ico::Copy, 11.5, t.muted))
                            .child(
                                div()
                                    .text_size(px(T_CAPTION))
                                    .text_color(t.muted)
                                    .child("Copy"),
                            ),
                    );
                }
                if item.worktree {
                    actions = actions.child(
                        div()
                            .id(SharedString::from(format!("rp-sub-wt-{idx}")))
                            .h(px(22.0))
                            .px(px(6.0))
                            .rounded(px(t.r_chip))
                            .cursor_pointer()
                            .hover(|s| s.bg(t.hover_side))
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.app.set_rp_tab(RpTab::Changes);
                                    cx.notify();
                                }),
                            )
                            .child(icon(Ico::FileDiff, 11.5, t.muted))
                            .child(
                                div()
                                    .text_size(px(T_CAPTION))
                                    .text_color(t.muted)
                                    .child("View Changes"),
                            ),
                    );
                }
                drawer = drawer.child(actions);
                wrap = wrap.child(drawer);
            }

            wrap.into_any_element()
        };

        if collapsed {
            let summary_item = items
                .iter()
                .find(|i| i.status == SubagentState::Running)
                .or_else(|| items.iter().find(|i| i.status == SubagentState::Queued));
            if let Some(active) = summary_item {
                card = card.child(render_row(0, active, false, cx));
            } else {
                let summary_lbl = if failed > 0 {
                    format!("{done} complete · {failed} failed")
                } else {
                    format!(
                        "{done} subagent{} complete",
                        if done == 1 { "" } else { "s" }
                    )
                };
                card = card.child(
                    div()
                        .px(px(6.0))
                        .py(px(2.0))
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(icon(
                            if failed > 0 { Ico::X } else { Ico::Check },
                            12.0,
                            if failed > 0 { t.red } else { t.ok },
                        ))
                        .child(
                            div()
                                .text_size(px(T_MICRO))
                                .text_color(if failed > 0 { t.red } else { t.ok })
                                .child(SharedString::from(summary_lbl)),
                        ),
                );
            }
        } else {
            let mut list = div().flex().flex_col().gap(px(2.0));
            for (idx, item) in items.iter().enumerate() {
                let expandable = !item.reply.is_empty()
                    || !item.task.is_empty()
                    || !item.detail.is_empty();
                list = list.child(render_row(idx, item, expandable, cx));
            }
            card = card.child(list);
        }

        Some(card.into_any_element())
    }
}
