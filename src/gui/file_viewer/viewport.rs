// Virtualized file viewer viewport: display/search cache maintenance, shared ui_kit::find_bar,
// gutter/diff/selection rendering via ScrollArea::show_rows, and borderless top_scroll_fade.
use super::header::HeaderActions;
use super::model::{build_display_lines_mode, file_lang, search_match_rows, DisplayLine, FileView};
use crate::gui::theme::*;
use crate::gui::ui_kit;
use eframe::egui::text::{LayoutJob, TextFormat};
use eframe::egui::{self, Align, Align2, CornerRadius, Frame, Margin, Sense, Stroke, Vec2};
use std::collections::HashSet;
use std::path::Path;

fn ensure_display_cache(fv: &mut FileView, lang: &str, bucket: u32) {
    let need_rebuild = match &fv.wrapped_cache {
        Some((b, w_cached, d_cached, _, _, _)) => {
            *b != bucket || *w_cached != fv.wrap || *d_cached != fv.is_diff
        }
        None => true,
    };
    if need_rebuild {
        let src = if fv.is_diff {
            fv.diff_text.as_deref().unwrap_or(fv.text.as_str())
        } else {
            fv.text.as_str()
        };
        let disp = build_display_lines_mode(src, lang, fv.wrap, bucket as usize, fv.is_diff);
        let max_chars_line = disp
            .iter()
            .map(|dl| dl.segs.iter().map(|(s, _)| s.chars().count()).sum::<usize>())
            .max()
            .unwrap_or(0);
        let max_ln = disp
            .iter()
            .filter_map(|dl| dl.line_no)
            .max()
            .unwrap_or(fv.lines);
        fv.wrapped_cache = Some((bucket, fv.wrap, fv.is_diff, disp, max_chars_line, max_ln));
        fv.search_cache = None;
    }
}

fn ensure_search_cache(fv: &mut FileView, bucket: u32) {
    let stale = match &fv.search_cache {
        Some((b, w_c, d_c, q_c, _, _)) => {
            *b != bucket
                || *w_c != fv.wrap
                || *d_c != fv.is_diff
                || *q_c != fv.search_query
        }
        None => true,
    };
    if stale {
        let rows = fv
            .wrapped_cache
            .as_ref()
            .map(|c| search_match_rows(&c.3, &fv.search_query))
            .unwrap_or_default();
        let set: HashSet<usize> = rows.iter().copied().collect();
        fv.search_cache = Some((bucket, fv.wrap, fv.is_diff, fv.search_query.clone(), rows, set));
    }
}

fn render_find_bar(ui: &mut egui::Ui, fv: &mut FileView, bucket: u32) {
    if !fv.search_open {
        return;
    }
    let match_count = fv.search_cache.as_ref().map(|c| c.4.len()).unwrap_or(0);
    let mut action = ui_kit::FindBarAction {
        changed: false,
        step: 0,
        close: false,
    };
    let sbar = Frame::new()
        .fill(theme().side)
        .inner_margin(Margin::symmetric(16, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width().max(160.0));
            action = ui_kit::find_bar(
                ui,
                "fv-find",
                &mut fv.search_query,
                &mut fv.search_focus,
                match_count,
                fv.search_idx,
                "Find in file…",
            );
        });
    ui.painter().line_segment(
        [
            egui::pos2(sbar.response.rect.min.x, sbar.response.rect.max.y - 0.5),
            egui::pos2(sbar.response.rect.max.x, sbar.response.rect.max.y - 0.5),
        ],
        Stroke::new(1.0, theme().hair),
    );

    if action.close {
        fv.search_open = false;
        fv.search_query.clear();
        fv.search_cache = None;
        ui.ctx().request_discard("fv-search-close");
        return;
    }

    let mut need_discard = false;
    if action.changed {
        fv.search_idx = 0;
        fv.search_scroll_to = true;
        ensure_search_cache(fv, bucket);
        need_discard = true;
    }
    if action.step != 0 {
        let hits = fv.search_cache.as_ref().map(|c| c.4.len()).unwrap_or(0);
        if hits > 0 {
            let len = hits as isize;
            let cur = fv.search_idx.min(hits - 1) as isize;
            fv.search_idx = (cur + action.step).rem_euclid(len) as usize;
            fv.search_scroll_to = true;
            need_discard = true;
        }
    }
    if need_discard {
        ui.ctx().request_discard("fv-search-update");
    }
}

fn build_row_layout_job(
    dl: &DisplayLine,
    code_font: &FontId,
    t: Theme,
    q_low: &str,
    is_match: bool,
    is_active_match: bool,
) -> LayoutJob {
    let mut job = LayoutJob::default();
    if !q_low.is_empty() && is_match {
        let mut flat = String::new();
        let mut char_cols: Vec<egui::Color32> = Vec::new();
        for (seg, tok) in &dl.segs {
            let col = tok.color(t);
            flat.push_str(seg);
            for _ in seg.chars() {
                char_cols.push(col);
            }
        }
        let flat_low = flat.to_lowercase();
        let chars: Vec<char> = flat.chars().collect();
        let mut is_hit = vec![false; chars.len()];
        let q_chars_len = q_low.chars().count();
        if q_chars_len > 0 && flat_low.chars().count() == chars.len() {
            let mut from = 0usize;
            while let Some(pos) = flat_low[from..].find(q_low) {
                let byte_pos = from + pos;
                let c_start = flat_low[..byte_pos].chars().count();
                for hit in &mut is_hit[c_start..(c_start + q_chars_len).min(chars.len())] {
                    *hit = true;
                }
                from = byte_pos + q_low.len();
            }
        }
        let mut ci = 0usize;
        while ci < chars.len() {
            let hit = is_hit[ci];
            let col = char_cols[ci];
            let start = ci;
            while ci < chars.len() && is_hit[ci] == hit && char_cols[ci] == col {
                ci += 1;
            }
            let chunk: String = chars[start..ci].iter().collect();
            let fmt = if hit {
                TextFormat {
                    font_id: code_font.clone(),
                    color: t.ink,
                    background: if is_active_match {
                        with_alpha(t.find_active, 110)
                    } else {
                        t.find_bg
                    },
                    ..Default::default()
                }
            } else {
                TextFormat {
                    font_id: code_font.clone(),
                    color: col,
                    ..Default::default()
                }
            };
            job.append(&chunk, 0.0, fmt);
        }
    } else {
        for (seg, tok) in &dl.segs {
            job.append(
                seg,
                0.0,
                TextFormat {
                    font_id: code_font.clone(),
                    color: tok.color(t),
                    ..Default::default()
                },
            );
        }
    }
    job
}

/// Renders the optional Find bar + virtualized code/diff viewport.
/// Returns `Some((line_no, is_deleted_side, shift_held))` when the user clicks a gutter line number.
pub(crate) fn render_viewport(
    ui: &mut egui::Ui,
    fv: &mut FileView,
    path: &Path,
    path_str: &str,
    actions: &HeaderActions,
) -> Option<(usize, bool, bool)> {
    // Apply wrap/diff/search toggles immediately so header & viewport never lag 1 frame.
    if actions.toggle_wrap {
        fv.pending_scroll_logical = fv.last_top_logical;
        fv.wrap = !fv.wrap;
    }
    if actions.toggle_diff && fv.diff_text.is_some() {
        fv.is_diff = !fv.is_diff;
        fv.sel_start = None;
        fv.sel_end = None;
        fv.sel_is_deleted = false;
        fv.last_top_logical = None;
        fv.pending_scroll_logical = None;
    }
    if actions.toggle_wrap || (actions.toggle_diff && fv.diff_text.is_some()) {
        ui.ctx().request_discard("fv-mode-toggle");
    }
    if actions.toggle_search {
        fv.search_open = !fv.search_open;
        if fv.search_open {
            fv.search_focus = true;
        } else {
            fv.search_query.clear();
            fv.search_cache = None;
        }
        ui.ctx().request_discard("fv-search-toggle");
    }

    let code_font = mono(T_MONO);
    let char_w = ui.ctx().fonts_mut(|fonts| {
        fonts
            .layout(
                "M".to_string(),
                code_font.clone(),
                theme().ink,
                f32::INFINITY,
            )
            .size()
            .x
            .max(6.0)
    });
    let row_h = ui.ctx().fonts_mut(|fonts| fonts.row_height(&code_font)).max(16.0) * 1.18;
    let cached_max_ln = fv.wrapped_cache.as_ref().map(|c| c.5).unwrap_or(fv.lines);
    let mut digits = cached_max_ln.max(fv.lines).max(1).to_string().len().max(3);
    let mut gutter_w = digits as f32 * char_w + 26.0;
    let avail_code_w = (ui.available_width() - gutter_w - 36.0).max(160.0);
    let max_chars = ((avail_code_w / char_w).floor() as usize).max(20);
    let bucket = if fv.wrap {
        (max_chars / 2).max(10) as u32 * 2
    } else {
        0
    };
    let lang = file_lang(path);

    ensure_display_cache(fv, lang, bucket);
    let disp_max_ln = fv.wrapped_cache.as_ref().map(|c| c.5).unwrap_or(fv.lines);
    digits = disp_max_ln.max(fv.lines).max(1).to_string().len().max(3);
    gutter_w = digits as f32 * char_w + 26.0;

    ensure_search_cache(fv, bucket);
    render_find_bar(ui, fv, bucket);
    ensure_search_cache(fv, bucket);

    let active_match_row = fv.search_cache.as_ref().and_then(|c| {
        c.4.get(fv.search_idx.min(c.4.len().saturating_sub(1)))
            .copied()
    });
    let scroll_to_match = fv.search_scroll_to && active_match_row.is_some();
    fv.search_scroll_to = false;
    let pending_logical = fv.pending_scroll_logical.take();

    let total_rows = fv.wrapped_cache.as_ref().map(|c| c.3.len()).unwrap_or(0);
    let avail_h = ui.available_height().max(row_h);
    let max_scroll_y = ((total_rows as f32) * row_h - avail_h).max(0.0);
    let scroll_y = if scroll_to_match {
        active_match_row.map(|r| ((r.saturating_sub(4) as f32) * row_h).clamp(0.0, max_scroll_y))
    } else if let Some(target_ln) = pending_logical {
        fv.wrapped_cache
            .as_ref()
            .and_then(|c| {
                c.3.iter()
                    .position(|dl| dl.logical_line.is_some_and(|ln| ln >= target_ln))
            })
            .map(|r| ((r as f32) * row_h).clamp(0.0, max_scroll_y))
    } else {
        None
    };

    let wrap = fv.wrap;
    let is_diff = fv.is_diff;
    let search_open = fv.search_open;
    let sel_is_deleted = fv.sel_is_deleted;
    let sel_range = fv.sel_range();
    let q_low = fv.search_query.trim().to_lowercase();

    let mut sa = if wrap {
        egui::ScrollArea::vertical()
    } else {
        egui::ScrollArea::both()
    }
    .id_salt(("fv-scroll", path_str, wrap, is_diff))
    .auto_shrink([false, false]);
    if let Some(y) = scroll_y {
        sa = sa.vertical_scroll_offset(y);
    }

    let mut clicked_line: Option<(usize, bool, bool)> = None;
    let mut observed_top_logical: Option<usize> = None;
    let t = theme();

    if let Some((_, _, _, ref disp, max_line_chars, _)) = fv.wrapped_cache {
        let match_set = fv.search_cache.as_ref().map(|c| &c.5);
        let min_unwrapped_w = if wrap {
            0.0
        } else {
            gutter_w + (max_line_chars as f32) * char_w + 48.0
        };
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            let out = sa.show_rows(ui, row_h, total_rows, |ui, range| {
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                observed_top_logical = disp.get(range.start).and_then(|dl| dl.logical_line);
                for row_idx in range {
                    let dl = &disp[row_idx];
                    let is_active_match = active_match_row == Some(row_idx);
                    let is_match = match_set.map(|s| s.contains(&row_idx)).unwrap_or(false);
                    let side_matches = !is_diff || ((dl.diff_kind == -1) == sel_is_deleted);
                    let is_selected = side_matches
                        && dl
                            .logical_line
                            .and_then(|ln| sel_range.map(|(a, b)| ln >= a && ln <= b))
                            .unwrap_or(false);
                    let row_w = if wrap {
                        ui.available_width()
                    } else {
                        ui.available_width().max(min_unwrapped_w)
                    };
                    let row_top = ui.cursor().min;
                    let diff_bg = match dl.diff_kind {
                        1 => Some(t.diff_add_bg),
                        -1 => Some(t.diff_del_bg),
                        2 => Some(t.diff_hunk_bg),
                        _ => None,
                    };
                    let bg = if is_active_match {
                        Some(t.find_row_bg)
                    } else if is_selected {
                        Some(t.sel_line_bg)
                    } else {
                        diff_bg
                    };
                    if let Some(fill) = bg {
                        ui.painter().rect_filled(
                            egui::Rect::from_min_size(row_top, Vec2::new(row_w, row_h)),
                            CornerRadius::ZERO,
                            fill,
                        );
                    }
                    if !is_selected {
                        let gutter_bg = match dl.diff_kind {
                            1 => Some(t.diff_add_gutter),
                            -1 => Some(t.diff_del_gutter),
                            _ => None,
                        };
                        if let Some(gfill) = gutter_bg {
                            ui.painter().rect_filled(
                                egui::Rect::from_min_size(row_top, Vec2::new(gutter_w, row_h)),
                                CornerRadius::ZERO,
                                gfill,
                            );
                        }
                    }
                    if is_active_match {
                        ui.painter().rect_filled(
                            egui::Rect::from_min_size(row_top, Vec2::new(2.5, row_h)),
                            CornerRadius::ZERO,
                            t.find_active,
                        );
                    } else if is_selected {
                        ui.painter().rect_filled(
                            egui::Rect::from_min_size(row_top, Vec2::new(2.0, row_h)),
                            CornerRadius::ZERO,
                            t.link,
                        );
                    }
                    ui.painter().line_segment(
                        [
                            egui::pos2(row_top.x + gutter_w - 0.5, row_top.y),
                            egui::pos2(row_top.x + gutter_w - 0.5, row_top.y + row_h),
                        ],
                        Stroke::new(1.0, t.hair),
                    );
                    ui.push_id(row_idx, |ui| {
                        ui.allocate_ui_with_layout(
                            Vec2::new(row_w, row_h),
                            egui::Layout::left_to_right(Align::Center),
                            |ui| {
                                ui.spacing_mut().item_spacing = Vec2::ZERO;
                                let (gr, gresp) = ui.allocate_exact_size(
                                    Vec2::new(gutter_w, row_h),
                                    if dl.show_line_no {
                                        Sense::click()
                                    } else {
                                        Sense::hover()
                                    },
                                );
                                if dl.show_line_no {
                                    if let Some(ln) = dl.line_no {
                                        ui.painter().text(
                                            egui::pos2(gr.max.x - 14.0, gr.center().y),
                                            Align2::RIGHT_CENTER,
                                            ln.to_string(),
                                            mono(T_MONO_MICRO),
                                            if is_selected || gresp.hovered() || gresp.has_focus() {
                                                t.ink
                                            } else {
                                                t.muted
                                            },
                                        );
                                        if gresp.has_focus() {
                                            focus_ring(ui, gr, 2);
                                        }
                                        if gresp
                                            .on_hover_text(
                                                "Click to select line (Shift+click range)",
                                            )
                                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                                            .clicked()
                                        {
                                            let shift = ui.input(|i| i.modifiers.shift);
                                            clicked_line = Some((ln, dl.diff_kind == -1, shift));
                                        }
                                    }
                                }
                                ui.add_space(10.0);
                                let job = build_row_layout_job(
                                    dl,
                                    &code_font,
                                    t,
                                    &q_low,
                                    is_match,
                                    is_active_match,
                                );
                                ui.add(
                                    egui::Label::new(job)
                                        .selectable(true)
                                        .wrap_mode(egui::TextWrapMode::Extend),
                                );
                            },
                        );
                    });
                }
            });

            // Softly dissolve scrolled code beneath the borderless header when find bar is closed.
            if !search_open {
                let fade_h = out.state.unclamped_offset().y.clamp(0.0, 14.0);
                if fade_h > 1.0 {
                    ui_kit::top_scroll_fade(ui.painter(), out.inner_rect, fade_h);
                }
            }
        });
    }

    if observed_top_logical.is_some() {
        fv.last_top_logical = observed_top_logical;
    }

    clicked_line
}
