// Unified segmented tabs/controls, chip flows, keyboard badges, monogram tiles, and context rings.
use super::chrome::focus_ring;
use crate::gui::theme::*;
use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, Layout, RichText, Sense, Stroke, Vec2,
};

pub(crate) fn paint_monogram_tile(
    painter: &egui::Painter,
    rect: egui::Rect,
    name: &str,
    font_size: f32,
    radius: u8,
) {
    painter.rect_filled(rect, CornerRadius::same(radius), theme().press_side);
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        monogram(name),
        fm(font_size),
        theme().soft,
    );
}

pub(crate) fn paint_segmented_track(painter: &egui::Painter, rect: egui::Rect) {
    let t = theme();
    let fill = if t.is_light {
        t.hover_side
    } else {
        t.pill_fill(14)
    };
    painter.rect_filled(rect, CornerRadius::same(t.r_ctrl), fill);
}

pub(crate) fn paint_segmented_pill(
    painter: &egui::Painter,
    rect: egui::Rect,
    selected: bool,
    hovered: bool,
) {
    let t = theme();
    let cr = CornerRadius::same(t.r_chip);
    if selected {
        painter.rect_filled(rect, cr, if t.is_light { t.raised } else { t.sel_side });
    } else if hovered {
        painter.rect_filled(rect, cr, t.hover_tint);
    }
}

/// Interactive horizontal segmented pill control.
/// When `width` is `Some(w)`, stretches evenly across `w`; when `None`, sizes tightly to labels.
pub(crate) fn segmented_control<T: PartialEq + Copy>(
    ui: &mut egui::Ui,
    salt: &str,
    items: &[(&str, T)],
    current: Option<T>,
    width: Option<f32>,
    height: f32,
) -> Option<T> {
    if items.is_empty() {
        return None;
    }
    let pad = 2.0f32;
    let (track_w, widths): (f32, Vec<f32>) = if let Some(w) = width {
        let seg = ((w - pad * 2.0) / items.len() as f32).max(32.0);
        (w, vec![seg; items.len()])
    } else {
        let ws: Vec<f32> = items
            .iter()
            .map(|(lbl, _)| measure_text_w(ui, lbl, fm(T_MICRO)) + 20.0)
            .collect();
        (ws.iter().sum::<f32>() + pad * 2.0, ws)
    };
    let (track_r, _) = ui.allocate_exact_size(Vec2::new(track_w, height), Sense::hover());
    paint_segmented_track(ui.painter(), track_r);
    let mut picked = None;
    let mut x = track_r.min.x + pad;
    for (idx, ((label, val), seg_w)) in items.iter().zip(widths.iter()).enumerate() {
        let seg_r = egui::Rect::from_min_size(
            egui::pos2(x, track_r.min.y + pad),
            Vec2::new(*seg_w, (track_r.height() - pad * 2.0).max(16.0)),
        );
        x += *seg_w;
        let selected = current == Some(*val);
        let resp = ui
            .interact(
                seg_r,
                ui.make_persistent_id(("uk-seg", salt, idx)),
                Sense::click(),
            )
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let active = resp.hovered() || resp.has_focus();
        paint_segmented_pill(ui.painter(), seg_r, selected, active);
        ui.painter().text(
            seg_r.center(),
            Align2::CENTER_CENTER,
            *label,
            if selected { fm(T_MICRO) } else { f(T_MICRO) },
            if selected || active {
                theme().ink
            } else {
                theme().muted
            },
        );
        if resp.has_focus() {
            focus_ring(ui, seg_r, theme().r_chip);
        }
        if resp.clicked() {
            picked = Some(*val);
        }
    }
    picked
}

pub(crate) fn panel_tabs<T: PartialEq + Copy>(
    ui: &mut egui::Ui,
    tabs: &[(&str, Ico, Option<usize>, bool, T)],
    current: T,
    rect: egui::Rect,
) -> Option<T> {
    let font = fm(T_CAPTION);
    let total_label_width: f32 = tabs
        .iter()
        .map(|(label, ..)| measure_text_w(ui, label, font.clone()))
        .sum();
    let show_icons = total_label_width + tabs.len() as f32 * 34.0 <= rect.width();
    let gaps = 3.0 * tabs.len().saturating_sub(1) as f32;
    let padding = if show_icons {
        31.0
    } else {
        ((rect.width() - total_label_width - gaps) / tabs.len().max(1) as f32).clamp(0.0, 17.0)
    };
    let mut picked = None;
    let mut x = rect.left();
    let t = theme();
    for (index, (label, icon, count, unseen, value)) in tabs.iter().enumerate() {
        let selected = current == *value;
        let label_width = measure_text_w(ui, label, font.clone());
        let tab = egui::Rect::from_min_size(
            egui::pos2(x, rect.top()),
            Vec2::new(label_width + padding, rect.height()),
        );
        x = tab.right() + 3.0;
        let resp = ui
            .interact(
                tab,
                ui.make_persistent_id(("panel-tab", index)),
                Sense::click(),
            )
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let hovered = resp.hovered() || resp.has_focus();
        let fg = if selected || hovered { t.ink } else { t.muted };
        if selected || hovered {
            ui.painter().rect_filled(
                tab,
                CornerRadius::same(t.r_ctrl),
                if selected { t.sel_side } else { t.hover_side },
            );
        }
        let icon_pos = egui::pos2(tab.left() + 13.0, tab.center().y);
        if show_icons {
            stroke_icon(ui.painter(), icon_pos, 14.0, *icon, fg);
        }
        if *unseen {
            let dot = if show_icons {
                icon_pos + Vec2::new(6.0, -6.0)
            } else {
                egui::pos2(tab.right() - 4.0, tab.center().y - 5.0)
            };
            ui.painter().circle_filled(dot, 2.3, t.link);
        }
        let label_x = tab.left() + if show_icons { 24.0 } else { padding * 0.5 };
        ui.painter().text(
            egui::pos2(label_x, tab.center().y),
            Align2::LEFT_CENTER,
            *label,
            font.clone(),
            fg,
        );
        if resp.has_focus() {
            focus_ring(ui, tab, t.r_ctrl);
        }
        let resp = if let Some(count) = count.filter(|count| *count > 0) {
            resp.on_hover_text(format!("{label} ({count})"))
        } else {
            resp
        };
        if resp.clicked() {
            picked = Some(*value);
        }
    }
    picked
}

pub(crate) fn chip_flow<T: PartialEq + Copy>(
    ui: &mut egui::Ui,
    salt: &str,
    items: &[(&str, T)],
    current: Option<T>,
    max_w: f32,
    right: bool,
) -> Option<T> {
    let pad = 2.0f32;
    let total_seg_w: f32 = items
        .iter()
        .map(|(lbl, _)| measure_text_w(ui, lbl, fm(T_MICRO)) + 20.0)
        .sum::<f32>()
        + pad * 2.0;
    if items.len() >= 2 && total_seg_w <= max_w.max(80.0) {
        return segmented_control(ui, salt, items, current, None, 32.0);
    }
    let mut picked = None;
    let font = f(T_MICRO);
    let layout = if right {
        Layout::right_to_left(Align::Center).with_main_wrap(true)
    } else {
        Layout::left_to_right(Align::Center).with_main_wrap(true)
    };
    let draw_chip = |ui: &mut egui::Ui, idx: usize, label: &str, val: T| -> bool {
        let selected = current == Some(val);
        let tw = measure_text_w(ui, label, fm(T_MICRO));
        let (r, _) = ui.allocate_exact_size(Vec2::new(tw + 20.0, 32.0), Sense::hover());
        let resp = ui
            .interact(
                r,
                ui.make_persistent_id(("uk-chip", salt, idx)),
                Sense::click(),
            )
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let active = resp.hovered() || resp.has_focus();
        let (fill, fg) = if selected {
            (theme().sel_side, theme().ink)
        } else if active {
            (theme().hover_side, theme().ink)
        } else {
            (theme().chip_subtle, theme().muted)
        };
        let chip_font = if selected { fm(T_MICRO) } else { font.clone() };
        ui.painter()
            .rect_filled(r, CornerRadius::same(theme().r_ctrl), fill);
        ui.painter()
            .text(r.center(), Align2::CENTER_CENTER, label, chip_font, fg);
        if resp.has_focus() {
            focus_ring(ui, r, theme().r_ctrl);
        }
        resp.clicked()
    };
    ui.allocate_ui_with_layout(Vec2::new(max_w.max(80.0), 0.0), layout, |ui| {
        ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
        if right {
            for (idx, (label, val)) in items.iter().enumerate().rev() {
                if draw_chip(ui, idx, label, *val) {
                    picked = Some(*val);
                }
            }
        } else {
            for (idx, (label, val)) in items.iter().enumerate() {
                if draw_chip(ui, idx, label, *val) {
                    picked = Some(*val);
                }
            }
        }
    });
    picked
}

pub(crate) fn kbd_badge(ui: &mut egui::Ui, label: &str) {
    let font = fm(T_CAPTION);
    if label.starts_with('/') || !label.contains('+') {
        let tw = measure_text_w(ui, label, font.clone());
        let (r, _) = ui.allocate_exact_size(Vec2::new((tw + 14.0).max(24.0), 24.0), Sense::hover());
        ui.painter()
            .rect_filled(r, CornerRadius::same(theme().r_chip), theme().chip_subtle);
        ui.painter()
            .text(r.center(), Align2::CENTER_CENTER, label, font, theme().soft);
        return;
    }
    let rtl = ui.layout().main_dir() == egui::Direction::RightToLeft;
    let parts: Vec<&str> = label.split('+').map(str::trim).collect();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(4.0, 0.0);
        let iter: Vec<&str> = if rtl {
            parts.into_iter().rev().collect()
        } else {
            parts
        };
        for (i, p) in iter.into_iter().enumerate() {
            if i > 0 {
                ui.label(RichText::new("+").font(f(T_CAPTION)).color(theme().faint));
            }
            let tw = measure_text_w(ui, p, font.clone());
            let (r, _) =
                ui.allocate_exact_size(Vec2::new((tw + 14.0).max(24.0), 24.0), Sense::hover());
            ui.painter()
                .rect_filled(r, CornerRadius::same(theme().r_chip), theme().chip_subtle);
            ui.painter().text(
                r.center(),
                Align2::CENTER_CENTER,
                p,
                font.clone(),
                theme().soft,
            );
        }
    });
}

pub(crate) fn pill_badge(ui: &mut egui::Ui, label: &str, bg: Color32, fg: Color32) {
    let font = fm(T_CAPTION);
    let tw = measure_text_w(ui, label, font.clone());
    let (r, _) = ui.allocate_exact_size(Vec2::new(tw + 12.0, 20.0), Sense::hover());
    ui.painter()
        .rect_filled(r, CornerRadius::same(theme().r_chip.min(4)), bg);
    ui.painter()
        .text(r.center(), Align2::CENTER_CENTER, label, font, fg);
}

pub(crate) fn subtle_chip(ui: &mut egui::Ui, label: &str) {
    pill_badge(ui, label, theme().chip_subtle, theme().soft);
}

pub(crate) fn paint_context_ring(
    painter: &egui::Painter,
    center: egui::Pos2,
    radius: f32,
    ratio: f32,
    stroke_w: f32,
    track: Color32,
    fill: Color32,
) {
    painter.circle_stroke(center, radius, Stroke::new(stroke_w, track));
    let clamped = ratio.clamp(0.0, 1.0);
    if clamped > 0.005 {
        let steps = 24usize;
        let start = -std::f32::consts::FRAC_PI_2;
        let end = start + std::f32::consts::TAU * clamped;
        let pts: Vec<egui::Pos2> = (0..=steps)
            .map(|i| {
                let a = start + (end - start) * (i as f32 / steps as f32);
                egui::pos2(center.x + radius * a.cos(), center.y + radius * a.sin())
            })
            .collect();
        painter.add(egui::Shape::line(pts, Stroke::new(stroke_w, fill)));
    }
}
