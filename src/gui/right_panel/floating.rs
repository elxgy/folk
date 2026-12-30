//! Detachable floating widget blocks: move anywhere over the Folk workspace,
//! resize from edges or bottom-right corner grip, collapse to a titlebar shade,
//! bring to front on click, and dock back to the right sidebar at any time.
use crate::gui::app::{mtime_of, FolkApp};
use crate::gui::persistence::FloatingWidgetLayout;
use crate::gui::root::FolkRoot;
use crate::gui::theme::{icon, spx as px, with_alpha, Ico, Theme, T_MICRO, UI_FONT};
use crate::gui::ui_kit::{bounds_probe, folk_tooltip, icon_btn, popup_shadows};
use folk::agent;
use folk::json::Value;
use gpui::{
    canvas, div, point, prelude::*, AnyElement, Bounds, Context, FontWeight, PathBuilder, Pixels,
    ScrollHandle, SharedString,
};
use std::cell::Cell;
use std::rc::Rc;

pub(crate) const FLOAT_DEFAULT_W: f32 = 340.0;
pub(crate) const FLOAT_MIN_W: f32 = 220.0;
pub(crate) const FLOAT_MAX_W: f32 = 960.0;
pub(crate) const FLOAT_MIN_H: f32 = 120.0;
pub(crate) const FLOAT_MAX_H: f32 = 860.0;
const EDGE_MARGIN: f32 = 12.0;
const SNAP_DIST: f32 = 10.0;
const HEADER_SAFE_H: f32 = 44.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ResizeEdge {
    Left,
    Right,
    Bottom,
    BottomLeft,
    BottomRight,
}

#[derive(Clone, Debug)]
pub(crate) enum WidgetDrag {
    Move {
        wid: String,
        grab_dx: f32,
        grab_dy: f32,
    },
    Resize {
        wid: String,
        edge: ResizeEdge,
        start_mx: f32,
        start_my: f32,
        orig_x: f32,
        orig_y: f32,
        orig_w: f32,
        orig_h: f32,
    },
}

/// Clamp a floating layout into the current viewport `(vw, vh)` in logical design pixels.
pub(crate) fn clamp_floating_layout(
    layout: &FloatingWidgetLayout,
    vw: f32,
    vh: f32,
) -> (f32, f32, f32, f32) {
    let max_w = (vw - EDGE_MARGIN * 2.0).clamp(FLOAT_MIN_W, FLOAT_MAX_W);
    let w = layout.w.clamp(FLOAT_MIN_W.min(max_w), max_w);
    let max_h = (vh - EDGE_MARGIN * 2.0 - 20.0).clamp(FLOAT_MIN_H, FLOAT_MAX_H);
    let h = if layout.h <= 1.0 {
        0.0
    } else {
        layout.h.clamp(FLOAT_MIN_H.min(max_h), max_h)
    };
    let max_x = (vw - w - EDGE_MARGIN).max(EDGE_MARGIN);
    let visible_h = if h > 0.0 { h.min(HEADER_SAFE_H + 40.0) } else { HEADER_SAFE_H };
    let max_y = (vh - visible_h - EDGE_MARGIN).max(EDGE_MARGIN);
    let x = layout.x.clamp(EDGE_MARGIN, max_x);
    let y = layout.y.clamp(EDGE_MARGIN, max_y);
    (x, y, w, h)
}

/// Gently snap a dragged floating block to the workspace margins when within `SNAP_DIST`.
fn snap_to_edges(x: f32, y: f32, w: f32, h_est: f32, vw: f32, vh: f32) -> (f32, f32) {
    let mut sx = x;
    let mut sy = y;
    let right_edge = (vw - w - EDGE_MARGIN).max(EDGE_MARGIN);
    let bottom_edge = (vh - h_est - EDGE_MARGIN).max(EDGE_MARGIN);
    if (sx - EDGE_MARGIN).abs() <= SNAP_DIST {
        sx = EDGE_MARGIN;
    } else if (sx - right_edge).abs() <= SNAP_DIST {
        sx = right_edge;
    }
    if (sy - EDGE_MARGIN).abs() <= SNAP_DIST {
        sy = EDGE_MARGIN;
    } else if (sy - 48.0).abs() <= SNAP_DIST {
        // Snap cleanly below the 44px top header bar.
        sy = 48.0;
    } else if h_est > 0.0 && (sy - bottom_edge).abs() <= SNAP_DIST {
        sy = bottom_edge;
    }
    (sx, sy)
}

impl FolkApp {
    /// Pop a widget out of the right sidebar into a draggable, resizable floating block.
    pub(crate) fn detach_widget(&mut self, wid: &str, vw: f32, vh: f32) {
        self.rp.widgets_collapsed.remove(wid);
        if self.rp.floating_widgets.contains_key(wid) {
            self.bring_widget_to_front(wid);
            return;
        }
        let n = self.rp.floating_widgets.len() as f32;
        let (rp_shown, _, _, rp_want) = self.rp_layout(vw);
        let w = FLOAT_DEFAULT_W.min((vw - 40.0).max(FLOAT_MIN_W));
        let anchor_right = if rp_shown {
            vw - rp_want - w - 20.0
        } else {
            vw - w - 24.0
        };
        let cascade = (n % 6.0) * 24.0;
        let raw = FloatingWidgetLayout {
            x: (anchor_right - cascade).max(20.0),
            y: 56.0 + cascade,
            w,
            h: 0.0, // auto-fit content height until resized
            z: self.rp.next_widget_z,
        };
        self.rp.next_widget_z += 1;
        let (x, y, cw, ch) = clamp_floating_layout(&raw, vw, vh);
        self.rp.floating_widgets.insert(
            wid.to_string(),
            FloatingWidgetLayout {
                x,
                y,
                w: cw,
                h: ch,
                z: raw.z,
            },
        );
        self.save_settings_live();
    }

    /// Dock a floating widget back into the right sidebar (expanded).
    pub(crate) fn dock_widget(&mut self, wid: &str) {
        self.rp.widgets_collapsed.remove(wid);
        if self.rp.floating_widgets.remove(wid).is_some() {
            if self.rp.open_widget_menu.as_deref() == Some(wid) {
                self.rp.open_widget_menu = None;
            }
            self.save_settings_live();
        }
    }

    /// Bring an already-floating widget above all other floating widgets.
    pub(crate) fn bring_widget_to_front(&mut self, wid: &str) {
        let z = self.rp.next_widget_z;
        if let Some(layout) = self.rp.floating_widgets.get_mut(wid) {
            if layout.z + 1 < z || layout.z == 0 {
                layout.z = z;
                self.rp.next_widget_z = z + 1;
            }
        }
    }

    /// Reset a floating widget's width to default and height back to auto-fit.
    pub(crate) fn reset_floating_widget_size(&mut self, wid: &str) {
        if let Some(layout) = self.rp.floating_widgets.get_mut(wid) {
            layout.w = FLOAT_DEFAULT_W;
            layout.h = 0.0;
            self.save_settings_live();
        }
    }

    /// Remove a widget from disk and clean up any floating layout state for it.
    pub(crate) fn remove_widget_by_id(&mut self, wid: &str) {
        let args = Value::obj(vec![
            ("action".into(), Value::str("remove")),
            ("name".into(), Value::str(wid)),
        ]);
        let proj = FolkApp::canonical_project_key(&self.cfg.workdir);
        let _ = agent::handle_widget_tool_for_project(&args, Some(&proj));
        self.rp.custom = agent::load_custom_widgets();
        self.rp.widgets_mtime = mtime_of(&agent::widgets_path());
        self.rp.widgets_collapsed.remove(wid);
        if self.rp.floating_widgets.remove(wid).is_some() {
            self.save_settings_live();
        }
    }
}

impl FolkRoot {
    /// Apply live pointer movement for a floating widget drag or resize.
    pub(crate) fn apply_widget_drag(&mut self, mx: f32, my: f32, vw: f32, vh: f32) -> bool {
        let Some(drag) = self.dragging_widget.clone() else {
            return false;
        };
        match drag {
            WidgetDrag::Move {
                wid,
                grab_dx,
                grab_dy,
            } => {
                let painted_h = self
                    .floating_widget_bounds
                    .get(&wid)
                    .and_then(|c| c.get())
                    .map(|b| f32::from(b.size.height) / self.app.theme_ui.ui_scale.clamp(0.85, 1.5))
                    .unwrap_or(0.0);
                if let Some(layout) = self.app.rp.floating_widgets.get_mut(&wid) {
                    let (_, _, w, h) = clamp_floating_layout(layout, vw, vh);
                    let h_est = if h > 0.0 { h } else { painted_h };
                    let (sx, sy) = snap_to_edges(mx - grab_dx, my - grab_dy, w, h_est, vw, vh);
                    layout.x = sx;
                    layout.y = sy;
                    let (cx, cy, _, _) = clamp_floating_layout(layout, vw, vh);
                    layout.x = cx;
                    layout.y = cy;
                    return true;
                }
            }
            WidgetDrag::Resize {
                wid,
                edge,
                start_mx,
                start_my,
                orig_x,
                orig_y,
                orig_w,
                orig_h,
            } => {
                if let Some(layout) = self.app.rp.floating_widgets.get_mut(&wid) {
                    let dx = mx - start_mx;
                    let dy = my - start_my;
                    let max_w = (vw - EDGE_MARGIN * 2.0).clamp(FLOAT_MIN_W, FLOAT_MAX_W);
                    let max_h = (vh - EDGE_MARGIN * 2.0 - 20.0).clamp(FLOAT_MIN_H, FLOAT_MAX_H);
                    match edge {
                        ResizeEdge::Right => {
                            layout.w = (orig_w + dx).clamp(FLOAT_MIN_W, (vw - orig_x - EDGE_MARGIN).clamp(FLOAT_MIN_W, max_w));
                        }
                        ResizeEdge::Left => {
                            let right_anchor = orig_x + orig_w;
                            let next_w = (orig_w - dx)
                                .clamp(FLOAT_MIN_W, (right_anchor - EDGE_MARGIN).clamp(FLOAT_MIN_W, max_w));
                            layout.w = next_w;
                            layout.x = (right_anchor - next_w).max(EDGE_MARGIN);
                        }
                        ResizeEdge::Bottom => {
                            layout.h = (orig_h + dy).clamp(
                                FLOAT_MIN_H,
                                (vh - orig_y - EDGE_MARGIN).clamp(FLOAT_MIN_H, max_h),
                            );
                        }
                        ResizeEdge::BottomRight => {
                            layout.w = (orig_w + dx).clamp(
                                FLOAT_MIN_W,
                                (vw - orig_x - EDGE_MARGIN).clamp(FLOAT_MIN_W, max_w),
                            );
                            layout.h = (orig_h + dy).clamp(
                                FLOAT_MIN_H,
                                (vh - orig_y - EDGE_MARGIN).clamp(FLOAT_MIN_H, max_h),
                            );
                        }
                        ResizeEdge::BottomLeft => {
                            let right_anchor = orig_x + orig_w;
                            let next_w = (orig_w - dx)
                                .clamp(FLOAT_MIN_W, (right_anchor - EDGE_MARGIN).clamp(FLOAT_MIN_W, max_w));
                            layout.w = next_w;
                            layout.x = (right_anchor - next_w).max(EDGE_MARGIN);
                            layout.h = (orig_h + dy).clamp(
                                FLOAT_MIN_H,
                                (vh - orig_y - EDGE_MARGIN).clamp(FLOAT_MIN_H, max_h),
                            );
                        }
                    }
                    return true;
                }
            }
        }
        false
    }

    /// True when the given window-space point is over any currently visible floating widget.
    pub(crate) fn point_in_floating_widget(&self, pos: gpui::Point<Pixels>) -> bool {
        if self.app.settings.open || self.app.rp.floating_widgets.is_empty() {
            return false;
        }
        self.app.rp.floating_widgets.keys().any(|wid| {
            self.floating_widget_bounds
                .get(wid)
                .and_then(|c| c.get())
                .is_some_and(|b| b.contains(&pos))
        })
    }

    fn start_widget_resize(
        &mut self,
        wid: &str,
        edge: ResizeEdge,
        mx: f32,
        my: f32,
        vw: f32,
        vh: f32,
    ) {
        self.app.rp.widgets_collapsed.remove(wid);
        self.app.bring_widget_to_front(wid);
        let scale = self.app.theme_ui.ui_scale.clamp(0.85, 1.5);
        let painted_h = self
            .floating_widget_bounds
            .get(wid)
            .and_then(|c| c.get())
            .map(|b| f32::from(b.size.height) / scale)
            .unwrap_or(240.0);
        if let Some(layout) = self.app.rp.floating_widgets.get(wid).cloned() {
            let (cx, cy, cw, ch) = clamp_floating_layout(&layout, vw, vh);
            let orig_h = if ch > 0.0 {
                ch
            } else {
                painted_h.clamp(FLOAT_MIN_H, FLOAT_MAX_H)
            };
            self.dragging_widget = Some(WidgetDrag::Resize {
                wid: wid.to_string(),
                edge,
                start_mx: mx,
                start_my: my,
                orig_x: cx,
                orig_y: cy,
                orig_w: cw,
                orig_h,
            });
        }
    }

    /// Render all visible detached floating widget blocks above the workspace
    /// (and below popovers, modals, and toasts), sorted by ascending z-order.
    pub(crate) fn render_floating_widgets(
        &mut self,
        vw: f32,
        vh: f32,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        if self.app.settings.open || self.app.rp.floating_widgets.is_empty() {
            return Vec::new();
        }
        let wd = self.app.cfg.workdir.clone();
        let active_project = self.app.cached_project_key(&wd);
        let visible = agent::widgets_for_project(&self.app.rp.custom, &active_project);

        let mut items: Vec<(u64, String, FloatingWidgetLayout, Value)> = Vec::new();
        for w in visible {
            let wid = w.get_str("id").unwrap_or("w").to_string();
            if let Some(layout) = self.app.rp.floating_widgets.get(&wid) {
                items.push((layout.z, wid, layout.clone(), w));
            }
        }
        if items.is_empty() {
            return Vec::new();
        }
        items.sort_by_key(|(z, _, _, _)| *z);

        // Clear stale bounds for widgets not rendered this frame.
        let active_ids: Vec<String> = items.iter().map(|(_, id, _, _)| id.clone()).collect();
        self.floating_widget_bounds
            .retain(|k, _| active_ids.contains(k));
        self.floating_widget_scrolls
            .retain(|k, _| active_ids.contains(k));

        items
            .into_iter()
            .map(|(_, wid, layout, widget)| {
                self.render_single_floating_widget(&wid, &layout, &widget, vw, vh, t, cx)
            })
            .collect()
    }

    #[allow(clippy::too_many_arguments)]
    fn render_single_floating_widget(
        &mut self,
        wid: &str,
        layout: &FloatingWidgetLayout,
        widget: &Value,
        vw: f32,
        vh: f32,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (x, y, w, h) = clamp_floating_layout(layout, vw, vh);
        let name = widget.get_str("name").unwrap_or(wid).to_string();
        let is_global = agent::is_global_widget(widget);
        let collapsed = self.app.rp.widgets_collapsed.contains(wid);
        let menu_open = self.app.rp.open_widget_menu.as_deref() == Some(wid);
        let is_moving = matches!(
            self.dragging_widget.as_ref(),
            Some(WidgetDrag::Move { wid: d, .. }) if d == wid
        );

        let bounds_slot = self
            .floating_widget_bounds
            .entry(wid.to_string())
            .or_insert_with(|| Rc::new(Cell::new(None)))
            .clone();
        let scroll_handle = self
            .floating_widget_scrolls
            .entry(wid.to_string())
            .or_insert_with(ScrollHandle::new)
            .clone();

        let wid_front = wid.to_string();
        let wid_move = wid.to_string();
        let wid_col = wid.to_string();
        let wid_dock = wid.to_string();
        let wid_menu = wid.to_string();
        let wid_rl = wid.to_string();
        let wid_rr = wid.to_string();
        let wid_rb = wid.to_string();
        let wid_rbl = wid.to_string();
        let wid_rbr = wid.to_string();

        let border_col = with_alpha(t.input_border, if t.is_light { 165 } else { 125 });

        let mut card = div()
            .id(SharedString::from(format!("fw-card-{wid}")))
            .absolute()
            .left(px(x))
            .top(px(y))
            .w(px(w))
            .rounded(px(t.r_card))
            .bg(t.raised)
            .border_1()
            .border_color(border_col)
            .shadow(popup_shadows(t))
            .font_family(UI_FONT)
            .text_color(t.ink)
            .flex()
            .flex_col()
            .overflow_hidden()
            .occlude()
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.app.close_inline_popups();
                    this.app.bring_widget_to_front(&wid_front);
                    cx.notify();
                }),
            )
            .child(bounds_probe(bounds_slot));

        if !collapsed {
            if h > 0.0 {
                card = card.h(px(h));
            } else {
                let avail_h = (vh - y - EDGE_MARGIN).max(48.0);
                let max_auto_h = avail_h.min(FLOAT_MAX_H);
                card = card.max_h(px(max_auto_h));
            }
        }

        // Draggable title bar
        let title_bar = div()
            .id(SharedString::from(format!("fw-hdr-{wid}")))
            .w_full()
            .flex_shrink_0()
            .px(px(10.0))
            .py(px(7.0))
            .when(!collapsed, |d| {
                d.border_b_1()
                    .border_color(with_alpha(t.hair, if t.is_light { 170 } else { 125 }))
            })
            .bg(with_alpha(t.side, if t.is_light { 115 } else { 130 }))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(5.0))
            .child(
                div()
                    .id(SharedString::from(format!("fw-col-{wid}")))
                    .size(px(20.0))
                    .rounded(px(t.r_chip))
                    .cursor_pointer()
                    .hover(|s| s.bg(t.hover_side))
                    .flex()
                    .items_center()
                    .justify_center()
                    .tooltip(folk_tooltip(if collapsed {
                        "Expand widget"
                    } else {
                        "Collapse to bar"
                    }))
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.app.bring_widget_to_front(&wid_col);
                            if this.app.rp.widgets_collapsed.contains(&wid_col) {
                                this.app.rp.widgets_collapsed.remove(&wid_col);
                            } else {
                                this.app.rp.widgets_collapsed.insert(wid_col.clone());
                            }
                            cx.notify();
                        }),
                    )
                    .child(icon(
                        if collapsed {
                            Ico::ChevRight
                        } else {
                            Ico::ChevDown
                        },
                        11.5,
                        t.muted,
                    )),
            )
            .child(
                div()
                    .id(SharedString::from(format!("fw-drag-{wid}")))
                    .flex_1()
                    .min_w_0()
                    .h(px(22.0))
                    .cursor(if is_moving {
                        gpui::CursorStyle::ClosedHand
                    } else {
                        gpui::CursorStyle::OpenHand
                    })
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            this.app.bring_widget_to_front(&wid_move);
                            if ev.click_count >= 2 {
                                if this.app.rp.widgets_collapsed.contains(&wid_move) {
                                    this.app.rp.widgets_collapsed.remove(&wid_move);
                                } else {
                                    this.app.rp.widgets_collapsed.insert(wid_move.clone());
                                }
                            } else {
                                let scale = this.app.theme_ui.ui_scale.clamp(0.85, 1.5);
                                let mx: f32 = f32::from(ev.position.x) / scale;
                                let my: f32 = f32::from(ev.position.y) / scale;
                                if let Some(l) = this.app.rp.floating_widgets.get(&wid_move) {
                                    let (cx_pos, cy_pos, _, _) =
                                        clamp_floating_layout(l, this.last_vw, this.last_vh);
                                    this.dragging_widget = Some(WidgetDrag::Move {
                                        wid: wid_move.clone(),
                                        grab_dx: mx - cx_pos,
                                        grab_dy: my - cy_pos,
                                    });
                                }
                            }
                            cx.notify();
                        }),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(T_MICRO))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.ink)
                            .child(SharedString::from(name)),
                    )
                    .when(is_global, |d| {
                        d.child(
                            div()
                                .px(px(5.0))
                                .py(px(0.5))
                                .rounded(px(3.0))
                                .bg(t.bg)
                                .text_size(px(9.5))
                                .text_color(t.faint)
                                .child("Global"),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(1.0))
                    .child(
                        icon_btn(
                            SharedString::from(format!("fw-dock-{wid}")),
                            Ico::Dock,
                            22.0,
                            12.5,
                            false,
                            false,
                            t,
                        )
                        .tooltip(folk_tooltip("Dock back to sidebar"))
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.app.dock_widget(&wid_dock);
                                cx.notify();
                            }),
                        ),
                    )
                    .child(
                        icon_btn(
                            SharedString::from(format!("fw-more-{wid}")),
                            Ico::MoreHorizontal,
                            22.0,
                            13.0,
                            menu_open,
                            false,
                            t,
                        )
                        .tooltip(folk_tooltip("Widget actions"))
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.app.bring_widget_to_front(&wid_menu);
                                this.app.rp.add_widget_menu_open = false;
                                if this.app.rp.open_widget_menu.as_deref()
                                    == Some(wid_menu.as_str())
                                {
                                    this.app.rp.open_widget_menu = None;
                                } else {
                                    this.app.rp.open_widget_menu = Some(wid_menu.clone());
                                }
                                cx.notify();
                            }),
                        ),
                    ),
            );

        card = card.child(title_bar);

        if menu_open {
            card = card.child(
                div()
                    .w_full()
                    .flex_shrink_0()
                    .px(px(9.0))
                    .pt(px(7.0))
                    .pb(px(if collapsed { 9.0 } else { 2.0 }))
                    .child(self.render_widget_menu(widget, true, t, cx)),
            );
        }

        if !collapsed {
            let body_el = self.render_widget_body(widget, t, cx);
            let body_wrap = div()
                .id(SharedString::from(format!("fw-body-{wid}")))
                .w_full()
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .track_scroll(&scroll_handle)
                .px(px(11.0))
                .py(px(9.0))
                .child(body_el);
            card = card.child(body_wrap);
        }

        // Invisible edge resize strips (left & right always active; bottom & corners when expanded).
        card = card
            .child(
                div()
                    .id(SharedString::from(format!("fw-rl-{wid}")))
                    .absolute()
                    .top(px(6.0))
                    .bottom(px(12.0))
                    .left_0()
                    .w(px(5.0))
                    .cursor(gpui::CursorStyle::ResizeLeftRight)
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            let scale = this.app.theme_ui.ui_scale.clamp(0.85, 1.5);
                            this.start_widget_resize(
                                &wid_rl,
                                ResizeEdge::Left,
                                f32::from(ev.position.x) / scale,
                                f32::from(ev.position.y) / scale,
                                this.last_vw,
                                this.last_vh,
                            );
                            cx.notify();
                        }),
                    ),
            )
            .child(
                div()
                    .id(SharedString::from(format!("fw-rr-{wid}")))
                    .absolute()
                    .top(px(6.0))
                    .bottom(px(14.0))
                    .right_0()
                    .w(px(5.0))
                    .cursor(gpui::CursorStyle::ResizeLeftRight)
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            let scale = this.app.theme_ui.ui_scale.clamp(0.85, 1.5);
                            this.start_widget_resize(
                                &wid_rr,
                                ResizeEdge::Right,
                                f32::from(ev.position.x) / scale,
                                f32::from(ev.position.y) / scale,
                                this.last_vw,
                                this.last_vh,
                            );
                            cx.notify();
                        }),
                    ),
            );

        if !collapsed {
            let grip_col = with_alpha(t.faint, if t.is_light { 165 } else { 150 });
            card = card
                .child(
                    div()
                        .id(SharedString::from(format!("fw-rb-{wid}")))
                        .absolute()
                        .left(px(12.0))
                        .right(px(14.0))
                        .bottom_0()
                        .h(px(5.0))
                        .cursor(gpui::CursorStyle::ResizeUpDown)
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                                cx.stop_propagation();
                                let scale = this.app.theme_ui.ui_scale.clamp(0.85, 1.5);
                                this.start_widget_resize(
                                    &wid_rb,
                                    ResizeEdge::Bottom,
                                    f32::from(ev.position.x) / scale,
                                    f32::from(ev.position.y) / scale,
                                    this.last_vw,
                                    this.last_vh,
                                );
                                cx.notify();
                            }),
                        ),
                )
                .child(
                    div()
                        .id(SharedString::from(format!("fw-rbl-{wid}")))
                        .absolute()
                        .left_0()
                        .bottom_0()
                        .size(px(12.0))
                        .cursor(gpui::CursorStyle::ResizeUpRightDownLeft)
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                                cx.stop_propagation();
                                let scale = this.app.theme_ui.ui_scale.clamp(0.85, 1.5);
                                this.start_widget_resize(
                                    &wid_rbl,
                                    ResizeEdge::BottomLeft,
                                    f32::from(ev.position.x) / scale,
                                    f32::from(ev.position.y) / scale,
                                    this.last_vw,
                                    this.last_vh,
                                );
                                cx.notify();
                            }),
                        ),
                )
                .child(
                    div()
                        .id(SharedString::from(format!("fw-rbr-{wid}")))
                        .absolute()
                        .right_0()
                        .bottom_0()
                        .size(px(14.0))
                        .cursor(gpui::CursorStyle::ResizeUpLeftDownRight)
                        .tooltip(folk_tooltip("Drag to resize · double-click to auto-fit"))
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                                cx.stop_propagation();
                                if ev.click_count >= 2 {
                                    this.app.reset_floating_widget_size(&wid_rbr);
                                } else {
                                    let scale = this.app.theme_ui.ui_scale.clamp(0.85, 1.5);
                                    this.start_widget_resize(
                                        &wid_rbr,
                                        ResizeEdge::BottomRight,
                                        f32::from(ev.position.x) / scale,
                                        f32::from(ev.position.y) / scale,
                                        this.last_vw,
                                        this.last_vh,
                                    );
                                }
                                cx.notify();
                            }),
                        )
                        .child(
                            canvas(
                                |_, _, _| {},
                                move |bounds: Bounds<Pixels>, _, window, _| {
                                    let ox: f32 = bounds.origin.x.into();
                                    let oy: f32 = bounds.origin.y.into();
                                    let bw: f32 = bounds.size.width.into();
                                    let bh: f32 = bounds.size.height.into();
                                    let mut pb = PathBuilder::stroke(gpui::px(1.2));
                                    // Two crisp diagonal resize corner strokes
                                    pb.move_to(point(
                                        gpui::px(ox + bw - 3.5),
                                        gpui::px(oy + bh - 8.5),
                                    ));
                                    pb.line_to(point(
                                        gpui::px(ox + bw - 8.5),
                                        gpui::px(oy + bh - 3.5),
                                    ));
                                    pb.move_to(point(
                                        gpui::px(ox + bw - 3.5),
                                        gpui::px(oy + bh - 5.2),
                                    ));
                                    pb.line_to(point(
                                        gpui::px(ox + bw - 5.2),
                                        gpui::px(oy + bh - 3.5),
                                    ));
                                    if let Ok(path) = pb.build() {
                                        window.paint_path(path, grip_col);
                                    }
                                },
                            )
                            .size_full(),
                        ),
                );
        }

        card.into_any_element()
    }
}
