// Lightweight GPUI SelectableText element wrapping StyledText:
// - Document-wide multi-block drag selection across headings, paragraphs, lists, tables, code fences
// - Exact per-visual-row highlight geometry via WrappedLineLayout (no Err(0) jump or oversized quads)
// - Shift+Click extension, double-click word select, triple-click block select, Ctrl+C copy
// - Clickable link ranges (PointingHand cursor on links, IBeam elsewhere, drag-to-select link text)
use gpui::{
    fill, point, px, App, Bounds, CursorStyle, DispatchPhase, Element, ElementId, FocusHandle,
    GlobalElementId, Hitbox, HitboxBehavior, Hsla, InspectorElementId, LayoutId, LineLayout,
    MouseButton, MouseDownEvent, MouseMoveEvent, Pixels, Point, SharedString, StyledText,
    TextLayout, Window,
};
use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

pub(crate) type LinkClickFn = Rc<dyn Fn(String, &mut Window, &mut App)>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TextPoint {
    pub(crate) block_id: u64,
    pub(crate) byte: usize,
}

#[derive(Clone)]
pub(crate) struct RegisteredBlock {
    pub(crate) block_id: u64,
    pub(crate) scope: u8,
    pub(crate) bounds: Bounds<Pixels>,
    pub(crate) layout: TextLayout,
    pub(crate) raw_text: SharedString,
}

pub(crate) struct PendingLinkClick {
    pub(crate) block_id: u64,
    pub(crate) down_pos: Point<Pixels>,
    pub(crate) url: SharedString,
    pub(crate) on_link: LinkClickFn,
}

#[derive(Default)]
pub(crate) struct TextSelectionState {
    pub(crate) anchor: Option<TextPoint>,
    pub(crate) head: Option<TextPoint>,
    pub(crate) scope: u8,
    pub(crate) dragging: bool,
    pub(crate) selected_text: String,
    pub(crate) mouse_down_pos: Option<Point<Pixels>>,
    pub(crate) pending_link: Option<PendingLinkClick>,
    pub(crate) blocks: Vec<RegisteredBlock>,
    /// Paint-order block IDs from the previous completed frame so range queries
    /// during early blocks of the current paint pass know the full document order.
    pub(crate) last_order: Vec<u64>,
}

impl TextSelectionState {
    /// Call once at the beginning of each `FolkRoot::render()` frame.
    pub(crate) fn begin_frame(&mut self) {
        if !self.blocks.is_empty() {
            self.last_order.clear();
            self.last_order
                .extend(self.blocks.iter().map(|b| b.block_id));
            self.blocks.clear();
        }
    }

    pub(crate) fn clear(&mut self) -> bool {
        let had = self.anchor.is_some()
            || self.head.is_some()
            || !self.selected_text.is_empty()
            || self.dragging
            || self.pending_link.is_some();
        self.anchor = None;
        self.head = None;
        self.dragging = false;
        self.selected_text.clear();
        self.mouse_down_pos = None;
        self.pending_link = None;
        had
    }

    fn order_index(&self, block_id: u64) -> Option<usize> {
        self.last_order
            .iter()
            .position(|&id| id == block_id)
            .or_else(|| self.blocks.iter().position(|b| b.block_id == block_id))
    }

    pub(crate) fn range_for(&self, block_id: u64, block_len: usize) -> Option<Range<usize>> {
        let (anchor, head) = (self.anchor?, self.head?);
        if anchor.block_id == head.block_id {
            if block_id != anchor.block_id {
                return None;
            }
            let lo = anchor.byte.min(head.byte).min(block_len);
            let hi = anchor.byte.max(head.byte).min(block_len);
            return (lo < hi).then_some(lo..hi);
        }

        let a_ord = self.order_index(anchor.block_id)?;
        let h_ord = self.order_index(head.block_id)?;
        let my_ord = self.order_index(block_id)?;
        let (start_ord, start_pt, end_ord, end_pt) = if a_ord <= h_ord {
            (a_ord, anchor, h_ord, head)
        } else {
            (h_ord, head, a_ord, anchor)
        };
        if my_ord < start_ord || my_ord > end_ord {
            return None;
        }
        let range = if my_ord == start_ord {
            start_pt.byte.min(block_len)..block_len
        } else if my_ord == end_ord {
            0..end_pt.byte.min(block_len)
        } else {
            0..block_len
        };
        (range.start < range.end).then_some(range)
    }

    /// Recompute `selected_text` across all currently registered blocks in paint order.
    pub(crate) fn rebuild_selected_text(&mut self) {
        self.selected_text.clear();
        let (Some(anchor), Some(head)) = (self.anchor, self.head) else {
            return;
        };
        if anchor.block_id == head.block_id {
            if let Some(blk) = self.blocks.iter().find(|b| b.block_id == anchor.block_id) {
                let lo = clamp_boundary(&blk.raw_text, anchor.byte.min(head.byte));
                let hi = clamp_boundary(&blk.raw_text, anchor.byte.max(head.byte));
                if lo < hi {
                    self.selected_text.push_str(&blk.raw_text[lo..hi]);
                }
            }
            return;
        }
        let Some(a_idx) = self.blocks.iter().position(|b| b.block_id == anchor.block_id) else {
            return;
        };
        let Some(h_idx) = self.blocks.iter().position(|b| b.block_id == head.block_id) else {
            return;
        };
        let (s_idx, s_byte, e_idx, e_byte) = if a_idx <= h_idx {
            (a_idx, anchor.byte, h_idx, head.byte)
        } else {
            (h_idx, head.byte, a_idx, anchor.byte)
        };
        let mut pieces: Vec<&str> = Vec::new();
        for (i, blk) in self.blocks.iter().enumerate().take(e_idx + 1).skip(s_idx) {
            if blk.scope != self.scope {
                continue;
            }
            let (lo, hi) = if i == s_idx {
                (clamp_boundary(&blk.raw_text, s_byte), blk.raw_text.len())
            } else if i == e_idx {
                (0, clamp_boundary(&blk.raw_text, e_byte))
            } else {
                (0, blk.raw_text.len())
            };
            if lo < hi {
                pieces.push(&blk.raw_text[lo..hi]);
            }
        }
        self.selected_text = pieces.join("\n");
    }

    /// Update `head` during a window-wide drag across any registered blocks in the same scope.
    /// Returns `true` if selection changed and the view should repaint.
    pub(crate) fn update_drag(&mut self, pos: Point<Pixels>) -> bool {
        if !self.dragging {
            return false;
        }
        let Some(target) = self.hit_test_point(pos, self.scope) else {
            return false;
        };
        if self.head == Some(target) {
            return false;
        }
        self.head = Some(target);
        self.rebuild_selected_text();
        true
    }

    /// Finish an active drag on window-level MouseUp; returns a pending link to activate
    /// if the interaction was a stationary click on a link without selecting text.
    pub(crate) fn finish_drag(&mut self, pos: Point<Pixels>) -> Option<(String, LinkClickFn)> {
        let was_dragging = self.dragging;
        self.dragging = false;
        let pending = self.pending_link.take();
        let down_pos = self.mouse_down_pos.take();
        if !was_dragging {
            return None;
        }
        if let Some(link) = pending {
            let small_move = {
                let p = down_pos.unwrap_or(link.down_pos);
                let dx = f32::from(pos.x - p.x).abs();
                let dy = f32::from(pos.y - p.y).abs();
                dx < 4.0 && dy < 4.0
            };
            let no_selection = self.anchor == self.head || self.selected_text.is_empty();
            if small_move && no_selection {
                if let Some(blk) = self.blocks.iter().find(|b| b.block_id == link.block_id) {
                    if blk.bounds.contains(&pos) {
                        self.clear();
                        return Some((link.url.to_string(), link.on_link));
                    }
                }
            }
        }
        None
    }

    fn hit_test_point(&self, pos: Point<Pixels>, scope: u8) -> Option<TextPoint> {
        let scoped: Vec<&RegisteredBlock> =
            self.blocks.iter().filter(|b| b.scope == scope).collect();
        if scoped.is_empty() {
            return None;
        }

        // 1. Direct hit inside a block's bounding box
        if let Some(blk) = scoped.iter().find(|b| b.bounds.contains(&pos)) {
            let byte = closest_byte_for_point(&blk.layout, &blk.raw_text, blk.bounds, pos);
            return Some(TextPoint {
                block_id: blk.block_id,
                byte,
            });
        }

        // 2. Vertically inside one or more blocks (e.g. cursor in left/right margin or table row)
        let mut band: Vec<&RegisteredBlock> = scoped
            .iter()
            .copied()
            .filter(|b| pos.y >= b.bounds.top() && pos.y <= b.bounds.bottom())
            .collect();
        if !band.is_empty() {
            band.sort_by(|a, b| {
                horiz_dist(pos.x, a.bounds)
                    .partial_cmp(&horiz_dist(pos.x, b.bounds))
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            let blk = band[0];
            let byte = closest_byte_for_point(&blk.layout, &blk.raw_text, blk.bounds, pos);
            return Some(TextPoint {
                block_id: blk.block_id,
                byte,
            });
        }

        // 3. Above all blocks / below all blocks / inside a vertical gap between blocks
        let mut prev_above: Option<&RegisteredBlock> = None;
        let mut next_below: Option<&RegisteredBlock> = None;
        for blk in &scoped {
            if blk.bounds.bottom() < pos.y {
                let closer = prev_above.is_none_or(|p| {
                    let dy_new = f32::from(pos.y - blk.bounds.bottom());
                    let dy_old = f32::from(pos.y - p.bounds.bottom());
                    dy_new < dy_old - 1.0
                        || ((dy_new - dy_old).abs() <= 1.0
                            && horiz_dist(pos.x, blk.bounds) < horiz_dist(pos.x, p.bounds))
                });
                if closer {
                    prev_above = Some(blk);
                }
            } else if blk.bounds.top() > pos.y {
                let closer = next_below.is_none_or(|n| {
                    let dy_new = f32::from(blk.bounds.top() - pos.y);
                    let dy_old = f32::from(n.bounds.top() - pos.y);
                    dy_new < dy_old - 1.0
                        || ((dy_new - dy_old).abs() <= 1.0
                            && horiz_dist(pos.x, blk.bounds) < horiz_dist(pos.x, n.bounds))
                });
                if closer {
                    next_below = Some(blk);
                }
            }
        }

        match (prev_above, next_below) {
            (None, Some(first)) => Some(TextPoint {
                block_id: first.block_id,
                byte: 0,
            }),
            (Some(last), None) => Some(TextPoint {
                block_id: last.block_id,
                byte: last.raw_text.len(),
            }),
            (Some(prev), Some(next)) => {
                let d_prev = f32::from(pos.y - prev.bounds.bottom());
                let d_next = f32::from(next.bounds.top() - pos.y);
                if d_prev <= d_next {
                    Some(TextPoint {
                        block_id: prev.block_id,
                        byte: prev.raw_text.len(),
                    })
                } else {
                    Some(TextPoint {
                        block_id: next.block_id,
                        byte: 0,
                    })
                }
            }
            (None, None) => None,
        }
    }
}

fn horiz_dist(x: Pixels, bounds: Bounds<Pixels>) -> f32 {
    if x < bounds.left() {
        f32::from(bounds.left() - x)
    } else if x > bounds.right() {
        f32::from(x - bounds.right())
    } else {
        0.0
    }
}

pub(crate) type TextSelectionHandle = Rc<RefCell<TextSelectionState>>;

#[derive(Clone)]
pub(crate) struct SelectableTextCtx {
    pub(crate) selection: TextSelectionHandle,
    pub(crate) focus_handle: FocusHandle,
    pub(crate) select_bg: Hsla,
    pub(crate) scope: u8,
    pub(crate) on_link: LinkClickFn,
}

pub(crate) struct SelectableText {
    block_id: u64,
    text: StyledText,
    raw_text: SharedString,
    links: Vec<(Range<usize>, SharedString)>,
    code_pills: Vec<Range<usize>>,
    code_pill_bg: Option<Hsla>,
    code_pill_border: Option<Hsla>,
    code_pill_radius: Pixels,
    ctx: SelectableTextCtx,
}

impl SelectableText {
    pub(crate) fn new(
        block_id: u64,
        raw_text: SharedString,
        text: StyledText,
        ctx: SelectableTextCtx,
    ) -> Self {
        Self {
            block_id,
            text,
            raw_text,
            links: Vec::new(),
            code_pills: Vec::new(),
            code_pill_bg: None,
            code_pill_border: None,
            code_pill_radius: px(4.0),
            ctx,
        }
    }

    pub(crate) fn with_links(mut self, links: Vec<(Range<usize>, SharedString)>) -> Self {
        self.links = links;
        self
    }

    pub(crate) fn with_code_pills(
        mut self,
        ranges: Vec<Range<usize>>,
        bg: Hsla,
        border: Hsla,
        radius: Pixels,
    ) -> Self {
        self.code_pills = ranges;
        self.code_pill_bg = Some(bg);
        self.code_pill_border = Some(border);
        self.code_pill_radius = radius;
        self
    }
}

pub(crate) fn clamp_boundary(s: &str, mut ix: usize) -> usize {
    ix = ix.min(s.len());
    while ix > 0 && !s.is_char_boundary(ix) {
        ix -= 1;
    }
    ix
}

pub(crate) fn word_bounds(s: &str, ix: usize) -> Range<usize> {
    let ix = clamp_boundary(s, ix);
    if s.is_empty() {
        return 0..0;
    }
    let is_word = |c: char| c.is_alphanumeric() || c == '_' || c == '-' || c == '/';
    let mut start = ix;
    for (i, ch) in s[..ix].char_indices().rev() {
        if !is_word(ch) {
            break;
        }
        start = i;
    }
    let mut end = ix;
    for (rel, ch) in s[ix..].char_indices() {
        if !is_word(ch) {
            break;
        }
        end = ix + rel + ch.len_utf8();
    }
    if start == end && ix < s.len() {
        if let Some(ch) = s[ix..].chars().next() {
            end = ix + ch.len_utf8();
        }
    }
    start..end
}

struct VisualRow {
    line_start_byte: usize,
    local_start: usize,
    local_end: usize,
    global_start: usize,
    global_end: usize,
    y0: Pixels,
    y1: Pixels,
    x_offset: Pixels,
    width: Pixels,
    is_last_wrapped_row: bool,
    unwrapped: Arc<LineLayout>,
}

fn visual_rows_for_layout(
    text_layout: &TextLayout,
    raw_text: &str,
    bounds: Bounds<Pixels>,
) -> Vec<VisualRow> {
    let layouts = text_layout.line_layouts();
    let lh = text_layout.line_height();
    let mut rows = Vec::with_capacity(layouts.len());
    let mut line_y = bounds.top();
    let mut line_start_byte = 0usize;

    for wl in &layouts {
        let unwrapped = wl.unwrapped_layout.clone();
        let line_len = unwrapped.len;
        let wraps = wl.wrap_boundaries();
        let n_rows = wraps.len() + 1;

        for row_ix in 0..n_rows {
            let (local_start, start_x) = if row_ix == 0 {
                (0, px(0.0))
            } else {
                let b = wraps[row_ix - 1];
                unwrapped
                    .runs
                    .get(b.run_ix)
                    .and_then(|r| r.glyphs.get(b.glyph_ix))
                    .map(|g| (g.index, g.position.x))
                    .unwrap_or((0, px(0.0)))
            };
            let (local_end, end_x) = if row_ix < wraps.len() {
                let b = wraps[row_ix];
                unwrapped
                    .runs
                    .get(b.run_ix)
                    .and_then(|r| r.glyphs.get(b.glyph_ix))
                    .map(|g| (g.index, g.position.x))
                    .unwrap_or((line_len, unwrapped.width))
            } else {
                (line_len, unwrapped.width)
            };
            let y0 = line_y + lh * row_ix as f32;
            let y1 = y0 + lh;
            let global_start = clamp_boundary(raw_text, line_start_byte + local_start);
            let global_end = clamp_boundary(raw_text, line_start_byte + local_end);
            rows.push(VisualRow {
                line_start_byte,
                local_start,
                local_end,
                global_start,
                global_end,
                y0,
                y1,
                x_offset: start_x,
                width: (end_x - start_x).max(px(0.0)),
                is_last_wrapped_row: row_ix + 1 == n_rows,
                unwrapped: unwrapped.clone(),
            });
        }

        line_y += wl.size(lh).height;
        line_start_byte = line_start_byte.saturating_add(line_len + 1);
    }

    rows
}

/// Exact nearest character boundary for `pos` across all wrapped/logical lines without
/// hitting GPUI's `WrappedLineLayout` bottom-edge `Err(0)` jump.
fn closest_byte_for_point(
    text_layout: &TextLayout,
    raw_text: &str,
    bounds: Bounds<Pixels>,
    pos: Point<Pixels>,
) -> usize {
    if raw_text.is_empty() || pos.y < bounds.top() {
        return 0;
    }
    let rows = visual_rows_for_layout(text_layout, raw_text, bounds);
    let Some(last) = rows.last() else {
        return 0;
    };
    if pos.y >= last.y1 {
        return raw_text.len();
    }
    let row = rows
        .iter()
        .find(|r| pos.y >= r.y0 && pos.y < r.y1)
        .unwrap_or(last);
    let local_x = pos.x - bounds.left();
    if local_x <= px(0.0) {
        return row.global_start;
    }
    if local_x >= row.width {
        return row.global_end;
    }
    let raw_local = row
        .unwrapped
        .closest_index_for_x(local_x + row.x_offset)
        .clamp(row.local_start, row.local_end);
    clamp_boundary(raw_text, row.line_start_byte + raw_local)
}

/// Strict hit-test inside a glyph range (used for link hover/click so empty margin
/// past the end of a line doesn't falsely trigger a trailing link).
fn strict_byte_for_point(
    text_layout: &TextLayout,
    raw_text: &str,
    bounds: Bounds<Pixels>,
    pos: Point<Pixels>,
) -> Option<usize> {
    if raw_text.is_empty() || !bounds.contains(&pos) {
        return None;
    }
    let rows = visual_rows_for_layout(text_layout, raw_text, bounds);
    let row = rows.iter().find(|r| pos.y >= r.y0 && pos.y < r.y1)?;
    let local_x = pos.x - bounds.left();
    if local_x < px(0.0) || local_x >= row.width {
        return None;
    }
    let raw_local = row.unwrapped.index_for_x(local_x + row.x_offset)?;
    if raw_local < row.local_start || raw_local >= row.local_end {
        return None;
    }
    Some(clamp_boundary(raw_text, row.line_start_byte + raw_local))
}

fn paint_range_rects(
    rows: &[VisualRow],
    bounds: Bounds<Pixels>,
    lo: usize,
    hi: usize,
    newline_stub: bool,
    mut paint_rect: impl FnMut(Pixels, Pixels, Pixels, Pixels),
) {
    if lo >= hi {
        return;
    }
    for row in rows {
        // Empty logical line inside a multi-line selection (e.g. blank line in code fence)
        if row.global_start == row.global_end {
            if newline_stub && lo <= row.global_start && hi > row.global_end {
                let x1 = (bounds.left() + px(6.0)).min(bounds.right());
                paint_rect(bounds.left(), row.y0, x1, row.y1);
            }
            continue;
        }
        let seg_lo = lo.max(row.global_start);
        let seg_hi = hi.min(row.global_end);
        if seg_lo >= seg_hi {
            continue;
        }
        let local_lo = seg_lo.saturating_sub(row.line_start_byte);
        let local_hi = seg_hi.saturating_sub(row.line_start_byte);
        let x0_rel = if local_lo <= row.local_start {
            px(0.0)
        } else {
            (row.unwrapped.x_for_index(local_lo) - row.x_offset).clamp(px(0.0), row.width)
        };
        let mut x1_rel = if local_hi >= row.local_end {
            row.width
        } else {
            (row.unwrapped.x_for_index(local_hi) - row.x_offset).clamp(x0_rel, row.width)
        };
        if newline_stub && row.is_last_wrapped_row && hi > row.global_end {
            x1_rel = (x1_rel + px(5.0)).min(bounds.size.width);
        }
        if x1_rel > x0_rel {
            paint_rect(
                bounds.left() + x0_rel,
                row.y0,
                bounds.left() + x1_rel,
                row.y1,
            );
        }
    }
}

impl Element for SelectableText {
    type RequestLayoutState = ();
    type PrepaintState = Hitbox;

    fn id(&self) -> Option<ElementId> {
        Some(ElementId::Integer(self.block_id))
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        self.text.request_layout(None, inspector_id, window, cx)
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Hitbox {
        self.text
            .prepaint(None, inspector_id, bounds, state, window, cx);
        window.insert_hitbox(bounds, HitboxBehavior::Normal)
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _state: &mut Self::RequestLayoutState,
        hitbox: &mut Hitbox,
        window: &mut Window,
        cx: &mut App,
    ) {
        let current_view = window.current_view();
        let text_layout = self.text.layout().clone();
        let block_id = self.block_id;
        let scope = self.ctx.scope;
        let raw_text = self.raw_text.clone();
        let links = std::mem::take(&mut self.links);
        let code_pills = std::mem::take(&mut self.code_pills);

        // Register this block in exact paint order for document-wide selection & Ctrl+C
        {
            let mut st = self.ctx.selection.borrow_mut();
            st.blocks.push(RegisteredBlock {
                block_id,
                scope,
                bounds,
                layout: text_layout.clone(),
                raw_text: raw_text.clone(),
            });
        }

        let sel_range = self.ctx.selection.borrow().range_for(block_id, raw_text.len());
        let need_rows = !code_pills.is_empty() || sel_range.is_some();
        let rows = if need_rows {
            visual_rows_for_layout(&text_layout, &raw_text, bounds)
        } else {
            Vec::new()
        };

        // 1. Background highlights & crisp rounded inline-code pills
        let _ = text_layout.paint_background(window, cx);
        if let Some(pill_bg) = self.code_pill_bg {
            if !code_pills.is_empty() {
                let rad = self.code_pill_radius;
                let border_col = self.code_pill_border;
                for range in &code_pills {
                    let lo = clamp_boundary(&raw_text, range.start);
                    let hi = clamp_boundary(&raw_text, range.end);
                    paint_range_rects(&rows, bounds, lo, hi, false, |x0, y0, x1, y1| {
                        let bleed = px(2.0);
                        let inset_y = px(1.0);
                        let rx0 = (x0 - bleed).max(bounds.left());
                        let rx1 = (x1 + bleed).min(bounds.right());
                        let rect = Bounds::from_corners(
                            point(rx0, y0 + inset_y),
                            point(rx1, (y1 - inset_y).max(y0 + px(4.0))),
                        );
                        let mut quad = fill(rect, pill_bg).corner_radii(rad);
                        if let Some(bc) = border_col {
                            quad = quad.border_color(bc).border_widths(px(1.0));
                        }
                        window.paint_quad(quad);
                    });
                }
            }
        }

        // 2. Active drag/click selection highlight quads behind glyphs (exact per visual row)
        if let Some(range) = sel_range {
            let lo = clamp_boundary(&raw_text, range.start);
            let hi = clamp_boundary(&raw_text, range.end);
            let bg = self.ctx.select_bg;
            paint_range_rects(&rows, bounds, lo, hi, true, |x0, y0, x1, y1| {
                window.paint_quad(fill(
                    Bounds::from_corners(point(x0, y0), point(x1, y1)),
                    bg,
                ));
            });
        }

        // 3. Foreground glyphs & underlines
        let _ = text_layout.paint_foreground(window, cx);

        // 4. Cursor style: PointingHand over links, IBeam over selectable text
        let mouse_pos = window.mouse_position();
        let over_link = !links.is_empty()
            && strict_byte_for_point(&text_layout, &raw_text, bounds, mouse_pos)
                .is_some_and(|ix| links.iter().any(|(r, _)| r.contains(&ix)));
        window.set_cursor_style(
            if over_link {
                CursorStyle::PointingHand
            } else {
                CursorStyle::IBeam
            },
            hitbox,
        );

        // 5. MouseDown: begin drag selection, Shift+Click extend, double/triple click select
        {
            let hb = hitbox.clone();
            let tl = text_layout.clone();
            let sel = self.ctx.selection.clone();
            let fh = self.ctx.focus_handle.clone();
            let text_s = raw_text.clone();
            let links_down = links.clone();
            let on_link = self.ctx.on_link.clone();
            window.on_mouse_event(move |ev: &MouseDownEvent, phase, window, cx| {
                if phase != DispatchPhase::Bubble
                    || ev.button != MouseButton::Left
                    || !hb.is_hovered(window)
                {
                    return;
                }
                cx.stop_propagation();
                window.focus(&fh, cx);
                let ix = closest_byte_for_point(&tl, &text_s, bounds, ev.position);
                let pt = TextPoint { block_id, byte: ix };
                let mut st = sel.borrow_mut();
                st.pending_link = None;
                if ev.click_count == 2 {
                    let r = word_bounds(&text_s, ix);
                    st.scope = scope;
                    st.anchor = Some(TextPoint {
                        block_id,
                        byte: r.start,
                    });
                    st.head = Some(TextPoint {
                        block_id,
                        byte: r.end,
                    });
                    st.dragging = false;
                    st.mouse_down_pos = None;
                    st.selected_text = text_s[r].to_string();
                } else if ev.click_count >= 3 {
                    st.scope = scope;
                    st.anchor = Some(TextPoint { block_id, byte: 0 });
                    st.head = Some(TextPoint {
                        block_id,
                        byte: text_s.len(),
                    });
                    st.dragging = false;
                    st.mouse_down_pos = None;
                    st.selected_text = text_s.to_string();
                } else if ev.modifiers.shift && st.anchor.is_some() && st.scope == scope {
                    st.head = Some(pt);
                    st.dragging = true;
                    st.mouse_down_pos = Some(ev.position);
                    st.rebuild_selected_text();
                } else {
                    st.scope = scope;
                    st.anchor = Some(pt);
                    st.head = Some(pt);
                    st.dragging = true;
                    st.mouse_down_pos = Some(ev.position);
                    st.selected_text.clear();
                    if !links_down.is_empty() {
                        if let Some(strict_ix) =
                            strict_byte_for_point(&tl, &text_s, bounds, ev.position)
                        {
                            if let Some((_, url)) =
                                links_down.iter().find(|(r, _)| r.contains(&strict_ix))
                            {
                                st.pending_link = Some(PendingLinkClick {
                                    block_id,
                                    down_pos: ev.position,
                                    url: url.clone(),
                                    on_link: on_link.clone(),
                                });
                            }
                        }
                    }
                }
                drop(st);
                cx.notify(current_view);
            });
        }

        // 6. Link hover cursor update (ONLY registered for blocks that actually contain links!)
        if !links.is_empty() {
            let hb = hitbox.clone();
            let tl = text_layout;
            let text_s = raw_text;
            let last_over_link = Cell::new(over_link);
            window.on_mouse_event(move |ev: &MouseMoveEvent, phase, window, _| {
                if phase != DispatchPhase::Bubble || !hb.is_hovered(window) {
                    return;
                }
                let now_over = strict_byte_for_point(&tl, &text_s, bounds, ev.position)
                    .is_some_and(|ix| links.iter().any(|(r, _)| r.contains(&ix)));
                if now_over != last_over_link.get() {
                    last_over_link.set(now_over);
                    window.refresh();
                }
            });
        }
    }
}
