// Overview Subagents section: clean T3-inspired view of live, queued, and completed subagents
// with inline click-to-inspect findings and server slot budget awareness.
use crate::gui::render::parse_subagent_sections;
use crate::gui::theme::*;
use crate::gui::ui_kit;
use crate::gui::{FolkApp, LiveSubagent, RpTab, SubagentState};
use eframe::egui::{self, Align2, CornerRadius, Frame, Margin, RichText, Sense, Vec2};
use folk::agent::subagent_concurrency;

#[derive(Clone, Debug)]
pub(super) struct OverviewSubagent {
    pub(super) key: String,
    pub(super) role: String,
    pub(super) task: String,
    pub(super) detail: String,
    pub(super) reply: String,
    pub(super) status: SubagentState,
    pub(super) worktree: bool,
    pub(super) slot_id: Option<i32>,
    pub(super) steps: usize,
    pub(super) elapsed_secs: Option<u64>,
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
    pub(super) fn collect_overview_subagents(&self) -> Vec<OverviewSubagent> {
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
                    // Running first, then queued, then completed from the active wave.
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
            }
            if out.len() >= 18 {
                break;
            }
        }
        out
    }

    pub(super) fn rp_subagents(&mut self, ui: &mut egui::Ui, items: &[OverviewSubagent]) {
        if items.is_empty() {
            return;
        }
        let w = ui.available_width();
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
        let time = ui.input(|i| i.time);

        let mut toggle_section = false;
        let mut toggle_row: Option<String> = None;
        let mut copy_reply: Option<String> = None;
        let mut open_changes = false;

        Frame::new()
            .inner_margin(Margin::symmetric(0, 2))
            .show(ui, |ui| {
                let inner_w = w;
                ui.set_width(inner_w);
                ui.spacing_mut().item_spacing = Vec2::ZERO;

                // 24px collapsible header row matching `Tasks` geometry.
                let (hrect, _) = ui.allocate_exact_size(Vec2::new(inner_w, 24.0), Sense::hover());
                let hy = hrect.center().y;
                let slot_tip = if self.server.slots > 0 {
                    let conc = subagent_concurrency(self.server.slots);
                    let extra = if self.server.slots >= 2 {
                        format!(
                            " · {} server slots (up to {} parallel; slot 0 reserved for main KV)",
                            self.server.slots, conc
                        )
                    } else {
                        " · 1 server slot (sequential isolated contexts)".to_string()
                    };
                    format!(
                        "{}{}",
                        if self.rp.subagents_collapsed {
                            "Expand subagents"
                        } else {
                            "Collapse subagents"
                        },
                        extra
                    )
                } else if self.rp.subagents_collapsed {
                    "Expand subagents".to_string()
                } else {
                    "Collapse subagents".to_string()
                };
                let hresp = ui
                    .interact(
                        hrect,
                        ui.make_persistent_id("rp-subagents-hdr"),
                        Sense::click(),
                    )
                    .on_hover_text(slot_tip)
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                let active_h = hresp.hovered() || hresp.has_focus();
                if active_h {
                    ui.painter().rect_filled(
                        hrect,
                        CornerRadius::same(theme().r_chip),
                        theme().hover_side,
                    );
                }
                if hresp.has_focus() {
                    ui_kit::focus_ring(ui, hrect, theme().r_chip);
                }
                stroke_icon(
                    ui.painter(),
                    egui::pos2(hrect.min.x + 8.0, hy),
                    13.0,
                    if self.rp.subagents_collapsed {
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
                ui.painter().text(
                    egui::pos2(hrect.min.x + 21.0, hy),
                    Align2::LEFT_CENTER,
                    "Subagents",
                    fm(T_CAPTION),
                    if active_h { theme().ink } else { theme().soft },
                );

                let (badge_txt, badge_col) = if running > 0 && queued > 0 {
                    (format!("{running} running · {queued} queued"), theme().link)
                } else if running > 0 {
                    (format!("{running} running"), theme().link)
                } else if queued > 0 {
                    (format!("{queued} queued"), theme().muted)
                } else if failed > 0 {
                    (format!("{done}/{total} · {failed} failed"), theme().red)
                } else {
                    (
                        format!("{done}/{total}"),
                        if all_done { theme().ok } else { theme().muted },
                    )
                };
                ui.painter().text(
                    egui::pos2(hrect.max.x - 4.0, hy),
                    Align2::RIGHT_CENTER,
                    &badge_txt,
                    f(T_CAPTION),
                    badge_col,
                );
                if hresp.clicked() {
                    toggle_section = true;
                }

                ui.add_space(3.0);

                let mut draw_row = |ui: &mut egui::Ui, item: &OverviewSubagent, expandable: bool| {
                    let is_open = expandable && self.rp.expanded_subagent_rows.contains(&item.key);
                    let has_sub = !is_open && !item.detail.is_empty();
                    let row_h = if has_sub { 39.0 } else { 26.0 };
                    let (rect, _) =
                        ui.allocate_exact_size(Vec2::new(inner_w, row_h), Sense::hover());
                    let resp = ui.interact(
                        rect,
                        ui.make_persistent_id(("rp-sub", &item.key)),
                        if expandable {
                            Sense::click()
                        } else {
                            Sense::hover()
                        },
                    );
                    let resp = if expandable {
                        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
                    } else {
                        resp
                    };
                    let hov = resp.hovered() || resp.has_focus();
                    if hov || is_open {
                        ui.painter().rect_filled(
                            rect,
                            CornerRadius::same(theme().r_ctrl),
                            if is_open && !hov {
                                with_alpha(theme().hover_side, 145)
                            } else {
                                theme().hover_side
                            },
                        );
                    }
                    if resp.has_focus() {
                        ui_kit::focus_ring(ui, rect, theme().r_ctrl);
                    }

                    let top_cy = if has_sub {
                        rect.min.y + 13.0
                    } else {
                        rect.center().y
                    };
                    let ix = rect.min.x + 11.0;
                    match item.status {
                        SubagentState::Running => {
                            ui_kit::paint_spinner(
                                ui.painter(),
                                egui::pos2(ix, top_cy),
                                4.6,
                                1.35,
                                time,
                                theme().link,
                            );
                        }
                        SubagentState::Queued => {
                            stroke_icon(
                                ui.painter(),
                                egui::pos2(ix, top_cy),
                                13.0,
                                Ico::Circle,
                                theme().faint,
                            );
                        }
                        SubagentState::Done => {
                            stroke_icon(
                                ui.painter(),
                                egui::pos2(ix, top_cy),
                                13.5,
                                Ico::Check,
                                theme().ok,
                            );
                        }
                        SubagentState::Error => {
                            stroke_icon(
                                ui.painter(),
                                egui::pos2(ix, top_cy),
                                13.5,
                                Ico::X,
                                theme().red,
                            );
                        }
                    }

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
                            (txt, theme().muted)
                        }
                        SubagentState::Queued => ("Queued".to_string(), theme().faint),
                        SubagentState::Done => {
                            let txt = match item.elapsed_secs {
                                Some(s) => format!("{s}s"),
                                None => "Done".to_string(),
                            };
                            (txt, theme().faint)
                        }
                        SubagentState::Error => ("Failed".to_string(), theme().red),
                    };
                    let chev_pad = if expandable && (hov || is_open) {
                        16.0
                    } else {
                        0.0
                    };
                    let trail_w = measure_text_w(ui, &trail_txt, f(T_CAPTION));
                    ui.painter().text(
                        egui::pos2(rect.max.x - 6.0 - chev_pad, top_cy),
                        Align2::RIGHT_CENTER,
                        &trail_txt,
                        f(T_CAPTION),
                        trail_col,
                    );
                    if expandable && (hov || is_open) {
                        stroke_icon(
                            ui.painter(),
                            egui::pos2(rect.max.x - 10.0, top_cy),
                            12.0,
                            if is_open {
                                Ico::ChevDown
                            } else {
                                Ico::ChevRight
                            },
                            theme().faint,
                        );
                    }

                    let wt_w = if item.worktree { 16.0 } else { 0.0 };
                    let role_x = rect.min.x + 24.0;
                    let role_max = (rect.max.x - 12.0 - chev_pad - trail_w - wt_w - role_x).max(32.0);
                    let role_shown = ellipsize(ui.ctx(), &item.role, fm(T_MICRO), role_max);
                    let role_w = measure_text_w(ui, &role_shown, fm(T_MICRO));
                    let role_col = match item.status {
                        SubagentState::Running => theme().ink,
                        SubagentState::Queued => theme().muted,
                        SubagentState::Error => theme().red,
                        SubagentState::Done => {
                            if hov || is_open {
                                theme().ink
                            } else {
                                theme().soft
                            }
                        }
                    };
                    ui.painter().text(
                        egui::pos2(role_x, top_cy),
                        Align2::LEFT_CENTER,
                        &role_shown,
                        fm(T_MICRO),
                        role_col,
                    );
                    if item.worktree {
                        stroke_icon(
                            ui.painter(),
                            egui::pos2(role_x + role_w + 9.0, top_cy),
                            12.0,
                            Ico::GitBranch,
                            theme().muted,
                        );
                    }

                    if has_sub {
                        let sub_max = (rect.width() - 32.0).max(40.0);
                        ui.painter().text(
                            egui::pos2(role_x, rect.min.y + 28.5),
                            Align2::LEFT_CENTER,
                            ellipsize(ui.ctx(), &item.detail, f(T_CAPTION), sub_max),
                            f(T_CAPTION),
                            if item.status == SubagentState::Error {
                                theme().red
                            } else {
                                theme().muted
                            },
                        );
                    }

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
                    if resp.on_hover_text(tip).clicked() && expandable {
                        toggle_row = Some(item.key.clone());
                    }

                    if is_open {
                        let body_w = (inner_w - 24.0).max(80.0);
                        let hr = Frame::new()
                            .inner_margin(Margin {
                                left: 24,
                                right: 4,
                                top: 3,
                                bottom: 6,
                            })
                            .show(ui, |ui| {
                                ui.set_width(body_w);
                                ui.set_max_width(body_w);
                                ui.spacing_mut().item_spacing = Vec2::new(0.0, 5.0);
                                if !item.task.is_empty()
                                    && item.task != item.reply
                                    && !item.task.eq_ignore_ascii_case(&item.role)
                                {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(truncate(&item.task, 240))
                                                .font(f(T_CAPTION))
                                                .color(theme().faint),
                                        )
                                        .wrap(),
                                    );
                                }
                                let shown_body = if !item.reply.is_empty() {
                                    truncate(item.reply.trim(), 1600)
                                } else {
                                    truncate(&item.detail, 600)
                                };
                                if !shown_body.is_empty() {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(shown_body)
                                                .font(f(T_CAPTION))
                                                .color(if item.status == SubagentState::Error {
                                                    theme().red
                                                } else {
                                                    theme().soft
                                                }),
                                        )
                                        .selectable(true)
                                        .wrap(),
                                    );
                                }
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
                                    let mini_btn = |ui: &mut egui::Ui,
                                                    salt: (&str, &str),
                                                    label: &str,
                                                    ico: Ico|
                                     -> bool {
                                        let tw = measure_text_w(ui, label, f(T_CAPTION));
                                        let (br, _) = ui.allocate_exact_size(
                                            Vec2::new(tw + 23.0, 22.0),
                                            Sense::hover(),
                                        );
                                        let bresp = ui
                                            .interact(
                                                br,
                                                ui.make_persistent_id(salt),
                                                Sense::click(),
                                            )
                                            .on_hover_cursor(egui::CursorIcon::PointingHand);
                                        let act = bresp.hovered() || bresp.has_focus();
                                        if act {
                                            ui.painter().rect_filled(
                                                br,
                                                CornerRadius::same(theme().r_chip),
                                                theme().hover_side,
                                            );
                                        }
                                        let fg = if act { theme().ink } else { theme().muted };
                                        stroke_icon(
                                            ui.painter(),
                                            egui::pos2(br.min.x + 8.0, br.center().y),
                                            12.5,
                                            ico,
                                            fg,
                                        );
                                        ui.painter().text(
                                            egui::pos2(br.min.x + 17.0, br.center().y),
                                            Align2::LEFT_CENTER,
                                            label,
                                            f(T_CAPTION),
                                            fg,
                                        );
                                        if bresp.has_focus() {
                                            ui_kit::focus_ring(ui, br, theme().r_chip);
                                        }
                                        bresp.clicked()
                                    };
                                    let copy_src = if !item.reply.is_empty() {
                                        &item.reply
                                    } else {
                                        &item.detail
                                    };
                                    if !copy_src.is_empty()
                                        && mini_btn(
                                            ui,
                                            ("rp-sub-copy", item.key.as_str()),
                                            "Copy",
                                            Ico::Copy,
                                        )
                                    {
                                        copy_reply = Some(copy_src.clone());
                                    }
                                    if item.worktree
                                        && mini_btn(
                                            ui,
                                            ("rp-sub-wt", item.key.as_str()),
                                            "View Changes",
                                            Ico::FileDiff,
                                        )
                                    {
                                        open_changes = true;
                                    }
                                });
                            });
                        ui.painter().rect_filled(
                            egui::Rect::from_min_max(
                                egui::pos2(rect.min.x + 10.0, hr.response.rect.min.y + 2.0),
                                egui::pos2(rect.min.x + 12.0, hr.response.rect.max.y - 4.0),
                            ),
                            CornerRadius::same(1),
                            theme().guide_line,
                        );
                    }
                };

                if self.rp.subagents_collapsed {
                    let summary_item = items
                        .iter()
                        .find(|i| i.status == SubagentState::Running)
                        .or_else(|| items.iter().find(|i| i.status == SubagentState::Queued));
                    if let Some(active) = summary_item {
                        draw_row(ui, active, false);
                    } else {
                        let (rect, _) =
                            ui.allocate_exact_size(Vec2::new(inner_w, 24.0), Sense::hover());
                        stroke_icon(
                            ui.painter(),
                            egui::pos2(rect.min.x + 11.0, rect.center().y),
                            13.5,
                            if failed > 0 { Ico::X } else { Ico::Check },
                            if failed > 0 { theme().red } else { theme().ok },
                        );
                        let summary_lbl = if failed > 0 {
                            format!("{done} complete · {failed} failed")
                        } else {
                            format!(
                                "{done} subagent{} complete",
                                if done == 1 { "" } else { "s" }
                            )
                        };
                        ui.painter().text(
                            egui::pos2(rect.min.x + 24.0, rect.center().y),
                            Align2::LEFT_CENTER,
                            summary_lbl,
                            f(T_MICRO),
                            if failed > 0 { theme().red } else { theme().ok },
                        );
                    }
                } else {
                    for (idx, item) in items.iter().enumerate() {
                        if idx > 0 {
                            ui.add_space(2.0);
                        }
                        let expandable = !item.reply.is_empty() || !item.task.is_empty();
                        draw_row(ui, item, expandable);
                    }
                }
            });

        if toggle_section {
            self.rp.subagents_collapsed = !self.rp.subagents_collapsed;
            ui.ctx().request_discard("rp-subagents-toggle");
        }
        if let Some(key) = toggle_row {
            if !self.rp.expanded_subagent_rows.remove(&key) {
                self.rp.expanded_subagent_rows.insert(key);
            }
            ui.ctx().request_discard("rp-subagents-row-toggle");
        }
        if let Some(txt) = copy_reply {
            ui.ctx().copy_text(txt);
            self.toast("Copied subagent output", false);
        }
        if open_changes {
            self.set_rp_tab(RpTab::Changes);
        }
    }
}
