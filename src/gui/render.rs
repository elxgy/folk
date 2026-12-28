// Transcript rendering: selectable shrink-to-fit bubbles, selectable syntax code fences,
// clickable markdown links, tool groups, thoughts, error cards, and regenerate/copy controls.
use super::theme::*;
use eframe::egui::text::{LayoutJob, TextFormat};
use eframe::egui::{self, Align, Align2, Color32, CornerRadius, Frame, Margin, RichText, Sense, Stroke, Vec2};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum SegKind {
    Plain,
    Code,
    Bold,
    Link(String),
    Italic,
    Strike,
    BoldItalic,
}

#[derive(Default)]
pub(crate) struct MessageActions {
    pub(crate) retry: bool,
    pub(crate) open_settings: bool,
    pub(crate) regenerate: bool,
    pub(crate) quote: Option<String>,
    pub(crate) branch_at_final: Option<usize>,
    pub(crate) open_image: Option<(std::path::PathBuf, String)>,
}

pub(crate) fn render_message(
    ui: &mut egui::Ui,
    line: &str,
    col_w: f32,
    idx: usize,
    final_ordinal: Option<usize>,
    is_last_final: bool,
    can_regen: bool,
    is_find_active: bool,
    open_thoughts: &mut HashSet<usize>,
    first_you: &mut bool,
    actions: &mut MessageActions,
    thumb_lookup: &mut dyn FnMut(&str) -> Option<(std::path::PathBuf, egui::TextureId, [usize; 2])>,
) -> bool {
    if let Some(rest) = line.strip_prefix("You: ") {
        let first = *first_you;
        *first_you = false;
        render_you(ui, rest, first, col_w, is_find_active, thumb_lookup, actions);
        return false;
    }
    if let Some(rest) = line.strip_prefix("@steer ") {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
            Frame::new()
                .fill(theme().sel_side)
                .corner_radius(CornerRadius::same(theme().r_chip))
                .inner_margin(Margin::symmetric(6, 2))
                .show(ui, |ui| {
                    ui.label(RichText::new("Steered").font(fm(T_CAPTION)).color(theme().soft));
                });
            ui.add(
                egui::Label::new(RichText::new(rest).font(f(T_SMALL)).color(theme().soft))
                    .selectable(true)
                    .wrap(),
            );
        });
        ui.add_space(4.0);
        return false;
    }
    if let Some(rest) = line.strip_prefix("@oracle ") {
        render_oracle_entry(ui, rest, col_w);
        return false;
    }
    if let Some(rest) = line.strip_prefix("@subagent ") {
        return render_subagent_entry(ui, rest, idx, col_w, open_thoughts);
    }
    if let Some(rest) = line.strip_prefix("@loop ") {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
            let (ir, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
            stroke_icon(ui.painter(), ir.center(), 15.0, Ico::Refresh, theme().link);
            ui.add(
                egui::Label::new(
                    RichText::new(rest)
                        .font(mono(T_MONO_CAPTION))
                        .color(theme().muted),
                )
                .selectable(true)
                .wrap(),
            );
        });
        ui.add_space(4.0);
        return false;
    }
    if let Some(rest) = line.strip_prefix("thinking: ") {
        return render_thought_chip(ui, rest, idx, open_thoughts);
    }
    if let Some(rest) = line.strip_prefix("--- final ---\n") {
        let (regen, quote, branch) = render_final(ui, idx, rest, col_w, is_last_final && can_regen);
        if regen {
            actions.regenerate = true;
        }
        if quote {
            actions.quote = Some(rest.to_string());
        }
        if branch {
            actions.branch_at_final = final_ordinal;
        }
        return false;
    }
    if line.starts_with("@turn ") {
        render_turn_summary(ui, line);
        return false;
    }
    if line.starts_with("[compacted:") {
        render_compacted(ui, line);
        return false;
    }
    if let Some(rest) = line.strip_prefix("@note ") {
        ui.add_space(8.0);
        ui.label(RichText::new(rest).font(f(T_MICRO)).color(theme().faint));
        ui.add_space(6.0);
        return false;
    }
    if let Some(rest) = line.strip_prefix("ERROR: ") {
        let (r, s) = render_error(ui, rest, col_w, false);
        actions.retry |= r;
        actions.open_settings |= s;
        return false;
    }
    ui.add_space(4.0);
    render_prose_paragraph(ui, line, col_w, 0.0);
    false
}

// Shrink-to-fit, right-aligned raised bubble (selectable text, T3 --message-surface).
pub(crate) fn render_you(
    ui: &mut egui::Ui,
    rest: &str,
    first: bool,
    col_w: f32,
    is_find_active: bool,
    thumb_lookup: &mut dyn FnMut(&str) -> Option<(std::path::PathBuf, egui::TextureId, [usize; 2])>,
    actions: &mut MessageActions,
) {
    // Parse optional leading `[IMG foo.png] [FILE bar.rs]` attachment header tags.
    let (badges, body_text): (Vec<(String, String)>, &str) = {
        let (first_line, tail) = rest.split_once('\n').unwrap_or((rest, ""));
        if first_line.starts_with('[') && first_line.ends_with(']') {
            let mut parsed = Vec::new();
            let mut scan = first_line;
            let mut ok = true;
            while !scan.is_empty() {
                scan = scan.trim_start();
                if let Some(after) = scan.strip_prefix('[') {
                    if let Some(end) = after.find(']') {
                        let inner = &after[..end];
                        if let Some((k, name)) = inner.split_once(' ') {
                            if matches!(k, "IMG" | "PDF" | "DOC" | "FILE") && !name.is_empty() {
                                parsed.push((k.to_string(), name.to_string()));
                                scan = &after[end + 1..];
                                continue;
                            }
                        }
                    }
                }
                ok = false;
                break;
            }
            if ok && !parsed.is_empty() {
                (parsed, if tail.is_empty() { "" } else { tail })
            } else {
                (Vec::new(), rest)
            }
        } else {
            (Vec::new(), rest)
        }
    };

    ui.add_space(if first { 4.0 } else { 24.0 });
    let max_w = (col_w * 0.80 - 28.0).max(160.0);
    let font = f(T_PROSE);
    let text_w = if body_text.is_empty() {
        0.0
    } else {
        ui.ctx()
            .fonts_mut(|fv| fv.layout(body_text.to_string(), font.clone(), theme().ink, max_w))
            .size()
            .x
            .ceil()
    };
    let badge_w: f32 = if badges.is_empty() {
        0.0
    } else {
        badges
            .iter()
            .map(|(k, n)| {
                let s = format!("{k} {n}");
                measure_text_w(ui, &s, mono(T_MONO_CAPTION)) + 24.0
            })
            .sum::<f32>()
            .min(max_w)
    };
    let inner_w = text_w.max(badge_w).min(max_w).max(20.0);
    let stroke = if is_find_active {
        Stroke::new(1.5, theme().find_active)
    } else {
        Stroke::NONE
    };
    ui.with_layout(egui::Layout::right_to_left(Align::TOP), |ui| {
        Frame::new()
            .fill(theme().message)
            .stroke(stroke)
            .corner_radius(CornerRadius::same(theme().r_modal))
            .inner_margin(Margin::symmetric(14, 9))
            .show(ui, |ui| {
                ui.set_width(inner_w);
                ui.with_layout(egui::Layout::top_down(Align::LEFT), |ui| {
                    if !badges.is_empty() {
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = Vec2::new(6.0, 4.0);
                            for (k, name) in &badges {
                                Frame::new()
                                    .fill(theme().raised)
                                    .corner_radius(CornerRadius::same(theme().r_chip))
                                    .inner_margin(Margin::symmetric(6, 2))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing = Vec2::new(4.0, 0.0);
                                            ui.label(
                                                RichText::new(k)
                                                    .font(mono(T_CAPTION))
                                                    .color(if k == "IMG" {
                                                        theme().link_prose
                                                    } else {
                                                        theme().badge_accent
                                                    }),
                                            );
                                            ui.label(
                                                RichText::new(name)
                                                    .font(mono(T_MONO_CAPTION))
                                                    .color(theme().soft),
                                            );
                                        });
                                    });
                            }
                        });
                        // Render compact inline PNG thumbnails below badges (click opens lightbox).
                        let thumbs: Vec<(String, std::path::PathBuf, egui::TextureId, [usize; 2])> = badges
                            .iter()
                            .filter(|(k, _)| k == "IMG")
                            .filter_map(|(_, name)| {
                                thumb_lookup(name).map(|(p, tid, sz)| (name.clone(), p, tid, sz))
                            })
                            .collect();
                        if !thumbs.is_empty() {
                            ui.add_space(6.0);
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = Vec2::new(8.0, 6.0);
                                for (name, path, tid, [tw, th]) in thumbs {
                                    let aspect = if th > 0 { tw as f32 / th as f32 } else { 1.0 };
                                    let max_w = 180.0_f32.min(max_w);
                                    let max_h = 120.0_f32;
                                    let (dw, dh) = if aspect >= max_w / max_h {
                                        (max_w, (max_w / aspect).max(24.0))
                                    } else {
                                        ((max_h * aspect).max(24.0), max_h)
                                    };
                                    let (tr, tresp) = ui.allocate_exact_size(
                                        Vec2::new(dw, dh),
                                        Sense::click(),
                                    );
                                    let tresp = tresp
                                        .on_hover_text(format!("View {name}"))
                                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                                    egui::Image::from_texture((tid, Vec2::new(dw, dh)))
                                        .corner_radius(CornerRadius::same(theme().r_ctrl))
                                        .paint_at(ui, tr);
                                    if tresp.hovered() {
                                        ui.painter().rect_filled(
                                            tr,
                                            CornerRadius::same(theme().r_ctrl),
                                            theme().hover_tint,
                                        );
                                    }
                                    if tresp.clicked() {
                                        actions.open_image = Some((path, name));
                                    }
                                }
                            });
                        }
                        if !body_text.is_empty() {
                            ui.add_space(6.0);
                        }
                    }
                    if !body_text.is_empty() {
                        ui.add(
                            egui::Label::new(RichText::new(body_text).font(font).color(theme().ink))
                                .selectable(true)
                                .wrap(),
                        );
                    }
                });
            });
    });
    ui.add_space(16.0);
}

pub(crate) fn render_oracle_entry(ui: &mut egui::Ui, rest: &str, col_w: f32) {
    let (hdr, body) = match rest.split_once('\n') {
        Some((h, b)) => (h, b),
        None => (rest, ""),
    };
    ui.add_space(6.0);
    Frame::new()
        .fill(theme().raised)
        .corner_radius(CornerRadius::same(theme().r_ctrl))
        .inner_margin(Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.set_width((col_w - 26.0).max(160.0));
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
                let (ir, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                stroke_icon(ui.painter(), ir.center(), 15.0, Ico::ArrowUpRight, theme().muted);
                ui.label(RichText::new("Oracle").font(fm(T_MICRO)).color(theme().soft));
                ui.label(RichText::new(hdr).font(mono(T_MONO_CAPTION)).color(theme().faint));
            });
            if !body.trim().is_empty() {
                ui.add_space(4.0);
                ui.add(
                    egui::Label::new(RichText::new(body.trim()).font(f(T_SMALL)).color(theme().soft))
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
    open_items: &mut HashSet<usize>,
) -> bool {
    let (hdr, body) = match rest.split_once('\n') {
        Some((h, b)) => (h.trim(), b),
        None => (rest.trim(), ""),
    };
    let sections = parse_subagent_sections(hdr, body);
    let mut toggled = false;
    ui.add_space(4.0);
    let card_w = (col_w - 2.0).max(160.0);
    Frame::new()
        .fill(theme().raised)
        .stroke(Stroke::new(1.0, theme().hair))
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
                egui::pos2(hrect.min.x + 8.0, hrect.center().y),
                15.0,
                Ico::GitBranch,
                theme().muted,
            );
            ui.painter().text(
                egui::pos2(hrect.min.x + 22.0, hrect.center().y),
                Align2::LEFT_CENTER,
                &title,
                fm(T_MICRO),
                theme().soft,
            );
            if !task_hint.is_empty() {
                let tw = measure_text_w(ui, &title, fm(T_MICRO));
                let hx = hrect.min.x + 22.0 + tw + 8.0;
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
                let key = idx.wrapping_mul(4096).wrapping_add(si + 1);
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
                    egui::pos2(r.min.x + 20.0, r.center().y),
                    Align2::LEFT_CENTER,
                    ellipsize(ui.ctx(), role, fm(T_SMALL), role_w + 4.0),
                    fm(T_SMALL),
                    theme().ink,
                );
                let px = r.min.x + 20.0 + role_w + 10.0;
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
                    if is_open { Ico::ChevDown } else { Ico::ChevRight },
                    theme().faint,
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
                            left: 20,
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

/// Collapsed quiet work group combining contiguous thoughts, commands, tool outputs,
/// subagent runs, and oracle consultations between user/final prose turns.
pub(crate) fn render_work_group(
    ui: &mut egui::Ui,
    group: &[String],
    idx: usize,
    expanded: &mut HashSet<usize>,
    auto_expanded: &mut HashSet<usize>,
    open_thoughts: &mut HashSet<usize>,
) -> bool {
    if group.len() == 1 {
        if let Some(rest) = group[0].strip_prefix("thinking: ") {
            return render_thought_chip(ui, rest, idx, open_thoughts);
        }
        if let Some(rest) = group[0].strip_prefix("@subagent ") {
            return render_subagent_entry(ui, rest, idx, ui.available_width().max(160.0), open_thoughts);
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
            for line in out.lines() {
                if let Some(code) = line.trim_start().strip_prefix("exit code: ") {
                    if code.trim() != "0" {
                        failed = Some(format!("exit {}", code.trim()));
                    }
                } else if line.starts_with("[stopped by user]")
                    || line.starts_with("[timed out")
                {
                    failed = Some("failed".to_string());
                }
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
            theme().hover_bg,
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
        if fg == theme().ink { theme().soft } else { theme().faint },
    );
    let mut parts: Vec<String> = Vec::new();
    if n_tools > 0 {
        let noun = if non_bash_tool { "tool" } else { "command" };
        parts.push(format!("{n_tools} {noun}{}", if n_tools == 1 { "" } else { "s" }));
    }
    if n_subagents > 0 {
        parts.push(format!(
            "{n_subagents} subagent{}",
            if n_subagents == 1 { "" } else { "s" }
        ));
    }
    if n_thoughts > 0 {
        parts.push(format!("{n_thoughts} thought{}", if n_thoughts == 1 { "" } else { "s" }));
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
    let inner_w = (row_w - 28.0).max(120.0);
    let mut i = 0usize;
    while i < group.len() {
        let l = &group[i];
        if let Some(thought) = l.strip_prefix("thinking: ") {
            let sub_key = idx.wrapping_mul(1024).wrapping_add(i + 1);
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
            let sub_key = idx.wrapping_mul(1024).wrapping_add(i + 1);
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
                    render_subagent_entry(ui, sub_txt, sub_key, inner_w, open_thoughts)
                })
                .inner;
            toggled |= inner_toggled;
            i += 1;
        } else if let Some(loop_note) = l.strip_prefix("@loop ") {
            Frame::new()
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
                            RichText::new(loop_note)
                                .font(mono(T_MONO_CAPTION))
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
                    left: 22,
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
            Frame::new()
                .inner_margin(Margin {
                    left: 22,
                    right: 0,
                    top: 0,
                    bottom: 0,
                })
                .show(ui, |ui| {
                    ui.set_width(inner_w);
                    ui.set_max_width(inner_w);
                    let card_w = (inner_w - 2.0).max(100.0);
                    Frame::new()
                        .fill(theme().code_bg)
                        .stroke(Stroke::new(1.0, theme().code_border))
                        .corner_radius(CornerRadius::same(theme().r_ctrl))
                        .inner_margin(Margin::ZERO)
                        .show(ui, |ui| {
                            ui.set_width(card_w);
                            ui.set_max_width(card_w);
                            ui.spacing_mut().item_spacing = Vec2::ZERO;
                            let text_w = (card_w - 20.0).max(80.0);
                            Frame::new()
                                .fill(theme().code_header)
                                .corner_radius(CornerRadius {
                                    nw: theme().r_ctrl,
                                    ne: theme().r_ctrl,
                                    sw: if out_opt.is_some() { 0 } else { theme().r_ctrl },
                                    se: if out_opt.is_some() { 0 } else { theme().r_ctrl },
                                })
                                .inner_margin(Margin::symmetric(10, 6))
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
                                });
                            if let Some(out) = out_opt {
                                let lines: Vec<&str> = out
                                    .lines()
                                    .filter(|sl| !sl.trim_start().starts_with("exit code:"))
                                    .collect();
                                let cap = 24;
                                let mut shown =
                                    lines.iter().take(cap).copied().collect::<Vec<_>>().join("\n");
                                if lines.len() > cap {
                                    shown.push_str(&format!("\n… {} more lines", lines.len() - cap));
                                }
                                let shown = truncate(&shown, 3000);
                                if !shown.is_empty() {
                                    let (sep, _) =
                                        ui.allocate_exact_size(Vec2::new(card_w, 1.0), Sense::hover());
                                    ui.painter().rect_filled(sep, CornerRadius::ZERO, theme().hair);
                                    Frame::new().inner_margin(Margin::symmetric(10, 6)).show(
                                        ui,
                                        |ui| {
                                            ui.set_width(text_w);
                                            ui.set_max_width(text_w);
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(shown)
                                                        .font(mono(T_MONO_MICRO))
                                                        .color(theme().muted),
                                                )
                                                .selectable(true)
                                                .wrap(),
                                            );
                                        },
                                    );
                                }
                            }
                        });
                });
            ui.add_space(6.0);
            i += if out_opt.is_some() { 2 } else { 1 };
        } else if let Some(out) = l.strip_prefix("> ") {
            Frame::new()
                .inner_margin(Margin {
                    left: 22,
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
    idx: usize,
    open_thoughts: &mut HashSet<usize>,
) -> bool {
    let open = open_thoughts.contains(&idx);
    ui.add_space(4.0);
    let row_w = ui.available_width().max(120.0);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(row_w, 28.0), Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    if resp.hovered() || resp.has_focus() {
        ui.painter().rect_filled(
            rect,
            CornerRadius::same(theme().r_ctrl),
            theme().hover_bg,
        );
    }
    stroke_icon(
        ui.painter(),
        egui::pos2(rect.min.x + 8.0, rect.center().y),
        15.0,
        if open { Ico::ChevDown } else { Ico::ChevRight },
        theme().faint,
    );
    let fg = if resp.hovered() || resp.has_focus() {
        theme().ink
    } else {
        theme().muted
    };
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
            open_thoughts.remove(&idx);
        } else {
            open_thoughts.insert(idx);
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
                    egui::Label::new(RichText::new(shown).font(f(T_SMALL)).color(theme().muted))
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

fn markdown_stream(ui: &mut egui::Ui, rest: &str, col_w: f32) {
    let mut in_code = false;
    let mut code = String::new();
    let mut cur_lang = String::new();
    let mut para: Vec<String> = Vec::new();
    let flush = |ui: &mut egui::Ui, para: &Vec<String>| {
        if !para.is_empty() {
            render_blocks(ui, para, col_w, 1.0);
        }
    };
    for l in rest.lines() {
        if l.trim_start().starts_with("```") {
            flush(ui, &para);
            para.clear();
            if in_code {
                let body = code.trim_end().to_string();
                render_code_fence(ui, col_w, &body, &cur_lang);
                in_code = false;
                code.clear();
            } else {
                in_code = true;
                cur_lang = l
                    .trim_start()
                    .trim_start_matches("```")
                    .trim()
                    .to_string();
            }
            continue;
        }
        if in_code {
            code.push_str(l);
            code.push('\n');
        } else if l.trim().is_empty() {
            flush(ui, &para);
            para.clear();
        } else {
            para.push(l.to_string());
        }
    }
    if in_code {
        let body = code.trim_end().to_string();
        if !body.is_empty() {
            render_code_fence(ui, col_w, &body, &cur_lang);
        }
    }
    flush(ui, &para);
}

fn hash_str(salt: &str, body: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    salt.hash(&mut h);
    body.hash(&mut h);
    h.finish()
}

pub(crate) fn render_live_markdown(ui: &mut egui::Ui, rest: &str, col_w: f32) {
    ui.add_space(4.0);
    markdown_stream(ui, rest, col_w);
    let t = ui.input(|i| i.time);
    let alpha = ((0.55 + 0.45 * (t * 5.2).sin()).clamp(0.15, 1.0) * 255.0).round() as u8;
    let (cr, _) = ui.allocate_exact_size(Vec2::new(10.0, 14.0), Sense::hover());
    ui.painter().rect_filled(
        egui::Rect::from_min_size(egui::pos2(cr.min.x, cr.min.y + 1.0), Vec2::new(3.0, 12.0)),
        CornerRadius::same(1),
        with_alpha(theme().link, alpha),
    );
    ui.ctx()
        .request_repaint_after(std::time::Duration::from_millis(16));
    ui.add_space(4.0);
}

pub(crate) fn render_final(
    ui: &mut egui::Ui,
    idx: usize,
    rest: &str,
    col_w: f32,
    show_regen: bool,
) -> (bool, bool, bool) {
    let mut regen = false;
    let mut quote = false;
    let mut branch = false;
    let idle_col = if show_regen { theme().muted } else { theme().faint };
    ui.add_space(8.0);
    markdown_stream(ui, rest, col_w);
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(4.0, 0.0);
        if copy_icon_button(ui, idx, idle_col, "Copy answer as markdown") {
            ui.ctx().copy_text(rest.to_string());
        }
        if meta_icon_button(ui, idx, Ico::GitFork, idle_col, "Fork thread from this answer") {
            branch = true;
        }
        if meta_icon_button(ui, idx, Ico::Reply, idle_col, "Quote reply into composer") {
            quote = true;
        }
        if show_regen && meta_icon_button(ui, idx, Ico::Refresh, idle_col, "Regenerate last answer") {
            regen = true;
        }
    });
    ui.add_space(6.0);
    (regen, quote, branch)
}

fn meta_icon_button(ui: &mut egui::Ui, idx: usize, icon: Ico, idle_col: Color32, tip: &str) -> bool {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(30.0), Sense::click());
    let active = resp.hovered() || resp.has_focus();
    if active {
        ui.painter().rect(
            rect,
            CornerRadius::same(theme().r_ctrl),
            theme().hover_side,
            Stroke::NONE,
            egui::StrokeKind::Inside,
        );
    }
    stroke_icon(
        ui.painter(),
        rect.center(),
        16.0,
        icon,
        if active { theme().ink } else { idle_col },
    );
    let _ = idx;
    let resp = resp
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(tip);
    if resp.has_focus() {
        focus_ring(ui, rect, theme().r_ctrl);
    }
    resp.clicked()
}

fn copy_icon_button(ui: &mut egui::Ui, idx: usize, idle_col: Color32, tip: &str) -> bool {
    let now = std::time::Instant::now();
    let id = ui.make_persistent_id(("copy-ico", idx, tip));
    let copied_at = ui.data(|d| d.get_temp::<std::time::Instant>(id));
    let showing_copied = copied_at
        .map(|t| now.saturating_duration_since(t) < std::time::Duration::from_millis(1500))
        .unwrap_or(false);
    if let Some(t) = copied_at {
        if showing_copied {
            let rem = std::time::Duration::from_millis(1500)
                .saturating_sub(now.saturating_duration_since(t));
            ui.ctx()
                .request_repaint_after(rem + std::time::Duration::from_millis(30));
        }
    }
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(30.0), Sense::click());
    let active = resp.hovered() || resp.has_focus();
    if active {
        ui.painter().rect(
            rect,
            CornerRadius::same(theme().r_ctrl),
            theme().hover_side,
            Stroke::NONE,
            egui::StrokeKind::Inside,
        );
    }
    let col = if showing_copied {
        theme().ok
    } else if active {
        theme().ink
    } else {
        idle_col
    };
    stroke_icon(
        ui.painter(),
        rect.center(),
        16.0,
        if showing_copied { Ico::Check } else { Ico::Copy },
        col,
    );
    let resp = resp
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(if showing_copied { "Copied" } else { tip });
    if resp.has_focus() {
        focus_ring(ui, rect, theme().r_ctrl);
    }
    if resp.clicked() {
        ui.data_mut(|d| d.insert_temp(id, std::time::Instant::now()));
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(1550));
        return true;
    }
    false
}

fn copy_button(ui: &mut egui::Ui, id_salt: u64, tip: &str) -> bool {
    let now = std::time::Instant::now();
    let id = ui.make_persistent_id(("copy-btn", id_salt, tip));
    let copied_at = ui.data(|d| d.get_temp::<std::time::Instant>(id));
    let showing_copied = copied_at
        .map(|t| now.saturating_duration_since(t) < std::time::Duration::from_millis(1500))
        .unwrap_or(false);
    if let Some(t) = copied_at {
        if showing_copied {
            let rem = std::time::Duration::from_millis(1500)
                .saturating_sub(now.saturating_duration_since(t));
            ui.ctx()
                .request_repaint_after(rem + std::time::Duration::from_millis(30));
        }
    }
    let font = f(T_MICRO);
    let tw_max = measure_text_w(ui, "Copy", font.clone())
        .max(measure_text_w(ui, "Copied", font.clone()));
    let bw = 28.0 + tw_max + 14.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(bw, 28.0), Sense::click());
    let active = resp.hovered() || resp.has_focus();
    if active {
        ui.painter().rect(
            rect,
            CornerRadius::same(theme().r_ctrl),
            theme().hover_bg,
            Stroke::NONE,
            egui::StrokeKind::Inside,
        );
    }
    let icon_col = if showing_copied {
        theme().ok
    } else if active {
        theme().ink
    } else {
        theme().muted
    };
    let text_col = if showing_copied {
        theme().soft
    } else if active {
        theme().ink
    } else {
        theme().muted
    };
    stroke_icon(
        ui.painter(),
        egui::pos2(rect.min.x + 13.0, rect.center().y),
        16.0,
        if showing_copied { Ico::Check } else { Ico::Copy },
        icon_col,
    );
    ui.painter().text(
        egui::pos2(rect.min.x + 28.0, rect.center().y),
        Align2::LEFT_CENTER,
        if showing_copied { "Copied" } else { "Copy" },
        font,
        text_col,
    );
    let resp = resp
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(tip);
    if resp.has_focus() {
        focus_ring(ui, rect, theme().r_ctrl);
    }
    if resp.clicked() {
        ui.data_mut(|d| d.insert_temp(id, std::time::Instant::now()));
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(1550));
        return true;
    }
    false
}

// Selectable syntax-highlighted code fence rendered via a single LayoutJob.
pub(crate) fn render_code_fence(ui: &mut egui::Ui, col_w: f32, body: &str, lang: &str) {
    ui.add_space(8.0);
    let content_w = (col_w - 2.0).max(80.0);
    let inner_w = (content_w - 32.0).max(20.0);
    let t = theme();
    let salt = hash_str(lang, body);
    Frame::new()
        .fill(t.code_bg)
        .corner_radius(CornerRadius::same(t.r_card))
        .stroke(Stroke::new(1.0, t.code_border))
        .show(ui, |ui| {
            ui.set_max_width(col_w);
            ui.set_width(content_w);
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            Frame::new()
                .fill(t.code_header)
                .corner_radius(CornerRadius {
                    nw: t.r_card.saturating_sub(1),
                    ne: t.r_card.saturating_sub(1),
                    sw: 0,
                    se: 0,
                })
                .inner_margin(Margin::ZERO)
                .show(ui, |ui| {
                    ui.allocate_ui_with_layout(
                        Vec2::new(content_w, 34.0),
                        egui::Layout::left_to_right(Align::Center),
                        |ui| {
                            ui.spacing_mut().item_spacing = Vec2::ZERO;
                            ui.add_space(14.0);
                            let label = if lang.is_empty() { "text" } else { lang };
                            ui.label(RichText::new(label).font(mono(T_MICRO)).color(t.muted));
                            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                                ui.add_space(8.0);
                                if copy_button(ui, salt, "Copy code") {
                                    ui.ctx().copy_text(body.to_string());
                                }
                            });
                        },
                    );
                });
            let (sep, _) = ui.allocate_exact_size(Vec2::new(content_w, 1.0), Sense::hover());
            ui.painter().rect_filled(sep, CornerRadius::ZERO, t.hair);
            ui.add_space(10.0);
            let mut job = LayoutJob::default();
            job.wrap.max_width = inner_w;
            let row_h = ui.ctx().fonts_mut(|fv| fv.row_height(&mono(T_MONO)));
            let line_h = Some(row_h * 1.12);
            let lines: Vec<&str> = body.lines().collect();
            for (li, l) in lines.iter().enumerate() {
                if li > 0 {
                    job.append(
                        "\n",
                        0.0,
                        TextFormat {
                            font_id: mono(T_MONO),
                            color: t.soft,
                            line_height: line_h,
                            ..Default::default()
                        },
                    );
                }
                for (seg, tok) in hl_segments(l, lang) {
                    job.append(
                        &seg,
                        0.0,
                        TextFormat {
                            font_id: mono(T_MONO),
                            color: tok.color(t),
                            line_height: line_h,
                            ..Default::default()
                        },
                    );
                }
            }
            ui.horizontal(|ui| {
                ui.add_space(16.0);
                ui.add(egui::Label::new(job).selectable(true).wrap());
                ui.add_space(16.0);
            });
            ui.add_space(12.0);
        });
    ui.add_space(8.0);
}

pub(crate) fn render_turn_summary(ui: &mut egui::Ui, line: &str) {
    ui.add_space(10.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(4.0, 0.0);
        let rest = &line[6..];
        let (count, tail) = rest.split_once(' ').unwrap_or((rest, ""));
        ui.label(RichText::new(count).font(f(T_MICRO)).color(theme().muted));
        ui.label(RichText::new(tail).font(f(T_MICRO)).color(theme().faint));
    });
    ui.add_space(4.0);
}

pub(crate) fn render_compacted(ui: &mut egui::Ui, line: &str) {
    let detail = line
        .strip_prefix("[compacted:")
        .and_then(|s| s.strip_suffix(']'))
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let text = match detail {
        Some(d) => format!("Context compacted · {d}"),
        None => line.to_string(),
    };
    ui.add_space(12.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
        let (ir, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
        stroke_icon(ui.painter(), ir.center(), 15.0, Ico::Refresh, theme().faint);
        ui.label(RichText::new(text).font(f(T_MICRO)).color(theme().muted));
    });
    ui.add_space(12.0);
}

pub(crate) fn render_error(
    ui: &mut egui::Ui,
    rest: &str,
    col_w: f32,
    can_retry: bool,
) -> (bool, bool) {
    let low = rest.to_lowercase();
    let (headline, hint) = if low.contains("max_tokens") {
        (
            "Response truncated",
            "The model hit Max tokens before finishing — raise Max tokens in Settings.",
        )
    } else if low.contains("empty reply") || low.contains("no sse events") {
        (
            "Empty reply",
            "The model returned no text. Try again or adjust Reasoning / Max tokens in Settings.",
        )
    } else if low.contains("max turns") {
        ("Turn limit reached", "Raise Max turns in Settings to continue.")
    } else if low.contains("connect ")
        || low.contains("request failed")
        || low.contains("http ")
        || low.contains("unreachable")
    {
        (
            "Model server unreachable",
            "Check the Base URL in Settings and that the local server is running.",
        )
    } else {
        (
            "Request failed",
            "Check the details above; if it repeats, review Settings.",
        )
    };
    ui.add_space(10.0);
    let mut retry = false;
    let mut open_settings = false;
    let err_salt = hash_str("err-copy", rest);
    let copied_id = ui.make_persistent_id(("err-copied", err_salt));
    let fr = Frame::new()
        .fill(theme().err_bg)
        .corner_radius(CornerRadius::same(theme().r_card))
        .stroke(Stroke::new(
            1.0,
            theme().err_border,
        ))
        .inner_margin(Margin::symmetric(14, 12))
        .show(ui, |ui| {
            ui.set_width((col_w - 30.0).max(200.0));
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
                let (dot, _) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
                ui.painter().circle_filled(dot.center(), 4.0, theme().red);
                ui.label(RichText::new(headline).font(fb(T_UI)).color(theme().ink));
            });
            if !rest.trim().is_empty() {
                ui.add_space(4.0);
                ui.add(
                    egui::Label::new(RichText::new(rest).font(f(T_SMALL)).color(theme().muted))
                        .selectable(true)
                        .wrap(),
                );
            }
            ui.add_space(4.0);
            ui.label(RichText::new(hint).font(f(T_SMALL)).color(theme().soft));
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
                let now = std::time::Instant::now();
                let copied_at = ui.data(|d| d.get_temp::<std::time::Instant>(copied_id));
                let showing_copied = copied_at
                    .map(|t| now.saturating_duration_since(t) < std::time::Duration::from_millis(1500))
                    .unwrap_or(false);
                if let Some(t) = copied_at {
                    if showing_copied {
                        let rem = std::time::Duration::from_millis(1500)
                            .saturating_sub(now.saturating_duration_since(t));
                        ui.ctx()
                            .request_repaint_after(rem + std::time::Duration::from_millis(30));
                    }
                }
                let draw_btn = |ui: &mut egui::Ui, label: &str, primary: bool, ok_icon: bool| -> bool {
                    let icon_w = if ok_icon { 18.0 } else { 0.0 };
                    let tw = measure_text_w(ui, label, fm(T_SMALL));
                    let bw = tw + icon_w + 28.0;
                    let (r, resp) = ui.allocate_exact_size(Vec2::new(bw, 34.0), Sense::click());
                    let hovered = resp.hovered() || resp.has_focus();
                    let (fill, fg) = if primary {
                        (
                            if hovered { theme().send_hover } else { theme().link },
                            theme().primary_fg,
                        )
                    } else {
                        (
                            if hovered {
                                theme().sel_side
                            } else {
                                theme().chip_subtle
                            },
                            if hovered { theme().ink } else { theme().soft },
                        )
                    };
                    ui.painter().rect_filled(
                        r,
                        CornerRadius::same(theme().r_ctrl),
                        fill,
                    );
                    if ok_icon {
                        let x0 = r.center().x - (tw + icon_w) * 0.5;
                        stroke_icon(
                            ui.painter(),
                            egui::pos2(x0 + 6.0, r.center().y),
                            15.0,
                            Ico::Check,
                            theme().ok,
                        );
                        ui.painter()
                            .text(egui::pos2(x0 + icon_w, r.center().y), Align2::LEFT_CENTER, label, fm(T_SMALL), fg);
                    } else {
                        ui.painter()
                            .text(r.center(), Align2::CENTER_CENTER, label, fm(T_SMALL), fg);
                    }
                    if resp.has_focus() {
                        if primary {
                            focus_ring_color(ui, r, theme().r_ctrl, theme().primary_fg);
                        } else {
                            focus_ring(ui, r, theme().r_ctrl);
                        }
                    }
                    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
                };
                if can_retry && draw_btn(ui, "Retry", true, false) {
                    retry = true;
                }
                if draw_btn(ui, "Open Settings", false, false) {
                    open_settings = true;
                }
                let copy_lbl = if showing_copied { "Copied" } else { "Copy details" };
                if draw_btn(ui, copy_lbl, false, showing_copied) {
                    ui.ctx().copy_text(rest.to_string());
                    ui.data_mut(|d| d.insert_temp(copied_id, std::time::Instant::now()));
                    ui.ctx()
                        .request_repaint_after(std::time::Duration::from_millis(1550));
                }
            });
        });
    let _ = fr;
    ui.add_space(8.0);
    (retry, open_settings)
}

fn is_list_item(t: &str) -> bool {
    t.starts_with("- ")
        || t.starts_with("* ")
        || (t.chars().next().map(|c| c.is_ascii_digit()).unwrap_or(false) && t.find(". ").is_some())
}

fn table_cell(raw: &str) -> (String, u8) {
    let mut out = String::new();
    let mut flags = 0u8;
    for (text, kind) in prose_segs(raw) {
        match kind {
            SegKind::Bold => flags |= 1,
            SegKind::Italic => flags |= 2,
            SegKind::BoldItalic => flags |= 3,
            _ => {}
        }
        out.push_str(&text);
    }
    (out, flags)
}

fn table_cell_font(header: bool, flags: u8) -> egui::FontId {
    let bold = flags & 1 != 0;
    let italic = flags & 2 != 0;
    let size = T_SMALL;
    if header || bold {
        if italic { fbi(size) } else { fb(size) }
    } else if italic {
        fi(size)
    } else {
        f(size)
    }
}

pub(crate) fn render_blocks(
    ui: &mut egui::Ui,
    lines: &[String],
    col_w: f32,
    heading_scale: f32,
) {
    let col_w = col_w.max(1.0);
    let mut i = 0;
    while i < lines.len() {
        let t = lines[i].trim_start();
        if t.is_empty() {
            i += 1;
            continue;
        }
        if lines[i].starts_with("    ") || lines[i].starts_with('\t') {
            let mut body: Vec<String> = Vec::new();
            while i < lines.len() {
                let raw = &lines[i];
                if let Some(stripped) = raw.strip_prefix("    ") {
                    body.push(stripped.to_string());
                } else if let Some(stripped) = raw.strip_prefix('\t') {
                    body.push(stripped.to_string());
                } else if raw.trim().is_empty() {
                    body.push(String::new());
                } else {
                    break;
                }
                i += 1;
            }
            while body.last().map(|l| l.trim().is_empty()).unwrap_or(false) {
                body.pop();
            }
            if !body.is_empty() {
                render_code_fence(ui, col_w, &body.join("\n"), "");
            }
            continue;
        }
        let hashes = t.chars().take_while(|&c| c == '#').count();
        if (1..=6).contains(&hashes) && t[hashes..].starts_with(' ') {
            let size = match hashes {
                1 => 23.0,
                2 => 20.5,
                3 => 18.5,
                4 => 17.5,
                5 => 16.5,
                _ => 16.0,
            } * heading_scale;
            let color = if hashes >= 5 { theme().muted } else { theme().ink };
            let font = if hashes <= 2 { fb(size) } else { fm(size) };
            ui.add_space(12.0 * heading_scale);
            ui.add(
                egui::Label::new(RichText::new(t[hashes..].trim()).font(font).color(color))
                    .selectable(true)
                    .wrap(),
            );
            ui.add_space(6.0 * heading_scale);
            i += 1;
            continue;
        }
        if t == "---" || t == "***" || t == "___" {
            ui.add_space(10.0);
            ui.painter().rect(
                egui::Rect::from_min_size(ui.cursor().min, Vec2::new(col_w, 1.0)),
                CornerRadius::ZERO,
                theme().hair,
                Stroke::NONE,
                egui::StrokeKind::Inside,
            );
            ui.add_space(10.0);
            i += 1;
            continue;
        }
        if t.starts_with('>') {
            let mut quote: Vec<String> = Vec::new();
            while i < lines.len() {
                let qt = lines[i].trim_start();
                if !qt.starts_with('>') {
                    break;
                }
                let body = &qt[1..];
                let body = body.strip_prefix(' ').unwrap_or(body);
                quote.push(body.to_string());
                i += 1;
            }
            let y0 = ui.cursor().min.y;
            let x0 = ui.cursor().min.x;
            let qw = (col_w - 18.0).max(120.0);
            for (n, q) in quote.iter().enumerate() {
                if n > 0 {
                    ui.add_space(3.0);
                }
                render_prose_paragraph(ui, q, qw, 14.0);
            }
            let y1 = ui.cursor().min.y;
            ui.painter().rect(
                egui::Rect::from_min_size(
                    egui::pos2(x0, y0),
                    Vec2::new(3.0, (y1 - y0).max(1.0)),
                ),
                CornerRadius::same(1),
                theme().guide_line,
                Stroke::NONE,
                egui::StrokeKind::Inside,
            );
            ui.add_space(6.0);
            continue;
        }
        if is_list_item(t) {
            let bullet = t.starts_with("- ") || t.starts_with("* ");
            ui.add_space(4.0);
            while i < lines.len() {
                let lt = lines[i].trim_start();
                let is_item = if bullet {
                    lt.starts_with("- ") || lt.starts_with("* ")
                } else {
                    lt.chars().next().map(|c| c.is_ascii_digit()).unwrap_or(false)
                        && lt.find(". ").is_some()
                };
                if !is_item {
                    break;
                }
                let indent = (lines[i].len() - lines[i].trim_start().len()) / 2;
                let mut task: Option<bool> = None;
                let (marker, text) = if bullet {
                    let body = lt[2..].to_string();
                    if let Some(t) = body.strip_prefix("[ ] ") {
                        task = Some(false);
                        (String::new(), t.to_string())
                    } else if let Some(t) =
                        body.strip_prefix("[x] ").or_else(|| body.strip_prefix("[X] "))
                    {
                        task = Some(true);
                        (String::new(), t.to_string())
                    } else {
                        (String::new(), body)
                    }
                } else {
                    let (num, rest) = lt.split_once(". ").unwrap_or(("1", lt));
                    (format!("{}.", num), rest.to_string())
                };
                let ind = 8.0 + indent as f32 * 12.0;
                let y0 = ui.cursor().min.y;
                let x0 = ui.cursor().min.x;
                let row_h = ui.ctx().fonts_mut(|fv| fv.row_height(&f(T_PROSE)));
                let cy = y0 + row_h * 0.5;
                let body_off = if let Some(checked) = task {
                    paint_checkbox(
                        ui.painter(),
                        egui::pos2(x0 + ind + 10.0, cy),
                        checked,
                        false,
                    );
                    28.0
                } else if bullet {
                    ui.painter()
                        .circle_filled(egui::pos2(x0 + ind + 7.0, cy), 2.6, theme().muted);
                    20.0
                } else {
                    ui.painter().text(
                        egui::pos2(x0 + ind + 30.0, cy),
                        Align2::RIGHT_CENTER,
                        marker.as_str(),
                        f(T_PROSE),
                        theme().muted,
                    );
                    38.0
                };
                render_prose_paragraph(ui, &text, (col_w - ind - body_off).max(120.0), ind + body_off);
                ui.add_space(3.0);
                i += 1;
            }
            ui.add_space(3.0);
            continue;
        }
        if t.starts_with('|') {
            let mut rows: Vec<Vec<String>> = Vec::new();
            let mut aligns: Vec<u8> = Vec::new();
            while i < lines.len() && lines[i].trim_start().starts_with('|') {
                let cells = split_table_row(lines[i].trim());
                let is_sep = !cells.is_empty()
                    && cells.iter().all(|c| {
                        !c.is_empty()
                            && c.contains('-')
                            && c.chars().all(|ch| ch == '-' || ch == ':' || ch == ' ')
                    });
                if is_sep {
                    if aligns.is_empty() {
                        aligns = cells
                            .iter()
                            .map(|c| {
                                let c = c.trim();
                                let l = c.starts_with(':');
                                let r = c.ends_with(':');
                                if l && r {
                                    1
                                } else if r {
                                    2
                                } else {
                                    0
                                }
                            })
                            .collect();
                    }
                } else {
                    rows.push(cells);
                }
                i += 1;
            }
            if !rows.is_empty() {
                render_table(ui, &rows, &aligns, col_w);
            }
            continue;
        }
        let mut para: Vec<String> = Vec::new();
        while i < lines.len() {
            let pt = lines[i].trim_start();
            let ph = pt.chars().take_while(|&c| c == '#').count();
            if pt.is_empty()
                || pt.starts_with('>')
                || pt.starts_with('|')
                || ((1..=6).contains(&ph) && pt[ph..].starts_with(' '))
                || pt == "---"
                || pt == "***"
                || pt == "___"
                || is_list_item(pt)
                || lines[i].starts_with("    ")
                || lines[i].starts_with('\t')
            {
                break;
            }
            para.push(lines[i].clone());
            i += 1;
        }
        if !para.is_empty() {
            ui.add_space(5.0);
            render_prose_paragraph(ui, &para.join(" "), col_w.max(120.0), 0.0);
            ui.add_space(5.0);
        }
    }
}

fn split_table_row(row: &str) -> Vec<String> {
    let s = row.strip_prefix('|').unwrap_or(row);
    let s = if s.ends_with('|') && !s.ends_with("\\|") {
        &s[..s.len() - 1]
    } else {
        s
    };
    let mut cells = Vec::new();
    let mut cur = String::new();
    let mut in_tick = false;
    let mut chars = s.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\\' && chars.peek() == Some(&'|') {
            cur.push('|');
            chars.next();
        } else if ch == '`' {
            in_tick = !in_tick;
            cur.push(ch);
        } else if ch == '|' && !in_tick {
            cells.push(cur.trim().to_string());
            cur.clear();
        } else {
            cur.push(ch);
        }
    }
    cells.push(cur.trim().to_string());
    cells
}

fn render_table(ui: &mut egui::Ui, rows: &[Vec<String>], aligns: &[u8], col_w: f32) {
    ui.add_space(8.0);
    let ncols = rows.iter().map(|r| r.len()).max().unwrap_or(0).max(1);
    let parsed: Vec<Vec<(String, u8)>> = rows
        .iter()
        .map(|r| {
            (0..ncols)
                .map(|k| table_cell(r.get(k).map(|s| s.as_str()).unwrap_or("")))
                .collect()
        })
        .collect();
    let mut widths: Vec<f32> = vec![0.0; ncols];
    for (ri, row) in parsed.iter().enumerate() {
        let header = ri == 0;
        for (k, (text, flags)) in row.iter().enumerate() {
            let font = table_cell_font(header, *flags);
            let w = measure_text_w(ui, text, font);
            widths[k] = widths[k].max(w + 24.0);
        }
    }
    let body_font = table_cell_font(false, 0);
    let mut floors: Vec<f32> = vec![0.0; ncols];
    for row in &parsed {
        for (k, (text, _)) in row.iter().enumerate() {
            let longest = text
                .split_whitespace()
                .map(|w| measure_text_w(ui, w, body_font.clone()))
                .fold(0.0f32, f32::max);
            let need = (longest + 24.0).clamp(52.0, 160.0);
            floors[k] = floors[k].max(need.min(widths[k]));
        }
    }
    let total: f32 = widths.iter().sum();
    if total < col_w && total > 0.0 {
        let scale = col_w / total;
        for w in &mut widths {
            *w *= scale;
        }
    } else if total > col_w && total > 0.0 {
        let sum_floors: f32 = floors.iter().sum();
        if sum_floors >= col_w {
            let scale = col_w / sum_floors;
            for k in 0..ncols {
                widths[k] = (floors[k] * scale).max(24.0);
            }
        } else {
            let extra_total: f32 = widths
                .iter()
                .zip(floors.iter())
                .map(|(w, f)| (w - f).max(0.0))
                .sum::<f32>()
                .max(1.0);
            let pool = col_w - sum_floors;
            for k in 0..ncols {
                let extra = (widths[k] - floors[k]).max(0.0);
                widths[k] = floors[k] + pool * (extra / extra_total);
            }
        }
    }
    let total_after: f32 = widths.iter().sum();
    if total_after > col_w && total_after > 0.0 {
        let scale = col_w / total_after;
        for w in &mut widths {
            *w *= scale;
        }
    }
    let total_w: f32 = widths.iter().sum::<f32>().min(col_w).max(1.0);
    let mut col_x: Vec<f32> = Vec::with_capacity(ncols);
    let mut acc = 0.0f32;
    for w in &widths {
        col_x.push(acc);
        acc += *w;
    }
    let x0 = ui.cursor().min.x;
    let table_y0 = ui.cursor().min.y;
    let base_h = ui.ctx().fonts_mut(|fv| fv.row_height(&f(T_SMALL)));
    let n_rows = parsed.len();
    for (ri, row) in parsed.iter().enumerate() {
        let header = ri == 0;
        let row_y = ui.cursor().min.y;
        let color = if header { theme().ink } else { theme().soft };
        let mut laid = Vec::new();
        let mut max_h = 0.0f32;
        for (k, (text, flags)) in row.iter().enumerate() {
            let font = table_cell_font(header, *flags);
            let wrap_w = (widths[k] - 24.0).max(8.0);
            let galley = ui
                .ctx()
                .fonts_mut(|fv| fv.layout(text.clone(), font, color, wrap_w));
            max_h = max_h.max(galley.size().y);
            laid.push((k, wrap_w, galley));
        }
        let pad_v = if header { 18.0 } else { 16.0 };
        let row_h = max_h.max(base_h) + pad_v;
        if header {
            ui.painter().rect_filled(
                egui::Rect::from_min_size(egui::pos2(x0, row_y), Vec2::new(total_w, row_h)),
                CornerRadius {
                    nw: theme().r_ctrl,
                    ne: theme().r_ctrl,
                    sw: 0,
                    se: 0,
                },
                theme().code_header,
            );
        }
        for (k, wrap_w, galley) in laid {
            let align = aligns.get(k).copied().unwrap_or(0);
            let offset = match align {
                1 => ((wrap_w - galley.size().x) * 0.5).max(0.0),
                2 => (wrap_w - galley.size().x).max(0.0),
                _ => 0.0,
            };
            let gy = row_y + pad_v * 0.5 + ((max_h.max(base_h) - galley.size().y) * 0.5).max(0.0);
            ui.painter()
                .galley(egui::pos2(x0 + col_x[k] + 12.0 + offset, gy), galley, color);
        }
        if ri + 1 < n_rows {
            ui.painter().rect_filled(
                egui::Rect::from_min_size(
                    egui::pos2(x0, row_y + row_h - 1.0),
                    Vec2::new(total_w, 1.0),
                ),
                CornerRadius::ZERO,
                theme().hair,
            );
        }
        ui.add_space(row_h);
        if ri + 1 == n_rows {
            let _ = table_y0;
            ui.painter().rect_filled(
                egui::Rect::from_min_size(
                    egui::pos2(x0, row_y + row_h - 1.0),
                    Vec2::new(total_w, 1.0),
                ),
                CornerRadius::ZERO,
                theme().hair,
            );
        }
    }
    ui.add_space(8.0);
}

thread_local! {
    static HL_CACHE: std::cell::RefCell<HashMap<String, Vec<(String, SynTok)>>> =
        std::cell::RefCell::new(HashMap::new());
}

pub(crate) fn hl_segments(line: &str, lang: &str) -> Vec<(String, SynTok)> {
    let key = format!("{lang}\u{0}{line}");
    if let Some(hit) = HL_CACHE.with(|c| c.borrow().get(&key).cloned()) {
        return hit;
    }
    let out = hl_segments_raw(line, lang);
    HL_CACHE.with(|c| {
        let mut m = c.borrow_mut();
        if m.len() > 4000 {
            m.clear();
        }
        m.insert(key, out.clone());
    });
    out
}

pub(crate) fn hl_segments_raw(line: &str, lang: &str) -> Vec<(String, SynTok)> {
    let kw: &[&str] = match lang {
        "rust" | "rs" => &[
            "fn", "let", "mut", "pub", "use", "mod", "struct", "enum", "impl", "match", "if",
            "else", "for", "while", "loop", "return", "self", "Self", "crate", "static", "const",
            "async", "await", "where", "trait", "type", "in", "as", "ref", "move", "true", "false",
        ],
        "js" | "javascript" | "ts" | "typescript" | "tsx" | "jsx" => &[
            "const", "let", "var", "function", "return", "if", "else", "for", "while", "import",
            "export", "async", "await", "new", "class", "typeof", "from", "default", "interface",
            "type", "true", "false", "null", "undefined",
        ],
        "bash" | "sh" | "shell" | "zsh" => &[
            "if", "then", "fi", "elif", "else", "for", "do", "done", "echo", "export", "local",
            "while", "case", "esac", "in", "return", "exit", "set",
        ],
        "python" | "py" => &[
            "def", "return", "if", "else", "elif", "for", "while", "import", "from", "class",
            "lambda", "with", "as", "True", "False", "None", "and", "or", "not", "in", "async",
            "await",
        ],
        "go" => &[
            "func", "var", "const", "type", "struct", "interface", "package", "import", "return",
            "if", "else", "for", "range", "switch", "case", "default", "defer", "go", "chan",
            "select", "map", "nil", "true", "false",
        ],
        "c" | "h" | "cpp" | "cc" | "hpp" => &[
            "if", "else", "for", "while", "do", "switch", "case", "return", "struct", "enum",
            "typedef", "const", "static", "void", "int", "char", "float", "double", "bool",
            "class", "namespace", "template", "auto", "nullptr", "true", "false",
        ],
        "java" => &[
            "public", "private", "protected", "class", "interface", "static", "final", "void",
            "return", "if", "else", "for", "while", "new", "import", "package", "true", "false",
            "null",
        ],
        "sql" => &[
            "SELECT", "FROM", "WHERE", "INSERT", "UPDATE", "DELETE", "JOIN", "LEFT", "RIGHT",
            "INNER", "ON", "GROUP", "BY", "ORDER", "LIMIT", "AS", "AND", "OR", "NOT", "NULL",
            "select", "from", "where", "insert", "update", "delete", "join", "on", "as", "and",
            "or", "not", "null",
        ],
        "json" => &["true", "false", "null"],
        "toml" | "yaml" | "yml" => &["true", "false", "null"],
        _ => &[],
    };
    let cmt = match lang {
        "python" | "py" | "bash" | "sh" | "shell" | "zsh" | "md" | "markdown" | "yaml" | "yml"
        | "toml" => '#',
        "sql" => '-',
        _ => '/',
    };
    let mut segs: Vec<(String, SynTok)> = Vec::new();
    let push_seg = |segs: &mut Vec<(String, SynTok)>, s: String, tok: SynTok| {
        if s.is_empty() {
            return;
        }
        if let Some((prev, pt)) = segs.last_mut() {
            if *pt == tok {
                prev.push_str(&s);
                return;
            }
        }
        segs.push((s, tok));
    };
    let chars: Vec<char> = line.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if (cmt == '#' && c == '#')
            || (cmt == '/' && c == '/' && chars.get(i + 1) == Some(&'/'))
            || (cmt == '-' && c == '-' && chars.get(i + 1) == Some(&'-'))
        {
            push_seg(&mut segs, chars[i..].iter().collect(), SynTok::Comment);
            break;
        }
        if c == '\''
            && matches!(lang, "rust" | "rs")
            && chars
                .get(i + 1)
                .map(|n| n.is_ascii_alphabetic() || *n == '_')
                .unwrap_or(false)
            && chars.get(i + 2) != Some(&'\'')
            && !matches!(
                (chars.get(i + 1), chars.get(i + 2), chars.get(i + 3)),
                (Some('\\'), Some(_), Some('\''))
            )
        {
            let start = i;
            i += 1;
            while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            push_seg(&mut segs, chars[start..i].iter().collect(), SynTok::Keyword);
            continue;
        }
        if c == '"' || c == '\'' || c == '`' {
            let start = i;
            i += 1;
            while i < chars.len() {
                if chars[i] == '\\' && i + 1 < chars.len() {
                    i += 2;
                    continue;
                }
                if chars[i] == c {
                    i += 1;
                    break;
                }
                i += 1;
            }
            push_seg(&mut segs, chars[start..i].iter().collect(), SynTok::String);
            continue;
        }
        if c.is_ascii_digit() {
            let start = i;
            while i < chars.len()
                && (chars[i].is_ascii_hexdigit()
                    || chars[i] == '.'
                    || chars[i] == '_'
                    || chars[i] == 'x'
                    || chars[i] == 'X')
            {
                i += 1;
            }
            push_seg(&mut segs, chars[start..i].iter().collect(), SynTok::Number);
            continue;
        }
        if c.is_alphanumeric() || c == '_' {
            let start = i;
            while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            let word: String = chars[start..i].iter().collect();
            let tok = if kw.contains(&word.as_str()) {
                SynTok::Keyword
            } else if chars.get(i) == Some(&'(') {
                SynTok::Func
            } else {
                SynTok::Plain
            };
            push_seg(&mut segs, word, tok);
            continue;
        }
        push_seg(&mut segs, c.to_string(), SynTok::Plain);
        i += 1;
    }
    segs
}

pub(crate) fn prose_segs(line: &str) -> Vec<(String, SegKind)> {
    let mut segs: Vec<(String, SegKind)> = Vec::new();
    let c: Vec<char> = line.chars().collect();
    let n = c.len();
    let push = |segs: &mut Vec<(String, SegKind)>, text: String, kind: SegKind| {
        if text.is_empty() {
            return;
        }
        if let Some(last) = segs.last_mut() {
            if last.1 == kind {
                last.0.push_str(&text);
                return;
            }
        }
        segs.push((text, kind));
    };
    let push_emph = |segs: &mut Vec<(String, SegKind)>, inner: &str, kind: SegKind| {
        let chars: Vec<char> = inner.chars().collect();
        let mut plain = String::new();
        let mut i = 0usize;
        while i < chars.len() {
            if chars[i] == '`' {
                if let Some(j) = chars[i + 1..].iter().position(|&ch| ch == '`') {
                    let k = i + 1 + j;
                    if k > i + 1 {
                        if !plain.is_empty() {
                            push(segs, std::mem::take(&mut plain), kind.clone());
                        }
                        push(segs, chars[i + 1..k].iter().collect(), SegKind::Code);
                        i = k + 1;
                        continue;
                    }
                }
            }
            plain.push(chars[i]);
            i += 1;
        }
        if !plain.is_empty() {
            push(segs, plain, kind);
        }
    };
    let mut i = 0;
    while i < n {
        if c[i] == '`' {
            let mut run = 0;
            while i + run < n && c[i + run] == '`' {
                run += 1;
            }
            let mut j = i + run;
            let mut close = None;
            while j < n {
                if c[j] == '`' {
                    let mut m = 0;
                    while j + m < n && c[j + m] == '`' {
                        m += 1;
                    }
                    if m == run {
                        close = Some(j);
                        break;
                    }
                    j += m;
                } else {
                    j += 1;
                }
            }
            if let Some(k) = close {
                let mut content: Vec<char> = c[i + run..k].to_vec();
                if content.len() >= 2
                    && content.first() == Some(&' ')
                    && content.last() == Some(&' ')
                    && content.iter().any(|ch| *ch != ' ')
                {
                    content.remove(0);
                    content.pop();
                }
                push(&mut segs, content.into_iter().collect(), SegKind::Code);
                i = k + run;
                continue;
            }
        }
        if c[i] == '!' && c.get(i + 1) == Some(&'[') {
            if let Some((text, url, end)) = parse_link_like(&c, i + 1) {
                push(&mut segs, text, SegKind::Link(url));
                i = end;
                continue;
            }
        }
        if c[i] == '[' {
            if let Some((text, url, end)) = parse_link_like(&c, i) {
                push(&mut segs, text, SegKind::Link(url));
                i = end;
                continue;
            }
        }
        if c[i] == '*' || c[i] == '_' {
            let ch = c[i];
            let prev_ok = ch != '_' || i == 0 || !c[i - 1].is_alphanumeric();
            if prev_ok {
                if c.get(i + 1) == Some(&ch) && c.get(i + 2) == Some(&ch) {
                    if let Some(k) = find_delim(&c, i + 3, ch, 3, ch == '_') {
                        let inner: String = c[i + 3..k].iter().collect();
                        push_emph(&mut segs, &inner, SegKind::BoldItalic);
                        i = k + 3;
                        continue;
                    }
                }
                if c.get(i + 1) == Some(&ch) {
                    if let Some(k) = find_delim(&c, i + 2, ch, 2, ch == '_') {
                        let inner: String = c[i + 2..k].iter().collect();
                        push_emph(&mut segs, &inner, SegKind::Bold);
                        i = k + 2;
                        continue;
                    }
                }
                if let Some(k) = find_delim(&c, i + 1, ch, 1, ch == '_') {
                    let inner: String = c[i + 1..k].iter().collect();
                    push_emph(&mut segs, &inner, SegKind::Italic);
                    i = k + 1;
                    continue;
                }
            }
        }
        if c[i] == '~' && c.get(i + 1) == Some(&'~') {
            if let Some(k) = find_delim(&c, i + 2, '~', 2, false) {
                push(&mut segs, c[i + 2..k].iter().collect(), SegKind::Strike);
                i = k + 2;
                continue;
            }
        }
        if c[i] == 'h' && starts_with_http(&c, i) {
            let mut j = i;
            while j < n && !c[j].is_whitespace() {
                j += 1;
            }
            while j > i {
                let last = c[j - 1];
                if matches!(last, '.' | ',' | ';' | ':' | '!' | '?') {
                    j -= 1;
                } else if last == ')' {
                    let slice = &c[i..j];
                    let opens = slice.iter().filter(|&&ch| ch == '(').count();
                    let closes = slice.iter().filter(|&&ch| ch == ')').count();
                    if closes > opens {
                        j -= 1;
                    } else {
                        break;
                    }
                } else {
                    break;
                }
            }
            let url: String = c[i..j].iter().collect();
            push(&mut segs, url.clone(), SegKind::Link(url));
            i = j;
            continue;
        }
        let start = i;
        while i < n {
            let ch = c[i];
            if matches!(ch, '`' | '*' | '_' | '~' | '!' | '[') {
                break;
            }
            if ch == 'h' && starts_with_http(&c, i) {
                break;
            }
            i += 1;
        }
        if i == start {
            push(&mut segs, c[start].to_string(), SegKind::Plain);
            i += 1;
        } else {
            push(&mut segs, c[start..i].iter().collect(), SegKind::Plain);
        }
    }
    segs
}

fn parse_link_like(c: &[char], i: usize) -> Option<(String, String, usize)> {
    if c.get(i) != Some(&'[') {
        return None;
    }
    let rb = i + 1 + c[i + 1..].iter().position(|&x| x == ']')?;
    if c.get(rb + 1) != Some(&'(') {
        return None;
    }
    let rp = rb + 2 + c[rb + 2..].iter().position(|&x| x == ')')?;
    let label: String = c[i + 1..rb].iter().collect();
    let url: String = c[rb + 2..rp].iter().collect();
    Some((label, url, rp + 1))
}

fn find_delim(
    c: &[char],
    from: usize,
    ch: char,
    len: usize,
    close_boundary: bool,
) -> Option<usize> {
    let mut j = from;
    while j < c.len() {
        if c[j] == ch {
            let mut run = 0;
            while j + run < c.len() && c[j + run] == ch {
                run += 1;
            }
            if (run == len || (len > 1 && run > len)) && j > from {
                let ok = !close_boundary
                    || c.get(j + len)
                        .map(|a| !a.is_alphanumeric())
                        .unwrap_or(true);
                if ok {
                    return Some(j);
                }
            }
            j += run;
        } else {
            j += 1;
        }
    }
    None
}

fn starts_with_http(c: &[char], i: usize) -> bool {
    if i > 0 && c[i - 1].is_alphanumeric() {
        return false;
    }
    let rest = &c[i..];
    rest.starts_with(&['h', 't', 't', 'p', 's', ':', '/', '/'])
        || rest.starts_with(&['h', 't', 't', 'p', ':', '/', '/'])
}

fn open_external_url(url: &str) {
    let u = url.trim();
    if u.starts_with("http://") || u.starts_with("https://") {
        let _ = std::process::Command::new("xdg-open")
            .arg(u)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
    }
}

/// Prose paragraph renderer: single selectable `LayoutJob` when link-free,
/// clickable link spans + selectable text when links are present.
pub(crate) fn render_prose_paragraph(ui: &mut egui::Ui, line: &str, width: f32, x_indent: f32) {
    let segs = prose_segs(line);
    let has_links = segs.iter().any(|(_, k)| matches!(k, SegKind::Link(_)));
    let row_h = ui.ctx().fonts_mut(|fv| fv.row_height(&f(T_PROSE)));
    let line_h = Some(row_h * 1.12);
    if !has_links {
        let mut job = LayoutJob::default();
        job.wrap.max_width = width.max(60.0);
        for (text, kind) in &segs {
            let fmt = match kind {
                SegKind::Code => TextFormat {
                    font_id: mono(T_MONO_INLINE),
                    color: theme().soft,
                    background: theme().code_header,
                    background_corner_radius: CornerRadius::same(theme().r_chip),
                    background_margin: Margin::symmetric(4, 1),
                    line_height: line_h,
                    ..Default::default()
                },
                SegKind::Bold => TextFormat {
                    font_id: fb(T_PROSE),
                    color: theme().ink,
                    line_height: line_h,
                    ..Default::default()
                },
                SegKind::Italic => TextFormat {
                    font_id: fi(T_PROSE),
                    color: theme().ink,
                    line_height: line_h,
                    ..Default::default()
                },
                SegKind::Strike => TextFormat {
                    font_id: f(T_PROSE),
                    color: theme().muted,
                    strikethrough: Stroke::new(1.0, theme().muted),
                    line_height: line_h,
                    ..Default::default()
                },
                SegKind::BoldItalic => TextFormat {
                    font_id: fbi(T_PROSE),
                    color: theme().ink,
                    line_height: line_h,
                    ..Default::default()
                },
                _ => TextFormat {
                    font_id: f(T_PROSE),
                    color: theme().ink,
                    line_height: line_h,
                    ..Default::default()
                },
            };
            job.append(text, 0.0, fmt);
        }
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            ui.add_space(x_indent);
            ui.add(egui::Label::new(job).selectable(true).wrap());
        });
        return;
    }

    // With clickable links: use wrapped horizontal flow so links receive
    // real hover tooltips and clicks while text/code share a baseline and wrap per word.
    fn split_word_chunks(s: &str) -> Vec<&str> {
        let mut out = Vec::new();
        let mut i = 0;
        let bytes = s.as_bytes();
        while i < bytes.len() {
            let start = i;
            while i < bytes.len() && bytes[i] != b' ' {
                i += 1;
            }
            while i < bytes.len() && bytes[i] == b' ' {
                i += 1;
            }
            out.push(&s[start..i]);
        }
        out
    }
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        ui.add_space(x_indent);
        ui.allocate_ui_with_layout(
            Vec2::new(width.max(60.0), 0.0),
            egui::Layout::left_to_right(Align::Center).with_main_wrap(true),
            |ui| {
                ui.spacing_mut().item_spacing = Vec2::new(0.0, (row_h * 0.12).max(2.0));
                for (text, kind) in &segs {
                    if text.is_empty() {
                        continue;
                    }
                    match kind {
                        SegKind::Link(url) => {
                            let safe =
                                url.starts_with("http://") || url.starts_with("https://");
                            for chunk in split_word_chunks(text) {
                                let resp = ui
                                    .add(
                                        egui::Label::new(
                                            RichText::new(chunk).font(f(T_PROSE)).color(theme().link_prose),
                                        )
                                        .sense(Sense::click()),
                                    )
                                    .on_hover_text(url.as_str());
                                let resp = if safe {
                                    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
                                } else {
                                    resp
                                };
                                if safe && resp.clicked() {
                                    open_external_url(url);
                                }
                            }
                        }
                        SegKind::Code => {
                            let mut job = LayoutJob::default();
                            job.append(
                                text,
                                0.0,
                                TextFormat {
                                    font_id: mono(T_MONO_INLINE),
                                    color: theme().soft,
                                    background: theme().code_header,
                                    background_corner_radius: CornerRadius::same(theme().r_chip),
                                    background_margin: Margin::symmetric(4, 1),
                                    line_height: line_h,
                                    ..Default::default()
                                },
                            );
                            ui.add(egui::Label::new(job).selectable(true));
                        }
                        SegKind::Bold => {
                            for chunk in split_word_chunks(text) {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(chunk).font(fb(T_PROSE)).color(theme().ink),
                                    )
                                    .selectable(true),
                                );
                            }
                        }
                        SegKind::Italic => {
                            for chunk in split_word_chunks(text) {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(chunk).font(fi(T_PROSE)).color(theme().ink),
                                    )
                                    .selectable(true),
                                );
                            }
                        }
                        SegKind::Strike => {
                            for chunk in split_word_chunks(text) {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(chunk)
                                            .font(f(T_PROSE))
                                            .strikethrough()
                                            .color(theme().muted),
                                    )
                                    .selectable(true),
                                );
                            }
                        }
                        SegKind::BoldItalic => {
                            for chunk in split_word_chunks(text) {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(chunk).font(fbi(T_PROSE)).color(theme().ink),
                                    )
                                    .selectable(true),
                                );
                            }
                        }
                        SegKind::Plain => {
                            for chunk in split_word_chunks(text) {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(chunk).font(f(T_PROSE)).color(theme().ink),
                                    )
                                    .selectable(true),
                                );
                            }
                        }
                    }
                }
            },
        );
    });
}

#[cfg(test)]
pub(crate) fn prose_words(line: &str) -> Vec<(String, SegKind, bool)> {
    let mut words: Vec<(String, SegKind, bool)> = Vec::new();
    let mut pending_space = false;
    let mut any = false;
    for (text, kind) in prose_segs(line) {
        for (k, w) in text.split(' ').enumerate() {
            if w.is_empty() {
                pending_space = true;
            } else {
                let space_before = (k > 0 || pending_space) && any;
                words.push((w.to_string(), kind.clone(), space_before));
                pending_space = false;
                any = true;
            }
        }
    }
    words
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prose_segs_nested_code_in_emphasis() {
        let segs = prose_segs("see **bold `code` here** ok");
        assert!(segs.contains(&("code".to_string(), SegKind::Code)));
        assert!(segs.iter().any(|(t, k)| *k == SegKind::Bold && t.contains("bold ")));
        assert!(!segs.iter().any(|(t, _)| t.contains('`')));
    }

    #[test]
    fn prose_segs_preserves_link_urls() {
        let segs = prose_segs("read [docs](https://example.com/guide) and https://foo.bar");
        assert!(segs.contains(&(
            "docs".to_string(),
            SegKind::Link("https://example.com/guide".to_string())
        )));
        assert!(segs.contains(&(
            "https://foo.bar".to_string(),
            SegKind::Link("https://foo.bar".to_string())
        )));
    }

    #[test]
    fn prose_words_keeps_adjacency() {
        let words = prose_words("Here `x`: ok");
        assert_eq!(words.len(), 4);
        assert_eq!(words[1], ("x".to_string(), SegKind::Code, true));
        assert_eq!(words[2], (":".to_string(), SegKind::Plain, false));
    }

    #[test]
    fn is_list_item_detects_items() {
        assert!(is_list_item("- x"));
        assert!(is_list_item("* x"));
        assert!(is_list_item("12. x"));
        assert!(!is_list_item("--"));
        assert!(!is_list_item("# head"));
    }

    #[test]
    fn hl_segments_uses_syntok_handles_escapes_and_lifetimes() {
        let segs = hl_segments("fn f<'a>(s: &'a str) { let x = \"a\\\"b\"; }", "rust");
        assert!(segs.contains(&("fn".to_string(), SynTok::Keyword)));
        assert!(segs.contains(&("'a".to_string(), SynTok::Keyword)));
        assert!(segs.contains(&("\"a\\\"b\"".to_string(), SynTok::String)));
        assert!(SynTok::Keyword.color(theme_storm_slate_dark()) != SynTok::Keyword.color(theme_storm_slate_light()));
    }

    #[test]
    fn split_table_row_preserves_escaped_and_code_pipes() {
        let row = split_table_row("| a \\| b | `c|d` | e |");
        assert_eq!(row, vec!["a | b", "`c|d`", "e"]);
    }

    #[test]
    fn prose_segs_trims_bare_url_trailing_punctuation() {
        let segs = prose_segs("see https://example.com/a(b). Next");
        assert!(segs.contains(&(
            "https://example.com/a(b)".to_string(),
            SegKind::Link("https://example.com/a(b)".to_string())
        )));
    }
}
