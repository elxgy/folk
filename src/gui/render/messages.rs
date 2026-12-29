// Turn-level message surfaces: user bubbles, assistant finals with hover-revealed actions,
// turn summaries, compaction dividers, and structured error cards.
use super::markdown::{hash_str, markdown_stream};
use super::MessageActions;
use crate::gui::theme::*;
use crate::gui::ui_kit;
use eframe::egui::{self, Align, Align2, CornerRadius, Frame, Margin, RichText, Sense, Stroke, Vec2};
use std::time::{Duration, Instant};

fn copied_recently(ui: &egui::Ui, id: egui::Id) -> bool {
    let now = Instant::now();
    let copied_at = ui.data(|d| d.get_temp::<Instant>(id));
    let showing = copied_at
        .map(|t| now.saturating_duration_since(t) < Duration::from_millis(1500))
        .unwrap_or(false);
    if let Some(t) = copied_at {
        if showing {
            let rem = Duration::from_millis(1500).saturating_sub(now.saturating_duration_since(t));
            ui.ctx()
                .request_repaint_after(rem + Duration::from_millis(30));
        }
    }
    showing
}

fn mark_copied(ui: &egui::Ui, id: egui::Id) {
    ui.data_mut(|d| d.insert_temp(id, Instant::now()));
    ui.ctx().request_repaint_after(Duration::from_millis(1550));
}

// Shrink-to-fit, right-aligned raised bubble (selectable text, T3 --message-surface + dark sheen).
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
        let sum: f32 = badges
            .iter()
            .map(|(k, n)| {
                let s = format!("{k} {n}");
                measure_text_w(ui, &s, f(T_CAPTION)) + 20.0
            })
            .sum();
        let gaps = badges.len().saturating_sub(1) as f32 * 6.0;
        (sum + gaps).min(max_w)
    };
    let thumbs: Vec<(String, std::path::PathBuf, egui::TextureId, f32, f32)> = badges
        .iter()
        .filter(|(k, _)| k == "IMG")
        .filter_map(|(_, name)| {
            let (p, tid, [tw, th]) = thumb_lookup(name)?;
            let aspect = if th > 0 { tw as f32 / th as f32 } else { 1.0 };
            let mw = 180.0_f32.min(max_w);
            let mh = 120.0_f32;
            let (dw, dh) = if aspect >= mw / mh {
                (mw, (mw / aspect).max(24.0))
            } else {
                ((mh * aspect).max(24.0), mh)
            };
            Some((name.clone(), p, tid, dw, dh))
        })
        .collect();
    let thumbs_w: f32 = if thumbs.is_empty() {
        0.0
    } else {
        let sum: f32 = thumbs.iter().map(|(_, _, _, dw, _)| *dw).sum();
        let gaps = thumbs.len().saturating_sub(1) as f32 * 8.0;
        (sum + gaps).min(max_w)
    };
    let inner_w = text_w.max(badge_w).max(thumbs_w).min(max_w).max(20.0);
    let stroke = if is_find_active {
        Stroke::new(1.5, theme().find_active)
    } else {
        Stroke::NONE
    };
    ui.with_layout(egui::Layout::right_to_left(Align::TOP), |ui| {
        let bubble = Frame::new()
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
                                                    .font(fm(T_CAPTION))
                                                    .color(if k == "IMG" {
                                                        theme().link_prose
                                                    } else {
                                                        theme().badge_accent
                                                    }),
                                            );
                                            ui.label(
                                                RichText::new(name)
                                                    .font(f(T_CAPTION))
                                                    .color(theme().soft),
                                            );
                                        });
                                    });
                            }
                        });
                        if !thumbs.is_empty() {
                            ui.add_space(6.0);
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = Vec2::new(8.0, 6.0);
                                for (name, path, tid, dw, dh) in &thumbs {
                                    let (tr, tresp) = ui.allocate_exact_size(
                                        Vec2::new(*dw, *dh),
                                        Sense::click(),
                                    );
                                    let tresp = tresp
                                        .on_hover_text(format!("View {name}"))
                                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                                    egui::Image::from_texture((*tid, Vec2::new(*dw, *dh)))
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
                                        actions.open_image = Some((path.clone(), name.clone()));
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
        ui_kit::paint_top_sheen(ui.painter(), bubble.response.rect, theme().r_modal);
    });
    ui.add_space(16.0);
}

pub(crate) fn render_final(
    ui: &mut egui::Ui,
    idx: usize,
    rest: &str,
    col_w: f32,
    is_latest: bool,
    show_regen: bool,
) -> (bool, bool, bool) {
    let mut regen = false;
    let mut quote = false;
    let mut branch = false;
    let msg_origin = ui.cursor().min;
    ui.add_space(8.0);
    markdown_stream(ui, rest, col_w);
    ui.add_space(4.0);
    let action_y = ui.cursor().min.y;
    let msg_rect = egui::Rect::from_min_max(
        msg_origin,
        egui::pos2(msg_origin.x + col_w, action_y + 30.0),
    );
    let copy_timer_id = ui.make_persistent_id(("final-copy-ts", idx));
    let showing_copied = copied_recently(ui, copy_timer_id);
    let copy_id = ui.make_persistent_id(("uk-copy-i", ("final-copy", idx)));
    let fork_id = ui.make_persistent_id(("uk-ico", ("final-fork", idx)));
    let quote_id = ui.make_persistent_id(("uk-ico", ("final-quote", idx)));
    let regen_id = ui.make_persistent_id(("uk-ico", ("final-regen", idx)));
    let any_focused = ui.memory(|m| {
        m.focused()
            .is_some_and(|fid| fid == copy_id || fid == fork_id || fid == quote_id || fid == regen_id)
    });
    let msg_hovered = ui
        .ctx()
        .pointer_hover_pos()
        .map(|p| msg_rect.contains(p))
        .unwrap_or(false);
    let want_visible = is_latest || msg_hovered || any_focused || showing_copied;
    let vis = if is_latest {
        1.0
    } else {
        ui.ctx().animate_value_with_time(
            ui.make_persistent_id(("final-actions-vis", idx)),
            if want_visible { 1.0 } else { 0.0 },
            0.14,
        )
    };
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(4.0, 0.0);
        ui.multiply_opacity(vis);
        if ui_kit::copy_icon_button(ui, ("final-copy", idx), showing_copied, "Copy answer as markdown") {
            ui.ctx().copy_text(rest.to_string());
            mark_copied(ui, copy_timer_id);
        }
        if ui_kit::icon_button(
            ui,
            ("final-fork", idx),
            Ico::GitFork,
            26.0,
            14.0,
            false,
            false,
            true,
            "Fork thread from this answer",
        ) {
            branch = true;
        }
        if ui_kit::icon_button(
            ui,
            ("final-quote", idx),
            Ico::Reply,
            26.0,
            14.0,
            false,
            false,
            true,
            "Quote reply into composer",
        ) {
            quote = true;
        }
        if show_regen
            && ui_kit::icon_button(
                ui,
                ("final-regen", idx),
                Ico::Refresh,
                26.0,
                14.0,
                false,
                false,
                true,
                "Regenerate last answer",
            )
        {
            regen = true;
        }
    });
    ui.add_space(6.0);
    (regen, quote, branch)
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
        .stroke(Stroke::new(1.0, theme().err_border))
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
                let showing_copied = copied_recently(ui, copied_id);
                if can_retry && ui_kit::button(ui, &format!("err-retry-{err_salt}"), "Retry", None, true) {
                    retry = true;
                }
                if ui_kit::button(ui, &format!("err-settings-{err_salt}"), "Open Settings", None, false) {
                    open_settings = true;
                }
                let copy_stable_w = (measure_text_w(ui, "Copy details", fm(T_SMALL)) + 26.0)
                    .max(measure_text_w(ui, "Copied", fm(T_SMALL)) + 46.0);
                let (r, _) = ui.allocate_exact_size(Vec2::new(copy_stable_w, 32.0), Sense::hover());
                let resp = ui
                    .interact(
                        r,
                        ui.make_persistent_id(("err-copy-btn", err_salt)),
                        Sense::click(),
                    )
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                let active = resp.hovered() || resp.has_focus();
                ui.painter().rect_filled(
                    r,
                    CornerRadius::same(theme().r_ctrl),
                    if active {
                        theme().sel_side
                    } else {
                        theme().chip_subtle
                    },
                );
                let fg = if active { theme().ink } else { theme().soft };
                if showing_copied {
                    let tw = measure_text_w(ui, "Copied", fm(T_SMALL));
                    let x0 = r.center().x - (tw + 20.0) * 0.5;
                    stroke_icon(
                        ui.painter(),
                        egui::pos2(x0 + 7.0, r.center().y),
                        15.0,
                        Ico::Check,
                        theme().ok,
                    );
                    ui.painter().text(
                        egui::pos2(x0 + 20.0, r.center().y),
                        Align2::LEFT_CENTER,
                        "Copied",
                        fm(T_SMALL),
                        fg,
                    );
                } else {
                    ui.painter().text(
                        r.center(),
                        Align2::CENTER_CENTER,
                        "Copy details",
                        fm(T_SMALL),
                        fg,
                    );
                }
                if resp.has_focus() {
                    focus_ring(ui, r, theme().r_ctrl);
                }
                if resp.clicked() {
                    ui.ctx().copy_text(rest.to_string());
                    mark_copied(ui, copied_id);
                }
            });
        });
    let _ = fr;
    ui.add_space(8.0);
    (retry, open_settings)
}
