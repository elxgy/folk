// Left-edge fisheye timeline minimap: turn extraction, markdown cleanup, rail math,
// interactive click/prev/next navigation, and floating hover preview card.
use super::layout_clamped_preview;
use crate::gui::theme::*;
use crate::gui::ui_kit;
use crate::gui::FolkApp;
use eframe::egui::{self, CornerRadius, Sense, Stroke, Vec2};

pub(crate) const MINIMAP_MIN_ITEMS: usize = 2;
const MINIMAP_ITEM_SPACING: f32 = 8.0;
const MINIMAP_MIN_MARK_SPACING: f32 = 5.0;
const MINIMAP_PERSISTENT_GUTTER: f32 = 46.0;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MinimapTurn {
    pub(crate) line_idx: usize,
    pub(crate) user_text: String,
    pub(crate) assistant_text: Option<String>,
}

fn strip_markdown_links(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'[' {
            if let Some(close_br) = s[i + 1..].find(']') {
                let after_br = i + 1 + close_br + 1;
                if bytes.get(after_br) == Some(&b'(') {
                    if let Some(close_par) = s[after_br + 1..].find(')') {
                        let label = &s[i + 1..i + 1 + close_br];
                        out.push_str(label);
                        i = after_br + 1 + close_par + 1;
                        continue;
                    }
                }
            }
        }
        let ch = s[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

pub(crate) fn clean_minimap_markdown(raw: &str) -> String {
    let mut parts: Vec<String> = Vec::new();
    let mut in_fence = false;
    for raw_line in raw.lines() {
        let mut line = raw_line.trim();
        if line.starts_with("```") {
            in_fence = !in_fence;
            continue;
        }
        if in_fence || line.is_empty() || line == "---" || line == "***" || line == "___" {
            continue;
        }
        // Strip markdown heading / blockquote / list prefixes
        let hashes = line.chars().take_while(|&c| c == '#').count();
        if (1..=6).contains(&hashes) && line[hashes..].starts_with(' ') {
            line = line[hashes + 1..].trim();
        }
        while let Some(rest) = line.strip_prefix('>') {
            line = rest.trim();
        }
        if let Some(rest) = line
            .strip_prefix("- ")
            .or_else(|| line.strip_prefix("* "))
            .or_else(|| line.strip_prefix("+ "))
        {
            line = rest.trim();
        } else {
            let digits = line.chars().take_while(|c| c.is_ascii_digit()).count();
            if digits > 0 && digits <= 3 {
                if let Some(rest) = line[digits..].strip_prefix(". ") {
                    line = rest.trim();
                }
            }
        }
        let no_links = strip_markdown_links(line);
        let cleaned = no_links
            .replace("**", "")
            .replace("__", "")
            .replace("~~", "")
            .replace('`', "");
        let collapsed = collapse_ws(&cleaned);
        if !collapsed.is_empty() {
            parts.push(collapsed);
        }
    }
    collapse_ws(&parts.join(" "))
}

pub(crate) fn derive_minimap_turns(lines: &[String]) -> Vec<MinimapTurn> {
    let mut turns = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        if let Some(rest) = lines[i].strip_prefix("You: ") {
            let body = if let Some((first_line, tail)) = rest.split_once('\n') {
                if first_line.starts_with('[')
                    && first_line.ends_with(']')
                    && (first_line.contains("[IMG ")
                        || first_line.contains("[FILE ")
                        || first_line.contains("[PDF ")
                        || first_line.contains("[DOC "))
                    && !tail.trim().is_empty()
                {
                    tail
                } else {
                    rest
                }
            } else {
                rest
            };
            let user_text = {
                let c = collapse_ws(body);
                if c.is_empty() {
                    "User message".to_string()
                } else {
                    c
                }
            };
            let mut assistant_text: Option<String> = None;
            let mut j = i + 1;
            while j < lines.len() && !lines[j].starts_with("You: ") {
                if let Some(final_body) = lines[j].strip_prefix("--- final ---\n") {
                    let cleaned = clean_minimap_markdown(final_body);
                    if !cleaned.is_empty() {
                        assistant_text = Some(cleaned);
                    }
                }
                j += 1;
            }
            turns.push(MinimapTurn {
                line_idx: i,
                user_text,
                assistant_text,
            });
            i = j;
        } else {
            i += 1;
        }
    }
    turns
}

pub(crate) fn minimap_mark_count(item_count: usize, rail_height: f32) -> usize {
    if item_count == 0 {
        return 0;
    }
    if rail_height <= 0.0 {
        return item_count;
    }
    let capacity = (rail_height / MINIMAP_MIN_MARK_SPACING).floor() as usize + 1;
    item_count.min(capacity.max(2))
}

pub(crate) fn minimap_mark_index(item_index: usize, item_count: usize, mark_count: usize) -> usize {
    if mark_count >= item_count || item_count <= 1 || mark_count <= 1 {
        return item_index.min(mark_count.saturating_sub(1));
    }
    ((item_index as f32 / (item_count - 1) as f32) * (mark_count - 1) as f32).round() as usize
}

pub(crate) fn minimap_index_from_pointer(
    item_count: usize,
    rail_top: f32,
    rail_height: f32,
    pointer_y: f32,
) -> Option<usize> {
    if item_count == 0 || rail_height <= 0.0 {
        return None;
    }
    if item_count == 1 {
        return Some(0);
    }
    let progress = ((pointer_y - rail_top) / rail_height).clamp(0.0, 1.0);
    Some((progress * (item_count - 1) as f32).round() as usize)
}

pub(crate) fn minimap_fisheye_width(distance: Option<usize>) -> f32 {
    match distance {
        Some(0) => 24.0,
        Some(1) => 16.0,
        Some(2) => 10.0,
        _ => 8.0,
    }
}

impl FolkApp {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn render_timeline_minimap(
        &self,
        ui: &mut egui::Ui,
        t_rect: egui::Rect,
        vp: egui::Rect,
        minimap_turns: &[MinimapTurn],
        turn_ranges: &[Option<(f32, f32)>],
        left_gutter_px: f32,
        at_bottom: bool,
    ) -> Option<usize> {
        let overlay_blocking = self.any_modal_open
            || self.composer.model_menu_open
            || self.composer.loop_menu_open
            || self.picker.open
            || self.oracle.picker_open
            || self.composer.stash_popup_open;
        if self.any_modal_open || minimap_turns.len() < MINIMAP_MIN_ITEMS {
            return None;
        }
        let in_view: Vec<bool> = turn_ranges
            .iter()
            .map(|r| {
                r.map(|(y0, y1)| y1 > vp.min.y + 8.0 && y0 < vp.max.y - 8.0)
                    .unwrap_or(false)
            })
            .collect();
        let current_idx = turn_ranges
            .iter()
            .position(|r| r.map(|(_, y1)| y1 > vp.min.y + 24.0).unwrap_or(false))
            .or_else(|| minimap_turns.len().checked_sub(1));
        let prev_turn = current_idx
            .and_then(|c| c.checked_sub(1))
            .and_then(|p| minimap_turns.get(p));
        let next_turn = if at_bottom {
            None
        } else {
            current_idx.and_then(|c| minimap_turns.get(c + 1))
        };
        let n = minimap_turns.len();
        let has_persistent_gutter = left_gutter_px >= MINIMAP_PERSISTENT_GUTTER;
        let panel_left = t_rect.min.x - 32.0;
        let rail_left = if has_persistent_gutter {
            panel_left + 16.0
        } else {
            panel_left + 10.0
        };
        let max_rail_h = (vp.height() - 140.0).max(64.0);
        let natural_h = ((n - 1) as f32 * MINIMAP_ITEM_SPACING).max(1.0);
        let rail_h = natural_h.min(max_rail_h);
        let rail_y0 = vp.center().y - rail_h * 0.5;
        let mark_count = minimap_mark_count(n, rail_h);
        let mut mark_in_view = vec![false; mark_count];
        for (ti, &iv) in in_view.iter().enumerate() {
            if iv {
                let mi = minimap_mark_index(ti, n, mark_count);
                if let Some(slot) = mark_in_view.get_mut(mi) {
                    *slot = true;
                }
            }
        }

        let area_x = (rail_left - 8.0).max(panel_left + 4.0);
        let area_y = rail_y0 - 30.0;
        let area_w = if has_persistent_gutter { 40.0 } else { 26.0 };
        let area_h = rail_h + 60.0;
        let edge_hovered = ui
            .ctx()
            .pointer_hover_pos()
            .map(|p| {
                p.x >= panel_left
                    && p.x <= panel_left + 28.0
                    && p.y >= area_y
                    && p.y <= area_y + area_h
            })
            .unwrap_or(false);
        let minimap_interactive = !overlay_blocking
            && (has_persistent_gutter || edge_hovered || self.demo.minimap_hover.is_some());
        let mut jump_line: Option<usize> = None;
        let mut active_idx: Option<usize> = None;

        if minimap_interactive || has_persistent_gutter {
            egui::Area::new(egui::Id::unique("chat-timeline-minimap"))
                .order(egui::Order::Middle)
                .constrain(false)
                .fade_in(false)
                .fixed_pos(egui::pos2(area_x, area_y))
                .show(ui.ctx(), |ui| {
                    let (bounds, _) =
                        ui.allocate_exact_size(Vec2::new(area_w, area_h), Sense::hover());
                    let rail_hit = egui::Rect::from_min_max(
                        egui::pos2(bounds.min.x, rail_y0 - 4.0),
                        egui::pos2(
                            (rail_left + 30.0).min(bounds.max.x),
                            rail_y0 + rail_h + 4.0,
                        ),
                    );
                    let prev_rect = egui::Rect::from_center_size(
                        egui::pos2(rail_left + 4.0, rail_y0 - 16.0),
                        Vec2::splat(22.0),
                    );
                    let next_rect = egui::Rect::from_center_size(
                        egui::pos2(rail_left + 4.0, rail_y0 + rail_h + 16.0),
                        Vec2::splat(22.0),
                    );

                    let mut any_hover = false;
                    let mut prev_hovered = false;
                    let mut next_hovered = false;
                    if minimap_interactive {
                        let rail_resp = ui
                            .interact(
                                rail_hit,
                                ui.make_persistent_id("minimap-rail-hit"),
                                Sense::click(),
                            )
                            .on_hover_cursor(egui::CursorIcon::PointingHand);
                        if rail_resp.hovered() {
                            any_hover = true;
                            if let Some(pos) = ui.ctx().pointer_hover_pos() {
                                active_idx = minimap_index_from_pointer(n, rail_y0, rail_h, pos.y);
                            }
                        }
                        if rail_resp.clicked() {
                            let click_idx = rail_resp
                                .interact_pointer_pos()
                                .and_then(|p| minimap_index_from_pointer(n, rail_y0, rail_h, p.y))
                                .or(active_idx)
                                .or(current_idx);
                            if let Some(ci) = click_idx {
                                if let Some(turn) = minimap_turns.get(ci) {
                                    jump_line = Some(turn.line_idx);
                                }
                            }
                        }
                        let prev_resp = ui.interact(
                            prev_rect,
                            ui.make_persistent_id("minimap-prev-turn"),
                            Sense::click(),
                        );
                        let prev_resp = if prev_turn.is_some() {
                            prev_resp
                                .on_hover_text("Previous turn")
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                        } else {
                            prev_resp
                        };
                        if prev_resp.hovered() {
                            any_hover = true;
                            prev_hovered = true;
                        }
                        if prev_resp.clicked() {
                            if let Some(t) = prev_turn {
                                jump_line = Some(t.line_idx);
                            }
                        }
                        let next_resp = ui.interact(
                            next_rect,
                            ui.make_persistent_id("minimap-next-turn"),
                            Sense::click(),
                        );
                        let next_resp = if next_turn.is_some() {
                            next_resp
                                .on_hover_text("Next turn")
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                        } else {
                            next_resp
                        };
                        if next_resp.hovered() {
                            any_hover = true;
                            next_hovered = true;
                        }
                        if next_resp.clicked() {
                            if let Some(t) = next_turn {
                                jump_line = Some(t.line_idx);
                            }
                        }
                    }
                    if active_idx.is_none() && !overlay_blocking {
                        if let Some(di) = self.demo.minimap_hover {
                            if di < n {
                                active_idx = Some(di);
                                any_hover = true;
                            }
                        }
                    }

                    let vis = if has_persistent_gutter {
                        1.0
                    } else {
                        ui.ctx().animate_value_with_time(
                            ui.make_persistent_id("minimap-vis"),
                            if any_hover { 1.0 } else { 0.0 },
                            0.15,
                        )
                    };
                    if vis > 0.01 {
                        let active_mark =
                            active_idx.map(|ai| minimap_mark_index(ai, n, mark_count));
                        // Paint prev/next subtle chevrons on hover
                        let prev_vis = ui.ctx().animate_value_with_time(
                            ui.make_persistent_id("minimap-prev-vis"),
                            if prev_hovered && prev_turn.is_some() {
                                1.0
                            } else {
                                0.0
                            },
                            0.15,
                        );
                        if prev_vis > 0.02 {
                            ui.painter().rect_filled(
                                prev_rect,
                                CornerRadius::same(theme().r_chip),
                                with_alpha(theme().hover_side, (220.0 * prev_vis) as u8),
                            );
                            stroke_icon(
                                ui.painter(),
                                prev_rect.center(),
                                15.0,
                                Ico::ChevUp,
                                with_alpha(theme().ink, (230.0 * prev_vis) as u8),
                            );
                        }
                        let next_vis = ui.ctx().animate_value_with_time(
                            ui.make_persistent_id("minimap-next-vis"),
                            if next_hovered && next_turn.is_some() {
                                1.0
                            } else {
                                0.0
                            },
                            0.15,
                        );
                        if next_vis > 0.02 {
                            ui.painter().rect_filled(
                                next_rect,
                                CornerRadius::same(theme().r_chip),
                                with_alpha(theme().hover_side, (220.0 * next_vis) as u8),
                            );
                            stroke_icon(
                                ui.painter(),
                                next_rect.center(),
                                15.0,
                                Ico::ChevDown,
                                with_alpha(theme().ink, (230.0 * next_vis) as u8),
                            );
                        }

                        // Paint left-aligned fisheye horizontal bars
                        for mi in 0..mark_count {
                            let frac = if mark_count <= 1 {
                                0.5
                            } else {
                                mi as f32 / (mark_count - 1) as f32
                            };
                            let cy = rail_y0 + frac * rail_h;
                            let dist = active_mark.map(|am| am.abs_diff(mi));
                            let target_w = minimap_fisheye_width(dist);
                            let anim_w = ui.ctx().animate_value_with_time(
                                ui.make_persistent_id(("minimap-w", mi)),
                                target_w,
                                0.15,
                            );
                            let iv_t = ui.ctx().animate_value_with_time(
                                ui.make_persistent_id(("minimap-iv", mi)),
                                if mark_in_view[mi] { 1.0 } else { 0.0 },
                                0.15,
                            );
                            let bar = egui::Rect::from_min_size(
                                egui::pos2(rail_left, cy - 1.0),
                                Vec2::new(anim_w, 2.0),
                            );
                            let base_alpha = if dist == Some(0) {
                                if theme().is_light { 165.0 } else { 155.0 }
                            } else if theme().is_light {
                                80.0
                            } else {
                                68.0
                            };
                            ui.painter().rect_filled(
                                bar,
                                CornerRadius::same(1),
                                with_alpha(theme().muted, (base_alpha * vis) as u8),
                            );
                            if iv_t > 0.01 {
                                let iv_alpha = if theme().is_light { 160.0 } else { 155.0 };
                                ui.painter().rect_filled(
                                    bar,
                                    CornerRadius::same(1),
                                    with_alpha(theme().ink, (iv_alpha * iv_t * vis) as u8),
                                );
                            }
                        }
                    }
                });
        }

        if let Some(ai) = active_idx {
            if let Some(item) = minimap_turns.get(ai) {
                let card_w = 320.0_f32.min((t_rect.width() - 48.0).max(180.0));
                let pad_x_card = 14.0;
                let pad_y_card = 12.0;
                let inner_w = (card_w - pad_x_card * 2.0).max(120.0);
                let user_font = fm(T_MICRO);
                let user_shown = ellipsize(ui.ctx(), &item.user_text, user_font.clone(), inner_w);
                let user_galley =
                    ui.ctx()
                        .fonts_mut(|fv| fv.layout_no_wrap(user_shown, user_font, theme().ink));
                let assistant_galley = item.assistant_text.as_deref().map(|a| {
                    layout_clamped_preview(
                        ui.ctx(),
                        a,
                        f(T_CAPTION),
                        theme().muted,
                        inner_w,
                        3,
                    )
                });
                let body_h = user_galley.size().y
                    + assistant_galley
                        .as_ref()
                        .map(|g| 4.0 + g.size().y)
                        .unwrap_or(0.0);
                let card_h = body_h + pad_y_card * 2.0;
                let frac = if n <= 1 {
                    0.5
                } else {
                    ai as f32 / (n - 1) as f32
                };
                let active_cy = rail_y0 + frac * rail_h;
                let card_x = rail_left + 32.0;
                let card_y = (active_cy - card_h * 0.5).clamp(
                    vp.min.y + 8.0,
                    (vp.max.y - card_h - 8.0).max(vp.min.y + 8.0),
                );
                let radius = theme().r_card;
                egui::Area::new(egui::Id::unique("chat-minimap-preview"))
                    .order(egui::Order::Middle)
                    .constrain_to(ui.ctx().viewport_rect())
                    .fade_in(false)
                    .interactable(false)
                    .fixed_pos(egui::pos2(card_x, card_y))
                    .show(ui.ctx(), |ui| {
                        let (rect, _) =
                            ui.allocate_exact_size(Vec2::new(card_w, card_h), Sense::hover());
                        ui.painter()
                            .add(popup_shadow(theme()).as_shape(rect, CornerRadius::same(radius)));
                        ui.painter().rect(
                            rect,
                            CornerRadius::same(radius),
                            theme().raised,
                            Stroke::new(1.0, theme().hair),
                            egui::StrokeKind::Inside,
                        );
                        ui_kit::paint_top_sheen(ui.painter(), rect, radius);
                        let ux = rect.min.x + pad_x_card;
                        let uy = rect.min.y + pad_y_card;
                        let uh = user_galley.size().y;
                        ui.painter()
                            .galley(egui::pos2(ux, uy), user_galley, theme().ink);
                        if let Some(ag) = assistant_galley {
                            ui.painter()
                                .galley(egui::pos2(ux, uy + uh + 4.0), ag, theme().muted);
                        }
                    });
            }
        }
        jump_line
    }
}
