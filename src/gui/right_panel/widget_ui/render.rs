// Declarative native `ui` widget tree renderer for GPUI: column, row, grid, card, text,
// metric, kv, badge, divider, progress, gauge, chart, svg, list, table, and interactive buttons.
use super::charts::{render_chart, render_gauge, render_progress};
use super::data::Data;
use super::svg::render_svg_element;
use crate::gui::root::FolkRoot;
use crate::gui::theme::{
    spx as px, with_alpha, Theme, MONO_FONT, T_CAPTION, T_MICRO, T_PROSE, T_SMALL, T_TITLE, T_UI,
    UI_FONT,
};
use folk::json::Value;
use gpui::{div, prelude::*, AnyElement, Context, FontWeight, SharedString};

#[derive(Clone, Debug)]
pub(crate) enum NativeAction {
    Refresh,
    Url(String),
    File(String, Option<usize>),
    Compose(String),
}

fn parse_action(node: &Value, data: Data<'_>) -> Option<NativeAction> {
    let act = node.get("action")?;
    let kind = act.get_str("type").or_else(|| act.as_str())?;
    match kind {
        "refresh" => Some(NativeAction::Refresh),
        "open_url" | "url" => Some(NativeAction::Url(data.string_field(act, "url")?)),
        "open_file" | "file" => {
            let file = data.string_field(act, "file")?;
            let line = data.number(act.get("line")).map(|n| n.max(1.0) as usize);
            Some(NativeAction::File(file, line))
        }
        "compose" => Some(NativeAction::Compose(data.string_field(act, "text")?)),
        _ => None,
    }
}

pub(crate) fn render_native_view(
    widget_id: &str,
    view: &Value,
    root_data: &Value,
    interactive: bool,
    t: Theme,
    load_svg: &mut dyn FnMut(&str) -> Option<String>,
    cx: &mut Context<FolkRoot>,
    on_action: &dyn Fn(&mut FolkRoot, NativeAction, &mut Context<FolkRoot>),
) -> AnyElement {
    let data = Data {
        root: root_data,
        item: None,
    };
    let mut seq = 0usize;
    render_node(
        widget_id,
        view,
        data,
        0,
        interactive,
        t,
        load_svg,
        &mut seq,
        cx,
        on_action,
    )
}

#[allow(clippy::too_many_arguments)]
fn render_node(
    wid: &str,
    node: &Value,
    data: Data<'_>,
    depth: usize,
    interactive: bool,
    t: Theme,
    load_svg: &mut dyn FnMut(&str) -> Option<String>,
    seq: &mut usize,
    cx: &mut Context<FolkRoot>,
    on_action: &dyn Fn(&mut FolkRoot, NativeAction, &mut Context<FolkRoot>),
) -> AnyElement {
    if depth > 10 {
        return div().into_any_element();
    }
    let kind = node.get_str("type").unwrap_or("text");
    *seq += 1;
    let nid = *seq;

    match kind {
        "column" | "vstack" => {
            let gap = node.get_num("gap").unwrap_or(6.0).clamp(0.0, 24.0) as f32;
            let children_arr = match node.get("children") {
                Some(Value::Arr(c)) => c.as_slice(),
                _ => &[],
            };
            let center_col = children_arr.iter().any(|ch| {
                ch.get_str("type") == Some("gauge")
                    || ch.get_str("align") == Some("center")
            });
            let mut col = div()
                .w_full()
                .font_family(UI_FONT)
                .flex()
                .flex_col()
                .when(center_col, |d| d.items_center())
                .gap(px(gap));
            for ch in children_arr {
                col = col.child(render_node(
                    wid,
                    ch,
                    data,
                    depth + 1,
                    interactive,
                    t,
                    load_svg,
                    seq,
                    cx,
                    on_action,
                ));
            }
            col.into_any_element()
        }
        "row" | "hstack" => {
            let gap = node.get_num("gap").unwrap_or(8.0).clamp(0.0, 24.0) as f32;
            let align = node.get_str("align").unwrap_or("start");
            let mut row = div().w_full().flex().flex_row().gap(px(gap));
            row = match align {
                "center" => row.items_center(),
                "end" => row.items_end(),
                _ => row.items_start(),
            };
            let weights: Vec<f32> = node
                .get("weights")
                .and_then(|v| match v {
                    Value::Arr(a) => Some(
                        a.iter()
                            .map(|n| match n {
                                Value::Num(x) => (*x as f32).max(0.1),
                                _ => 1.0,
                            })
                            .collect(),
                    ),
                    _ => None,
                })
                .unwrap_or_default();
            if let Some(Value::Arr(children)) = node.get("children") {
                for (ci, ch) in children.iter().enumerate() {
                    let child_el = render_node(
                        wid,
                        ch,
                        data,
                        depth + 1,
                        interactive,
                        t,
                        load_svg,
                        seq,
                        cx,
                        on_action,
                    );
                    let is_fixed_gauge = ch.get_str("type") == Some("gauge");
                    if is_fixed_gauge {
                        row = row.child(div().flex_shrink_0().child(child_el));
                    } else {
                        let _ = weights.get(ci);
                        row = row.child(div().flex_1().min_w_0().child(child_el));
                    }
                }
            }
            row.into_any_element()
        }
        "grid" => {
            let cols = (node.get_num("columns").unwrap_or(2.0) as usize).clamp(1, 4);
            let gap = node.get_num("gap").unwrap_or(6.0).clamp(0.0, 20.0) as f32;
            let mut outer = div().w_full().flex().flex_col().gap(px(gap));
            if let Some(Value::Arr(children)) = node.get("children") {
                for chunk in children.chunks(cols) {
                    let mut r = div().w_full().flex().flex_row().gap(px(gap));
                    for ch in chunk {
                        r = r.child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(render_node(
                                    wid,
                                    ch,
                                    data,
                                    depth + 1,
                                    interactive,
                                    t,
                                    load_svg,
                                    seq,
                                    cx,
                                    on_action,
                                )),
                        );
                    }
                    // Keep trailing incomplete rows aligned to the same column width
                    for _ in chunk.len()..cols {
                        r = r.child(div().flex_1().min_w_0());
                    }
                    outer = outer.child(r);
                }
            }
            outer.into_any_element()
        }
        "card" | "box" => {
            let pad = node.get_num("padding").unwrap_or(8.0).clamp(4.0, 18.0) as f32;
            let gap = node.get_num("gap").unwrap_or(6.0).clamp(0.0, 18.0) as f32;
            let mut card = div()
                .w_full()
                .rounded(px(t.r_ctrl))
                .bg(t.side)
                .p(px(pad))
                .flex()
                .flex_col()
                .gap(px(gap));
            if let Some(Value::Arr(children)) = node.get("children") {
                for ch in children {
                    card = card.child(render_node(
                        wid,
                        ch,
                        data,
                        depth + 1,
                        interactive,
                        t,
                        load_svg,
                        seq,
                        cx,
                        on_action,
                    ));
                }
            } else if let Some(ch) = node.get("child") {
                card = card.child(render_node(
                    wid,
                    ch,
                    data,
                    depth + 1,
                    interactive,
                    t,
                    load_svg,
                    seq,
                    cx,
                    on_action,
                ));
            }
            card.into_any_element()
        }
        "text" => {
            let txt = data.display_value(node.get("text"));
            let size = match node.get_str("size").unwrap_or("small") {
                "caption" => T_CAPTION,
                "micro" => T_MICRO,
                "body" => T_PROSE,
                "subtitle" | "title" => T_UI,
                "display" | "hero" => T_TITLE + 2.0,
                _ => T_SMALL,
            };
            let bold = matches!(node.get_str("size"), Some("title" | "hero" | "display"))
                || matches!(node.get("bold"), Some(Value::Bool(true)));
            let is_mono = matches!(node.get("mono"), Some(Value::Bool(true)));
            let col = data.tone_color(node, "tone", t.ink);
            let align = node.get_str("align").unwrap_or("left");
            div()
                .w_full()
                .flex()
                .when(align == "center", |d| d.justify_center())
                .when(align == "right", |d| d.justify_end())
                .child(
                    div()
                        .when(is_mono, |d| d.font_family(MONO_FONT))
                        .text_size(px(size))
                        .when(bold, |d| d.font_weight(FontWeight::SEMIBOLD))
                        .text_color(col)
                        .child(SharedString::from(txt)),
                )
                .into_any_element()
        }
        "metric" => {
            let lbl = data.string_field(node, "label").unwrap_or_default();
            let val = data.display_value(node.get("value"));
            let unit = data.string_field(node, "unit").unwrap_or_default();
            let shown_val = if unit.is_empty() {
                val
            } else {
                format!("{val} {unit}")
            };
            let sub = data
                .string_field(node, "sublabel")
                .or_else(|| data.string_field(node, "sub"))
                .or_else(|| data.string_field(node, "delta"));
            let col = data.tone_color(node, "tone", t.ink);
            let val_sz = match node.get_str("size").unwrap_or("default") {
                "compact" => T_SMALL,
                "large" => T_TITLE,
                _ => T_UI + 1.0,
            };
            let centered = node.get_str("align") == Some("center");
            div()
                .w_full()
                .rounded(px(t.r_ctrl))
                .bg(t.side)
                .px(px(9.0))
                .py(px(7.0))
                .flex()
                .flex_col()
                .when(centered, |d| d.items_center())
                .gap(px(2.0))
                .when(!lbl.is_empty(), |d| {
                    d.child(
                        div()
                            .text_size(px(T_CAPTION))
                            .text_color(t.muted)
                            .truncate()
                            .child(SharedString::from(lbl)),
                    )
                })
                .child(
                    div()
                        .text_size(px(val_sz))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(col)
                        .truncate()
                        .child(SharedString::from(shown_val)),
                )
                .when_some(sub, |d, s| {
                    d.child(
                        div()
                            .text_size(px(10.5))
                            .text_color(t.faint)
                            .truncate()
                            .child(SharedString::from(s)),
                    )
                })
                .into_any_element()
        }
        "kv" => {
            let lbl = data.string_field(node, "label").unwrap_or_default();
            let val = data.display_value(node.get("value"));
            let val_col = data.tone_color(node, "tone", t.ink);
            let is_mono = matches!(node.get("mono"), Some(Value::Bool(true)));
            let dot_col = node
                .get("dot")
                .is_some()
                .then(|| data.tone_color(node, "dot", t.ok));
            div()
                .w_full()
                .min_h(px(20.0))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(T_MICRO))
                        .text_color(t.muted)
                        .child(SharedString::from(lbl)),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .gap(px(5.0))
                        .when_some(dot_col, |d, dc| {
                            d.child(div().size(px(6.0)).rounded(px(99.0)).bg(dc))
                        })
                        .child(
                            div()
                                .when(is_mono, |d| d.font_family(MONO_FONT))
                                .text_size(px(T_MICRO))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(val_col)
                                .child(SharedString::from(val)),
                        ),
                )
                .into_any_element()
        }
        "badge" => {
            let txt = data.display_value(node.get("text"));
            let col = data.tone_color(node, "tone", t.soft);
            div()
                .flex()
                .child(
                    div()
                        .px(px(7.0))
                        .py(px(2.0))
                        .rounded(px(t.r_chip))
                        .bg(with_alpha(col, if t.is_light { 26 } else { 32 }))
                        .text_size(px(T_CAPTION))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(col)
                        .truncate()
                        .child(SharedString::from(txt)),
                )
                .into_any_element()
        }
        "divider" => div()
            .w_full()
            .h(gpui::px(1.0))
            .my(px(2.0))
            .bg(t.hair)
            .into_any_element(),
        "progress" => render_progress(node, data, t),
        "gauge" => render_gauge(node, data, t),
        "chart" | "sparkline" => render_chart(node, data, t),
        "svg" => {
            let h = node.get_num("height").unwrap_or(84.0) as f32;
            let col = data.tone_color(node, "tone", t.link);
            let markup = if let Some(inline) = node.get_str("svg").or_else(|| node.get_str("markup")) {
                Some(data.display(inline))
            } else if let Some(file) = data.string_field(node, "file") {
                load_svg(&file)
            } else {
                None
            };
            match markup {
                Some(svg_str) => render_svg_element(svg_str, h, col, t),
                None => div()
                    .w_full()
                    .h(px(32.0))
                    .flex()
                    .items_center()
                    .text_size(px(T_CAPTION))
                    .text_color(t.faint)
                    .child("SVG unavailable")
                    .into_any_element(),
            }
        }
        "list" => {
            let mut list = div().w_full().flex().flex_col().gap(px(3.0));
            let items = node
                .get("items")
                .and_then(|v| data.resolve(v))
                .and_then(|v| match v {
                    Value::Arr(a) => Some(a.as_slice()),
                    _ => None,
                })
                .unwrap_or(&[]);
            let template = node.get("item");
            for (li, it) in items.iter().take(24).enumerate() {
                let item_data = Data {
                    root: data.root,
                    item: Some(it),
                };
                if let Some(tpl) = template {
                    list = list.child(render_node(
                        wid,
                        tpl,
                        item_data,
                        depth + 1,
                        interactive,
                        t,
                        load_svg,
                        seq,
                        cx,
                        on_action,
                    ));
                } else {
                    let lbl = it
                        .get_str("label")
                        .or_else(|| it.get_str("title"))
                        .or_else(|| it.as_str())
                        .map(|s| item_data.display(s))
                        .unwrap_or_else(|| it.to_json());
                    let meta = it
                        .get_str("meta")
                        .or_else(|| it.get_str("value"))
                        .map(|s| item_data.display(s));
                    let dot = it
                        .get("tone")
                        .is_some()
                        .then(|| item_data.tone_color(it, "tone", t.muted));
                    let act = parse_action(it, item_data);
                    let mut row = div()
                        .id(SharedString::from(format!("nw-{wid}-{nid}-li-{li}")))
                        .min_h(px(22.0))
                        .px(px(5.0))
                        .rounded(px(t.r_chip))
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .when_some(dot, |d, dc| {
                            d.child(div().size(px(5.5)).rounded(px(99.0)).bg(dc))
                        })
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(T_MICRO))
                                .text_color(t.ink)
                                .child(SharedString::from(lbl)),
                        )
                        .when_some(meta, |d, m| {
                            d.child(
                                div()
                                    .text_size(px(T_CAPTION))
                                    .text_color(t.muted)
                                    .child(SharedString::from(m)),
                            )
                        });
                    if interactive {
                        if let Some(action) = act {
                            let handler = on_action;
                            // Capture action cleanly via dispatch enum
                            let a_clone = action.clone();
                            let _ = handler;
                            row = row
                                .cursor_pointer()
                                .hover(|s| s.bg(t.hover_side))
                                .on_mouse_down(
                                    gpui::MouseButton::Left,
                                    cx.listener(move |this, _, _, cx| {
                                        this.dispatch_native_widget_action(a_clone.clone());
                                        cx.notify();
                                    }),
                                );
                        }
                    }
                    list = list.child(row);
                }
            }
            list.into_any_element()
        }
        "table" => {
            let cols = node
                .get("columns")
                .and_then(|v| match v {
                    Value::Arr(a) => Some(a.as_slice()),
                    _ => None,
                })
                .unwrap_or(&[]);
            let rows = node
                .get("rows")
                .and_then(|v| data.resolve(v))
                .and_then(|v| match v {
                    Value::Arr(a) => Some(a.as_slice()),
                    _ => None,
                })
                .unwrap_or(&[]);
            let mut tbl = div().w_full().flex().flex_col();
            if !cols.is_empty() {
                let mut hdr = div()
                    .w_full()
                    .border_b_1()
                    .border_color(t.hair)
                    .pb(px(4.0))
                    .flex()
                    .gap(px(8.0));
                for c in cols {
                    let clbl = c.get_str("label").or_else(|| c.as_str()).unwrap_or("");
                    hdr = hdr.child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(10.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.faint)
                            .child(SharedString::from(clbl.to_string())),
                    );
                }
                tbl = tbl.child(hdr);
            }
            for r in rows.iter().take(16) {
                let mut rdiv = div()
                    .w_full()
                    .border_b_1()
                    .border_color(with_alpha(t.hair, 100))
                    .py(px(4.0))
                    .flex()
                    .gap(px(8.0));
                match r {
                    Value::Arr(cells) => {
                        for cell in cells {
                            rdiv = rdiv.child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(T_CAPTION))
                                    .text_color(t.ink)
                                    .child(SharedString::from(data.display_value(Some(cell)))),
                            );
                        }
                    }
                    Value::Obj(_) => {
                        for c in cols {
                            let key = c.get_str("key").or_else(|| c.as_str()).unwrap_or("");
                            let txt = data.display_value(r.get(key));
                            rdiv = rdiv.child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(T_CAPTION))
                                    .text_color(t.ink)
                                    .child(SharedString::from(txt)),
                            );
                        }
                    }
                    _ => {}
                }
                tbl = tbl.child(rdiv);
            }
            tbl.into_any_element()
        }
        "button" => {
            let lbl = data.display_value(node.get("label").or_else(|| node.get("text")));
            let primary = node.get_str("tone") == Some("accent")
                || matches!(node.get("primary"), Some(Value::Bool(true)));
            let act = parse_action(node, data);
            let mut b = div()
                .id(SharedString::from(format!("nw-btn-{wid}-{nid}")))
                .h(px(26.0))
                .px(px(10.0))
                .rounded(px(t.r_chip))
                .bg(if primary { t.link } else { t.chip_subtle })
                .text_size(px(T_CAPTION))
                .font_weight(FontWeight::MEDIUM)
                .text_color(if primary { t.primary_fg } else { t.soft })
                .flex()
                .items_center()
                .justify_center();
            if interactive {
                if let Some(action) = act {
                    b = b
                        .cursor_pointer()
                        .hover(|s| s.bg(if primary { t.send_hover } else { t.hover_side }))
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                this.dispatch_native_widget_action(action.clone());
                                cx.notify();
                            }),
                        );
                }
            }
            div().flex().child(b.child(SharedString::from(lbl))).into_any_element()
        }
        _ => div().into_any_element(),
    }
}
