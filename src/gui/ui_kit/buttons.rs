// Unified button, icon button, and copy-feedback button primitives.
use super::chrome::{focus_ring, focus_ring_color};
use crate::gui::theme::*;
use eframe::egui::{self, Align2, CornerRadius, Sense, Vec2};

pub(crate) fn button(
    ui: &mut egui::Ui,
    salt: &str,
    label: &str,
    icon: Option<Ico>,
    primary: bool,
) -> bool {
    let font = fm(T_SMALL);
    let tw = measure_text_w(ui, label, font.clone());
    let icon_w = if icon.is_some() { 20.0 } else { 0.0 };
    let bw = (tw + icon_w + 26.0).max(60.0);
    let enabled = ui.is_enabled();
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, _) = ui.allocate_exact_size(Vec2::new(bw, 32.0), Sense::hover());
    let resp = ui.interact(rect, ui.make_persistent_id(("uk-btn", salt)), sense);
    let active = enabled && (resp.hovered() || resp.has_focus());
    let (fill, fg) = if !enabled {
        (theme().track, theme().faint)
    } else if primary {
        (
            if active {
                theme().send_hover
            } else {
                theme().link
            },
            theme().primary_fg,
        )
    } else {
        (
            if active {
                theme().sel_side
            } else {
                theme().chip_subtle
            },
            if active { theme().ink } else { theme().soft },
        )
    };
    ui.painter()
        .rect_filled(rect, CornerRadius::same(theme().r_ctrl), fill);
    let x0 = rect.center().x - (tw + icon_w) * 0.5;
    if let Some(ico) = icon {
        stroke_icon(
            ui.painter(),
            egui::pos2(x0 + 7.0, rect.center().y),
            15.0,
            ico,
            fg,
        );
    }
    ui.painter().text(
        egui::pos2(x0 + icon_w, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        font,
        fg,
    );
    if enabled && resp.has_focus() {
        if primary {
            focus_ring_color(ui, rect, theme().r_ctrl, theme().primary_fg);
        } else {
            focus_ring(ui, rect, theme().r_ctrl);
        }
    }
    if !enabled {
        false
    } else {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
            .clicked()
    }
}

pub(crate) fn button_destructive(ui: &mut egui::Ui, salt: &str, label: &str) -> bool {
    let font = fm(T_SMALL);
    let tw = measure_text_w(ui, label, font.clone());
    let bw = (tw + 26.0).max(60.0);
    let enabled = ui.is_enabled();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(bw, 32.0), Sense::hover());
    let resp = ui.interact(
        rect,
        ui.make_persistent_id(("uk-btn-del", salt)),
        if enabled { Sense::click() } else { Sense::hover() },
    );
    let active = enabled && (resp.hovered() || resp.has_focus());
    let (fill, fg) = if !enabled {
        (theme().track, theme().faint)
    } else {
        let f = if active {
            theme().destructive_hover
        } else {
            theme().destructive
        };
        (f, theme().destructive_fg)
    };
    ui.painter()
        .rect_filled(rect, CornerRadius::same(theme().r_ctrl), fill);
    ui.painter()
        .text(rect.center(), Align2::CENTER_CENTER, label, font, fg);
    if enabled && resp.has_focus() {
        focus_ring_color(ui, rect, theme().r_ctrl, theme().destructive_fg);
    }
    if !enabled {
        false
    } else {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
            .clicked()
    }
}

pub(crate) fn outline_button(
    ui: &mut egui::Ui,
    salt: &str,
    label: &str,
    icon: Option<Ico>,
    width: f32,
    height: f32,
) -> bool {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    let resp = ui
        .interact(rect, ui.make_persistent_id(("uk-out", salt)), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let active = resp.hovered() || resp.has_focus();
    ui.painter().rect_filled(
        rect,
        CornerRadius::same(theme().r_ctrl),
        if active {
            theme().sel_side
        } else {
            theme().chip_subtle
        },
    );
    let font = fm(T_SMALL);
    let tw = measure_text_w(ui, label, font.clone());
    let icon_w = if icon.is_some() { 20.0 } else { 0.0 };
    let x0 = rect.center().x - (tw + icon_w) * 0.5;
    let fg = if active { theme().ink } else { theme().soft };
    if let Some(ico) = icon {
        stroke_icon(
            ui.painter(),
            egui::pos2(x0 + 7.0, rect.center().y),
            15.0,
            ico,
            if active { theme().ink } else { theme().muted },
        );
    }
    ui.painter().text(
        egui::pos2(x0 + icon_w, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        font,
        fg,
    );
    if resp.has_focus() {
        focus_ring(ui, rect, theme().r_ctrl);
    }
    resp.clicked()
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn icon_button_at(
    ui: &mut egui::Ui,
    rect: egui::Rect,
    salt: impl std::hash::Hash + std::fmt::Debug,
    icon: Ico,
    ico_size: f32,
    active: bool,
    danger: bool,
    enabled: bool,
    tip: &str,
) -> bool {
    let mut resp = ui.interact(
        rect,
        ui.make_persistent_id(("uk-ico", salt)),
        if enabled { Sense::click() } else { Sense::hover() },
    );
    if !tip.is_empty() {
        resp = resp.on_hover_text(tip);
    }
    if enabled {
        resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    }
    let hovered = enabled && (resp.hovered() || resp.has_focus());
    let rad = if rect.width() <= 26.0 {
        theme().r_chip
    } else {
        theme().r_ctrl
    };
    if enabled && (active || hovered) {
        let fill = if danger && hovered {
            with_alpha(theme().red, 30)
        } else if active {
            theme().sel_side
        } else {
            theme().hover_side
        };
        ui.painter()
            .rect_filled(rect, CornerRadius::same(rad), fill);
    }
    let col = if !enabled {
        theme().faint
    } else if danger && hovered {
        theme().red
    } else if active || hovered {
        theme().ink
    } else {
        theme().muted
    };
    stroke_icon(ui.painter(), rect.center(), ico_size, icon, col);
    if enabled && resp.has_focus() {
        focus_ring(ui, rect, rad);
    }
    enabled && resp.clicked()
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn icon_button(
    ui: &mut egui::Ui,
    salt: impl std::hash::Hash + std::fmt::Debug,
    icon: Ico,
    size: f32,
    ico_size: f32,
    active: bool,
    danger: bool,
    enabled: bool,
    tip: &str,
) -> bool {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    icon_button_at(ui, rect, salt, icon, ico_size, active, danger, enabled, tip)
}

pub(crate) fn copy_icon_button(
    ui: &mut egui::Ui,
    salt: impl std::hash::Hash + std::fmt::Debug,
    copied: bool,
    tip: &str,
) -> bool {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(26.0), Sense::hover());
    let resp = ui
        .interact(rect, ui.make_persistent_id(("uk-copy-i", salt)), Sense::click())
        .on_hover_text(if copied { "Copied" } else { tip })
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let hov = resp.hovered() || resp.has_focus();
    if hov {
        ui.painter().rect_filled(
            rect,
            CornerRadius::same(theme().r_chip),
            theme().hover_side,
        );
    }
    let (ico, col) = if copied {
        (Ico::Check, theme().ok)
    } else {
        (Ico::Copy, if hov { theme().ink } else { theme().muted })
    };
    stroke_icon(ui.painter(), rect.center(), 14.0, ico, col);
    if resp.has_focus() {
        focus_ring(ui, rect, theme().r_chip);
    }
    resp.clicked()
}

pub(crate) fn copy_button(
    ui: &mut egui::Ui,
    salt: impl std::hash::Hash + std::fmt::Debug,
    copied: bool,
) -> bool {
    let label = if copied { "Copied" } else { "Copy" };
    let font = fm(T_CAPTION);
    // Keep constant width between "Copy" and "Copied" so code headers never jump.
    let w = measure_text_w(ui, "Copied", font.clone()) + 28.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 24.0), Sense::hover());
    let resp = ui
        .interact(rect, ui.make_persistent_id(("uk-copy", salt)), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let hov = resp.hovered() || resp.has_focus();
    if hov {
        ui.painter().rect_filled(
            rect,
            CornerRadius::same(theme().r_chip),
            theme().hover_side,
        );
    }
    let (ico, col) = if copied {
        (Ico::Check, theme().ok)
    } else {
        (Ico::Copy, if hov { theme().ink } else { theme().muted })
    };
    stroke_icon(
        ui.painter(),
        egui::pos2(rect.min.x + 11.0, rect.center().y),
        13.0,
        ico,
        col,
    );
    ui.painter().text(
        egui::pos2(rect.min.x + 22.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        font,
        col,
    );
    if resp.has_focus() {
        focus_ring(ui, rect, theme().r_chip);
    }
    resp.clicked()
}
