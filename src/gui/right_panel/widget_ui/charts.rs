// Native data visualization nodes for Folk widgets:
// - `gauge`: smooth 240° arc / 180° semi-circle / 360° ring gauge with rounded caps, ticks & thresholds
// - `progress`: single or multi-segment stacked horizontal bars with right-aligned value readout
// - `chart`: line, area (smooth gradient mesh), bar, and sparkline with bounds & hover crosshair
use super::data::{fmt_compact_num, resolve_tone, Data};
use crate::gui::theme::*;
use eframe::egui::{self, Align2, Color32, CornerRadius, Pos2, Rect, Sense, Shape, Stroke, Vec2};
use folk::json::Value;
use std::f32::consts::{FRAC_PI_2, PI, TAU};

fn paint_arc(
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    start_angle: f32,
    sweep: f32,
    thickness: f32,
    color: Color32,
    round_caps: bool,
) {
    if sweep.abs() < 1e-4 || radius <= 1.0 {
        return;
    }
    let steps = ((sweep.abs() / (PI / 32.0)).ceil() as usize).clamp(12, 72);
    let pts: Vec<Pos2> = (0..=steps)
        .map(|i| {
            let a = start_angle + sweep * (i as f32 / steps as f32);
            Pos2::new(center.x + radius * a.cos(), center.y + radius * a.sin())
        })
        .collect();
    let first = pts[0];
    let last = pts[steps];
    painter.add(Shape::line(pts, Stroke::new(thickness, color)));
    if round_caps {
        let cap_r = (thickness * 0.5).max(0.5);
        painter.circle_filled(first, cap_r, color);
        painter.circle_filled(last, cap_r, color);
    }
}

pub(super) fn draw_gauge(ui: &mut egui::Ui, node: &Value, data: Data<'_>) {
    let style = node.get_str("style").unwrap_or("arc");
    let min = data.number(node.get("min")).unwrap_or(0.0);
    let max = data.number(node.get("max")).unwrap_or(100.0);
    let raw_val = data.number(node.get("value"));
    let span = (max - min).max(1e-6);
    let ratio = raw_val.map(|v| ((v - min) / span).clamp(0.0, 1.0));
    let accent = data.threshold_tone(node, ratio, theme().link);

    let avail_w = ui.available_width().max(56.0);
    let size = (node.get_num("size").unwrap_or(112.0) as f32)
        .clamp(56.0, 220.0)
        .min(avail_w);
    let thickness = (node.get_num("thickness").unwrap_or(8.0) as f32)
        .clamp(4.0, (size * 0.16).max(4.0));
    let ticks = node.get("ticks") == Some(&Value::Bool(true));

    let label = data.string_field(node, "label");
    let sublabel = data.string_field(node, "sublabel");
    let value_text = data.string_field(node, "value_text").unwrap_or_else(|| {
        ratio
            .map(|r| format!("{}%", (r * 100.0).round() as i32))
            .unwrap_or_else(|| "—".to_string())
    });

    // Allocate exact geometry tailored to each gauge style (compact, zero dead padding).
    let (box_h, center_y_off, start_angle, total_sweep, radius) = match style {
        "semi" => {
            let r = (size - thickness - 4.0) * 0.5;
            let extra_bot = if label.is_some() { 18.0 } else { 8.0 };
            let h = r + thickness * 0.5 + 4.0 + extra_bot;
            (h, r + thickness * 0.5 + 2.0, PI, PI, r)
        }
        "ring" => {
            let r = (size - thickness - 4.0) * 0.5;
            let extra_bot = if label.is_some() { 18.0 } else { 2.0 };
            let h = size + extra_bot;
            (h, size * 0.5, -FRAC_PI_2, TAU, r)
        }
        // Default "arc": 240° precision tachometer sweep from 150° to 390° (open at bottom).
        _ => {
            let r = (size - thickness - 4.0) * 0.5;
            // Bottom endpoints sit at sin(30°) = 0.5 * r below center.
            let h = r + thickness * 0.5 + 2.0 + r * 0.55 + thickness * 0.5 + 6.0;
            (h, r + thickness * 0.5 + 2.0, 150.0_f32.to_radians(), 240.0_f32.to_radians(), r)
        }
    };

    let (rect, resp) = ui.allocate_exact_size(Vec2::new(avail_w, box_h), Sense::hover());
    let center = Pos2::new(rect.center().x, rect.top() + center_y_off);
    let painter = ui.painter();

    // Track arc
    if style == "ring" {
        painter.circle_stroke(center, radius, Stroke::new(thickness, theme().track));
    } else {
        paint_arc(
            painter,
            center,
            radius,
            start_angle,
            total_sweep,
            thickness,
            theme().track,
            true,
        );
    }

    // Subtle instrument tick marks inside the arc
    if ticks && radius >= 28.0 {
        let tick_count = if style == "ring" { 8 } else { 5 };
        let r_out = radius - thickness * 0.5 - 2.5;
        let r_in = (r_out - 3.0).max(8.0);
        let tick_col = with_alpha(theme().faint, 110);
        for i in 0..tick_count {
            let frac = if style == "ring" {
                i as f32 / tick_count as f32
            } else {
                i as f32 / (tick_count - 1) as f32
            };
            let a = start_angle + total_sweep * frac;
            painter.line_segment(
                [
                    Pos2::new(center.x + r_in * a.cos(), center.y + r_in * a.sin()),
                    Pos2::new(center.x + r_out * a.cos(), center.y + r_out * a.sin()),
                ],
                Stroke::new(1.0, tick_col),
            );
        }
    }

    // Value arc
    if let Some(r) = ratio.filter(|r| *r > 0.002) {
        if style == "ring" && r >= 0.999 {
            painter.circle_stroke(center, radius, Stroke::new(thickness, accent));
        } else {
            paint_arc(
                painter,
                center,
                radius,
                start_angle,
                total_sweep * r,
                thickness,
                accent,
                true,
            );
        }
    }

    // Center tabular readout + optional sublabel + label (auto-fit font before ellipsizing)
    let inner_max_w = ((radius - thickness * 0.5) * 1.86).max(38.0);
    let mut val_font_sz = (size * 0.165).clamp(12.0, 21.0);
    while val_font_sz > 11.5 && measure_text_w(ui, &value_text, fm(val_font_sz)) > inner_max_w {
        val_font_sz -= 1.0;
    }
    let sub_font_sz = (size * 0.105).clamp(10.5, T_CAPTION);
    let shown_val = ellipsize(ui.ctx(), &value_text, fm(val_font_sz), inner_max_w);

    match style {
        "semi" => {
            let val_y = center.y - if sublabel.is_some() { val_font_sz * 0.72 } else { val_font_sz * 0.45 };
            painter.text(
                Pos2::new(center.x, val_y),
                Align2::CENTER_CENTER,
                &shown_val,
                fm(val_font_sz),
                theme().ink,
            );
            if let Some(ref sub) = sublabel {
                let shown_sub = ellipsize(ui.ctx(), sub, f(sub_font_sz), inner_max_w);
                painter.text(
                    Pos2::new(center.x, center.y - 2.0),
                    Align2::CENTER_CENTER,
                    &shown_sub,
                    f(sub_font_sz),
                    theme().muted,
                );
            }
            if let Some(ref lbl) = label {
                let shown_lbl = ellipsize(ui.ctx(), lbl, fm(T_CAPTION), avail_w);
                painter.text(
                    Pos2::new(center.x, rect.bottom() - 7.0),
                    Align2::CENTER_CENTER,
                    &shown_lbl,
                    fm(T_CAPTION),
                    theme().muted,
                );
            }
        }
        "ring" => {
            let val_y = if sublabel.is_some() {
                center.y - sub_font_sz * 0.55
            } else {
                center.y
            };
            painter.text(
                Pos2::new(center.x, val_y),
                Align2::CENTER_CENTER,
                &shown_val,
                fm(val_font_sz),
                theme().ink,
            );
            if let Some(ref sub) = sublabel {
                let shown_sub = ellipsize(ui.ctx(), sub, f(sub_font_sz), inner_max_w);
                painter.text(
                    Pos2::new(center.x, center.y + val_font_sz * 0.58),
                    Align2::CENTER_CENTER,
                    &shown_sub,
                    f(sub_font_sz),
                    theme().muted,
                );
            }
            if let Some(ref lbl) = label {
                let shown_lbl = ellipsize(ui.ctx(), lbl, fm(T_CAPTION), avail_w);
                painter.text(
                    Pos2::new(center.x, rect.bottom() - 7.0),
                    Align2::CENTER_CENTER,
                    &shown_lbl,
                    fm(T_CAPTION),
                    theme().muted,
                );
            }
        }
        // "arc": center readout in ring cavity, label cleanly nestled in the bottom opening.
        _ => {
            let val_y = if sublabel.is_some() {
                center.y - sub_font_sz * 0.52
            } else {
                center.y
            };
            painter.text(
                Pos2::new(center.x, val_y),
                Align2::CENTER_CENTER,
                &shown_val,
                fm(val_font_sz),
                theme().ink,
            );
            if let Some(ref sub) = sublabel {
                let shown_sub = ellipsize(ui.ctx(), sub, f(sub_font_sz), inner_max_w);
                painter.text(
                    Pos2::new(center.x, center.y + val_font_sz * 0.56),
                    Align2::CENTER_CENTER,
                    &shown_sub,
                    f(sub_font_sz),
                    theme().muted,
                );
            }
            if let Some(ref lbl) = label {
                let shown_lbl = ellipsize(ui.ctx(), lbl, fm(T_CAPTION), inner_max_w + 12.0);
                painter.text(
                    Pos2::new(center.x, rect.bottom() - 7.0),
                    Align2::CENTER_CENTER,
                    &shown_lbl,
                    fm(T_CAPTION),
                    theme().muted,
                );
            }
        }
    }

    if let (Some(v), Some(r)) = (raw_val, ratio) {
        let pct = (r * 100.0).round() as i32;
        let tip = match &label {
            Some(l) => format!("{l}: {} / {} ({pct}%)", fmt_compact_num(v), fmt_compact_num(max)),
            None => format!("{} / {} ({pct}%)", fmt_compact_num(v), fmt_compact_num(max)),
        };
        resp.on_hover_text(tip);
    }
}

pub(super) fn draw_progress(ui: &mut egui::Ui, node: &Value, data: Data<'_>) {
    let w = ui.available_width().max(40.0);
    let max = data.number(node.get("max")).unwrap_or(100.0).max(1e-6);
    let value = data.number(node.get("value"));
    let ratio = value.map(|v| (v / max).clamp(0.0, 1.0));
    let bar_h = (node.get_num("height").unwrap_or(5.0) as f32).clamp(3.0, 14.0);
    let radius = CornerRadius::same(((bar_h * 0.5).round() as u8).max(2));

    let label = data.string_field(node, "label");
    let value_text = data.string_field(node, "value_text");
    let accent = data.threshold_tone(node, ratio, theme().link);

    // Header row: left-aligned muted label + right-aligned tabular value_text (no wasted extra row).
    if label.is_some() || value_text.is_some() {
        let (hr, _) = ui.allocate_exact_size(Vec2::new(w, 16.0), Sense::hover());
        let cy = hr.center().y;
        let vw = if let Some(ref vt) = value_text {
            let vw = measure_text_w(ui, vt, f(T_CAPTION));
            let val_col = if ratio.is_some() && (accent == theme().warn || accent == theme().red) {
                accent
            } else {
                theme().soft
            };
            ui.painter().text(
                Pos2::new(hr.right(), cy),
                Align2::RIGHT_CENTER,
                vt,
                f(T_CAPTION),
                val_col,
            );
            vw + 8.0
        } else {
            0.0
        };
        if let Some(ref lbl) = label {
            let shown = ellipsize(ui.ctx(), lbl, f(T_CAPTION), (w - vw).max(20.0));
            ui.painter().text(
                Pos2::new(hr.left(), cy),
                Align2::LEFT_CENTER,
                &shown,
                f(T_CAPTION),
                theme().muted,
            );
        }
        ui.add_space(4.0);
    }

    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, bar_h), Sense::hover());
    ui.painter().rect_filled(rect, radius, theme().track);

    // Multi-segment stacked bar mode
    if let Some(seg_arr) = node
        .get("segments")
        .and_then(|s| data.resolve(s))
        .and_then(Value::as_arr)
    {
        let mut parsed: Vec<(f32, Color32, Option<String>)> = Vec::new();
        let default_tones = [theme().link, theme().ok, theme().warn, theme().badge_accent, theme().muted];
        for (idx, seg) in seg_arr.iter().take(8).enumerate() {
            let seg_val = data.number(seg.get("value")).unwrap_or(0.0).max(0.0);
            let seg_col = data.tone_color(seg, "tone", default_tones[idx % default_tones.len()]);
            let seg_lbl = data.string_field(seg, "label");
            if seg_val > 0.0 {
                parsed.push((seg_val, seg_col, seg_lbl));
            }
        }
        let sum: f32 = parsed.iter().map(|(v, _, _)| *v).sum();
        let denom = max.max(sum).max(1e-6);
        let gap = 1.5_f32;
        let mut cursor_x = rect.left();
        for (idx, (v, col, _)) in parsed.iter().enumerate() {
            let frac = (*v / denom).clamp(0.0, 1.0);
            let raw_w = rect.width() * frac;
            let seg_w = if idx + 1 < parsed.len() {
                (raw_w - gap).max(2.0)
            } else {
                raw_w.max(2.0)
            }
            .min((rect.right() - cursor_x).max(0.0));
            if seg_w >= 1.0 {
                let seg_r = Rect::from_min_size(Pos2::new(cursor_x, rect.top()), Vec2::new(seg_w, bar_h));
                ui.painter().rect_filled(seg_r, radius, *col);
                cursor_x += seg_w + gap;
            }
        }
        let named: Vec<&(f32, Color32, Option<String>)> =
            parsed.iter().filter(|(_, _, l)| l.is_some()).collect();
        if !named.is_empty() {
            let tip = named
                .iter()
                .map(|(v, _, l)| format!("{}: {}", l.as_deref().unwrap_or(""), fmt_compact_num(*v)))
                .collect::<Vec<_>>()
                .join(" · ");
            resp.on_hover_text(tip);
            // Compact single-line subtle legend beneath stacked bar
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(10.0, 2.0);
                for (v, col, lbl) in named {
                    let text = format!("{} {}", lbl.as_deref().unwrap_or(""), fmt_compact_num(*v));
                    let tw = measure_text_w(ui, &text, f(11.0));
                    let (lr, _) = ui.allocate_exact_size(Vec2::new(tw + 11.0, 14.0), Sense::hover());
                    ui.painter()
                        .circle_filled(Pos2::new(lr.left() + 3.0, lr.center().y), 2.5, *col);
                    ui.painter().text(
                        Pos2::new(lr.left() + 9.0, lr.center().y),
                        Align2::LEFT_CENTER,
                        &text,
                        f(11.0),
                        theme().muted,
                    );
                }
            });
        }
        return;
    }

    // Standard single-value bar
    if let Some(r) = ratio.filter(|r| *r > 0.001) {
        let fill_w = (rect.width() * r).clamp(bar_h.min(rect.width()), rect.width());
        let bar = Rect::from_min_size(rect.min, Vec2::new(fill_w, bar_h));
        ui.painter().rect_filled(bar, radius, accent);
    }
    if let (Some(v), Some(r)) = (value, ratio) {
        resp.on_hover_text(format!(
            "{} / {} ({}%)",
            fmt_compact_num(v),
            fmt_compact_num(max),
            (r * 100.0).round() as i32
        ));
    }
}

pub(super) fn draw_chart(ui: &mut egui::Ui, node: &Value, data: Data<'_>) {
    let w = ui.available_width().max(40.0);
    let style = node.get_str("style").unwrap_or("line");
    let bars = style == "bar";
    let area_fill = style == "area";
    let spark = style == "spark";
    let default_h = if spark { 28.0 } else { 48.0 };
    let height = (node.get_num("height").unwrap_or(default_h) as f32).clamp(20.0, 240.0);
    let color = data.tone_color(node, "tone", theme().link);
    let unit = data.string_field(node, "unit").unwrap_or_default();

    let raw_arr = node
        .get("values")
        .and_then(|value| data.resolve(value))
        .and_then(Value::as_arr)
        .unwrap_or_default();
    let values: Vec<Option<f32>> = raw_arr
        .iter()
        .rev()
        .take(96)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .map(|value| data.number(Some(value)))
        .collect();

    let label = data.string_field(node, "label");
    let value_text = data.string_field(node, "value_text");
    if label.is_some() || value_text.is_some() {
        let (hr, _) = ui.allocate_exact_size(Vec2::new(w, 16.0), Sense::hover());
        let cy = hr.center().y;
        let vw = if let Some(ref vt) = value_text {
            let vw = measure_text_w(ui, vt, f(T_CAPTION));
            ui.painter().text(
                Pos2::new(hr.right(), cy),
                Align2::RIGHT_CENTER,
                vt,
                f(T_CAPTION),
                theme().soft,
            );
            vw + 8.0
        } else {
            0.0
        };
        if let Some(ref lbl) = label {
            let shown = ellipsize(ui.ctx(), lbl, f(T_CAPTION), (w - vw).max(20.0));
            ui.painter().text(
                Pos2::new(hr.left(), cy),
                Align2::LEFT_CENTER,
                &shown,
                f(T_CAPTION),
                theme().muted,
            );
        }
        ui.add_space(4.0);
    }

    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, height), Sense::hover());
    let plot = Rect::from_min_max(
        Pos2::new(rect.left() + 2.0, rect.top() + 3.0),
        Pos2::new(rect.right() - 2.0, rect.bottom() - 3.0),
    );
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));

    let mut bounds = values
        .iter()
        .flatten()
        .fold(None, |bounds, &value| match bounds {
            Some((lo, hi)) => Some((f32::min(lo, value), f32::max(hi, value))),
            None => Some((value, value)),
        });
    if bars {
        bounds = bounds.map(|(lo, hi)| (lo.min(0.0), hi.max(0.0)));
    }
    let explicit_min = data.number(node.get("min"));
    let explicit_max = data.number(node.get("max"));
    if let Some((mut lo, mut hi)) = bounds {
        if let Some(emin) = explicit_min {
            lo = emin;
        }
        if let Some(emax) = explicit_max {
            hi = emax;
        }
        if hi < lo {
            std::mem::swap(&mut lo, &mut hi);
        }
        bounds = Some((lo, hi));
    }

    let Some((lo, hi)) = bounds else {
        painter.hline(
            plot.x_range(),
            plot.center().y,
            Stroke::new(1.0, theme().track),
        );
        return;
    };

    let y_of = |value: f32| -> f32 {
        if (hi - lo).abs() < 1e-6 {
            plot.center().y
        } else {
            let ratio = ((f64::from(value) - f64::from(lo)) / (f64::from(hi) - f64::from(lo)))
                .clamp(0.0, 1.0) as f32;
            egui::lerp(plot.y_range(), 1.0 - ratio)
        }
    };

    // Subtle baseline for area/bar charts
    if !spark {
        painter.hline(
            plot.x_range(),
            plot.bottom(),
            Stroke::new(1.0, with_alpha(theme().hair, 160)),
        );
    }

    let n = values.len();
    let step = plot.width() / (n.saturating_sub(usize::from(!bars)).max(1) as f32);

    if bars {
        let baseline = y_of(0.0);
        for (index, value) in values.iter().enumerate() {
            let Some(v) = value else { continue };
            let x0 = plot.left() + index as f32 * step;
            let py = y_of(*v);
            let bar = Rect::from_min_max(
                Pos2::new(x0 + step * 0.14, py.min(baseline)),
                Pos2::new(x0 + step * 0.86, py.max(baseline).max(py.min(baseline) + 1.5)),
            );
            painter.rect_filled(bar, CornerRadius::same(2), color);
        }
    } else {
        let mut pts: Vec<Pos2> = Vec::with_capacity(n);
        let flush_run = |run: &mut Vec<Pos2>| {
            if run.is_empty() {
                return;
            }
            if area_fill && run.len() >= 2 {
                let mut mesh = egui::Mesh::default();
                let top_col = with_alpha(color, if theme().is_light { 44 } else { 54 });
                let bot_col = with_alpha(color, 0);
                for seg in run.windows(2) {
                    let (a, b) = (seg[0], seg[1]);
                    let base = mesh.vertices.len() as u32;
                    mesh.colored_vertex(a, top_col);
                    mesh.colored_vertex(b, top_col);
                    mesh.colored_vertex(Pos2::new(b.x, plot.bottom()), bot_col);
                    mesh.colored_vertex(Pos2::new(a.x, plot.bottom()), bot_col);
                    mesh.add_triangle(base, base + 1, base + 2);
                    mesh.add_triangle(base, base + 2, base + 3);
                }
                painter.add(Shape::mesh(mesh));
            }
            if run.len() == 1 {
                painter.circle_filled(run[0], 2.2, color);
            } else {
                painter.add(Shape::line(
                    run.clone(),
                    Stroke::new(if spark { 1.4 } else { 1.75 }, color),
                ));
            }
            run.clear();
        };

        let mut last_pt: Option<Pos2> = None;
        for (index, value) in values.iter().enumerate() {
            let Some(v) = value else {
                flush_run(&mut pts);
                continue;
            };
            let px = if n == 1 {
                plot.center().x
            } else {
                plot.left() + index as f32 * step
            };
            let pt = Pos2::new(px, y_of(*v));
            pts.push(pt);
            last_pt = Some(pt);
        }
        flush_run(&mut pts);

        // Crisp endpoint dot on line / area / spark charts
        if let Some(ep) = last_pt {
            painter.circle_filled(ep, 2.5, color);
        }
    }

    // Optional quiet min/max bounds labels on right edge
    if node.get("show_bounds") == Some(&Value::Bool(true)) && height >= 36.0 {
        let hi_txt = format!("{}{}", fmt_compact_num(hi), unit);
        let lo_txt = format!("{}{}", fmt_compact_num(lo), unit);
        painter.text(
            Pos2::new(plot.right() - 2.0, plot.top() + 5.0),
            Align2::RIGHT_CENTER,
            &hi_txt,
            f(10.0),
            with_alpha(theme().faint, 190),
        );
        painter.text(
            Pos2::new(plot.right() - 2.0, plot.bottom() - 6.0),
            Align2::RIGHT_CENTER,
            &lo_txt,
            f(10.0),
            with_alpha(theme().faint, 190),
        );
    }

    // Interactive hover crosshair & exact value readout
    if let Some(hover_pos) = resp.hover_pos() {
        if n > 0 && plot.width() > 2.0 {
            let rel_x = ((hover_pos.x - plot.left()) / plot.width()).clamp(0.0, 1.0);
            let idx = if bars {
                ((rel_x * n as f32).floor() as usize).min(n - 1)
            } else {
                (rel_x * (n.saturating_sub(1)) as f32).round() as usize
            };
            if let Some(Some(val)) = values.get(idx) {
                let cx = if bars {
                    plot.left() + (idx as f32 + 0.5) * step
                } else if n == 1 {
                    plot.center().x
                } else {
                    plot.left() + idx as f32 * step
                };
                let cy = y_of(*val);
                painter.vline(
                    cx,
                    plot.y_range(),
                    Stroke::new(1.0, with_alpha(theme().faint, 120)),
                );
                painter.circle_filled(Pos2::new(cx, cy), 3.2, color);
                painter.circle_stroke(
                    Pos2::new(cx, cy),
                    4.5,
                    Stroke::new(1.2, with_alpha(color, 110)),
                );
                resp.on_hover_text(format!("{}{}", fmt_compact_num(*val), unit));
            }
        }
    }
    let _ = resolve_tone;
}
