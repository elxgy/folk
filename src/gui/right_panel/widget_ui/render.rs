use super::charts::{draw_chart, draw_gauge, draw_progress};
use super::data::{resolve_tone, Data};
use super::svg::render_svg;
use crate::gui::theme::*;
use eframe::egui::{self, Align, Align2, Color32, CornerRadius, Frame, Margin, Pos2, Rect, RichText, Sense, Stroke, Vec2};
use folk::json::Value;

pub(super) enum Action {
    Refresh,
    File(String, Option<usize>),
    Url(String),
    Compose(String),
}

pub(in crate::gui) fn preview(ui: &mut egui::Ui, view: &Value, data: &Value) {
    let _ = render(ui, view, data, false, &mut |_| None);
}

pub(super) fn render<'a>(
    ui: &mut egui::Ui,
    view: &Value,
    data: &Value,
    interactive: bool,
    load_svg: &mut dyn FnMut(&str) -> Option<String>,
) -> Option<Action> {
    let mut renderer = Renderer {
        budget: 320,
        action: None,
        interactive,
        load_svg,
    };
    renderer.draw(
        ui,
        view,
        Data {
            root: data,
            item: None,
        },
    );
    renderer.action
}

struct Renderer<'f> {
    budget: usize,
    action: Option<Action>,
    interactive: bool,
    load_svg: &'f mut dyn FnMut(&str) -> Option<String>,
}

impl<'f> Renderer<'f> {
    fn draw(&mut self, ui: &mut egui::Ui, node: &Value, data: Data<'_>) {
        if self.budget == 0 {
            return;
        }
        self.budget -= 1;
        match node.get_str("type").unwrap_or("") {
            "column" => {
                let children = node
                    .get("children")
                    .and_then(Value::as_arr)
                    .unwrap_or_default();
                let gap = node.get_num("gap").unwrap_or(6.0).clamp(0.0, 48.0) as f32;
                self.layout_column(ui, children.iter().map(|n| (n, data)), gap);
            }
            "row" => {
                let children = node
                    .get("children")
                    .and_then(Value::as_arr)
                    .unwrap_or_default();
                let gap = node.get_num("gap").unwrap_or(8.0).clamp(0.0, 48.0) as f32;
                let align = node.get_str("align").unwrap_or("start");
                let weights: Option<Vec<f32>> = node.get("weights").and_then(Value::as_arr).map(|arr| {
                    arr.iter()
                        .map(|v| match v {
                            Value::Num(n) if n.is_finite() => (*n).max(0.1) as f32,
                            _ => 1.0,
                        })
                        .collect()
                });
                self.layout_row(ui, children, gap, align, weights.as_deref(), data);
            }
            "grid" => {
                let children = node
                    .get("children")
                    .and_then(Value::as_arr)
                    .unwrap_or_default();
                let cols = (node.get_num("columns").unwrap_or(2.0).round() as usize).clamp(2, 4);
                let gap = node.get_num("gap").unwrap_or(8.0).clamp(0.0, 48.0) as f32;
                self.layout_grid(ui, children, cols, gap, data);
            }
            "surface" => {
                let children = node
                    .get("children")
                    .and_then(Value::as_arr)
                    .unwrap_or_default();
                let gap = node.get_num("gap").unwrap_or(6.0).clamp(0.0, 48.0) as f32;
                let pad = (node.get_num("padding").unwrap_or(10.0).round() as i8).clamp(0, 24);
                let tone_name = data.string_field(node, "tone");
                let fill = match tone_name.as_deref() {
                    Some("raised") => theme().raised,
                    Some("accent") => with_alpha(theme().link, if theme().is_light { 22 } else { 24 }),
                    Some("ok") => with_alpha(theme().ok, if theme().is_light { 22 } else { 24 }),
                    Some("warn") => with_alpha(theme().warn, if theme().is_light { 22 } else { 24 }),
                    Some("danger") => with_alpha(theme().red, if theme().is_light { 22 } else { 24 }),
                    _ => theme().bg,
                };
                let avail_w = ui.available_width();
                Frame::new()
                    .fill(fill)
                    .corner_radius(CornerRadius::same(theme().r_ctrl))
                    .inner_margin(Margin::same(pad))
                    .show(ui, |ui| {
                        ui.set_width((avail_w - (pad as f32) * 2.0).max(40.0));
                        self.layout_column(ui, children.iter().map(|n| (n, data)), gap);
                    });
            }
            "divider" => {
                let m = node.get_num("margin").unwrap_or(4.0).clamp(0.0, 24.0) as f32;
                if m > 0.0 {
                    ui.add_space(m);
                }
                let (r, _) =
                    ui.allocate_exact_size(Vec2::new(ui.available_width().max(1.0), 1.0), Sense::hover());
                ui.painter().rect_filled(r, CornerRadius::ZERO, theme().hair);
                if m > 0.0 {
                    ui.add_space(m);
                }
            }
            "spacer" => {
                ui.add_space(node.get_num("height").unwrap_or(8.0).clamp(0.0, 240.0) as f32);
            }
            "repeat" => {
                let items = node
                    .get("items")
                    .and_then(|items| data.resolve(items))
                    .and_then(Value::as_arr);
                let gap = node.get_num("gap").unwrap_or(6.0).clamp(0.0, 48.0) as f32;
                if let (Some(items), Some(template)) = (items, node.get("template")) {
                    let children = items.iter().take(30).map(|item| {
                        (
                            template,
                            Data {
                                root: data.root,
                                item: Some(item),
                            },
                        )
                    });
                    self.layout_column(ui, children, gap);
                }
            }
            "text" => self.draw_text(ui, node, data),
            "metric" => self.draw_metric(ui, node, data),
            "kv" => self.draw_kv(ui, node, data),
            "badge" => self.draw_badge(ui, node, data),
            "icon" => self.draw_icon(ui, node, data),
            "gauge" => draw_gauge(ui, node, data),
            "progress" => draw_progress(ui, node, data),
            "chart" => draw_chart(ui, node, data),
            "svg" => self.draw_svg(ui, node, data),
            "button" => self.draw_button(ui, node, data),
            _ => {}
        }
    }

    fn draw_text(&self, ui: &mut egui::Ui, node: &Value, data: Data<'_>) {
        let text = data.display(node.get_str("text").unwrap_or(""));
        let is_mono = node.get("mono") == Some(&Value::Bool(true));
        let font = match (node.get_str("size"), is_mono) {
            (Some("caption"), true) => mono(T_MONO_CAPTION),
            (Some("caption"), false) => f(T_CAPTION),
            (Some("subtitle"), true) => mono(T_MONO),
            (Some("subtitle"), false) => fm(T_UI),
            (Some("title"), true) => mono(16.0),
            (Some("title"), false) => fm(17.0),
            (Some("display"), true) => mono(25.0),
            (Some("display"), false) => fm(27.0),
            (_, true) => mono(T_MONO_MICRO),
            (_, false) => f(T_SMALL),
        };
        let color = data.tone_color(node, "tone", theme().ink);
        let align = node.get_str("align").unwrap_or("left");
        let add_label = |ui: &mut egui::Ui| {
            let label = egui::Label::new(RichText::new(&text).font(font.clone()).color(color));
            ui.add(if node.get("wrap") == Some(&Value::Bool(false)) {
                label.truncate()
            } else {
                label.wrap()
            });
        };
        match align {
            "center" => {
                ui.vertical_centered(add_label);
            }
            "right" => {
                ui.with_layout(egui::Layout::top_down(Align::Max), add_label);
            }
            _ => add_label(ui),
        }
    }

    fn draw_metric(&self, ui: &mut egui::Ui, node: &Value, data: Data<'_>) {
        let label = data.display(node.get_str("label").unwrap_or(""));
        let value = data.display_value(node.get("value"));
        let unit = data.string_field(node, "unit");
        let sublabel = data.string_field(node, "sublabel");
        let delta = data.string_field(node, "delta");
        let val_col = data.tone_color(node, "tone", theme().ink);
        let delta_col = data.tone_color(node, "delta_tone", theme().muted);
        let center = node.get_str("align") == Some("center");
        let (val_sz, unit_sz) = match node.get_str("size") {
            Some("compact") => (16.0, T_CAPTION),
            Some("large") => (27.0, T_SMALL),
            _ => (21.0, T_MICRO),
        };
        let body = |ui: &mut egui::Ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.add(
                egui::Label::new(RichText::new(&label).font(f(T_CAPTION)).color(theme().muted))
                    .truncate(),
            );
            let mut job = egui::text::LayoutJob::default();
            job.append(&value, 0.0, egui::TextFormat::simple(fm(val_sz), val_col));
            if let Some(ref u) = unit {
                let prefix = if u.starts_with('°') || u.starts_with('%') {
                    ""
                } else {
                    " "
                };
                job.append(
                    &format!("{prefix}{u}"),
                    0.0,
                    egui::TextFormat::simple(f(unit_sz), theme().muted),
                );
            }
            if let Some(ref d) = delta {
                job.append(
                    &format!("  {d}"),
                    0.0,
                    egui::TextFormat::simple(f(T_CAPTION), delta_col),
                );
            }
            ui.add(egui::Label::new(job).truncate());
            if let Some(ref sub) = sublabel {
                ui.add(
                    egui::Label::new(RichText::new(sub).font(f(T_CAPTION)).color(theme().faint))
                        .truncate(),
                );
            }
        };
        if center {
            ui.vertical_centered(body);
        } else {
            ui.vertical(body);
        }
    }

    fn draw_kv(&self, ui: &mut egui::Ui, node: &Value, data: Data<'_>) {
        let w = ui.available_width().max(40.0);
        let label = data.display(node.get_str("label").unwrap_or(""));
        let value = data.display_value(node.get("value"));
        let use_mono = node.get("mono") == Some(&Value::Bool(true));
        let val_font = if use_mono {
            mono(T_MONO_CAPTION)
        } else {
            f(T_CAPTION)
        };
        let val_col = data.tone_color(node, "tone", theme().ink);
        let dot_col = data
            .string_field(node, "dot")
            .map(|d| resolve_tone(Some(&d), theme().muted));

        let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 19.0), Sense::hover());
        let cy = rect.center().y;
        let dot_off = if let Some(dc) = dot_col {
            ui.painter()
                .circle_filled(Pos2::new(rect.left() + 4.0, cy), 2.75, dc);
            13.0
        } else {
            0.0
        };
        let max_val_w = (w - dot_off) * 0.62;
        let shown_val = ellipsize(ui.ctx(), &value, val_font.clone(), max_val_w.max(24.0));
        let vw = measure_text_w(ui, &shown_val, val_font.clone());
        let lbl_max = (w - dot_off - vw - 10.0).max(20.0);
        let shown_lbl = ellipsize(ui.ctx(), &label, f(T_CAPTION), lbl_max);
        ui.painter().text(
            Pos2::new(rect.left() + dot_off, cy),
            Align2::LEFT_CENTER,
            &shown_lbl,
            f(T_CAPTION),
            theme().muted,
        );
        ui.painter().text(
            Pos2::new(rect.right(), cy),
            Align2::RIGHT_CENTER,
            &shown_val,
            val_font,
            val_col,
        );
    }

    fn draw_badge(&self, ui: &mut egui::Ui, node: &Value, data: Data<'_>) {
        let text = data.display(node.get_str("text").unwrap_or(""));
        let tone_name = data.string_field(node, "tone");
        let (bg, fg) = match tone_name.as_deref() {
            Some("accent") => (with_alpha(theme().link, 30), theme().link),
            Some("ok") => (with_alpha(theme().ok, 30), theme().ok),
            Some("warn") => (with_alpha(theme().warn, 30), theme().warn),
            Some("danger") => (with_alpha(theme().red, 30), theme().red),
            _ => (theme().chip_subtle, theme().soft),
        };
        let dot = node.get("dot") == Some(&Value::Bool(true));
        let font = fm(T_CAPTION);
        let tw = measure_text_w(ui, &text, font.clone());
        let dot_w = if dot { 10.0 } else { 0.0 };
        let w = (tw + 14.0 + dot_w).min(ui.available_width().max(24.0));
        let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 20.0), Sense::hover());
        ui.painter()
            .rect_filled(rect, CornerRadius::same(theme().r_chip), bg);
        if dot {
            ui.painter()
                .circle_filled(Pos2::new(rect.left() + 8.5, rect.center().y), 2.5, fg);
        }
        let shown = ellipsize(ui.ctx(), &text, font.clone(), (w - 12.0 - dot_w).max(8.0));
        ui.painter().text(
            Pos2::new(rect.left() + 7.0 + dot_w, rect.center().y),
            Align2::LEFT_CENTER,
            &shown,
            font,
            fg,
        );
    }

    fn draw_icon(&self, ui: &mut egui::Ui, node: &Value, data: Data<'_>) {
        let name = data.display(node.get_str("name").unwrap_or("info"));
        let size = (node.get_num("size").unwrap_or(16.0) as f32).clamp(10.0, 48.0);
        let col = data.tone_color(node, "tone", theme().muted);
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
        paint_widget_icon(ui.painter(), rect.center(), size, &name, col);
    }

    fn draw_svg(&mut self, ui: &mut egui::Ui, node: &Value, data: Data<'_>) {
        let avail_w = ui.available_width().max(16.0);
        if let Some(label) = data.string_field(node, "label") {
            ui.add(
                egui::Label::new(RichText::new(label).font(f(T_CAPTION)).color(theme().muted))
                    .wrap(),
            );
            ui.add_space(4.0);
        }
        let raw_markup = if let Some(m) = node.get_str("markup") {
            Some(data.display(m))
        } else if let Some(file) = node.get_str("file") {
            (self.load_svg)(file).map(|loaded| data.display(&loaded))
        } else {
            None
        };
        let Some(markup) = raw_markup else {
            ui.label(
                RichText::new("SVG file unavailable")
                    .font(f(T_CAPTION))
                    .color(theme().muted),
            );
            return;
        };
        let height = (node.get_num("height").unwrap_or(80.0) as f32).clamp(16.0, 240.0);
        let width = node
            .get_num("width")
            .map(|w| (w as f32).clamp(16.0, 400.0).min(avail_w))
            .unwrap_or(avail_w);
        let (outer, _) = ui.allocate_exact_size(Vec2::new(avail_w, height), Sense::hover());
        let x = match node.get_str("align").unwrap_or("center") {
            "left" => outer.left(),
            "right" => outer.right() - width,
            _ => outer.center().x - width * 0.5,
        };
        let rect = Rect::from_min_size(Pos2::new(x, outer.top()), Vec2::new(width, height));
        let color = data.tone_color(node, "tone", theme().ink);
        render_svg(ui.painter(), rect, &markup, color);
    }

    fn draw_button(&mut self, ui: &mut egui::Ui, node: &Value, data: Data<'_>) {
        let label = data.display(node.get_str("label").unwrap_or(""));
        let icon = data.string_field(node, "icon");
        let style = node.get_str("style").unwrap_or("ghost");
        let action = node
            .get("action")
            .and_then(|action| Self::button_action(action, data));
        let clicked = ui
            .add_enabled_ui(self.interactive && action.is_some(), |ui| {
                styled_widget_button(ui, &label, icon.as_deref(), style, None)
            })
            .inner;
        if clicked {
            self.action = action;
        }
    }

    fn layout_row(
        &mut self,
        ui: &mut egui::Ui,
        children: &[Value],
        gap: f32,
        align: &str,
        weights: Option<&[f32]>,
        data: Data<'_>,
    ) {
        if children.is_empty() {
            return;
        }
        let width = ui.available_width();
        let total_gaps = gap * children.len().saturating_sub(1) as f32;
        let usable = (width - total_gaps).max(0.0);
        let col_widths: Vec<f32> = if let Some(ws) = weights.filter(|w| w.len() == children.len()) {
            let sum: f32 = ws.iter().sum::<f32>().max(0.01);
            ws.iter().map(|w| usable * (*w / sum)).collect()
        } else {
            vec![usable / children.len() as f32; children.len()]
        };

        let can_fit = col_widths.iter().all(|&cw| cw >= 64.0);
        if !can_fit {
            self.layout_column(ui, children.iter().map(|n| (n, data)), gap);
            return;
        }

        let origin = ui.next_widget_position();
        let row_id = ui.scope_id().with(("wrow-h", children.len()));
        let prev_heights: Option<(f32, Vec<f32>)> = if align != "start" {
            ui.ctx().data(|d| d.get_temp(row_id))
        } else {
            None
        };

        let mut x = origin.x;
        let mut max_h = 0.0_f32;
        let mut measured = Vec::with_capacity(children.len());
        for (index, (node, &col_w)) in children.iter().zip(col_widths.iter()).enumerate() {
            let y_off = prev_heights
                .as_ref()
                .and_then(|(row_h, hs)| {
                    let ch = *hs.get(index)?;
                    let spare = (*row_h - ch).max(0.0);
                    match align {
                        "center" => Some((spare * 0.5).floor()),
                        "end" => Some(spare.floor()),
                        _ => Some(0.0),
                    }
                })
                .unwrap_or(0.0);
            let rect = Rect::from_min_max(
                Pos2::new(x, origin.y + y_off),
                Pos2::new(x + col_w, ui.max_rect().bottom().max(origin.y + y_off)),
            );
            let mut column = ui.new_child(
                egui::UiBuilder::new()
                    .id_salt(("column", index))
                    .max_rect(rect)
                    .layout(egui::Layout::top_down(Align::Min)),
            );
            column.set_clip_rect(ui.clip_rect().intersect(rect));
            column.set_width(col_w);
            self.draw(&mut column, node, data);
            let child_h = (column.min_rect().bottom() - (origin.y + y_off)).max(0.0);
            measured.push(child_h);
            max_h = max_h.max(child_h + y_off);
            x += col_w + gap;
        }
        if align != "start" {
            let actual_max = measured.iter().copied().fold(0.0_f32, f32::max);
            ui.ctx()
                .data_mut(|d| d.insert_temp(row_id, (actual_max, measured)));
        }
        ui.allocate_space(Vec2::new(width, max_h));
    }

    fn layout_grid(
        &mut self,
        ui: &mut egui::Ui,
        children: &[Value],
        want_cols: usize,
        gap: f32,
        data: Data<'_>,
    ) {
        if children.is_empty() {
            return;
        }
        let width = ui.available_width();
        let mut cols = want_cols.clamp(1, 4);
        while cols > 1 {
            let cw = (width - gap * (cols - 1) as f32) / cols as f32;
            if cw >= 72.0 {
                break;
            }
            cols -= 1;
        }
        if cols <= 1 {
            self.layout_column(ui, children.iter().map(|n| (n, data)), gap);
            return;
        }
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for (row_idx, chunk) in children.chunks(cols).enumerate() {
                if self.budget == 0 {
                    break;
                }
                if row_idx > 0 {
                    ui.add_space(gap);
                }
                ui.push_id(("grid-row", row_idx), |ui| {
                    let origin = ui.next_widget_position();
                    let col_w = (width - gap * (cols - 1) as f32) / cols as f32;
                    let mut bottom = origin.y;
                    for (ci, node) in chunk.iter().enumerate() {
                        let cx = origin.x + ci as f32 * (col_w + gap);
                        let rect = Rect::from_min_max(
                            Pos2::new(cx, origin.y),
                            Pos2::new(cx + col_w, ui.max_rect().bottom().max(origin.y)),
                        );
                        let mut cell = ui.new_child(
                            egui::UiBuilder::new()
                                .id_salt(("cell", ci))
                                .max_rect(rect)
                                .layout(egui::Layout::top_down(Align::Min)),
                        );
                        cell.set_clip_rect(ui.clip_rect().intersect(rect));
                        cell.set_width(col_w);
                        self.draw(&mut cell, node, data);
                        bottom = bottom.max(cell.min_rect().bottom());
                    }
                    ui.allocate_space(Vec2::new(width, (bottom - origin.y).max(0.0)));
                });
            }
        });
    }

    fn layout_column<'a>(
        &mut self,
        ui: &mut egui::Ui,
        children: impl IntoIterator<Item = (&'a Value, Data<'a>)>,
        gap: f32,
    ) {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for (index, (node, data)) in children.into_iter().enumerate() {
                if self.budget == 0 {
                    break;
                }
                if index > 0 {
                    ui.add_space(gap);
                }
                ui.push_id(index, |ui| self.draw(ui, node, data));
            }
        });
    }

    fn button_action<'a>(action: &'a Value, data: Data<'a>) -> Option<Action> {
        let field = |name| {
            let (text, complete) = data.interpolate(action.get_str(name)?);
            (complete && !text.trim().is_empty()).then_some(text)
        };
        match action.get_str("type")? {
            "refresh" => Some(Action::Refresh),
            "open_file" => {
                let line = data
                    .number(action.get("line"))
                    .filter(|line| *line >= 1.0)
                    .map(|line| line as usize);
                Some(Action::File(field("path")?, line))
            }
            "open_url" => Some(Action::Url(field("url")?)),
            "compose" => Some(Action::Compose(field("text")?)),
            _ => None,
        }
    }
}

pub(super) fn ghost_button(ui: &mut egui::Ui, label: &str, hint: Option<&str>) -> bool {
    styled_widget_button(ui, label, None, "ghost", hint)
}

fn styled_widget_button(
    ui: &mut egui::Ui,
    label: &str,
    icon: Option<&str>,
    style: &str,
    hint: Option<&str>,
) -> bool {
    let icon_pad = if icon.is_some() { 18.0 } else { 0.0 };
    let font = fm(T_SMALL);
    let max_text_w = (ui.available_width() - 18.0 - icon_pad).max(16.0);
    let shown = ellipsize(ui.ctx(), label, font.clone(), max_text_w);
    let tw = measure_text_w(ui, &shown, font.clone());
    let btn_w = (tw + 18.0 + icon_pad).min(ui.available_width().max(28.0));
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(btn_w, 26.0), Sense::click());
    let resp = if let Some(hint) = hint {
        resp.on_hover_text(hint)
    } else {
        resp
    }
    .on_hover_cursor(egui::CursorIcon::PointingHand);

    let hovered = resp.hovered() || resp.has_focus();
    let (fill, fg) = match style {
        "primary" => (
            if hovered { theme().send_hover } else { theme().link },
            theme().primary_fg,
        ),
        "subtle" => (
            if hovered { theme().sel_side } else { theme().chip_subtle },
            if hovered { theme().ink } else { theme().soft },
        ),
        _ => (
            if hovered { theme().hover_side } else { Color32::TRANSPARENT },
            if hovered { theme().ink } else { theme().soft },
        ),
    };
    if fill != Color32::TRANSPARENT {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(theme().r_ctrl), fill);
    }
    if let Some(ic) = icon {
        paint_widget_icon(
            ui.painter(),
            Pos2::new(rect.left() + 14.0, rect.center().y),
            13.5,
            ic,
            fg,
        );
    }
    ui.painter().text(
        Pos2::new(rect.left() + 9.0 + icon_pad, rect.center().y),
        Align2::LEFT_CENTER,
        &shown,
        font,
        fg,
    );
    if resp.has_focus() {
        focus_ring(ui, rect, theme().r_ctrl);
    }
    resp.clicked()
}

pub(super) fn paint_widget_icon(
    painter: &egui::Painter,
    center: Pos2,
    size: f32,
    name: &str,
    color: Color32,
) {
    // Reuse Folk's core stroke icons where there is a direct match.
    let core = match name {
        "git-branch" => Some(Ico::GitBranch),
        "terminal" => Some(Ico::Terminal),
        "folder" => Some(Ico::Folder),
        "file" => Some(Ico::FileText),
        "check" => Some(Ico::Check),
        "info" => Some(Ico::Info),
        "server" => Some(Ico::Server),
        "refresh" => Some(Ico::Refresh),
        _ => None,
    };
    if let Some(ico) = core {
        stroke_icon(painter, center, size, ico, color);
        return;
    }

    let stroke = Stroke::new((size * 0.085).clamp(1.2, 1.75), color);
    let k = size / 24.0;
    let pt = |x: f32, y: f32| Pos2::new(center.x + (x - 12.0) * k, center.y + (y - 12.0) * k);
    let seg = |a: (f32, f32), b: (f32, f32)| {
        painter.line_segment([pt(a.0, a.1), pt(b.0, b.1)], stroke);
    };
    let rad = |v: f32| CornerRadius::same(((v * k).round() as u8).max(1));

    match name {
        "cpu" => {
            painter.rect_stroke(Rect::from_min_max(pt(6.0, 6.0), pt(18.0, 18.0)), rad(2.0), stroke, egui::StrokeKind::Middle);
            painter.rect_stroke(Rect::from_min_max(pt(9.5, 9.5), pt(14.5, 14.5)), rad(1.0), stroke, egui::StrokeKind::Middle);
            for p in [9.0, 15.0] {
                seg((p, 3.0), (p, 6.0));
                seg((p, 18.0), (p, 21.0));
                seg((3.0, p), (6.0, p));
                seg((18.0, p), (21.0, p));
            }
        }
        "gpu" => {
            painter.rect_stroke(Rect::from_min_max(pt(3.5, 6.5), pt(20.5, 17.5)), rad(2.0), stroke, egui::StrokeKind::Middle);
            painter.circle_stroke(pt(9.5, 12.0), 3.0 * k, stroke);
            painter.circle_stroke(pt(16.0, 12.0), 2.2 * k, stroke);
            seg((7.0, 17.5), (7.0, 20.0));
            seg((12.0, 17.5), (12.0, 20.0));
        }
        "memory" => {
            painter.rect_stroke(Rect::from_min_max(pt(3.5, 7.5), pt(20.5, 16.5)), rad(1.5), stroke, egui::StrokeKind::Middle);
            for x in [7.0, 11.0, 15.0, 18.0] {
                seg((x, 16.5), (x, 19.5));
            }
            seg((7.0, 10.5), (7.0, 13.5));
            seg((12.0, 10.5), (12.0, 13.5));
            seg((17.0, 10.5), (17.0, 13.5));
        }
        "disk" => {
            painter.rect_stroke(Rect::from_min_max(pt(4.0, 4.0), pt(20.0, 20.0)), rad(2.5), stroke, egui::StrokeKind::Middle);
            painter.circle_stroke(pt(12.0, 11.0), 4.0 * k, stroke);
            painter.circle_filled(pt(12.0, 11.0), 1.2 * k, color);
            seg((7.5, 17.5), (16.5, 17.5));
        }
        "thermometer" => {
            painter.circle_stroke(pt(12.0, 16.8), 3.2 * k, stroke);
            seg((10.3, 14.0), (10.3, 5.2));
            seg((13.7, 14.0), (13.7, 5.2));
            seg((10.3, 5.2), (13.7, 5.2));
            seg((12.0, 10.5), (12.0, 16.5));
        }
        "zap" => {
            let pts = vec![pt(13.0, 3.0), pt(5.5, 13.5), pt(11.5, 13.5), pt(10.5, 21.0), pt(18.5, 10.5), pt(12.5, 10.5)];
            painter.add(egui::Shape::closed_line(pts, stroke));
        }
        "activity" => {
            let pts = vec![pt(3.0, 12.5), pt(7.0, 12.5), pt(9.5, 6.0), pt(14.0, 18.0), pt(16.8, 12.5), pt(21.0, 12.5)];
            painter.add(egui::Shape::line(pts, stroke));
        }
        "clock" => {
            painter.circle_stroke(pt(12.0, 12.0), 8.2 * k, stroke);
            seg((12.0, 7.5), (12.0, 12.0));
            seg((12.0, 12.0), (15.5, 14.0));
        }
        "sun" => {
            painter.circle_stroke(pt(12.0, 12.0), 4.0 * k, stroke);
            for i in 0..8 {
                let a = i as f32 * std::f32::consts::TAU / 8.0;
                seg((12.0 + 6.5 * a.cos(), 12.0 + 6.5 * a.sin()), (12.0 + 9.0 * a.cos(), 12.0 + 9.0 * a.sin()));
            }
        }
        "cloud" | "rain" => {
            let pts = vec![pt(7.0, 16.0), pt(17.5, 16.0), pt(19.8, 14.2), pt(19.5, 11.2), pt(16.8, 9.8), pt(15.0, 7.0), pt(11.0, 6.8), pt(8.5, 9.2), pt(5.5, 10.5), pt(5.0, 13.8)];
            painter.add(egui::Shape::closed_line(pts, stroke));
            if name == "rain" {
                seg((8.5, 18.2), (7.5, 20.8));
                seg((12.5, 18.2), (11.5, 20.8));
                seg((16.5, 18.2), (15.5, 20.8));
            }
        }
        "wind" => {
            seg((3.5, 9.0), (16.5, 9.0));
            seg((3.5, 13.0), (20.0, 13.0));
            seg((3.5, 17.0), (14.0, 17.0));
        }
        "alert" => {
            let pts = vec![pt(12.0, 4.0), pt(20.5, 19.0), pt(3.5, 19.0)];
            painter.add(egui::Shape::closed_line(pts, stroke));
            seg((12.0, 9.5), (12.0, 13.8));
            painter.circle_filled(pt(12.0, 16.3), (1.1 * k).max(1.0), color);
        }
        "globe" => {
            painter.circle_stroke(pt(12.0, 12.0), 8.2 * k, stroke);
            seg((4.0, 12.0), (20.0, 12.0));
            seg((12.0, 3.8), (12.0, 20.2));
        }
        "play" => {
            let pts = vec![pt(7.5, 5.5), pt(18.5, 12.0), pt(7.5, 18.5)];
            painter.add(egui::Shape::closed_line(pts, stroke));
        }
        "sparkles" => {
            let pts = vec![pt(12.0, 3.5), pt(14.0, 10.0), pt(20.5, 12.0), pt(14.0, 14.0), pt(12.0, 20.5), pt(10.0, 14.0), pt(3.5, 12.0), pt(10.0, 10.0)];
            painter.add(egui::Shape::closed_line(pts, stroke));
        }
        "gauge" => {
            let mut pts = Vec::new();
            for i in 0..=16 {
                let a = (150.0 + 240.0 * (i as f32 / 16.0)).to_radians();
                pts.push(pt(12.0 + 7.8 * a.cos(), 13.0 + 7.8 * a.sin()));
            }
            painter.add(egui::Shape::line(pts, stroke));
            seg((12.0, 13.0), (16.5, 9.0));
            painter.circle_filled(pt(12.0, 13.0), (1.4 * k).max(1.0), color);
        }
        _ => stroke_icon(painter, center, size, Ico::Info, color),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use folk::json;

    #[test]
    fn widget_rows_stack_and_action_bindings_require_data() {
        let view = json::parse(r#"{
            "version":1,"type":"row","children":[
                {"type":"text","text":"Open {{count}}"},
                {"type":"repeat","items":"{{items}}","template":{"type":"text","text":"{{item.label}}"}},
                {"type":"button","label":"Open issue","action":{"type":"compose","text":"Review {{items.0.label}}"}}
            ]
        }"#).unwrap();
        let data =
            json::parse(r#"{"count":2,"items":[{"label":"Release checks"},{"label":"Docs"}]}"#)
                .unwrap();
        let ctx = egui::Context::default();
        for width in [170.0, 300.0] {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(
                        Pos2::ZERO,
                        Vec2::new(width, 200.0),
                    )),
                    ..Default::default()
                },
                |ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        render(ui, &view, &data, true, &mut |_| None);
                    });
                },
            );
            output.textures_delta.clear();
            let position = |text: &str| {
                output
                    .shapes
                    .iter()
                    .find_map(|shape| {
                        if let egui::Shape::Text(value) = &shape.shape {
                            (value.galley.text() == text).then_some(value.pos)
                        } else {
                            None
                        }
                    })
                    .unwrap_or_else(|| panic!("missing {text} at width {width}"))
            };
            let (first, second) = (position("Open 2"), position("Release checks"));
            if width < 200.0 {
                assert!(second.y > first.y);
            } else {
                assert!(second.x > first.x);
            }
            assert!(position("Docs").y > second.y);
        }
        let button = view.get("children").unwrap().as_arr().unwrap()[2]
            .get("action")
            .unwrap();
        let bound = Renderer::button_action(
            button,
            Data {
                root: &data,
                item: None,
            },
        );
        assert!(matches!(bound, Some(Action::Compose(text)) if text == "Review Release checks"));
        assert!(Renderer::button_action(
            button,
            Data {
                root: &Value::Null,
                item: None
            }
        )
        .is_none());
    }

    #[test]
    fn renders_vram_gauge_segments_area_chart_and_kv() {
        let view = json::parse(r#"{
            "version": 1,
            "type": "column",
            "gap": 8,
            "children": [
                {"type": "row", "weights": [1.0, 1.3], "align": "center", "children": [
                    {"type": "gauge", "value": "{{used}}", "max": "{{total}}", "style": "arc", "size": 108, "label": "VRAM", "value_text": "{{used}} GB", "sublabel": "{{pct}}%", "warn_at": 75, "danger_at": 90, "ticks": true},
                    {"type": "column", "gap": 4, "children": [
                        {"type": "kv", "label": "Temp", "value": "{{temp}}°C", "dot": "ok"},
                        {"type": "badge", "text": "RTX 4090", "tone": "accent"}
                    ]}
                ]},
                {"type": "progress", "label": "Split", "max": 24, "segments": [
                    {"value": 14.2, "tone": "accent", "label": "Model"},
                    {"value": 3.4, "tone": "ok", "label": "KV"}
                ]},
                {"type": "chart", "values": [40, 55, 72, 74], "style": "area", "min": 0, "max": 100, "unit": "%", "height": 44}
            ]
        }"#).unwrap();
        let data = json::parse(r#"{"used": 18.4, "total": 24, "pct": 77, "temp": 64}"#).unwrap();
        let ctx = egui::Context::default();
        let mut out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(340.0, 320.0))),
                ..Default::default()
            },
            |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    render(ui, &view, &data, true, &mut |_| None);
                });
            },
        );
        out.textures_delta.clear();
        let texts: Vec<String> = out
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Text(t) => Some(t.galley.text().to_string()),
                _ => None,
            })
            .collect();
        for needle in ["18.4 GB", "77%", "VRAM", "64°C", "RTX 4090", "Split"] {
            assert!(texts.iter().any(|t| t.contains(needle)), "missing {needle} in {texts:?}");
        }
    }
}
