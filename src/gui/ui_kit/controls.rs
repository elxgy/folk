// Borderless T3-inspired GPUI control primitives: buttons, icon buttons, badges,
// monogram tiles, GPU arc spinner, input chrome, modal/popover shells, and dividers.
use crate::gui::theme::{
    icon, monogram, with_alpha, Ico, Theme, T_CAPTION, T_MICRO, T_MONOGRAM, T_SMALL, UI_FONT,
};
use gpui::{
    canvas, div, point, prelude::*, px, BoxShadow, Div, ElementId, FontWeight, Hsla, LineCap,
    LineJoin, PathBuilder, PathStyle, Pixels, Stateful, StrokeOptions,
};

pub(crate) fn modal_shadows(t: Theme) -> Vec<BoxShadow> {
    vec![
        BoxShadow {
            color: t.shadow,
            offset: point(px(0.0), px(12.0)),
            blur_radius: px(28.0),
            spread_radius: px(0.0),
            inset: false,
        },
        BoxShadow {
            color: with_alpha(t.shadow, if t.is_light { 24 } else { 90 }),
            offset: point(px(0.0), px(2.0)),
            blur_radius: px(6.0),
            spread_radius: px(0.0),
            inset: false,
        },
    ]
}

pub(crate) fn popup_shadows(t: Theme) -> Vec<BoxShadow> {
    vec![BoxShadow {
        color: t.shadow,
        offset: point(px(0.0), px(8.0)),
        blur_radius: px(20.0),
        spread_radius: px(0.0),
        inset: false,
    }]
}

pub(crate) fn btn(
    id: impl Into<ElementId>,
    label: impl Into<gpui::SharedString>,
    ico: Option<Ico>,
    primary: bool,
    enabled: bool,
    t: Theme,
) -> Stateful<Div> {
    let (bg, hover_bg, fg) = if !enabled {
        (t.track, t.track, t.faint)
    } else if primary {
        (t.link, t.send_hover, t.primary_fg)
    } else {
        (t.chip_subtle, t.sel_side, t.soft)
    };
    let mut el = div()
        .id(id)
        .h(px(30.0))
        .px(px(12.0))
        .rounded(px(t.r_ctrl))
        .bg(bg)
        .text_color(fg)
        .font_family(UI_FONT)
        .text_size(px(T_SMALL))
        .font_weight(FontWeight::MEDIUM)
        .flex()
        .items_center()
        .justify_center()
        .gap(px(6.0))
        .flex_shrink_0();
    if enabled {
        el = el.cursor_pointer().hover(move |s| {
            s.bg(hover_bg)
                .text_color(if primary { t.primary_fg } else { t.ink })
        });
    }
    if let Some(k) = ico {
        el = el.child(icon(k, 14.0, fg));
    }
    el.child(label.into())
}

pub(crate) fn btn_compact(
    id: impl Into<ElementId>,
    label: impl Into<gpui::SharedString>,
    ico: Option<Ico>,
    primary: bool,
    t: Theme,
) -> Stateful<Div> {
    let (bg, hover_bg, fg) = if primary {
        (t.link, t.send_hover, t.primary_fg)
    } else {
        (t.chip_subtle, t.hover_side, t.soft)
    };
    let mut el = div()
        .id(id)
        .h(px(24.0))
        .px(px(9.0))
        .rounded(px(t.r_chip))
        .bg(bg)
        .text_color(fg)
        .font_family(UI_FONT)
        .text_size(px(T_CAPTION))
        .font_weight(FontWeight::MEDIUM)
        .flex()
        .items_center()
        .gap(px(5.0))
        .flex_shrink_0()
        .cursor_pointer()
        .hover(move |s| {
            s.bg(hover_bg)
                .text_color(if primary { t.primary_fg } else { t.ink })
        });
    if let Some(k) = ico {
        el = el.child(icon(k, 12.0, fg));
    }
    el.child(label.into())
}

pub(crate) fn btn_destructive(
    id: impl Into<ElementId>,
    label: impl Into<gpui::SharedString>,
    t: Theme,
) -> Stateful<Div> {
    div()
        .id(id)
        .h(px(30.0))
        .px(px(12.0))
        .rounded(px(t.r_ctrl))
        .bg(t.destructive)
        .text_color(t.destructive_fg)
        .font_family(UI_FONT)
        .text_size(px(T_SMALL))
        .font_weight(FontWeight::MEDIUM)
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .cursor_pointer()
        .hover(move |s| s.bg(t.destructive_hover))
        .child(label.into())
}

pub(crate) fn icon_btn(
    id: impl Into<ElementId>,
    ico: Ico,
    btn_sz: f32,
    ico_sz: f32,
    active: bool,
    destructive: bool,
    t: Theme,
) -> Stateful<Div> {
    let fg = if destructive {
        t.muted
    } else if active {
        t.ink
    } else {
        t.muted
    };
    let hover_bg = if destructive {
        with_alpha(t.red, 30)
    } else {
        t.hover_side
    };
    let base_bg = if active {
        t.sel_side
    } else {
        gpui::transparent_black()
    };
    div()
        .id(id)
        .w(px(btn_sz))
        .h(px(btn_sz))
        .rounded(px(t.r_chip))
        .bg(base_bg)
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .cursor_pointer()
        .hover(move |s| s.bg(hover_bg))
        .child(icon(ico, ico_sz, fg))
}

pub(crate) fn monogram_tile(title: &str, sz: f32, t: Theme) -> Div {
    let ch = monogram(title);
    div()
        .w(px(sz))
        .h(px(sz))
        .rounded(px(t.r_chip))
        .bg(t.chip_subtle)
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .text_size(px((sz * 0.58).min(T_MONOGRAM)))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(t.soft)
        .child(ch)
}

pub(crate) fn badge(label: impl Into<gpui::SharedString>, fg: Hsla, bg: Hsla, t: Theme) -> Div {
    div()
        .px(px(6.0))
        .py(px(1.5))
        .rounded(px(t.r_chip))
        .bg(bg)
        .text_color(fg)
        .text_size(px(T_CAPTION))
        .font_weight(FontWeight::MEDIUM)
        .flex_shrink_0()
        .child(label.into())
}

pub(crate) fn input_box(focused: bool, t: Theme) -> Div {
    div()
        .w_full()
        .px(px(10.0))
        .py(px(7.0))
        .rounded(px(t.r_ctrl))
        .bg(if focused {
            with_alpha(t.link, if t.is_light { 16 } else { 22 })
        } else {
            t.surface_ctrl
        })
        .border_1()
        .border_color(if focused {
            with_alpha(t.link, 96)
        } else {
            gpui::transparent_black()
        })
}

pub(crate) fn hairline_h(t: Theme) -> Div {
    div().w_full().h(px(1.0)).bg(t.hair)
}

pub(crate) fn section_label(label: impl Into<gpui::SharedString>, t: Theme) -> Div {
    div()
        .text_size(px(T_CAPTION))
        .font_weight(FontWeight::MEDIUM)
        .text_color(t.muted)
        .child(label.into())
}

pub(crate) fn modal_card(width: f32, t: Theme) -> Div {
    div()
        .w(px(width))
        .max_w_full()
        .rounded(px(t.r_modal))
        .bg(t.raised)
        .p(px(20.0))
        .shadow(modal_shadows(t))
        .flex()
        .flex_col()
        .text_color(t.ink)
        .font_family(UI_FONT)
}

pub(crate) fn popover_card(width: f32, t: Theme) -> Div {
    div()
        .w(px(width))
        .rounded(px(t.r_card))
        .bg(t.raised)
        .p(px(6.0))
        .shadow(popup_shadows(t))
        .flex()
        .flex_col()
        .text_color(t.ink)
        .font_family(UI_FONT)
}

/// Crisp T3-style GPU arc spinner rendered directly via GPUI `canvas` + `PathBuilder::stroke`.
pub(crate) fn arc_spinner(diameter: f32, stroke_w: f32, phase_rad: f32, color: Hsla) -> Div {
    div().w(px(diameter)).h(px(diameter)).flex_shrink_0().child(
        canvas(
            move |_, _, _| {},
            move |bounds: gpui::Bounds<Pixels>, _, window, _| {
                let cx: f32 = bounds.center().x.into();
                let cy: f32 = bounds.center().y.into();
                let r = (diameter * 0.5 - stroke_w).max(2.0);
                // Faint track circle
                let mut track = PathBuilder::stroke(px(stroke_w));
                let segs = 24;
                for i in 0..=segs {
                    let a = (i as f32 / segs as f32) * std::f32::consts::TAU;
                    let p = point(px(cx + r * a.cos()), px(cy + r * a.sin()));
                    if i == 0 {
                        track.move_to(p);
                    } else {
                        track.line_to(p);
                    }
                }
                if let Ok(path) = track.build() {
                    window.paint_path(path, with_alpha(color, 44));
                }
                // Active 240° sweeping arc with rounded caps
                let mut arc = PathBuilder::stroke(px(stroke_w)).with_style(PathStyle::Stroke(
                    StrokeOptions {
                        line_width: stroke_w,
                        line_cap: LineCap::Round,
                        line_join: LineJoin::Round,
                        ..Default::default()
                    },
                ));
                let sweep = std::f32::consts::TAU * 0.62;
                let steps = 18;
                for i in 0..=steps {
                    let a = phase_rad + (i as f32 / steps as f32) * sweep;
                    let p = point(px(cx + r * a.cos()), px(cy + r * a.sin()));
                    if i == 0 {
                        arc.move_to(p);
                    } else {
                        arc.line_to(p);
                    }
                }
                if let Ok(path) = arc.build() {
                    window.paint_path(path, color);
                }
            },
        )
        .size_full(),
    )
}

pub(crate) fn status_dot(color: Hsla, diameter: f32) -> Div {
    div()
        .w(px(diameter))
        .h(px(diameter))
        .rounded_full()
        .bg(color)
        .flex_shrink_0()
}

pub(crate) fn checkbox_box(checked: bool, t: Theme) -> Div {
    let mut b = div()
        .w(px(15.0))
        .h(px(15.0))
        .rounded(px(t.r_chip))
        .bg(if checked { t.link } else { t.chip_subtle })
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0();
    if checked {
        b = b.child(icon(Ico::Check, 11.0, t.primary_fg));
    }
    b
}

pub(crate) fn kv_row(label: impl Into<gpui::SharedString>, val: impl Into<gpui::SharedString>, val_col: Hsla, t: Theme) -> Div {
    div()
        .w_full()
        .h(px(22.0))
        .flex()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .child(
            div()
                .text_size(px(T_MICRO))
                .text_color(t.muted)
                .truncate()
                .child(label.into()),
        )
        .child(
            div()
                .text_size(px(T_MICRO))
                .text_color(val_col)
                .flex_shrink_0()
                .child(val.into()),
        )
}
