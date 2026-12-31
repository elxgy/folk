// Borderless T3-inspired GPUI control primitives: buttons, icon buttons, badges,
// monogram tiles, GPU arc spinner, input chrome, modal/popover shells, and dividers.
use crate::gui::theme::{
    icon, monogram, spx as px, theme, with_alpha, Ico, Theme, T_CAPTION, T_MICRO, T_MONOGRAM,
    T_SMALL, UI_FONT,
};
use gpui::{
    canvas, div, point, prelude::*, size, svg, Animation, AnimationExt as _, AnyView, App, Bounds,
    BoxShadow, ContentMask, Context, Div, Element, ElementId, FontWeight, GlobalElementId, Hsla,
    InspectorElementId, LayoutId, Pixels, SharedString, Stateful, StyledText, Svg,
    TimedTransformation, Transformation, Window,
};
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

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
        .h(px(32.0))
        .px(px(13.0))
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
        .h(px(26.0))
        .px(px(10.0))
        .rounded(px(t.r_chip))
        .bg(bg)
        .text_color(fg)
        .font_family(UI_FONT)
        .text_size(px(T_CAPTION))
        .font_weight(FontWeight::MEDIUM)
        .flex()
        .items_center()
        .justify_center()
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
        .h(px(32.0))
        .px(px(13.0))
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
        .bg(t.bg)
        .border_1()
        .border_color(with_alpha(
            t.input_border,
            if focused {
                if t.is_light { 155 } else { 115 }
            } else if t.is_light {
                135
            } else {
                90
            },
        ))
}

pub(crate) fn hairline_h(t: Theme) -> Div {
    div().w_full().h(gpui::px(1.0)).bg(t.hair)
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
        .border_1()
        .border_color(with_alpha(
            t.input_border,
            if t.is_light { 155 } else { 115 },
        ))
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
        .border_1()
        .border_color(with_alpha(
            t.input_border,
            if t.is_light { 155 } else { 120 },
        ))
        .p(px(6.0))
        .shadow(popup_shadows(t))
        .flex()
        .flex_col()
        .text_color(t.ink)
        .font_family(UI_FONT)
}

/// Native GPU scene-animated T3 `LoaderCircle` spinner via GPUI `TimedTransformation`.
/// Reserved for short indeterminate async actions (server probes, commit draft, Basalt start/stop).
pub(crate) fn arc_spinner(diameter: f32, _stroke_w: f32, _phase_rad: f32, color: Hsla) -> Svg {
    svg()
        .path("icons/loader_circle.svg")
        .size(px(diameter))
        .flex_shrink_0()
        .text_color(color)
        .with_timed_transformation(TimedTransformation::rotation(
            Duration::from_millis(900),
            Transformation::default(),
        ))
}

/// T3-style calm working indicator (`CircleDashed` with duty-cycled status-pulse opacity).
/// Matches T3's `TOP_STATUS_ICONS.working` + `--animate-status-pulse` (2s stepped hold/fade).
pub(crate) fn working_indicator(
    id: impl Into<ElementId>,
    diameter: f32,
    color: Hsla,
) -> impl IntoElement {
    icon(Ico::CircleDashed, diameter, color).with_animation(
        id,
        Animation::new(Duration::from_millis(2000))
            .repeat_synced()
            .with_steps(12),
        |el, delta| {
            // 0.0..0.4 hold 1.0, 0.4..0.5 ease down, 0.5..0.9 hold 0.5, 0.9..1.0 ease up
            let alpha = if delta < 0.4 {
                1.0
            } else if delta < 0.5 {
                1.0 - 0.5 * ((delta - 0.4) / 0.1)
            } else if delta < 0.9 {
                0.5
            } else {
                0.5 + 0.5 * ((delta - 0.9) / 0.1)
            };
            el.opacity(alpha)
        },
    )
}

const SHIMMER_LAYERS: usize = 10;
const SHIMMER_HALF_WIDTH_PX: f32 = 36.0;

struct ShimmerGlyphs {
    text: StyledText,
    highlight: Hsla,
    is_light: bool,
    phase: f32,
}

impl ShimmerGlyphs {
    fn paint_highlight(&self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        let width: f32 = bounds.size.width.into();
        let height: f32 = bounds.size.height.into();
        if width <= 0.0 || height <= 0.0 {
            return;
        }
        let half_w = SHIMMER_HALF_WIDTH_PX.min((width * 0.65).max(18.0));
        let pad = half_w + 8.0;
        let center = -pad + self.phase * (width + pad * 2.0);
        let masks: [Option<ContentMask<Pixels>>; SHIMMER_LAYERS] = std::array::from_fn(|layer| {
            let radius = half_w * (1.0 - layer as f32 / SHIMMER_LAYERS as f32);
            let left = (center - radius).max(0.0);
            let right = (center + radius).min(width);
            (right > left).then(|| ContentMask {
                bounds: Bounds::new(
                    point(bounds.origin.x + gpui::px(left), bounds.origin.y),
                    size(gpui::px(right - left), bounds.size.height),
                ),
            })
        });
        if masks.iter().all(Option::is_none) {
            return;
        }
        let peak_opacity: f32 = if self.is_light { 0.86 } else { 0.82 };
        let layer_opacity = 1.0 - (1.0 - peak_opacity).powf(1.0 / SHIMMER_LAYERS as f32);
        let color = Hsla {
            a: self.highlight.a * layer_opacity,
            ..self.highlight
        };
        let layout = self.text.layout();
        let line_height = layout.line_height();
        let mut line_origin = bounds.origin;
        window.paint_layer(|window| {
            for wrapped in layout.line_layouts() {
                let line = &wrapped.unwrapped_layout;
                let baseline_offset = point(
                    gpui::px(0.0),
                    (line_height - line.ascent - line.descent) / 2.0 + line.ascent,
                );
                let mut wraps = wrapped.wrap_boundaries.iter().peekable();
                let mut glyph_origin = line_origin;
                let mut prev_x = gpui::px(0.0);
                for (run_ix, run) in line.runs.iter().enumerate() {
                    let glyph_size = cx
                        .text_system()
                        .bounding_box(run.font_id, line.font_size)
                        .size;
                    for (glyph_ix, glyph) in run.glyphs.iter().enumerate() {
                        glyph_origin.x += glyph.position.x - prev_x;
                        if wraps
                            .peek()
                            .is_some_and(|w| w.run_ix == run_ix && w.glyph_ix == glyph_ix)
                        {
                            wraps.next();
                            glyph_origin.x = line_origin.x;
                            glyph_origin.y += line_height;
                        }
                        prev_x = glyph.position.x;
                        if glyph.is_emoji {
                            continue;
                        }
                        let glyph_bounds = Bounds::new(glyph_origin, glyph_size);
                        let paint_origin =
                            glyph_origin + baseline_offset + point(gpui::px(0.0), glyph.position.y);
                        for mask in masks.iter().flatten() {
                            if !glyph_bounds.intersects(&mask.bounds) {
                                continue;
                            }
                            window.with_content_mask(Some(*mask), |window| {
                                let _ = window.paint_glyph(
                                    paint_origin,
                                    run.font_id,
                                    glyph.id,
                                    line.font_size,
                                    color,
                                );
                            });
                        }
                    }
                }
                line_origin.y += wrapped.size(line_height).height;
            }
        });
    }
}

impl Element for ShimmerGlyphs {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        global_id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        self.text
            .request_layout(global_id, inspector_id, window, cx)
    }

    fn prepaint(
        &mut self,
        global_id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        self.text
            .prepaint(global_id, inspector_id, bounds, layout, window, cx);
    }

    fn paint(
        &mut self,
        global_id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.text
            .paint(global_id, inspector_id, bounds, layout, prepaint, window, cx);
        self.paint_highlight(bounds, window, cx);
    }
}

/// T3-style sweeping text highlight (`live-activity-focus`, 2.2s steps(30) infinite).
/// Inherits parent font, size, color, and truncation via `StyledText`.
pub(crate) fn shimmer_text(
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
    highlight: Hsla,
    is_light: bool,
) -> impl IntoElement {
    ShimmerGlyphs {
        text: StyledText::new(text.into()),
        highlight,
        is_light,
        phase: 0.0,
    }
    .with_animation(
        id,
        Animation::new(Duration::from_millis(2200))
            .repeat_synced()
            .with_steps(30),
        |mut this, phase| {
            this.phase = phase;
            this
        },
    )
}

/// Zero-cost overlay probe that records its parent's exact window-space bounds on prepaint
/// so floating popovers anchor directly to their trigger button without stealing clicks.
pub(crate) fn bounds_probe(slot: Rc<Cell<Option<Bounds<Pixels>>>>) -> impl IntoElement {
    canvas(
        move |bounds: Bounds<Pixels>, _, _| {
            slot.set(Some(bounds));
        },
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0()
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
        .border_1()
        .border_color(if checked {
            t.link
        } else {
            with_alpha(t.ink, if t.is_light { 105 } else { 125 })
        })
        .bg(if checked { t.link } else { t.bg })
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0();
    if checked {
        b = b.child(icon(Ico::Check, 11.0, t.primary_fg));
    }
    b
}

/// T3-style circular single-select radio indicator.
pub(crate) fn radio_dot(checked: bool, t: Theme) -> Div {
    let mut outer = div()
        .w(px(15.0))
        .h(px(15.0))
        .rounded_full()
        .border_1()
        .border_color(if checked {
            t.link
        } else {
            with_alpha(t.ink, if t.is_light { 115 } else { 135 })
        })
        .bg(if checked { t.link } else { t.bg })
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0();
    if checked {
        outer = outer.child(
            div()
                .w(px(5.5))
                .h(px(5.5))
                .rounded_full()
                .bg(t.primary_fg),
        );
    }
    outer
}

/// Subtle T3-style keyboard shortcut chip (e.g. `1`, `Alt+1`).
pub(crate) fn kbd_chip(label: impl Into<gpui::SharedString>, t: Theme) -> Div {
    div()
        .min_w(px(18.0))
        .h(px(18.0))
        .px(px(4.5))
        .rounded(px(4.0))
        .bg(t.chip_subtle)
        .border_1()
        .border_color(with_alpha(
            t.input_border,
            if t.is_light { 125 } else { 85 },
        ))
        .font_family(crate::gui::theme::MONO_FONT)
        .text_size(px(10.5))
        .text_color(t.muted)
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .child(label.into())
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

struct FolkTooltipView {
    label: SharedString,
}

impl Render for FolkTooltipView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme();
        div()
            .px(px(8.0))
            .py(px(4.0))
            .rounded(px(t.r_chip))
            .bg(t.raised)
            .shadow(popup_shadows(t))
            .font_family(UI_FONT)
            .text_size(px(T_CAPTION))
            .text_color(t.ink)
            .child(self.label.clone())
    }
}

/// Crisp T3-style hover tooltip builder for GPUI `.tooltip(...)`.
pub(crate) fn folk_tooltip(
    label: impl Into<SharedString>,
) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    let label: SharedString = label.into();
    move |_window: &mut Window, cx: &mut App| {
        let text = label.clone();
        cx.new(move |_| FolkTooltipView { label: text }).into()
    }
}
