// Unified text input, checkbox/radio, search bar, and in-view find bar primitives.
use super::buttons::icon_button_at;
use crate::gui::theme::*;
use eframe::egui::{
    self, Align, Align2, CornerRadius, Frame, Layout, Margin, RichText, Sense, Vec2,
};

pub(crate) fn choice_menu<'a, T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    salt: &str,
    label: &str,
    selected: Option<T>,
    choices: &[(&'a str, T)],
) -> Option<(&'a str, T)> {
    let t = theme();
    let font = fm(T_SMALL);
    let text = choices
        .iter()
        .find(|(_, value)| Some(*value) == selected)
        .map_or(label, |(name, _)| *name);
    let choice_width = choices
        .iter()
        .map(|(name, _)| measure_text_w(ui, name, font.clone()))
        .fold(0.0_f32, f32::max);
    let trigger_width = measure_text_w(ui, text, font.clone()) + 34.0;
    let row_width = (choice_width + 8.0).max(trigger_width - 8.0);

    let previous = ui.style().clone();
    let style = ui.style_mut();
    style.spacing.interact_size.y = 28.0;
    style.spacing.button_padding = Vec2::new(8.0, 4.0);
    style.spacing.icon_width = 14.0;
    style.visuals.widgets.inactive.weak_bg_fill = egui::Color32::TRANSPARENT;
    style.visuals.widgets.open.weak_bg_fill = t.hover_side;
    style.visuals.widgets.hovered.expansion = 0.0;
    let result = egui::ComboBox::from_id_salt(salt)
        .selected_text(RichText::new(text).font(font).color(t.soft))
        .width(trigger_width)
        .truncate()
        .icon(move |ui, rect, _, _| {
            stroke_icon(ui.painter(), rect.center(), 14.0, Ico::ChevDown, t.muted);
        })
        .popup_style(egui::style::StyleModifier::new(move |style| {
            style.spacing.menu_margin = Margin::same(4);
            style.spacing.button_padding = Vec2::new(4.0, 3.0);
            style.spacing.item_spacing.y = 2.0;
            style.visuals.window_stroke = egui::Stroke::NONE;
            style.visuals.selection.bg_fill = t.hover_side;
            style.visuals.selection.stroke = egui::Stroke::new(1.0, t.ink);
            style.visuals.widgets.hovered.expansion = 0.0;
        }))
        .show_ui(ui, |ui| {
            let mut next = None;
            for &(name, value) in choices {
                let row = egui::Button::selectable(
                    selected == Some(value),
                    RichText::new(name).font(f(T_SMALL)),
                )
                .min_size(Vec2::new(row_width, 26.0))
                .corner_radius(t.r_chip)
                .stroke(egui::Stroke::NONE);
                if ui.add(row).clicked() {
                    next = Some((name, value));
                }
            }
            next
        });
    ui.set_style(previous);
    result.inner.flatten()
}

pub(crate) fn paint_checkbox(
    painter: &egui::Painter,
    center: egui::Pos2,
    checked: bool,
    hovered: bool,
) {
    let t = theme();
    let r = egui::Rect::from_center_size(center, egui::Vec2::splat(16.0));
    let cr = CornerRadius::same(t.r_chip.min(4));
    if checked {
        painter.rect_filled(r, cr, t.link);
        stroke_icon(painter, r.center(), 12.0, Ico::Check, t.primary_fg);
    } else {
        painter.rect_filled(r, cr, if hovered { t.sel_side } else { t.chip_subtle });
    }
}

pub(crate) fn paint_radio(
    painter: &egui::Painter,
    center: egui::Pos2,
    selected: bool,
    hovered: bool,
) {
    let t = theme();
    if selected {
        painter.circle_filled(center, 8.0, t.link);
        painter.circle_filled(center, 3.2, t.primary_fg);
    } else {
        painter.circle_filled(
            center,
            7.5,
            if hovered { t.sel_side } else { t.chip_subtle },
        );
    }
}

/// Canonical borderless frame for single-line / multi-line form inputs across the app.
/// Uses pure recessed surface contrast (`bg` -> `hover_bg` on raised cards; `pill_fill` -> `sel_side`
/// on `bg`/`side`; `err_bg` on error) with zero borders.
pub(crate) fn text_input_frame(focused: bool, error: bool, on_raised: bool) -> Frame {
    let t = theme();
    let fill = if error {
        t.err_bg
    } else if on_raised {
        if focused {
            t.hover_bg
        } else {
            t.bg
        }
    } else if focused {
        t.sel_side
    } else if t.is_light {
        t.hover_side
    } else {
        t.surface_ctrl
    };
    Frame::new()
        .fill(fill)
        .corner_radius(CornerRadius::same(t.r_ctrl))
        .inner_margin(Margin::symmetric(10, 7))
}

/// Move a `TextEdit`'s caret to the end of `text` after programmatic mutation.
pub(crate) fn set_text_edit_cursor_end(ctx: &egui::Context, id: egui::Id, text: &str) {
    let mut state = egui::text_edit::TextEditState::load(ctx, id).unwrap_or_default();
    let end = egui::text::CCursor::new(text.chars().count());
    state
        .cursor
        .set_char_range(Some(egui::text::CCursorRange::one(end)));
    state.store(ctx, id);
}

/// Reset a `TextEdit`'s undo history and move its caret to the end of `text`
/// (e.g. when switching drafts or threads).
pub(crate) fn reset_text_edit_state(ctx: &egui::Context, id: egui::Id, text: &str) {
    let mut state = egui::text_edit::TextEditState::load(ctx, id).unwrap_or_default();
    let end = egui::text::CCursor::new(text.chars().count());
    state
        .cursor
        .set_char_range(Some(egui::text::CCursorRange::one(end)));
    state.clear_undoer();
    state.store(ctx, id);
}

pub(crate) fn text_input(
    ui: &mut egui::Ui,
    salt: &str,
    w: f32,
    buf: &mut String,
    hint: &str,
    password: bool,
) -> egui::Response {
    let id = ui.make_persistent_id(("uk-text", salt));
    let focused = ui.memory(|m| m.has_focus(id));
    let te = egui::TextEdit::singleline(buf)
        .id(id)
        .hint_text(RichText::new(hint).font(f(T_SMALL)).color(theme().faint))
        .font(f(T_SMALL))
        .text_color(theme().ink)
        .align(Align2::LEFT_CENTER)
        .desired_width(w.max(80.0))
        .password(password)
        .frame(text_input_frame(focused, false, true));
    ui.add(te)
}

pub(crate) struct SearchBarOutput {
    pub(crate) response: egui::Response,
    pub(crate) cleared: bool,
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn search_bar(
    ui: &mut egui::Ui,
    salt: &str,
    buf: &mut String,
    hint: &str,
    width: f32,
    height: f32,
    focus_req: &mut bool,
    shortcut_hint: Option<&str>,
    on_raised: bool,
) -> SearchBarOutput {
    let w = width.max(100.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, height), Sense::hover());
    let id = ui.make_persistent_id(("uk-search", salt));
    let focused = ui.memory(|m| m.has_focus(id));
    let focus_vis = focused || *focus_req;
    let hovered = ui.rect_contains_pointer(rect);
    let has_text = !buf.is_empty();
    let t = theme();
    let fill = if on_raised {
        if focus_vis {
            t.hover_bg
        } else if hovered {
            t.hover_side
        } else {
            t.bg
        }
    } else if focus_vis {
        t.sel_side
    } else if hovered || has_text {
        if t.is_light {
            t.sel_side
        } else {
            t.hover_side
        }
    } else if t.is_light {
        t.hover_side
    } else {
        t.surface_ctrl
    };
    ui.painter()
        .rect_filled(rect, CornerRadius::same(t.r_ctrl), fill);
    let icon_rect = egui::Rect::from_min_size(rect.min, Vec2::new(30.0, rect.height()));
    let icon_resp = ui.interact(
        icon_rect,
        ui.make_persistent_id(("uk-search-ico", salt)),
        Sense::click(),
    );
    stroke_icon(
        ui.painter(),
        egui::pos2(rect.min.x + 15.0, rect.center().y),
        15.0,
        Ico::Search,
        if focus_vis { t.soft } else { t.muted },
    );
    if icon_resp.clicked() {
        ui.memory_mut(|m| m.request_focus(id));
    }
    let right_pad = if has_text || shortcut_hint.is_some() {
        30.0
    } else {
        8.0
    };
    let te_rect = egui::Rect::from_min_max(
        egui::pos2(rect.min.x + 30.0, rect.min.y),
        egui::pos2((rect.max.x - right_pad).max(rect.min.x + 48.0), rect.max.y),
    );
    // Use `new_child` inside the already-allocated `rect` so the parent layout's cursor
    // never gets overwritten by `te_rect` (which previously caused adjacent buttons to overlap).
    let mut te_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(te_rect)
            .layout(Layout::left_to_right(Align::Center)),
    );
    let response = te_ui.add(
        egui::TextEdit::singleline(buf)
            .id(id)
            .hint_text(RichText::new(hint).font(f(T_SMALL)).color(t.muted))
            .font(f(T_SMALL))
            .text_color(t.ink)
            .align(Align2::LEFT_CENTER)
            .min_size(Vec2::new(te_rect.width(), rect.height()))
            .desired_width(te_rect.width())
            .frame(Frame::NONE),
    );
    if *focus_req {
        response.request_focus();
        *focus_req = false;
    }
    let mut cleared = false;
    if !buf.is_empty() {
        let cr = egui::Rect::from_center_size(
            egui::pos2(rect.max.x - 15.0, rect.center().y),
            Vec2::splat(22.0),
        );
        if icon_button_at(
            ui,
            cr,
            ("uk-search-clr", salt),
            Ico::X,
            13.0,
            false,
            false,
            true,
            "Clear",
        ) {
            buf.clear();
            cleared = true;
            ui.memory_mut(|m| m.request_focus(id));
            ui.ctx().request_discard("search-clear");
        }
    } else if let Some(key_lbl) = shortcut_hint {
        let kr = egui::Rect::from_center_size(
            egui::pos2(rect.max.x - 16.0, rect.center().y),
            Vec2::splat(22.0),
        );
        ui.painter()
            .rect_filled(kr, CornerRadius::same(t.r_chip), t.chip_subtle);
        ui.painter().text(
            kr.center(),
            Align2::CENTER_CENTER,
            key_lbl,
            fm(T_CAPTION),
            t.muted,
        );
    }
    if response.changed() && buf.is_empty() != !has_text {
        ui.ctx().request_discard("search-clear-toggle");
    }
    SearchBarOutput { response, cleared }
}

pub(crate) struct FindBarAction {
    pub(crate) changed: bool,
    pub(crate) step: isize,
    pub(crate) close: bool,
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn find_bar(
    ui: &mut egui::Ui,
    salt: &str,
    query: &mut String,
    focus_req: &mut bool,
    match_count: usize,
    current_idx: usize,
    hint: &str,
) -> FindBarAction {
    let mut changed = false;
    let mut step = 0isize;
    let mut close = false;
    let sid = ui.make_persistent_id(("uk-find-in", salt));
    let focused = ui.memory(|m| m.has_focus(sid));
    if focused {
        let enter_step = ui.input_mut(|i| {
            if !i.modifiers.ctrl && !i.modifiers.alt && !i.modifiers.mac_cmd {
                if i.consume_key(egui::Modifiers::SHIFT, egui::Key::Enter) {
                    Some(-1isize)
                } else if i.consume_key(egui::Modifiers::NONE, egui::Key::Enter) {
                    Some(1isize)
                } else {
                    None
                }
            } else {
                None
            }
        });
        if let Some(st) = enter_step {
            step = st;
        }
    }
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
        let input_w = (ui.available_width() - 196.0).clamp(110.0, 260.0);
        let resp = ui.add(
            egui::TextEdit::singleline(query)
                .id(sid)
                .hint_text(RichText::new(hint).font(f(T_SMALL)).color(theme().muted))
                .font(f(T_SMALL))
                .text_color(theme().ink)
                .align(Align2::LEFT_CENTER)
                .desired_width(input_w)
                .frame(
                    text_input_frame(focused || *focus_req, false, false)
                        .inner_margin(Margin::symmetric(10, 5)),
                ),
        );
        if *focus_req {
            resp.request_focus();
            *focus_req = false;
        }
        if resp.changed() {
            changed = true;
        }
        let counter = if query.trim().is_empty() {
            String::new()
        } else if match_count == 0 {
            "0 matches".to_string()
        } else {
            format!("{} / {}", current_idx.min(match_count - 1) + 1, match_count)
        };
        if !counter.is_empty() {
            ui.label(RichText::new(counter).font(f(T_CAPTION)).color(
                if match_count == 0 {
                    theme().red
                } else {
                    theme().muted
                },
            ));
        }
        let has_hits = match_count > 0;
        let btn = |ui: &mut egui::Ui, sub: &str, ico: Ico, en: bool, tip: &str| -> bool {
            let (r, _) = ui.allocate_exact_size(Vec2::splat(26.0), Sense::hover());
            let clicked = icon_button_at(ui, r, (salt, sub), ico, 15.0, false, false, en, tip);
            clicked
        };
        if btn(ui, "prev", Ico::ChevUp, has_hits, "Previous (Shift+Enter)") {
            step = -1;
        }
        if btn(ui, "next", Ico::ChevDown, has_hits, "Next (Enter)") {
            step = 1;
        }
        if btn(ui, "close", Ico::X, true, "Close find (Esc)") {
            close = true;
        }
    });
    FindBarAction {
        changed,
        step,
        close,
    }
}
