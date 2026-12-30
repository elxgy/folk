// GPU-native GPUI 0.3.0 terminal grid canvas + T3-inspired borderless bottom drawer
// with top resize grip, floating top-right toolbar, ANSI/256/RGB theme mapping,
// cell selection & copy/paste, and zero-allocation per-row text shaping.
use super::keymap::{encode_keystroke, encode_mouse_wheel};
use super::{TerminalSelection, TerminalStatus, DEFAULT_TERMINAL_HEIGHT};
use crate::gui::persistence::project_name;
use crate::gui::right_panel::spawn_terminal_in;
use crate::gui::root::FolkRoot;
use crate::gui::theme::{
    icon, rgb, rgba_u8, sc, spx as px, ui_scale, with_alpha, Ico, Theme, MONO_FONT, T_CAPTION,
    T_MONO, UI_FONT,
};
use crate::gui::ui_kit::{btn_compact, folk_tooltip, popup_shadows};
use gpui::{
    canvas, div, fill, point, prelude::*, quad, size, AnyElement, Bounds, ClipboardItem, Context,
    Corners, Edges, Font, FontStyle, FontWeight, Hsla, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, Point, ScrollDelta, ScrollEvent, SharedString, TextAlign, TextRun,
    UnderlineStyle,
};
use std::cell::Cell;
use std::rc::Rc;

const PAD_X: f32 = 12.0;
const PAD_Y: f32 = 8.0;
const TERM_LINE_H: f32 = 18.5;

fn ansi_color(idx: u8, t: Theme) -> Hsla {
    if idx < 16 {
        if t.is_light {
            match idx {
                0 => rgb(0x28323e),
                1 => rgb(0xb8383b),
                2 => rgb(0x2b7a57),
                3 => rgb(0x9a6b16),
                4 => rgb(0x246b94),
                5 => rgb(0x7c4a9c),
                6 => rgb(0x1f7685),
                7 => rgb(0x637384),
                8 => rgb(0x7e8e9f),
                9 => rgb(0xd04548),
                10 => rgb(0x2f9165),
                11 => rgb(0xb57c18),
                12 => rgb(0x2b82b5),
                13 => rgb(0x945bb8),
                14 => rgb(0x228da0),
                _ => rgb(0x18212b),
            }
        } else {
            match idx {
                0 => rgb(0x233040),
                1 => t.red,
                2 => t.ok,
                3 => t.warn,
                4 => rgb(0x76b2d6),
                5 => rgb(0xc4aee0),
                6 => t.link,
                7 => t.soft,
                8 => t.faint,
                9 => rgb(0xf09595),
                10 => rgb(0x93d6ba),
                11 => rgb(0xf0d68e),
                12 => rgb(0x94c8e8),
                13 => rgb(0xd5c4ec),
                14 => rgb(0x82d8ea),
                _ => t.ink,
            }
        }
    } else if idx < 232 {
        let v = idx - 16;
        let r = v / 36;
        let g = (v % 36) / 6;
        let b = v % 6;
        let ch = |c: u8| if c == 0 { 0 } else { 55 + c * 40 };
        rgba_u8(ch(r), ch(g), ch(b), 255)
    } else {
        let gray = 8 + (idx - 232) * 10;
        rgba_u8(gray, gray, gray, 255)
    }
}

fn resolve_color(c: vt100::Color, default_col: Hsla, t: Theme) -> Hsla {
    match c {
        vt100::Color::Default => default_col,
        vt100::Color::Idx(i) => ansi_color(i, t),
        vt100::Color::Rgb(r, g, b) => rgba_u8(r, g, b, 255),
    }
}

fn cell_in_selection(sel: Option<TerminalSelection>, row: u16, col: u16) -> bool {
    let Some(s) = sel else {
        return false;
    };
    let (a, b) = if s.anchor <= s.head {
        (s.anchor, s.head)
    } else {
        (s.head, s.anchor)
    };
    if a == b {
        return false;
    }
    let pos = (row, col);
    pos >= a && pos <= b
}

fn point_to_cell(
    pos: Point<Pixels>,
    bounds: Bounds<Pixels>,
    cell_w: f32,
    cell_h: f32,
    rows: u16,
    cols: u16,
) -> (u16, u16) {
    let pad_x = sc(PAD_X);
    let pad_y = sc(PAD_Y);
    let rel_x = (f32::from(pos.x) - f32::from(bounds.left()) - pad_x).max(0.0);
    let rel_y = (f32::from(pos.y) - f32::from(bounds.top()) - pad_y).max(0.0);
    let col = ((rel_x / cell_w.max(1.0)).floor() as u16).min(cols.saturating_sub(1));
    let row = ((rel_y / cell_h.max(1.0)).floor() as u16).min(rows.saturating_sub(1));
    (row, col)
}

#[derive(Clone)]
struct PaintedRow {
    text: String,
    runs: Vec<TextRun>,
    has_wide: bool,
    bg_spans: Vec<(u16, u16, Hsla)>,
    sel_spans: Vec<(u16, u16)>,
}

struct SnapshotGrid {
    rows: u16,
    cols: u16,
    cursor: (u16, u16),
    cursor_visible: bool,
    painted_rows: Vec<PaintedRow>,
}

fn snapshot_screen(
    screen: &vt100::Screen,
    selection: Option<TerminalSelection>,
    t: Theme,
) -> SnapshotGrid {
    let (rows, cols) = screen.size();
    let default_fg = t.ink;
    let default_bg = t.code_bg;
    let base_font = Font {
        family: SharedString::from(MONO_FONT),
        ..Default::default()
    };

    let mut painted_rows = Vec::with_capacity(rows as usize);
    for r in 0..rows {
        let mut last_non_empty: Option<u16> = None;
        for c in (0..cols).rev() {
            if let Some(cell) = screen.cell(r, c) {
                let has_bg = cell.bgcolor() != vt100::Color::Default || cell.inverse();
                if cell.has_contents() || has_bg || cell.underline() {
                    last_non_empty = Some(c);
                    break;
                }
            }
        }

        let mut bg_spans: Vec<(u16, u16, Hsla)> = Vec::new();
        let mut sel_spans: Vec<(u16, u16)> = Vec::new();
        let mut text = String::new();
        let mut runs: Vec<TextRun> = Vec::new();
        let mut has_wide = false;

        // Collect background & selection spans across full row width.
        let mut c = 0u16;
        while c < cols {
            if cell_in_selection(selection, r, c) {
                let start = c;
                while c < cols && cell_in_selection(selection, r, c) {
                    c += 1;
                }
                sel_spans.push((start, c));
            } else {
                c += 1;
            }
        }

        if let Some(end_col) = last_non_empty {
            let mut active_bg: Option<(u16, u16, Hsla)> = None;
            for col in 0..=end_col {
                let Some(cell) = screen.cell(r, col) else {
                    continue;
                };
                if cell.is_wide_continuation() {
                    continue;
                }
                if cell.is_wide() {
                    has_wide = true;
                }

                let mut fg = resolve_color(cell.fgcolor(), default_fg, t);
                let mut bg = resolve_color(cell.bgcolor(), default_bg, t);
                let mut has_custom_bg = cell.bgcolor() != vt100::Color::Default;
                if cell.inverse() {
                    std::mem::swap(&mut fg, &mut bg);
                    has_custom_bg = true;
                }
                if cell.dim() {
                    fg = with_alpha(fg, if t.is_light { 145 } else { 150 });
                }

                let span_cols = if cell.is_wide() { 2 } else { 1 };
                if has_custom_bg {
                    if let Some((s, e, prev_bg)) = active_bg {
                        if e == col && prev_bg == bg {
                            active_bg = Some((s, col + span_cols, prev_bg));
                        } else {
                            bg_spans.push((s, e, prev_bg));
                            active_bg = Some((col, col + span_cols, bg));
                        }
                    } else {
                        active_bg = Some((col, col + span_cols, bg));
                    }
                } else if let Some(prev) = active_bg.take() {
                    bg_spans.push(prev);
                }

                let contents = cell.contents();
                let glyph = if contents.is_empty() || contents.contains('\n') {
                    " "
                } else {
                    contents
                };
                let byte_len = glyph.len();
                text.push_str(glyph);

                let mut font = base_font.clone();
                if cell.bold() {
                    font.weight = FontWeight::SEMIBOLD;
                }
                if cell.italic() {
                    font.style = FontStyle::Italic;
                }
                let underline = cell.underline().then(|| UnderlineStyle {
                    color: Some(fg),
                    thickness: gpui::px(1.0),
                    wavy: false,
                });

                let mergeable = runs.last().is_some_and(|prev| {
                    prev.color == fg
                        && prev.font.weight == font.weight
                        && prev.font.style == font.style
                        && prev.underline == underline
                });
                if mergeable {
                    if let Some(last) = runs.last_mut() {
                        last.len += byte_len;
                    }
                } else {
                    runs.push(TextRun {
                        len: byte_len,
                        font,
                        color: fg,
                        background_color: None,
                        underline,
                        strikethrough: None,
                    });
                }
            }
            if let Some(prev) = active_bg {
                bg_spans.push(prev);
            }
        }

        painted_rows.push(PaintedRow {
            text,
            runs,
            has_wide,
            bg_spans,
            sel_spans,
        });
    }

    SnapshotGrid {
        rows,
        cols,
        cursor: screen.cursor_position(),
        cursor_visible: !screen.hide_cursor() && screen.scrollback() == 0,
        painted_rows,
    }
}

impl FolkRoot {
    pub(crate) fn terminal_focused(&self, window: &gpui::Window) -> bool {
        let key = self.app.active_terminal_key();
        self.app.terminal.is_open(&key) && self.terminal_focus_handle.is_focused(window)
    }

    pub(crate) fn update_terminal_drag_selection(&mut self, pos: Point<Pixels>) -> bool {
        if !self.app.terminal.selecting {
            return false;
        }
        let Some(bounds) = self.terminal_grid_bounds.get() else {
            return false;
        };
        let (cw, ch) = self.terminal_cell_metrics.get();
        let k = self.app.active_terminal_key();
        let Some(session) = self.app.terminal.entry(&k).and_then(|e| e.session.as_ref()) else {
            return false;
        };
        let (rows, cols) = session.size();
        let cell = point_to_cell(pos, bounds, cw, ch, rows, cols);
        if let Some(sel) = self.app.terminal.selection.as_mut() {
            if sel.head != cell {
                sel.head = cell;
                return true;
            }
        }
        false
    }

    pub(crate) fn render_terminal_drawer(
        &mut self,
        vh: f32,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let key = self.app.active_terminal_key();
        if !self.app.terminal.is_open(&key) {
            return None;
        }

        let drawer_h = self.app.terminal.clamp_height(vh);
        let dragging = self.dragging_terminal;
        let focused = self.terminal_focused_flag;
        let selection = self.app.terminal.selection;

        // Apply any pending PTY resize observed from the previous prepaint BEFORE snapshotting,
        // preventing a 1-frame stale grid render and redundant wake cycle.
        if let Some((want_r, want_c)) = self.terminal_pending_size.take() {
            if let Some(s) = self
                .app
                .terminal
                .entry_mut(&key)
                .and_then(|e| e.session.as_mut())
            {
                let _ = s.resize(want_r, want_c);
            }
        }

        let (shell_label, cwd_label, status, scrollback, err_msg, has_session) = {
            if let Some(entry) = self.app.terminal.entry(&key) {
                if let Some(ref s) = entry.session {
                    (
                        s.display_label(),
                        project_name(Some(&s.cwd.to_string_lossy())),
                        s.status(),
                        s.scrollback_offset(),
                        None,
                        true,
                    )
                } else {
                    (
                        "terminal".to_string(),
                        project_name(Some(&self.app.cfg.workdir.to_string_lossy())),
                        TerminalStatus::Exited(None),
                        0,
                        entry.last_error.clone(),
                        false,
                    )
                }
            } else {
                return None;
            }
        };

        // Snapshot grid once for the GPU canvas paint closure.
        let snapshot = self
            .app
            .terminal
            .entry(&key)
            .and_then(|e| e.session.as_ref())
            .map(|s| s.with_screen(|scr| snapshot_screen(scr, selection, t)));

        let pending_size = self.terminal_pending_size.clone();
        let grid_bounds_slot = self.terminal_grid_bounds.clone();
        let cell_metrics_slot = self.terminal_cell_metrics.clone();
        let wake_on_resize = self.app.wake.clone();

        // Top 6px borderless resize grip matching T3's `ThreadTerminalDrawer`.
        let resize_grip = div()
            .id("term-resize-grip")
            .group("term-grip")
            .absolute()
            .top(px(-2.0))
            .left_0()
            .right_0()
            .h(px(6.0))
            .cursor_row_resize()
            .flex()
            .items_center()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, ev: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    if ev.click_count >= 2 {
                        this.dragging_terminal = false;
                        this.app.terminal.height = DEFAULT_TERMINAL_HEIGHT;
                        this.app.terminal.dirty = false;
                        this.app.save_settings_live();
                    } else {
                        this.dragging_terminal = true;
                    }
                    cx.notify();
                }),
            )
            .child(
                div()
                    .w_full()
                    .h(gpui::px(2.0))
                    .bg(if dragging {
                        t.link
                    } else {
                        gpui::transparent_black()
                    })
                    .group_hover("term-grip", move |s| {
                        s.bg(if dragging { t.link } else { t.hover_strong })
                    }),
            );

        // Compact T3-style FloatingTerminalToolbar pinned top-right over the canvas.
        let tool_sep = || div().w(gpui::px(1.0)).h(px(14.0)).bg(t.hair);
        let tool_icon_btn = |id: &'static str, ico: Ico, tip: &'static str, destructive: bool| {
            let hover_bg = if destructive {
                with_alpha(t.red, 30)
            } else {
                t.hover_side
            };
            div()
                .id(id)
                .h(px(24.0))
                .px(px(6.0))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .tooltip(folk_tooltip(tip))
                .hover(move |s| s.bg(hover_bg))
                .child(icon(ico, 13.0, t.muted))
        };

        let mut toolbar = div()
            .flex()
            .items_center()
            .rounded(px(t.r_ctrl))
            .bg(t.raised)
            .border_1()
            .border_color(with_alpha(
                t.input_border,
                if t.is_light { 155 } else { 115 },
            ))
            .shadow(popup_shadows(t))
            .overflow_hidden()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    if this.app.close_inline_popups() {
                        cx.notify();
                    }
                }),
            );

        let mut need_sep = false;
        if let TerminalStatus::Exited(code) = status {
            let exited_lbl = match code {
                Some(c) => format!("exited ({c})"),
                None => "exited".to_string(),
            };
            toolbar = toolbar.child(
                div()
                    .h(px(24.0))
                    .px(px(8.0))
                    .flex()
                    .items_center()
                    .gap(px(5.0))
                    .child(
                        div()
                            .size(px(5.5))
                            .rounded_full()
                            .flex_shrink_0()
                            .bg(if code == Some(0) { t.muted } else { t.warn }),
                    )
                    .child(
                        div()
                            .text_size(px(T_CAPTION))
                            .text_color(t.muted)
                            .child(SharedString::from(exited_lbl)),
                    ),
            );
            need_sep = true;
        }

        if scrollback > 0 {
            if need_sep {
                toolbar = toolbar.child(tool_sep());
            }
            toolbar = toolbar.child(
                div()
                    .id("term-jump-bottom")
                    .h(px(24.0))
                    .px(px(7.0))
                    .flex()
                    .items_center()
                    .cursor_pointer()
                    .text_size(px(T_CAPTION))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(t.link_prose)
                    .hover(move |s| s.bg(t.hover_side))
                    .tooltip(folk_tooltip("Jump to live prompt"))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            cx.stop_propagation();
                            let k = this.app.active_terminal_key();
                            if let Some(s) = this
                                .app
                                .terminal
                                .entry(&k)
                                .and_then(|e| e.session.as_ref())
                            {
                                s.scroll_to_bottom();
                                cx.notify();
                            }
                        }),
                    )
                    .child(SharedString::from(format!("↓ {scrollback}"))),
            );
            need_sep = true;
        }

        // Clear (running) or Restart (exited)
        if need_sep {
            toolbar = toolbar.child(tool_sep());
        }
        let clear_tip = if matches!(status, TerminalStatus::Running) {
            format!("Clear {shell_label} · {cwd_label}")
        } else {
            format!("Restart {shell_label} in {cwd_label}")
        };
        toolbar = toolbar.child(
            div()
                .id("term-refresh")
                .h(px(24.0))
                .px(px(6.0))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .tooltip(folk_tooltip(clear_tip))
                .hover(move |s| s.bg(t.hover_side))
                .child(icon(Ico::Refresh, 13.0, t.muted))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, window, cx| {
                        cx.stop_propagation();
                        let k = this.app.active_terminal_key();
                        let running = this.app.terminal.has_live_session(&k);
                        if running {
                            if let Some(s) = this
                                .app
                                .terminal
                                .entry(&k)
                                .and_then(|e| e.session.as_ref())
                            {
                                s.clear_screen();
                            }
                        } else {
                            let cwd = this.app.cfg.workdir.clone();
                            let wake = this.app.wake.clone();
                            if let Err(e) = this.app.terminal.restart(&k, &cwd, &wake) {
                                this.app.toast(&e, true);
                            }
                        }
                        window.focus(&this.terminal_focus_handle, cx);
                        cx.notify();
                    }),
                ),
        );

        // Open in external terminal emulator
        toolbar = toolbar.child(tool_sep()).child(
            tool_icon_btn(
                "term-external",
                Ico::ArrowUpRight,
                "Open in external terminal",
                false,
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    if let Err(e) = spawn_terminal_in(&this.app.cfg.workdir) {
                        this.app.toast(&e, true);
                    }
                    cx.notify();
                }),
            ),
        );

        // Kill & close terminal session
        toolbar = toolbar.child(tool_sep()).child(
            tool_icon_btn(
                "term-kill",
                Ico::Trash,
                "Close terminal and stop shell",
                true,
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    let k = this.app.active_terminal_key();
                    this.app.terminal.close_and_kill(&k);
                    this.app.composer.want_focus = true;
                    cx.notify();
                }),
            ),
        );

        // Hide drawer (keeps shell running in background)
        toolbar = toolbar.child(tool_sep()).child(
            tool_icon_btn("term-hide", Ico::X, "Hide terminal (Ctrl+J / Ctrl+`)", false).on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    let k = this.app.active_terminal_key();
                    this.app.terminal.hide(&k);
                    this.app.composer.want_focus = true;
                    cx.notify();
                }),
            ),
        );

        // Main viewport: either GPU terminal canvas or clean error/restart prompt.
        let body: AnyElement = if let Some(grid) = snapshot {
            let term_canvas = canvas(
                move |bounds: Bounds<Pixels>, window, _cx| {
                    grid_bounds_slot.set(Some(bounds));
                    let font_size = px(T_MONO);
                    let line_h = sc(TERM_LINE_H);
                    let probe_run = TextRun {
                        len: 1,
                        font: Font {
                            family: SharedString::from(MONO_FONT),
                            ..Default::default()
                        },
                        color: t.ink,
                        background_color: None,
                        underline: None,
                        strikethrough: None,
                    };
                    let m_shaped = window.text_system().shape_line(
                        SharedString::from("M"),
                        font_size,
                        &[probe_run],
                        None,
                    );
                    let cell_w = f32::from(m_shaped.width).max(6.0 * ui_scale());
                    cell_metrics_slot.set((cell_w, line_h));

                    let inner_w = (f32::from(bounds.size.width) - 2.0 * sc(PAD_X)).max(cell_w * 8.0);
                    let inner_h = (f32::from(bounds.size.height) - 2.0 * sc(PAD_Y)).max(line_h * 2.0);
                    let want_cols = ((inner_w / cell_w).floor() as u16).clamp(8, 320);
                    let want_rows = ((inner_h / line_h).floor() as u16).clamp(2, 120);
                    if (want_rows, want_cols) != (grid.rows, grid.cols) {
                        pending_size.set(Some((want_rows, want_cols)));
                        wake_on_resize.notify();
                    }
                    (cell_w, line_h)
                },
                move |bounds: Bounds<Pixels>, (cell_w, line_h), window, cx| {
                    let origin_x = f32::from(bounds.left()) + sc(PAD_X);
                    let origin_y = f32::from(bounds.top()) + sc(PAD_Y);
                    let font_size = px(T_MONO);
                    let line_h_px = gpui::px(line_h);
                    let sel_bg = with_alpha(t.link, if t.is_light { 72 } else { 88 });

                    // 1. Background quads & selection quads
                    for (r_idx, row) in grid.painted_rows.iter().enumerate() {
                        let y = origin_y + (r_idx as f32) * line_h;
                        if y > f32::from(bounds.bottom()) {
                            break;
                        }
                        for &(c0, c1, bg_col) in &row.bg_spans {
                            let x0 = origin_x + (c0 as f32) * cell_w;
                            let w = ((c1 - c0) as f32) * cell_w;
                            window.paint_quad(fill(
                                Bounds::new(point(gpui::px(x0), gpui::px(y)), size(gpui::px(w), line_h_px)),
                                bg_col,
                            ));
                        }
                        for &(c0, c1) in &row.sel_spans {
                            let x0 = origin_x + (c0 as f32) * cell_w;
                            let w = ((c1 - c0) as f32) * cell_w;
                            window.paint_quad(fill(
                                Bounds::new(point(gpui::px(x0), gpui::px(y)), size(gpui::px(w), line_h_px)),
                                sel_bg,
                            ));
                        }
                    }

                    // 2. Active cursor block (filled when focused, subtle outline when unfocused)
                    if grid.cursor_visible && grid.cursor.0 < grid.rows && grid.cursor.1 < grid.cols {
                        let cx_pos = origin_x + (grid.cursor.1 as f32) * cell_w;
                        let cy_pos = origin_y + (grid.cursor.0 as f32) * line_h;
                        let rect = Bounds::new(
                            point(gpui::px(cx_pos), gpui::px(cy_pos + 1.0)),
                            size(gpui::px(cell_w.max(2.0)), gpui::px((line_h - 2.0).max(8.0))),
                        );
                        if focused {
                            window.paint_quad(fill(
                                rect,
                                with_alpha(t.link, if t.is_light { 135 } else { 155 }),
                            ));
                        } else {
                            window.paint_quad(quad(
                                rect,
                                Corners::all(gpui::px(1.0)),
                                gpui::transparent_black(),
                                Edges::all(gpui::px(1.0)),
                                with_alpha(t.muted, 150),
                                Default::default(),
                            ));
                        }
                    }

                    // 3. Monospace text runs (one shaped line per non-empty row)
                    for (r_idx, row) in grid.painted_rows.iter().enumerate() {
                        if row.text.is_empty() || row.runs.is_empty() {
                            continue;
                        }
                        let y = origin_y + (r_idx as f32) * line_h;
                        if y > f32::from(bounds.bottom()) {
                            break;
                        }
                        let force_w = (!row.has_wide).then_some(gpui::px(cell_w));
                        let shaped = window.text_system().shape_line(
                            SharedString::from(row.text.clone()),
                            font_size,
                            &row.runs,
                            force_w,
                        );
                        let _ = shaped.paint(
                            point(gpui::px(origin_x), gpui::px(y)),
                            line_h_px,
                            TextAlign::Left,
                            None,
                            window,
                            cx,
                        );
                    }
                },
            )
            .size_full();

            div()
                .id("term-surface")
                .track_focus(&self.terminal_focus_handle)
                .size_full()
                .cursor_text()
                .bg(t.code_bg)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, ev: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        this.app.close_inline_popups();
                        window.focus(&this.terminal_focus_handle, cx);
                        let k = this.app.active_terminal_key();
                        let Some(bounds) = this.terminal_grid_bounds.get() else {
                            cx.notify();
                            return;
                        };
                        let (cw, ch) = this.terminal_cell_metrics.get();
                        let Some(session) =
                            this.app.terminal.entry(&k).and_then(|e| e.session.as_ref())
                        else {
                            return;
                        };
                        let (rows, cols) = session.size();
                        let cell = point_to_cell(ev.position, bounds, cw, ch, rows, cols);
                        if ev.click_count >= 3 {
                            this.app.terminal.selection = Some(TerminalSelection {
                                anchor: (cell.0, 0),
                                head: (cell.0, cols.saturating_sub(1)),
                            });
                            this.app.terminal.selecting = false;
                        } else if ev.click_count == 2 {
                            let (c0, c1) = session.word_bounds_at(cell.0, cell.1);
                            this.app.terminal.selection = Some(TerminalSelection {
                                anchor: (cell.0, c0),
                                head: (cell.0, c1),
                            });
                            this.app.terminal.selecting = false;
                        } else {
                            this.app.terminal.selection = Some(TerminalSelection {
                                anchor: cell,
                                head: cell,
                            });
                            this.app.terminal.selecting = true;
                        }
                        cx.notify();
                    }),
                )
                .on_mouse_down(
                    MouseButton::Middle,
                    cx.listener(|this, _, window, cx| {
                        cx.stop_propagation();
                        window.focus(&this.terminal_focus_handle, cx);
                        if let Some(txt) = cx.read_from_clipboard().and_then(|i| i.text()) {
                            let k = this.app.active_terminal_key();
                            if let Some(s) = this
                                .app
                                .terminal
                                .entry(&k)
                                .and_then(|e| e.session.as_ref())
                            {
                                s.paste_text(&txt);
                            }
                        }
                        cx.notify();
                    }),
                )
                .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _, cx| {
                    if this.update_terminal_drag_selection(ev.position) {
                        cx.notify();
                    }
                }))
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(|this, _: &MouseUpEvent, _, cx| {
                        if this.app.terminal.selecting {
                            this.app.terminal.selecting = false;
                            if let Some(sel) = this.app.terminal.selection {
                                if sel.anchor == sel.head {
                                    this.app.terminal.selection = None;
                                }
                            }
                            cx.notify();
                        }
                    }),
                )
                .on_scroll(cx.listener(|this, ev: &ScrollEvent, _, cx| {
                    cx.stop_propagation();
                    let dy = match ev.delta {
                        ScrollDelta::Lines(p) => p.y,
                        ScrollDelta::Pixels(p) => f32::from(p.y) / 18.0,
                    };
                    if dy.abs() < 0.01 {
                        return;
                    }
                    let lines = (dy.abs().ceil() as isize).clamp(1, 10);
                    let scroll_up = dy > 0.0;
                    let k = this.app.active_terminal_key();
                    let Some(session) =
                        this.app.terminal.entry(&k).and_then(|e| e.session.as_ref())
                    else {
                        return;
                    };
                    let (alt_screen, m_mode, m_enc, app_cursor) = session.with_screen(|scr| {
                        (
                            scr.alternate_screen(),
                            scr.mouse_protocol_mode(),
                            scr.mouse_protocol_encoding(),
                            scr.application_cursor(),
                        )
                    });
                    if let Some(bounds) = this.terminal_grid_bounds.get() {
                        let (cw, ch) = this.terminal_cell_metrics.get();
                        let (rows, cols) = session.size();
                        let (r, c) = point_to_cell(ev.position, bounds, cw, ch, rows, cols);
                        if let Some(bytes) = encode_mouse_wheel(scroll_up, r, c, m_mode, m_enc) {
                            for _ in 0..lines.min(3) {
                                let _ = session.write_bytes(&bytes);
                            }
                            return;
                        }
                    }
                    if alt_screen {
                        let seq: &[u8] = match (scroll_up, app_cursor) {
                            (true, true) => b"\x1bOA",
                            (true, false) => b"\x1b[A",
                            (false, true) => b"\x1bOB",
                            (false, false) => b"\x1b[B",
                        };
                        for _ in 0..lines.min(3) {
                            let _ = session.write_bytes(seq);
                        }
                    } else {
                        let delta = if scroll_up { lines } else { -lines };
                        if session.scroll_by(delta) {
                            cx.notify();
                        }
                    }
                }))
                .on_key_down(cx.listener(|this, ev: &gpui::KeyDownEvent, _, cx| {
                    let ks = &ev.keystroke;
                    let m = ks.modifiers;
                    let key_str = ks.key.as_str();
                    // Let terminal toggle (Ctrl+J / Ctrl+`) & zoom/settings shortcuts propagate;
                    // keep Ctrl+B/K/N/F/C/Esc inside the PTY.
                    if (m.control || m.platform)
                        && !m.alt
                        && !m.shift
                        && matches!(key_str, "j" | "`" | "," | "=" | "+" | "-" | "0")
                    {
                        return;
                    }
                    if (m.control || m.platform)
                        && m.shift
                        && matches!(key_str, "b" | "B" | "=" | "+")
                    {
                        return;
                    }

                    let k = this.app.active_terminal_key();
                    // Copy: Ctrl+Shift+C (always) or Ctrl+C when a terminal selection is active.
                    let has_sel = this
                        .app
                        .terminal
                        .selection
                        .is_some_and(|s| s.anchor != s.head);
                    if (m.control && m.shift && key_str.eq_ignore_ascii_case("c"))
                        || (m.control
                            && !m.shift
                            && !m.alt
                            && key_str.eq_ignore_ascii_case("c")
                            && has_sel)
                    {
                        cx.stop_propagation();
                        if let Some(sel) = this.app.terminal.selection.take() {
                            if let Some(s) = this
                                .app
                                .terminal
                                .entry(&k)
                                .and_then(|e| e.session.as_ref())
                            {
                                let txt = s.extract_selection(sel.anchor, sel.head);
                                if !txt.is_empty() {
                                    cx.write_to_clipboard(ClipboardItem::new_string(txt));
                                    this.app.toast("Copied terminal selection", false);
                                }
                            }
                            cx.notify();
                        }
                        return;
                    }

                    // Paste: Ctrl+Shift+V
                    if m.control && m.shift && key_str.eq_ignore_ascii_case("v") {
                        cx.stop_propagation();
                        if let Some(txt) = cx.read_from_clipboard().and_then(|i| i.text()) {
                            if let Some(s) = this
                                .app
                                .terminal
                                .entry(&k)
                                .and_then(|e| e.session.as_ref())
                            {
                                s.paste_text(&txt);
                            }
                        }
                        return;
                    }

                    // Shift+PageUp / Shift+PageDown local scrollback navigation
                    if m.shift && !m.control && !m.alt && matches!(key_str, "pageup" | "pagedown") {
                        cx.stop_propagation();
                        if let Some(s) = this
                            .app
                            .terminal
                            .entry(&k)
                            .and_then(|e| e.session.as_ref())
                        {
                            let step = (s.size().0 as isize).saturating_sub(2).max(4);
                            let delta = if key_str == "pageup" { step } else { -step };
                            if s.scroll_by(delta) {
                                cx.notify();
                            }
                        }
                        return;
                    }

                    // Restart on Enter if the shell already exited
                    if !this.app.terminal.has_live_session(&k) && key_str == "enter" {
                        cx.stop_propagation();
                        let cwd = this.app.cfg.workdir.clone();
                        let wake = this.app.wake.clone();
                        if let Err(e) = this.app.terminal.restart(&k, &cwd, &wake) {
                            this.app.toast(&e, true);
                        }
                        cx.notify();
                        return;
                    }

                    let app_cursor = {
                        let Some(session) =
                            this.app.terminal.entry(&k).and_then(|e| e.session.as_ref())
                        else {
                            return;
                        };
                        session.with_screen(|s| s.application_cursor())
                    };
                    if let Some(bytes) = encode_keystroke(ks, app_cursor) {
                        cx.stop_propagation();
                        this.app.terminal.selection = None;
                        if let Some(session) =
                            this.app.terminal.entry(&k).and_then(|e| e.session.as_ref())
                        {
                            let _ = session.write_bytes(&bytes);
                        }
                    }
                }))
                .child(term_canvas)
                .into_any_element()
        } else {
            let msg = err_msg.unwrap_or_else(|| {
                if has_session {
                    "Terminal session closed".to_string()
                } else {
                    "Terminal failed to start".to_string()
                }
            });
            div()
                .size_full()
                .bg(t.code_bg)
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(8.0))
                .px(px(20.0))
                .child(
                    div()
                        .text_size(px(T_CAPTION))
                        .text_color(t.muted)
                        .child(SharedString::from(msg)),
                )
                .child(
                    btn_compact("term-retry-btn", "Restart terminal", Some(Ico::Refresh), false, t)
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, window, cx| {
                                cx.stop_propagation();
                                let k = this.app.active_terminal_key();
                                let cwd = this.app.cfg.workdir.clone();
                                let wake = this.app.wake.clone();
                                if let Err(e) = this.app.terminal.restart(&k, &cwd, &wake) {
                                    this.app.toast(&e, true);
                                }
                                window.focus(&this.terminal_focus_handle, cx);
                                cx.notify();
                            }),
                        ),
                )
                .into_any_element()
        };

        Some(
            div()
                .id("term-drawer")
                .relative()
                .w_full()
                .h(px(drawer_h))
                .flex_shrink_0()
                .bg(t.code_bg)
                .border_t_1()
                .border_color(t.hair)
                .font_family(UI_FONT)
                .overflow_hidden()
                .child(body)
                .child(
                    div()
                        .absolute()
                        .top(px(7.0))
                        .right(px(10.0))
                        .child(toolbar),
                )
                .child(resize_grip)
                .into_any_element(),
        )
    }
}

pub(crate) fn new_pending_size_cell() -> Rc<Cell<Option<(u16, u16)>>> {
    Rc::new(Cell::new(None))
}
