// Collapsed activity work groups, sleek single-line WorkLog command rows,
// thought disclosures, subagent summaries, and oracle consultation cards.
use crate::gui::theme::*;
use crate::gui::ThoughtKey;
use eframe::egui::{self, Align2, CornerRadius, Frame, Margin, RichText, Sense, Vec2};
use std::collections::HashSet;

pub(crate) fn render_oracle_entry(ui: &mut egui::Ui, rest: &str, col_w: f32) {
    let (hdr, body) = match rest.split_once('\n') {
        Some((h, b)) => (h, b),
        None => (rest, ""),
    };
    ui.add_space(6.0);
    let card_w = col_w.max(160.0);
    Frame::new()
        .fill(theme().raised)
        .corner_radius(CornerRadius::same(theme().r_card))
        .inner_margin(Margin::symmetric(12, 9))
        .show(ui, |ui| {
            let inner_w = (card_w - 24.0).max(120.0);
            ui.set_width(inner_w);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
                let (ir, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                stroke_icon(
                    ui.painter(),
                    ir.center(),
                    15.0,
                    Ico::ArrowUpRight,
                    theme().muted,
                );
                ui.label(RichText::new("Oracle").font(fm(T_MICRO)).color(theme().soft));
                ui.label(
                    RichText::new(hdr)
                        .font(f(T_CAPTION))
                        .color(theme().faint),
                );
            });
            if !body.trim().is_empty() {
                ui.add_space(4.0);
                ui.add(
                    egui::Label::new(
                        RichText::new(body.trim())
                            .font(f(T_SMALL))
                            .color(theme().soft),
                    )
                    .selectable(true)
                    .wrap(),
                );
            }
        });
    ui.add_space(4.0);
}

pub(crate) fn parse_subagent_sections(hdr: &str, body: &str) -> Vec<(String, String, bool)> {
    let mut sections: Vec<(String, String, bool)> = Vec::new();
    let mut cur_role: Option<String> = None;
    let mut cur_lines: Vec<&str> = Vec::new();
    for line in body.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("=== [") {
            if let Some(close_br) = rest.find("] ") {
                if let Some(role) = rest[close_br + 2..].strip_suffix(" ===") {
                    if let Some(prev) = cur_role.take() {
                        let txt = cur_lines.join("\n").trim().to_string();
                        let failed = txt.starts_with("subagent failed:")
                            || txt.starts_with("error:")
                            || txt.contains("subagent thread panicked");
                        sections.push((prev, txt, failed));
                        cur_lines.clear();
                    }
                    cur_role = Some(role.trim().to_string());
                    continue;
                }
            }
        }
        if cur_role.is_some() {
            cur_lines.push(line);
        }
    }
    if let Some(prev) = cur_role.take() {
        let txt = cur_lines.join("\n").trim().to_string();
        let failed = txt.starts_with("subagent failed:")
            || txt.starts_with("error:")
            || txt.contains("subagent thread panicked");
        sections.push((prev, txt, failed));
    }
    if sections.is_empty() {
        let role = hdr
            .split_once(':')
            .map(|(r, _)| r.trim())
            .filter(|r| !r.is_empty())
            .unwrap_or("subagent")
            .to_string();
        let txt = body.trim().to_string();
        let failed = txt.starts_with("subagent failed:") || txt.starts_with("error:");
        sections.push((role, txt, failed));
    }
    sections
}

pub(crate) fn render_subagent_entry(
    ui: &mut egui::Ui,
    rest: &str,
    idx: usize,
    col_w: f32,
    open_items: &mut HashSet<ThoughtKey>,
) -> bool {
    let (hdr, body) = match rest.split_once('\n') {
        Some((h, b)) => (h.trim(), b),
        None => (rest.trim(), ""),
    };
    let sections = parse_subagent_sections(hdr, body);
    let mut toggled = false;
    ui.add_space(4.0);
    let card_w = col_w.max(160.0);
    Frame::new()
        .fill(theme().raised)
        .corner_radius(CornerRadius::same(theme().r_card))
        .inner_margin(Margin::symmetric(12, 9))
        .show(ui, |ui| {
            let inner_w = (card_w - 24.0).max(120.0);
            ui.set_width(inner_w);
            ui.set_max_width(inner_w);
            let title = if sections.len() == 1 {
                "Subagent".to_string()
            } else {
                format!("Subagents · {}", sections.len())
            };
            let task_hint = if sections.len() == 1 {
                hdr.split_once(':').map(|(_, t)| t.trim()).unwrap_or("")
            } else {
                ""
            };
            let (hrect, _) = ui.allocate_exact_size(Vec2::new(inner_w, 22.0), Sense::hover());
            stroke_icon(
                ui.painter(),
                egui::pos2(hrect.min.x + 9.0, hrect.center().y),
                15.0,
                Ico::GitBranch,
                theme().muted,
            );
            ui.painter().text(
                egui::pos2(hrect.min.x + 24.0, hrect.center().y),
                Align2::LEFT_CENTER,
                &title,
                fm(T_MICRO),
                theme().soft,
            );
            if !task_hint.is_empty() {
                let tw = measure_text_w(ui, &title, fm(T_MICRO));
                let hx = hrect.min.x + 24.0 + tw + 8.0;
                let hw = (hrect.max.x - hx).max(20.0);
                ui.painter().text(
                    egui::pos2(hx, hrect.center().y),
                    Align2::LEFT_CENTER,
                    ellipsize(ui.ctx(), task_hint, f(T_CAPTION), hw),
                    f(T_CAPTION),
                    theme().faint,
                );
            }
            ui.add_space(4.0);
            for (si, (role, reply, failed)) in sections.iter().enumerate() {
                if si > 0 {
                    let (sep, _) = ui.allocate_exact_size(Vec2::new(inner_w, 1.0), Sense::hover());
                    ui.painter()
                        .rect_filled(sep, CornerRadius::ZERO, with_alpha(theme().hair, 180));
                }
                let key = ThoughtKey::Subagent(idx, si);
                let is_open = open_items.contains(&key);
                let (r, resp) = ui.allocate_exact_size(Vec2::new(inner_w, 30.0), Sense::click());
                let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                if resp.hovered() || resp.has_focus() {
                    ui.painter().rect_filled(
                        r,
                        CornerRadius::same(theme().r_ctrl),
                        theme().hover_side,
                    );
                }
                let dot_col = if *failed { theme().red } else { theme().ok };
                ui.painter()
                    .circle_filled(egui::pos2(r.min.x + 9.0, r.center().y), 3.5, dot_col);
                let role_w = measure_text_w(ui, role, fm(T_SMALL)).min(inner_w * 0.35);
                ui.painter().text(
                    egui::pos2(r.min.x + 22.0, r.center().y),
                    Align2::LEFT_CENTER,
                    ellipsize(ui.ctx(), role, fm(T_SMALL), role_w + 4.0),
                    fm(T_SMALL),
                    theme().ink,
                );
                let px = r.min.x + 22.0 + role_w + 10.0;
                let pw = (r.max.x - 24.0 - px).max(20.0);
                let preview = collapse_ws(reply);
                if !preview.is_empty() && !is_open {
                    ui.painter().text(
                        egui::pos2(px, r.center().y),
                        Align2::LEFT_CENTER,
                        ellipsize(ui.ctx(), &preview, f(T_MICRO), pw),
                        f(T_MICRO),
                        if *failed { theme().red } else { theme().muted },
                    );
                }
                stroke_icon(
                    ui.painter(),
                    egui::pos2(r.max.x - 10.0, r.center().y),
                    14.0,
                    if is_open {
                        Ico::ChevDown
                    } else {
                        Ico::ChevRight
                    },
                    if resp.hovered() || resp.has_focus() {
                        theme().soft
                    } else {
                        theme().faint
                    },
                );
                if resp.has_focus() {
                    focus_ring(ui, r, theme().r_ctrl);
                }
                if resp.clicked() {
                    toggled = true;
                    if is_open {
                        open_items.remove(&key);
                    } else {
                        open_items.insert(key);
                    }
                }
                if is_open && !reply.is_empty() {
                    let body_w = (inner_w - 22.0).max(100.0);
                    let hr = Frame::new()
                        .inner_margin(Margin {
                            left: 22,
                            right: 2,
                            top: 3,
                            bottom: 6,
                        })
                        .show(ui, |ui| {
                            ui.set_width(body_w);
                            ui.set_max_width(body_w);
                            ui.add(
                                egui::Label::new(
                                    RichText::new(truncate(reply, 3000))
                                        .font(f(T_SMALL))
                                        .color(if *failed { theme().red } else { theme().soft }),
                                )
                                .selectable(true)
                                .wrap(),
                            );
                        });
                    ui.painter().rect_filled(
                        egui::Rect::from_min_max(
                            egui::pos2(r.min.x + 8.0, hr.response.rect.min.y),
                            egui::pos2(r.min.x + 10.0, hr.response.rect.max.y),
                        ),
                        CornerRadius::same(1),
                        theme().guide_line,
                    );
                }
            }
        });
    ui.add_space(4.0);
    toggled
}

fn summarize_tool_cmd(cmd: &str) -> (Ico, &'static str, String) {
    let trimmed = cmd.trim();
    if let Some(rest) = trimmed.strip_prefix("bash ") {
        (Ico::Terminal, "Ran", collapse_ws(rest))
    } else if let Some(rest) = trimmed.strip_prefix("edit_file ") {
        (Ico::Pencil, "Edited", collapse_ws(rest))
    } else if let Some(rest) = trimmed.strip_prefix("repo_map ") {
        (Ico::FolderOpen, "Mapped", collapse_ws(rest))
    } else if let Some(rest) = trimmed.strip_prefix("web_fetch ") {
        (Ico::Globe, "Fetched", collapse_ws(rest))
    } else if let Some(rest) = trimmed.strip_prefix("web_search ") {
        (Ico::Search, "Searched", collapse_ws(rest))
    } else if let Some(rest) = trimmed.strip_prefix("plan ") {
        (Ico::FileText, "Planned", collapse_ws(rest))
    } else if let Some(rest) = trimmed.strip_prefix("delegate ") {
        (Ico::GitBranch, "Delegated", collapse_ws(rest))
    } else if let Some(rest) = trimmed.strip_prefix("widget ") {
        (Ico::Sliders, "Widget", collapse_ws(rest))
    } else if let Some(rest) = trimmed.strip_prefix("ask_oracle ") {
        (Ico::ArrowUpRight, "Asked oracle", collapse_ws(rest))
    } else if let Some(rest) = trimmed.strip_prefix("ask_user ") {
        (Ico::Reply, "Asked user", collapse_ws(rest))
    } else if let Some(rest) = trimmed.strip_prefix("context_prune") {
        (Ico::Refresh, "Pruned context", collapse_ws(rest))
    } else {
        (Ico::Terminal, "Ran", collapse_ws(trimmed))
    }
}

fn command_failure_tag(out_opt: Option<&str>) -> Option<String> {
    let out = out_opt?;
    for line in out.lines() {
        if let Some(code) = line.trim_start().strip_prefix("exit code: ") {
            if code.trim() != "0" {
                return Some(format!("exit {}", code.trim()));
            }
        } else if line.starts_with("[stopped by user]") || line.starts_with("[timed out") {
            return Some("failed".to_string());
        }
    }
    None
}

/// Collapsed quiet work group combining contiguous thoughts, commands, tool outputs,
/// subagent runs, and oracle consultations between user/final prose turns.
pub(crate) fn render_work_group(
    ui: &mut egui::Ui,
    group: &[String],
    idx: usize,
    expanded: &mut HashSet<usize>,
    auto_expanded: &mut HashSet<usize>,
    open_thoughts: &mut HashSet<ThoughtKey>,
) -> bool {
    if group.len() == 1 {
        if let Some(rest) = group[0].strip_prefix("thinking: ") {
            return render_thought_chip(ui, rest, ThoughtKey::Top(idx), open_thoughts);
        }
        if let Some(rest) = group[0].strip_prefix("@subagent ") {
            return render_subagent_entry(
                ui,
                rest,
                idx,
                ui.available_width().max(160.0),
                open_thoughts,
            );
        }
    }
    ui.add_space(6.0);
    let mut n_tools = 0usize;
    let mut non_bash_tool = false;
    let mut n_thoughts = 0usize;
    let mut n_oracle = 0usize;
    let mut n_subagents = 0usize;
    let mut n_loops = 0usize;
    let mut failed: Option<String> = None;
    for l in group {
        if let Some(cmd) = l.strip_prefix("$ ") {
            n_tools += 1;
            if [
                "repo_map ",
                "web_fetch ",
                "web_search ",
                "plan ",
                "delegate ",
                "widget ",
                "context_prune ",
                "ask_user ",
                "ask_oracle ",
                "edit_file ",
            ]
            .iter()
            .any(|p| cmd.starts_with(p))
            {
                non_bash_tool = true;
            }
        } else if l.starts_with("thinking: ") {
            n_thoughts += 1;
        } else if l.starts_with("@oracle ") {
            n_oracle += 1;
        } else if let Some(rest) = l.strip_prefix("@subagent ") {
            let (hdr, body) = rest.split_once('\n').unwrap_or((rest, ""));
            let secs = parse_subagent_sections(hdr, body);
            n_subagents += secs.len().max(1);
            if secs.iter().any(|(_, _, f)| *f) {
                failed = Some("subagent error".to_string());
            }
        } else if l.starts_with("@loop ") {
            n_loops += 1;
        } else if let Some(out) = l.strip_prefix("> ") {
            if let Some(tag) = command_failure_tag(Some(out)) {
                failed = Some(tag);
            }
        }
    }
    if failed.is_some() && !auto_expanded.contains(&idx) {
        auto_expanded.insert(idx);
        expanded.insert(idx);
    }
    let open = expanded.contains(&idx);
    let row_w = ui.available_width().max(120.0);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(row_w, 28.0), Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    if resp.hovered() || resp.has_focus() {
        ui.painter().rect_filled(
            rect,
            CornerRadius::same(theme().r_ctrl),
            theme().hover_side,
        );
    }
    let mut toggled = false;
    if resp.clicked() {
        toggled = true;
        if open {
            expanded.remove(&idx);
        } else {
            expanded.insert(idx);
        }
    }
    let fg = if resp.hovered() || resp.has_focus() {
        theme().ink
    } else {
        theme().muted
    };
    stroke_icon(
        ui.painter(),
        egui::pos2(rect.min.x + 8.0, rect.center().y),
        15.0,
        if open { Ico::ChevDown } else { Ico::ChevRight },
        if fg == theme().ink {
            theme().soft
        } else {
            theme().faint
        },
    );
    let mut parts: Vec<String> = Vec::new();
    if n_tools > 0 {
        let noun = if non_bash_tool { "tool" } else { "command" };
        parts.push(format!(
            "{n_tools} {noun}{}",
            if n_tools == 1 { "" } else { "s" }
        ));
    }
    if n_subagents > 0 {
        parts.push(format!(
            "{n_subagents} subagent{}",
            if n_subagents == 1 { "" } else { "s" }
        ));
    }
    if n_thoughts > 0 {
        parts.push(format!(
            "{n_thoughts} thought{}",
            if n_thoughts == 1 { "" } else { "s" }
        ));
    }
    if n_oracle > 0 {
        parts.push(format!("{n_oracle} oracle"));
    }
    if n_loops > 0 {
        parts.push("refined".to_string());
    }
    let label = if parts.is_empty() {
        "Activity".to_string()
    } else {
        parts.join(", ")
    };
    let fail_reserve = failed
        .as_deref()
        .map(|tag| measure_text_w(ui, tag, f(T_MICRO)) + 34.0)
        .unwrap_or(10.0);
    let max_label_w = (rect.width() - 28.0 - fail_reserve).max(40.0);
    ui.painter().text(
        egui::pos2(rect.min.x + 22.0, rect.center().y),
        Align2::LEFT_CENTER,
        ellipsize(ui.ctx(), &label, f(T_SMALL), max_label_w),
        f(T_SMALL),
        fg,
    );
    if resp.has_focus() {
        focus_ring(ui, rect, theme().r_ctrl);
    }
    if let Some(tag) = failed {
        let tw = measure_text_w(ui, &tag, f(T_MICRO));
        ui.painter().text(
            egui::pos2(rect.max.x - 10.0, rect.center().y),
            Align2::RIGHT_CENTER,
            &tag,
            f(T_MICRO),
            theme().red,
        );
        stroke_icon(
            ui.painter(),
            egui::pos2(rect.max.x - 10.0 - tw - 11.0, rect.center().y),
            13.0,
            Ico::X,
            theme().red,
        );
    }
    if !open {
        ui.add_space(4.0);
        return toggled;
    }
    ui.add_space(4.0);
    let inner_w = (row_w - 20.0).max(120.0);
    let mut i = 0usize;
    while i < group.len() {
        let l = &group[i];
        if let Some(thought) = l.strip_prefix("thinking: ") {
            let sub_key = ThoughtKey::Work(idx, i);
            let inner_toggled = Frame::new()
                .inner_margin(Margin {
                    left: 20,
                    right: 0,
                    top: 0,
                    bottom: 0,
                })
                .show(ui, |ui| {
                    ui.set_width(inner_w);
                    ui.set_max_width(inner_w);
                    render_thought_chip(ui, thought, sub_key, open_thoughts)
                })
                .inner;
            toggled |= inner_toggled;
            i += 1;
        } else if let Some(sub_txt) = l.strip_prefix("@subagent ") {
            let sub_idx = idx.wrapping_mul(1024).wrapping_add(i + 1);
            let inner_toggled = Frame::new()
                .inner_margin(Margin {
                    left: 20,
                    right: 0,
                    top: 0,
                    bottom: 0,
                })
                .show(ui, |ui| {
                    ui.set_width(inner_w);
                    ui.set_max_width(inner_w);
                    render_subagent_entry(ui, sub_txt, sub_idx, inner_w, open_thoughts)
                })
                .inner;
            toggled |= inner_toggled;
            i += 1;
        } else if let Some(loop_note) = l.strip_prefix("@loop ") {
            Frame::new()
                .inner_margin(Margin {
                    left: 20,
                    right: 0,
                    top: 2,
                    bottom: 2,
                })
                .show(ui, |ui| {
                    ui.set_width(inner_w);
                    ui.set_max_width(inner_w);
                    ui.add(
                        egui::Label::new(
                            RichText::new(loop_note)
                                .font(f(T_CAPTION))
                                .color(theme().faint),
                        )
                        .selectable(true)
                        .wrap(),
                    );
                });
            ui.add_space(4.0);
            i += 1;
        } else if let Some(oracle_txt) = l.strip_prefix("@oracle ") {
            Frame::new()
                .inner_margin(Margin {
                    left: 20,
                    right: 0,
                    top: 0,
                    bottom: 0,
                })
                .show(ui, |ui| {
                    ui.set_width(inner_w);
                    ui.set_max_width(inner_w);
                    render_oracle_entry(ui, oracle_txt, inner_w);
                });
            i += 1;
        } else if let Some(cmd) = l.strip_prefix("$ ") {
            let out_opt = group.get(i + 1).and_then(|s| s.strip_prefix("> "));
            let fail_tag = command_failure_tag(out_opt);
            let cmd_key = ThoughtKey::Work(idx, i);
            // Auto-expand failed commands once so errors are immediately inspectable,
            // while still letting the user collapse or re-expand any row.
            let auto_id = ui.make_persistent_id(("wg-cmd-auto", idx, i));
            let already_seeded: bool = ui.data(|d| d.get_temp(auto_id).unwrap_or(false));
            if fail_tag.is_some() && !already_seeded {
                ui.data_mut(|d| d.insert_temp(auto_id, true));
                open_thoughts.insert(cmd_key);
            }
            let is_cmd_open = open_thoughts.contains(&cmd_key);
            let (out_lines, shown_out) = match out_opt {
                Some(out) => {
                    let lines: Vec<&str> = out
                        .lines()
                        .filter(|sl| !sl.trim_start().starts_with("exit code:"))
                        .collect();
                    let total_lines = lines.len();
                    let cap = 24;
                    let mut shown = lines.iter().take(cap).copied().collect::<Vec<_>>().join("\n");
                    if total_lines > cap {
                        shown.push_str(&format!("\n… {} more lines", total_lines - cap));
                    }
                    let trimmed = truncate(&shown, 3000);
                    let opt = (!trimmed.is_empty()).then_some(trimmed);
                    (total_lines, opt)
                }
                None => (0, None),
            };
            let (ico, verb, summary) = summarize_tool_cmd(cmd);
            let cmd_toggled = Frame::new()
                .inner_margin(Margin {
                    left: 20,
                    right: 0,
                    top: 0,
                    bottom: 0,
                })
                .show(ui, |ui| {
                    ui.set_width(inner_w);
                    ui.set_max_width(inner_w);
                    let mut row_toggled = false;
                    // Sleek single-line 26px WorkLog row
                    let (r, resp) =
                        ui.allocate_exact_size(Vec2::new(inner_w, 26.0), Sense::click());
                    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                    let active = resp.hovered() || resp.has_focus();
                    if active {
                        ui.painter().rect_filled(
                            r,
                            CornerRadius::same(theme().r_ctrl),
                            theme().hover_side,
                        );
                    }
                    let icon_col = if fail_tag.is_some() {
                        theme().red
                    } else if active || is_cmd_open {
                        theme().soft
                    } else {
                        theme().muted
                    };
                    stroke_icon(
                        ui.painter(),
                        egui::pos2(r.min.x + 11.0, r.center().y),
                        14.0,
                        ico,
                        icon_col,
                    );
                    let verb_w = measure_text_w(ui, verb, fm(T_MICRO));
                    ui.painter().text(
                        egui::pos2(r.min.x + 25.0, r.center().y),
                        Align2::LEFT_CENTER,
                        verb,
                        fm(T_MICRO),
                        if active || is_cmd_open {
                            theme().ink
                        } else {
                            theme().soft
                        },
                    );
                    // Right status / expand chevron reserve
                    let right_meta = fail_tag.as_deref().map(|tag| (tag, theme().red));
                    let meta_str = if right_meta.is_none() && !is_cmd_open && out_lines > 0 {
                        Some(format!(
                            "{out_lines} line{}",
                            if out_lines == 1 { "" } else { "s" }
                        ))
                    } else {
                        None
                    };
                    let meta_w = if let Some((tag, _)) = right_meta {
                        measure_text_w(ui, tag, f(T_CAPTION)) + 8.0
                    } else if let Some(ref ms) = meta_str {
                        measure_text_w(ui, ms, f(T_CAPTION)) + 8.0
                    } else {
                        0.0
                    };
                    let chev_reserve = 24.0;
                    let sum_x = r.min.x + 25.0 + verb_w + 7.0;
                    let sum_max = (r.max.x - chev_reserve - meta_w - sum_x).max(24.0);
                    if !summary.is_empty() && sum_max >= 24.0 {
                        ui.painter().text(
                            egui::pos2(sum_x, r.center().y),
                            Align2::LEFT_CENTER,
                            ellipsize(ui.ctx(), &summary, f(T_CAPTION), sum_max),
                            f(T_CAPTION),
                            if active { theme().soft } else { theme().muted },
                        );
                    }
                    if let Some((tag, col)) = right_meta {
                        ui.painter().text(
                            egui::pos2(r.max.x - chev_reserve, r.center().y),
                            Align2::RIGHT_CENTER,
                            tag,
                            f(T_CAPTION),
                            col,
                        );
                    } else if let Some(ref ms) = meta_str {
                        ui.painter().text(
                            egui::pos2(r.max.x - chev_reserve, r.center().y),
                            Align2::RIGHT_CENTER,
                            ms,
                            f(T_CAPTION),
                            theme().faint,
                        );
                    }
                    stroke_icon(
                        ui.painter(),
                        egui::pos2(r.max.x - 11.0, r.center().y),
                        13.0,
                        if is_cmd_open {
                            Ico::ChevDown
                        } else {
                            Ico::ChevRight
                        },
                        if active { theme().soft } else { theme().faint },
                    );
                    if resp.has_focus() {
                        focus_ring(ui, r, theme().r_ctrl);
                    }
                    if resp.clicked() {
                        row_toggled = true;
                        if is_cmd_open {
                            open_thoughts.remove(&cmd_key);
                        } else {
                            open_thoughts.insert(cmd_key);
                        }
                    }
                    if is_cmd_open {
                        ui.add_space(4.0);
                        let card_w = (inner_w - 2.0).max(100.0);
                        let text_w = (card_w - 20.0).max(80.0);
                        Frame::new()
                            .fill(theme().code_bg)
                            .corner_radius(CornerRadius::same(theme().r_ctrl))
                            .inner_margin(Margin::symmetric(10, 8))
                            .show(ui, |ui| {
                                ui.set_width(text_w);
                                ui.set_max_width(text_w);
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(format!("$ {cmd}"))
                                            .font(mono(T_MONO_MICRO))
                                            .color(theme().soft),
                                    )
                                    .selectable(true)
                                    .wrap(),
                                );
                                if let Some(ref shown) = shown_out {
                                    ui.add_space(6.0);
                                    let (sep, _) = ui.allocate_exact_size(
                                        Vec2::new(text_w, 1.0),
                                        Sense::hover(),
                                    );
                                    ui.painter().rect_filled(
                                        sep,
                                        CornerRadius::ZERO,
                                        with_alpha(theme().code_border, 190),
                                    );
                                    ui.add_space(6.0);
                                    let draw_out = |ui: &mut egui::Ui, w: f32| {
                                        ui.set_width(w);
                                        ui.set_max_width(w);
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(shown)
                                                    .font(mono(T_MONO_MICRO))
                                                    .color(if fail_tag.is_some() {
                                                        theme().red
                                                    } else {
                                                        theme().muted
                                                    }),
                                            )
                                            .selectable(true)
                                            .wrap(),
                                        );
                                    };
                                    let need_scroll =
                                        shown.lines().count() > 14 || shown.len() > 1200;
                                    if need_scroll {
                                        egui::ScrollArea::vertical()
                                            .id_salt(("wg-cmd-out", idx, i))
                                            .max_height(240.0)
                                            .auto_shrink([false, true])
                                            .scroll_bar_visibility(
                                                egui::containers::scroll_area::ScrollBarVisibility::VisibleWhenNeeded,
                                            )
                                            .show(ui, |ui| draw_out(ui, (text_w - 8.0).max(100.0)));
                                    } else {
                                        draw_out(ui, text_w);
                                    }
                                }
                            });
                        ui.add_space(4.0);
                    }
                    row_toggled
                })
                .inner;
            toggled |= cmd_toggled;
            ui.add_space(2.0);
            i += if out_opt.is_some() { 2 } else { 1 };
        } else if let Some(out) = l.strip_prefix("> ") {
            Frame::new()
                .inner_margin(Margin {
                    left: 20,
                    right: 0,
                    top: 0,
                    bottom: 0,
                })
                .show(ui, |ui| {
                    ui.set_width(inner_w);
                    ui.set_max_width(inner_w);
                    ui.add(
                        egui::Label::new(
                            RichText::new(truncate(out, 600))
                                .font(mono(T_MONO_MICRO))
                                .color(theme().muted),
                        )
                        .selectable(true)
                        .wrap(),
                    );
                });
            i += 1;
        } else {
            i += 1;
        }
    }
    ui.add_space(4.0);
    toggled
}

pub(crate) fn render_thought_chip(
    ui: &mut egui::Ui,
    rest: &str,
    key: ThoughtKey,
    open_thoughts: &mut HashSet<ThoughtKey>,
) -> bool {
    let open = open_thoughts.contains(&key);
    ui.add_space(4.0);
    let row_w = ui.available_width().max(120.0);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(row_w, 28.0), Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let active = resp.hovered() || resp.has_focus();
    if active {
        ui.painter().rect_filled(
            rect,
            CornerRadius::same(theme().r_ctrl),
            theme().hover_side,
        );
    }
    stroke_icon(
        ui.painter(),
        egui::pos2(rect.min.x + 8.0, rect.center().y),
        15.0,
        if open { Ico::ChevDown } else { Ico::ChevRight },
        if active { theme().soft } else { theme().faint },
    );
    let fg = if active { theme().ink } else { theme().muted };
    ui.painter().text(
        egui::pos2(rect.min.x + 22.0, rect.center().y),
        Align2::LEFT_CENTER,
        "Thought",
        f(T_SMALL),
        fg,
    );
    if !open {
        let label_w = measure_text_w(ui, "Thought", f(T_SMALL));
        let px = rect.min.x + 22.0 + label_w + 8.0;
        let pw = (rect.max.x - px - 10.0).max(20.0);
        let preview = collapse_ws(rest);
        if !preview.is_empty() {
            ui.painter().text(
                egui::pos2(px, rect.center().y),
                Align2::LEFT_CENTER,
                ellipsize(ui.ctx(), &preview, f(T_SMALL), pw),
                f(T_SMALL),
                theme().faint,
            );
        }
    }
    if resp.has_focus() {
        focus_ring(ui, rect, theme().r_ctrl);
    }
    let mut toggled = false;
    if resp.clicked() {
        toggled = true;
        if open {
            open_thoughts.remove(&key);
        } else {
            open_thoughts.insert(key);
        }
    }
    if open {
        let inner_w = (row_w - 22.0).max(120.0);
        let shown = truncate(rest, 3000);
        let hr = Frame::new()
            .inner_margin(Margin {
                left: 22,
                right: 0,
                top: 2,
                bottom: 2,
            })
            .show(ui, |ui| {
                ui.set_width(inner_w);
                ui.set_max_width(inner_w);
                ui.add(
                    egui::Label::new(
                        RichText::new(shown)
                            .font(f(T_SMALL))
                            .color(theme().muted),
                    )
                    .selectable(true)
                    .wrap(),
                );
            });
        ui.painter().rect_filled(
            egui::Rect::from_min_max(
                egui::pos2(rect.min.x + 8.0, hr.response.rect.min.y),
                egui::pos2(rect.min.x + 10.0, hr.response.rect.max.y),
            ),
            CornerRadius::same(1),
            theme().guide_line,
        );
    }
    ui.add_space(4.0);
    toggled
}
