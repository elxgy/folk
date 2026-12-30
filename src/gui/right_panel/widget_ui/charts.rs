// Hardware-accelerated GPUI `canvas()` + `PathBuilder` native widget charts, gauges, and progress bars.
use super::data::{fmt_compact_num, resolve_tone, Data};
use crate::gui::theme::{sc, spx, with_alpha, Theme, T_CAPTION, T_MICRO, UI_FONT};
use folk::json::Value;
use gpui::{
    canvas, div, point, prelude::*, px, AnyElement, Bounds, FontWeight, Hsla, LineCap, LineJoin,
    PathBuilder, PathStyle, Pixels, SharedString, StrokeOptions,
};
use std::f32::consts::{FRAC_PI_2, PI, TAU};

fn rounded_stroke(w: f32) -> PathBuilder {
    PathBuilder::stroke(px(w)).with_style(PathStyle::Stroke(StrokeOptions {
        line_width: w,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Default::default()
    }))
}

/// Render a single-value or multi-segment progress bar.
pub(super) fn render_progress(node: &Value, data: Data<'_>, t: Theme) -> AnyElement {
    let label = data.string_field(node, "label");
    let value_text = data.string_field(node, "value_text");
    let height = node.get_num("height").unwrap_or(6.0).clamp(3.0, 18.0) as f32;

    // Multi-segment stacked bar
    if let Some(Value::Arr(segs)) = node.get("segments").and_then(|v| data.resolve(v)) {
        let mut parsed: Vec<(String, f32, Hsla)> = Vec::new();
        let mut total = 0.0f32;
        for (i, s) in segs.iter().enumerate() {
            let v = data.number(s.get("value")).unwrap_or(0.0).max(0.0);
            let lbl = s
                .get_str("label")
                .map(|x| data.display(x))
                .unwrap_or_default();
            let def_col = match i % 4 {
                0 => t.link,
                1 => t.ok,
                2 => t.warn,
                _ => t.badge_accent,
            };
            let col = data.tone_color(s, "tone", def_col);
            total += v;
            parsed.push((lbl, v, col));
        }
        let denom = data
            .number(node.get("max"))
            .filter(|m| *m > 0.0)
            .unwrap_or(total.max(1.0));
        let r = spx(height * 0.5);
        let mut bar = div()
            .w_full()
            .h(spx(height))
            .rounded(r)
            .bg(t.track)
            .overflow_hidden()
            .flex()
            .flex_row()
            .gap(spx(1.5));
        let vis: Vec<(f32, Hsla)> = parsed
            .iter()
            .filter_map(|(_, v, col)| {
                let pct = (*v / denom).clamp(0.0, 1.0);
                (pct > 0.005).then_some((pct, *col))
            })
            .collect();
        let last_idx = vis.len().saturating_sub(1);
        for (idx, (pct, col)) in vis.into_iter().enumerate() {
            let mut seg = div().h_full().w(gpui::relative(pct)).bg(col);
            if idx == 0 {
                seg = seg.rounded_tl(r).rounded_bl(r);
            }
            if idx == last_idx {
                seg = seg.rounded_tr(r).rounded_br(r);
            }
            bar = bar.child(seg);
        }
        let mut legend = div().flex().flex_wrap().gap(spx(8.0));
        let mut has_legend = false;
        for (lbl, v, col) in parsed {
            if !lbl.is_empty() {
                has_legend = true;
                legend = legend.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(spx(4.0))
                        .child(div().size(spx(6.0)).rounded(spx(99.0)).bg(col))
                        .child(
                            div()
                                .text_size(spx(T_CAPTION))
                                .text_color(t.muted)
                                .child(SharedString::from(format!(
                                    "{lbl} {}",
                                    fmt_compact_num(v)
                                ))),
                        ),
                );
            }
        }
        return div()
            .w_full()
            .flex()
            .flex_col()
            .gap(spx(4.0))
            .when(label.is_some() || value_text.is_some(), |d| {
                d.child(
                    div()
                        .w_full()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(spx(8.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(spx(T_CAPTION))
                                .text_color(t.muted)
                                .child(SharedString::from(label.unwrap_or_default())),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_size(spx(T_CAPTION))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(t.soft)
                                .child(SharedString::from(value_text.unwrap_or_default())),
                        ),
                )
            })
            .child(bar)
            .when(has_legend, |d| d.child(legend))
            .into_any_element();
    }

    // Single value bar
    let val = data.number(node.get("value")).unwrap_or(0.0);
    let max = data.number(node.get("max")).unwrap_or(100.0).max(0.0001);
    let ratio = (val / max).clamp(0.0, 1.0);
    let col = data.threshold_tone(node, Some(ratio), t.link);
    let right_txt = value_text.unwrap_or_else(|| format!("{}%", (ratio * 100.0).round() as i32));

    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(spx(4.0))
        .when(label.is_some() || !right_txt.is_empty(), |d| {
            d.child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(spx(8.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(spx(T_CAPTION))
                            .text_color(t.muted)
                            .child(SharedString::from(label.unwrap_or_default())),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_size(spx(T_CAPTION))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.soft)
                            .child(SharedString::from(right_txt)),
                    ),
            )
        })
        .child(
            div()
                .w_full()
                .h(spx(height))
                .rounded(spx(height * 0.5))
                .bg(t.track)
                .overflow_hidden()
                .child(
                    div()
                        .h_full()
                        .w(gpui::relative(ratio))
                        .rounded(spx(height * 0.5))
                        .bg(col),
                ),
        )
        .into_any_element()
}

/// Hardware-accelerated 240° arc or 360° ring gauge via GPUI `canvas()` + `PathBuilder`.
pub(super) fn render_gauge(node: &Value, data: Data<'_>, t: Theme) -> AnyElement {
    let val = data.number(node.get("value")).unwrap_or(0.0);
    let min = data.number(node.get("min")).unwrap_or(0.0);
    let max = data.number(node.get("max")).unwrap_or(100.0);
    let span = (max - min).abs().max(0.0001);
    let ratio = ((val - min) / span).clamp(0.0, 1.0);
    let col = data.threshold_tone(node, Some(ratio), t.link);
    let track_col = t.track;
    let tick_col = with_alpha(t.muted, 90);

    let sz = node.get_num("size").unwrap_or(104.0).clamp(56.0, 180.0) as f32;
    let thickness = node.get_num("thickness").unwrap_or(7.5).clamp(3.0, 16.0) as f32;
    let style = node.get_str("style").unwrap_or("arc");
    let is_ring = style == "ring";
    let is_semi = style == "semi";
    let show_ticks = matches!(node.get("ticks"), Some(Value::Bool(true)));
    let label = data.string_field(node, "label");
    let value_text = data
        .string_field(node, "value_text")
        .unwrap_or_else(|| format!("{}%", (ratio * 100.0).round() as i32));
    let sublabel = data.string_field(node, "sublabel");

    let th_scaled = sc(thickness);
    let pad_scaled = sc(2.5);
    let gauge_canvas = canvas(
        move |_, _, _| {},
        move |bounds: Bounds<Pixels>, _, window, _| {
            let cx: f32 = bounds.center().x.into();
            let cy: f32 = bounds.center().y.into();
            let bw: f32 = bounds.size.width.into();
            let bh: f32 = bounds.size.height.into();
            let r = (bw.min(bh) * 0.5 - th_scaled * 0.55 - pad_scaled).max(10.0);

            let (start_a, total_sweep) = if is_ring {
                (-FRAC_PI_2, TAU)
            } else if is_semi {
                (PI, PI)
            } else {
                // 240° open-bottom arc starting at 150° (5π/6) clockwise to 390°
                (PI * 5.0 / 6.0, TAU * (240.0 / 360.0))
            };

            let paint_arc = |window: &mut gpui::Window, a0: f32, sweep: f32, w: f32, color: Hsla| {
                if sweep.abs() < 0.002 {
                    return;
                }
                let segs = ((sweep.abs() / TAU) * 72.0).ceil().clamp(12.0, 72.0) as usize;
                let mut pb = rounded_stroke(w);
                for i in 0..=segs {
                    let a = a0 + sweep * (i as f32 / segs as f32);
                    let p = point(px(cx + r * a.cos()), px(cy + r * a.sin()));
                    if i == 0 {
                        pb.move_to(p);
                    } else {
                        pb.line_to(p);
                    }
                }
                if let Ok(path) = pb.build() {
                    window.paint_path(path, color);
                }
            };

            paint_arc(window, start_a, total_sweep, th_scaled, track_col);
            if show_ticks {
                let tick_n = 8usize;
                for i in 0..=tick_n {
                    let a = start_a + total_sweep * (i as f32 / tick_n as f32);
                    let r0 = r - th_scaled * 0.78;
                    let r1 = r - th_scaled * 0.42;
                    let mut pb = rounded_stroke(1.0);
                    pb.move_to(point(px(cx + r0 * a.cos()), px(cy + r0 * a.sin())));
                    pb.line_to(point(px(cx + r1 * a.cos()), px(cy + r1 * a.sin())));
                    if let Ok(path) = pb.build() {
                        window.paint_path(path, tick_col);
                    }
                }
            }
            if ratio > 0.001 {
                // Ensure tiny non-zero ratios still draw a neat rounded cap pill on the track
                let val_sweep = (total_sweep * ratio).max(0.02);
                paint_arc(window, start_a, val_sweep, th_scaled, col);
            }
        },
    )
    .size_full();

    let val_px = (sz * 0.132).clamp(11.5, 14.5);
    let sub_px = (sz * 0.095).clamp(9.5, 10.5);
    let center_overlay = div()
        .absolute()
        .inset_0()
        .font_family(UI_FONT)
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(spx(1.5))
        .when_some(label, |d, lbl| {
            d.child(
                div()
                    .text_size(spx(9.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(t.muted)
                    .child(SharedString::from(lbl)),
            )
        })
        .child(
            div()
                .text_size(spx(val_px))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(t.ink)
                .child(SharedString::from(value_text)),
        )
        .when_some(sublabel, |d, sub| {
            d.child(
                div()
                    .text_size(spx(sub_px))
                    .text_color(t.muted)
                    .child(SharedString::from(sub)),
            )
        });

    div()
        .relative()
        .w(spx(sz))
        .h(spx(if is_ring { sz } else { sz * 0.92 }))
        .flex_shrink_0()
        .child(gauge_canvas)
        .child(center_overlay)
        .into_any_element()
}

/// Hardware-accelerated area / line / bar / sparkline GPU chart.
pub(super) fn render_chart(node: &Value, data: Data<'_>, t: Theme) -> AnyElement {
    let kind = node.get_str("kind").or_else(|| node.get_str("style")).unwrap_or("area");
    let height = node.get_num("height").unwrap_or(68.0).clamp(24.0, 200.0) as f32;
    let label = data.string_field(node, "label");
    let col = data.tone_color(node, "tone", t.link);

    // Extract numeric series from `values` or `series[0].values`
    let mut series_list: Vec<(Vec<f32>, Hsla)> = Vec::new();
    if let Some(Value::Arr(arr)) = node.get("values").and_then(|v| data.resolve(v)) {
        let nums: Vec<f32> = arr
            .iter()
            .filter_map(|v| data.number(Some(v)))
            .collect();
        if !nums.is_empty() {
            series_list.push((nums, col));
        }
    } else if let Some(Value::Arr(sarr)) = node.get("series").and_then(|v| data.resolve(v)) {
        for (i, s) in sarr.iter().enumerate() {
            if let Some(Value::Arr(vals)) = s.get("values").and_then(|v| data.resolve(v)) {
                let nums: Vec<f32> = vals.iter().filter_map(|v| data.number(Some(v))).collect();
                if !nums.is_empty() {
                    let def = match i % 3 {
                        0 => t.link,
                        1 => t.ok,
                        _ => t.warn,
                    };
                    let sc = resolve_tone(s.get_str("tone"), def);
                    series_list.push((nums, sc));
                }
            }
        }
    }

    if series_list.is_empty() {
        return div()
            .w_full()
            .h(spx(height))
            .rounded(spx(t.r_ctrl))
            .bg(t.bg)
            .flex()
            .items_center()
            .justify_center()
            .text_size(spx(T_CAPTION))
            .text_color(t.faint)
            .child("No chart data")
            .into_any_element();
    }

    let mut min_v = f32::INFINITY;
    let mut max_v = f32::NEG_INFINITY;
    for (vals, _) in &series_list {
        for &v in vals {
            min_v = min_v.min(v);
            max_v = max_v.max(v);
        }
    }
    if let Some(fixed_min) = data.number(node.get("min")) {
        min_v = fixed_min;
    } else if kind == "bar" {
        min_v = min_v.min(0.0);
    }
    if let Some(fixed_max) = data.number(node.get("max")) {
        max_v = fixed_max;
    }
    if (max_v - min_v).abs() < 0.001 {
        max_v = min_v + 1.0;
    }
    let unit = data.string_field(node, "unit").unwrap_or_default();
    let last_val = data.string_field(node, "value_text").unwrap_or_else(|| {
        let base = series_list
            .first()
            .and_then(|(v, _)| v.last().copied())
            .map(fmt_compact_num)
            .unwrap_or_default();
        if unit.is_empty() {
            base
        } else {
            format!("{base} {unit}")
        }
    });

    let is_bar = kind == "bar";
    let fill_area = kind == "area" || kind == "sparkline" || kind == "spark";
    let grid_col = with_alpha(t.hair, 140);
    let series_paint = series_list.clone();
    let pad_y = sc(4.0);
    let stroke_w = sc(1.8).max(1.2);
    let bar_rad = spx(2.0);

    let plot = canvas(
        move |_, _, _| {},
        move |bounds: Bounds<Pixels>, _, window, _| {
            let x0: f32 = bounds.origin.x.into();
            let y0: f32 = bounds.origin.y.into();
            let w: f32 = bounds.size.width.into();
            let h: f32 = bounds.size.height.into();
            if w < 8.0 || h < 8.0 {
                return;
            }
            let ph = (h - pad_y * 2.0).max(4.0);
            let span = (max_v - min_v).max(0.001);

            // Subtle mid & bottom horizontal hairlines
            for frac in [0.0f32, 0.5, 1.0] {
                let gy = y0 + pad_y + ph * frac;
                let mut pb = PathBuilder::stroke(px(1.0));
                pb.move_to(point(px(x0), px(gy)));
                pb.line_to(point(px(x0 + w), px(gy)));
                if let Ok(p) = pb.build() {
                    window.paint_path(p, grid_col);
                }
            }

            if is_bar {
                if let Some((vals, scol)) = series_paint.first() {
                    let n = vals.len().max(1);
                    let gap = if n > 20 { 1.5 } else { 3.0 };
                    let bw = ((w - gap * (n.saturating_sub(1) as f32)) / n as f32).max(2.0);
                    for (i, &v) in vals.iter().enumerate() {
                        let norm = ((v - min_v) / span).clamp(0.0, 1.0);
                        let bh = (norm * ph).max(2.0);
                        let bx = x0 + i as f32 * (bw + gap);
                        let by = y0 + pad_y + (ph - bh);
                        window.paint_quad(gpui::quad(
                            Bounds::new(point(px(bx), px(by)), gpui::size(px(bw), px(bh))),
                            gpui::Corners::all(bar_rad),
                            *scol,
                            gpui::Edges::default(),
                            gpui::transparent_black(),
                            gpui::BorderStyle::default(),
                        ));
                    }
                }
            } else {
                for (vals, scol) in &series_paint {
                    if vals.len() < 2 {
                        continue;
                    }
                    let step_x = w / (vals.len() - 1) as f32;
                    let pts: Vec<gpui::Point<Pixels>> = vals
                        .iter()
                        .enumerate()
                        .map(|(i, &v)| {
                            let norm = ((v - min_v) / span).clamp(0.0, 1.0);
                            point(
                                px(x0 + i as f32 * step_x),
                                px(y0 + pad_y + (1.0 - norm) * ph),
                            )
                        })
                        .collect();

                    if fill_area {
                        let mut fill_pb = PathBuilder::fill();
                        let base_y = px(y0 + pad_y + ph);
                        fill_pb.move_to(point(pts[0].x, base_y));
                        for &p in &pts {
                            fill_pb.line_to(p);
                        }
                        fill_pb.line_to(point(pts[pts.len() - 1].x, base_y));
                        fill_pb.close();
                        if let Ok(path) = fill_pb.build() {
                            window.paint_path(path, with_alpha(*scol, 46));
                        }
                    }

                    let mut line_pb = rounded_stroke(stroke_w);
                    for (i, &p) in pts.iter().enumerate() {
                        if i == 0 {
                            line_pb.move_to(p);
                        } else {
                            line_pb.line_to(p);
                        }
                    }
                    if let Ok(path) = line_pb.build() {
                        window.paint_path(path, *scol);
                    }
                }
            }
        },
    )
    .size_full();

    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(spx(4.0))
        .when(label.is_some(), |d| {
            d.child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(spx(8.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(spx(T_CAPTION))
                            .text_color(t.muted)
                            .child(SharedString::from(label.unwrap_or_default())),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_size(spx(T_MICRO))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.soft)
                            .child(SharedString::from(last_val)),
                    ),
            )
        })
        .child(div().w_full().h(spx(height)).child(plot))
        .into_any_element()
}
