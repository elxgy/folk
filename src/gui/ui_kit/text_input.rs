// Production single-line & multiline GPUI TextInput entity:
// - True two-pass measured height via `request_measured_layout` (zero Shift+Enter flicker)
// - Full keyboard editing: word jump/delete, undo/redo, selection, Shift+Enter, Ctrl+Enter
// - Mouse click, double-click word select, triple-click line select, drag selection
// - Clipboard text AND image paste (GPUI ClipboardEntry::Image + empty-clipboard fallback signal)
use crate::gui::theme::{sc, spx, theme, ui_scale, MONO_FONT, UI_FONT};
use crate::gui::ui_kit::selectable_text::word_bounds;
use gpui::{
    actions, div, fill, point, prelude::*, px, relative, size, App, AvailableSpace, Bounds,
    ClipboardEntry, ClipboardItem, Context, CursorStyle, DispatchPhase, Element, ElementId,
    Entity, EntityInputHandler, ElementInputHandler, EventEmitter, FocusHandle, Focusable,
    GlobalElementId, Hsla, KeyBinding, LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, PaintQuad, Pixels, Point, ScrollDelta, ScrollEvent, SharedString, Size, Style,
    TextAlign, TextRun, UTF16Selection, UnderlineStyle, Window, WrappedLine,
};
use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;
use unicode_segmentation::UnicodeSegmentation;

actions!(
    folk_text_input,
    [
        Backspace,
        Delete,
        DeleteWordBack,
        Left,
        Right,
        Up,
        Down,
        WordLeft,
        WordRight,
        SelectLeft,
        SelectRight,
        SelectUp,
        SelectDown,
        SelectWordLeft,
        SelectWordRight,
        SelectAll,
        Home,
        End,
        SelectHome,
        SelectEnd,
        Paste,
        Cut,
        Copy,
        Undo,
        Redo,
        Enter,
        ShiftEnter,
        CtrlEnter,
        Escape,
        Tab,
    ]
);

pub(crate) fn register_text_input_keybindings(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("backspace", Backspace, Some("TextInput")),
        KeyBinding::new("delete", Delete, Some("TextInput")),
        KeyBinding::new("ctrl-backspace", DeleteWordBack, Some("TextInput")),
        KeyBinding::new("alt-backspace", DeleteWordBack, Some("TextInput")),
        KeyBinding::new("left", Left, Some("TextInput")),
        KeyBinding::new("right", Right, Some("TextInput")),
        KeyBinding::new("up", Up, Some("TextInput")),
        KeyBinding::new("down", Down, Some("TextInput")),
        KeyBinding::new("ctrl-left", WordLeft, Some("TextInput")),
        KeyBinding::new("ctrl-right", WordRight, Some("TextInput")),
        KeyBinding::new("shift-left", SelectLeft, Some("TextInput")),
        KeyBinding::new("shift-right", SelectRight, Some("TextInput")),
        KeyBinding::new("shift-up", SelectUp, Some("TextInput")),
        KeyBinding::new("shift-down", SelectDown, Some("TextInput")),
        KeyBinding::new("ctrl-shift-left", SelectWordLeft, Some("TextInput")),
        KeyBinding::new("ctrl-shift-right", SelectWordRight, Some("TextInput")),
        KeyBinding::new("ctrl-a", SelectAll, Some("TextInput")),
        KeyBinding::new("home", Home, Some("TextInput")),
        KeyBinding::new("end", End, Some("TextInput")),
        KeyBinding::new("shift-home", SelectHome, Some("TextInput")),
        KeyBinding::new("shift-end", SelectEnd, Some("TextInput")),
        KeyBinding::new("ctrl-v", Paste, Some("TextInput")),
        KeyBinding::new("ctrl-c", Copy, Some("TextInput")),
        KeyBinding::new("ctrl-x", Cut, Some("TextInput")),
        KeyBinding::new("ctrl-z", Undo, Some("TextInput")),
        KeyBinding::new("ctrl-shift-z", Redo, Some("TextInput")),
        KeyBinding::new("ctrl-y", Redo, Some("TextInput")),
        KeyBinding::new("enter", Enter, Some("TextInput")),
        KeyBinding::new("shift-enter", ShiftEnter, Some("TextInput")),
        KeyBinding::new("ctrl-enter", CtrlEnter, Some("TextInput")),
        KeyBinding::new("cmd-enter", CtrlEnter, Some("TextInput")),
        KeyBinding::new("escape", Escape, Some("TextInput")),
        KeyBinding::new("tab", Tab, Some("TextInput")),
    ]);
}

#[derive(Clone, Debug)]
pub(crate) enum TextInputEvent {
    Change(String),
    Submit,
    SubmitSecondary,
    Escape,
    Tab,
    Up,
    Down,
    PasteImage(Vec<u8>),
    PasteFallback,
}

struct ShapedPara {
    /// Byte offset of this paragraph inside `TextInput::content`.
    start_byte: usize,
    /// Byte length excluding trailing `\n`.
    len_bytes: usize,
    /// Top Y offset relative to text origin.
    y_offset: Pixels,
    /// Shaped wrapped line.
    line: WrappedLine,
}

#[derive(Clone, PartialEq)]
struct ShapeCacheKey {
    text: String,
    font_size_bits: u32,
    line_height_bits: u32,
    wrap_width_bits: Option<u32>,
    monospace: bool,
    marked: Option<Range<usize>>,
    color_bits: [u32; 4],
}

impl ShapeCacheKey {
    fn new(
        text: &str,
        font_size: Pixels,
        line_height: Pixels,
        wrap_width: Option<Pixels>,
        monospace: bool,
        marked: Option<Range<usize>>,
        color: Hsla,
    ) -> Self {
        Self {
            text: text.to_string(),
            font_size_bits: f32::from(font_size).to_bits(),
            line_height_bits: f32::from(line_height).to_bits(),
            wrap_width_bits: wrap_width.map(|w| f32::from(w).round().to_bits()),
            monospace,
            marked,
            color_bits: [
                color.h.to_bits(),
                color.s.to_bits(),
                color.l.to_bits(),
                color.a.to_bits(),
            ],
        }
    }
}

#[derive(Default)]
struct TextLayoutCache {
    key: Option<ShapeCacheKey>,
    paras: Vec<ShapedPara>,
    total_height: Pixels,
}

pub(crate) struct TextInput {
    focus_handle: FocusHandle,
    content: String,
    placeholder: SharedString,
    selected_range: Range<usize>,
    selection_reversed: bool,
    marked_range: Option<Range<usize>>,
    is_selecting: bool,
    multiline: bool,
    monospace: bool,
    masked: bool,
    font_size: f32,
    line_height_mult: f32,
    min_lines: usize,
    max_lines: usize,
    /// When true, Up/Down/Tab emit events to parent instead of moving cursor (e.g. popup open).
    intercept_nav: bool,
    /// When true, Enter emits Submit; Shift+Enter inserts newline (in multiline).
    enter_submits: bool,
    undo_stack: Vec<(String, Range<usize>)>,
    redo_stack: Vec<(String, Range<usize>)>,
    layout_cache: Rc<RefCell<TextLayoutCache>>,
    last_bounds: Option<Bounds<Pixels>>,
    last_line_height: Pixels,
    last_total_height: Pixels,
    scroll_x: Pixels,
    scroll_y: Pixels,
    follow_caret: bool,
}

impl EventEmitter<TextInputEvent> for TextInput {}

impl Focusable for TextInput {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl TextInput {
    pub(crate) fn single_line(placeholder: impl Into<SharedString>, cx: &mut Context<Self>) -> Self {
        Self {
            focus_handle: cx.focus_handle(),
            content: String::new(),
            placeholder: placeholder.into(),
            selected_range: 0..0,
            selection_reversed: false,
            marked_range: None,
            is_selecting: false,
            multiline: false,
            monospace: false,
            masked: false,
            font_size: 13.5,
            line_height_mult: 1.45,
            min_lines: 1,
            max_lines: 1,
            intercept_nav: false,
            enter_submits: true,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            layout_cache: Rc::new(RefCell::new(TextLayoutCache::default())),
            last_bounds: None,
            last_line_height: px(20.0),
            last_total_height: px(20.0),
            scroll_x: px(0.0),
            scroll_y: px(0.0),
            follow_caret: true,
        }
    }

    pub(crate) fn multi_line(
        placeholder: impl Into<SharedString>,
        min_lines: usize,
        max_lines: usize,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut s = Self::single_line(placeholder, cx);
        s.multiline = true;
        s.font_size = 14.5;
        s.min_lines = min_lines.max(1);
        s.max_lines = max_lines.max(s.min_lines);
        s
    }

    pub(crate) fn with_font_size(mut self, sz: f32) -> Self {
        self.font_size = sz;
        self
    }

    pub(crate) fn with_monospace(mut self, mono: bool) -> Self {
        self.monospace = mono;
        self
    }

    pub(crate) fn with_masked(mut self, masked: bool) -> Self {
        self.masked = masked;
        self
    }

    pub(crate) fn set_masked(&mut self, masked: bool, cx: &mut Context<Self>) {
        if self.masked != masked {
            self.masked = masked;
            cx.notify();
        }
    }

    pub(crate) fn with_enter_submits(mut self, submit: bool) -> Self {
        self.enter_submits = submit;
        self
    }

    pub(crate) fn set_intercept_nav(&mut self, intercept: bool) {
        self.intercept_nav = intercept;
    }

    pub(crate) fn set_placeholder(&mut self, placeholder: impl Into<SharedString>, cx: &mut Context<Self>) {
        let next = placeholder.into();
        if self.placeholder != next {
            self.placeholder = next;
            cx.notify();
        }
    }

    pub(crate) fn text(&self) -> &str {
        &self.content
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.content.is_empty()
    }

    pub(crate) fn scrollable_bounds(&self) -> Option<Bounds<Pixels>> {
        if !self.multiline {
            return None;
        }
        let b = self.last_bounds?;
        (self.last_total_height > b.size.height + px(0.5)).then_some(b)
    }

    pub(crate) fn set_text(&mut self, text: impl Into<String>, cx: &mut Context<Self>) {
        let next = text.into();
        if self.content == next {
            return;
        }
        self.content = next;
        let len = self.content.len();
        self.selected_range = len..len;
        self.selection_reversed = false;
        self.marked_range = None;
        self.undo_stack.clear();
        self.redo_stack.clear();
        self.scroll_x = px(0.0);
        self.scroll_y = px(0.0);
        self.follow_caret = !self.multiline;
        cx.notify();
    }

    pub(crate) fn set_text_and_select_all(&mut self, text: impl Into<String>, cx: &mut Context<Self>) {
        self.content = text.into();
        self.selected_range = 0..self.content.len();
        self.selection_reversed = false;
        self.marked_range = None;
        cx.notify();
    }

    pub(crate) fn clear(&mut self, cx: &mut Context<Self>) {
        self.set_text(String::new(), cx);
    }

    pub(crate) fn set_cursor_end(&mut self, cx: &mut Context<Self>) {
        let len = self.content.len();
        self.selected_range = len..len;
        self.selection_reversed = false;
        self.follow_caret = true;
        cx.notify();
    }

    pub(crate) fn focus(&self, window: &mut Window, cx: &mut App) {
        window.focus(&self.focus_handle, cx);
    }

    pub(crate) fn is_focused(&self, window: &Window) -> bool {
        self.focus_handle.is_focused(window)
    }

    fn push_undo(&mut self) {
        if self.undo_stack.len() >= 100 {
            self.undo_stack.remove(0);
        }
        self.undo_stack
            .push((self.content.clone(), self.selected_range.clone()));
        self.redo_stack.clear();
    }

    fn cursor_offset(&self) -> usize {
        if self.selection_reversed {
            self.selected_range.start
        } else {
            self.selected_range.end
        }
    }

    fn move_to(&mut self, offset: usize, window: &Window, cx: &mut Context<Self>) {
        let clamped = self.clamp_char_boundary(offset);
        self.selected_range = clamped..clamped;
        self.selection_reversed = false;
        self.follow_caret = true;
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify();
    }

    fn select_to(&mut self, offset: usize, window: &Window, cx: &mut Context<Self>) {
        let clamped = self.clamp_char_boundary(offset);
        if self.selection_reversed {
            self.selected_range.start = clamped;
        } else {
            self.selected_range.end = clamped;
        }
        if self.selected_range.end < self.selected_range.start {
            self.selection_reversed = !self.selection_reversed;
            self.selected_range = self.selected_range.end..self.selected_range.start;
        }
        self.follow_caret = true;
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify();
    }

    fn clamp_char_boundary(&self, mut offset: usize) -> usize {
        offset = offset.min(self.content.len());
        while offset > 0 && !self.content.is_char_boundary(offset) {
            offset -= 1;
        }
        offset
    }

    fn previous_boundary(&self, offset: usize) -> usize {
        self.content
            .grapheme_indices(true)
            .rev()
            .find_map(|(idx, _)| (idx < offset).then_some(idx))
            .unwrap_or(0)
    }

    fn next_boundary(&self, offset: usize) -> usize {
        self.content
            .grapheme_indices(true)
            .find_map(|(idx, _)| (idx > offset).then_some(idx))
            .unwrap_or(self.content.len())
    }

    fn previous_word_boundary(&self, offset: usize) -> usize {
        let slice = &self.content[..self.clamp_char_boundary(offset)];
        let trimmed = slice.trim_end_matches(|c: char| c.is_whitespace());
        if trimmed.is_empty() {
            return 0;
        }
        let last_is_word = trimmed
            .chars()
            .next_back()
            .map(|c| c.is_alphanumeric() || c == '_')
            .unwrap_or(false);
        let mut idx = trimmed.len();
        for (i, ch) in trimmed.char_indices().rev() {
            let is_w = ch.is_alphanumeric() || ch == '_';
            if is_w != last_is_word {
                break;
            }
            idx = i;
        }
        idx
    }

    fn next_word_boundary(&self, offset: usize) -> usize {
        let start = self.clamp_char_boundary(offset);
        let slice = &self.content[start..];
        let mut iter = slice.char_indices().peekable();
        while let Some(&(_, ch)) = iter.peek() {
            if !ch.is_whitespace() {
                break;
            }
            iter.next();
        }
        let Some(&(_, first)) = iter.peek() else {
            return self.content.len();
        };
        let first_word = first.is_alphanumeric() || first == '_';
        for (i, ch) in iter {
            let is_w = ch.is_alphanumeric() || ch == '_';
            if is_w != first_word {
                return start + i;
            }
        }
        self.content.len()
    }

    fn line_start(&self, offset: usize) -> usize {
        let o = self.clamp_char_boundary(offset);
        self.content[..o].rfind('\n').map(|i| i + 1).unwrap_or(0)
    }

    fn line_end(&self, offset: usize) -> usize {
        let o = self.clamp_char_boundary(offset);
        self.content[o..]
            .find('\n')
            .map(|i| o + i)
            .unwrap_or(self.content.len())
    }

    fn offset_from_utf16(&self, offset: usize) -> usize {
        let mut utf8 = 0;
        let mut utf16 = 0;
        for ch in self.content.chars() {
            if utf16 >= offset {
                break;
            }
            utf16 += ch.len_utf16();
            utf8 += ch.len_utf8();
        }
        utf8
    }

    fn offset_to_utf16(&self, offset: usize) -> usize {
        let mut utf16 = 0;
        let mut utf8 = 0;
        for ch in self.content.chars() {
            if utf8 >= offset {
                break;
            }
            utf8 += ch.len_utf8();
            utf16 += ch.len_utf16();
        }
        utf16
    }

    fn range_to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.offset_to_utf16(range.start)..self.offset_to_utf16(range.end)
    }

    fn range_from_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.offset_from_utf16(range.start)..self.offset_from_utf16(range.end)
    }

    fn position_for_byte_offset(&self, offset: usize) -> Point<Pixels> {
        let lh = self.last_line_height;
        let cache = self.layout_cache.borrow();
        for p in &cache.paras {
            if offset >= p.start_byte && offset <= p.start_byte + p.len_bytes {
                let local = offset - p.start_byte;
                let pos = p
                    .line
                    .position_for_index(local, lh)
                    .unwrap_or(point(px(0.0), px(0.0)));
                return point(pos.x, p.y_offset + pos.y);
            }
        }
        if let Some(last) = cache.paras.last() {
            let pos = last
                .line
                .position_for_index(last.len_bytes, lh)
                .unwrap_or(point(px(0.0), px(0.0)));
            return point(pos.x, last.y_offset + pos.y);
        }
        point(px(0.0), px(0.0))
    }

    fn byte_offset_for_mouse(&self, mouse: Point<Pixels>) -> usize {
        if self.content.is_empty() {
            return 0;
        }
        let Some(bounds) = self.last_bounds else {
            return self.content.len();
        };
        let local_x = mouse.x - bounds.left() + self.scroll_x;
        let local_y = mouse.y - bounds.top() + self.scroll_y;
        if local_y < px(0.0) {
            return 0;
        }
        let lh = self.last_line_height;
        let cache = self.layout_cache.borrow();
        for p in &cache.paras {
            let p_h = p.line.size(lh).height.max(lh);
            if local_y <= p.y_offset + p_h {
                // Clamp Y strictly inside `[0, p_h - 0.5)` so GPUI's WrappedLineLayout never
                // overflows `wrap_boundaries` and jumps back to `Err(0)`.
                let rel_y = (local_y - p.y_offset).clamp(px(0.0), (p_h - px(0.5)).max(px(0.0)));
                let pt = point(local_x.max(px(0.0)), rel_y);
                let idx = match p.line.closest_index_for_position(pt, lh) {
                    Ok(i) | Err(i) => i,
                };
                if self.masked {
                    let bullet_bytes = "•".len();
                    let char_ix = (idx / bullet_bytes).min(self.content.chars().count());
                    return self
                        .content
                        .char_indices()
                        .nth(char_ix)
                        .map(|(b, _)| b)
                        .unwrap_or(self.content.len());
                }
                return self.clamp_char_boundary(p.start_byte + idx.min(p.len_bytes));
            }
        }
        self.content.len()
    }

    // --- Action handlers ---
    fn left(&mut self, _: &Left, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.move_to(self.previous_boundary(self.cursor_offset()), window, cx);
        } else {
            self.move_to(self.selected_range.start, window, cx);
        }
    }

    fn right(&mut self, _: &Right, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.move_to(self.next_boundary(self.cursor_offset()), window, cx);
        } else {
            self.move_to(self.selected_range.end, window, cx);
        }
    }

    fn up(&mut self, _: &Up, window: &mut Window, cx: &mut Context<Self>) {
        if self.intercept_nav || !self.multiline {
            cx.emit(TextInputEvent::Up);
            return;
        }
        let pos = self.position_for_byte_offset(self.cursor_offset());
        if pos.y <= px(1.0) {
            self.move_to(0, window, cx);
            return;
        }
        if let Some(bounds) = self.last_bounds {
            let target = point(
                bounds.left() + pos.x - self.scroll_x,
                bounds.top() + pos.y - self.scroll_y - self.last_line_height * 0.5,
            );
            let idx = self.byte_offset_for_mouse(target);
            self.move_to(idx, window, cx);
        }
    }

    fn down(&mut self, _: &Down, window: &mut Window, cx: &mut Context<Self>) {
        if self.intercept_nav || !self.multiline {
            cx.emit(TextInputEvent::Down);
            return;
        }
        let pos = self.position_for_byte_offset(self.cursor_offset());
        if let Some(bounds) = self.last_bounds {
            let target = point(
                bounds.left() + pos.x - self.scroll_x,
                bounds.top() + pos.y - self.scroll_y + self.last_line_height * 1.3,
            );
            let idx = self.byte_offset_for_mouse(target);
            self.move_to(idx, window, cx);
        }
    }

    fn word_left(&mut self, _: &WordLeft, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.previous_word_boundary(self.cursor_offset()), window, cx);
    }

    fn word_right(&mut self, _: &WordRight, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.next_word_boundary(self.cursor_offset()), window, cx);
    }

    fn select_left(&mut self, _: &SelectLeft, window: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.previous_boundary(self.cursor_offset()), window, cx);
    }

    fn select_right(&mut self, _: &SelectRight, window: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.next_boundary(self.cursor_offset()), window, cx);
    }

    fn select_up(&mut self, _: &SelectUp, window: &mut Window, cx: &mut Context<Self>) {
        if !self.multiline {
            self.select_to(0, window, cx);
            return;
        }
        let pos = self.position_for_byte_offset(self.cursor_offset());
        if pos.y <= px(1.0) {
            self.select_to(0, window, cx);
            return;
        }
        if let Some(bounds) = self.last_bounds {
            let target = point(
                bounds.left() + pos.x - self.scroll_x,
                bounds.top() + pos.y - self.scroll_y - self.last_line_height * 0.5,
            );
            let idx = self.byte_offset_for_mouse(target);
            self.select_to(idx, window, cx);
        }
    }

    fn select_down(&mut self, _: &SelectDown, window: &mut Window, cx: &mut Context<Self>) {
        if !self.multiline {
            self.select_to(self.content.len(), window, cx);
            return;
        }
        let pos = self.position_for_byte_offset(self.cursor_offset());
        if let Some(bounds) = self.last_bounds {
            let target = point(
                bounds.left() + pos.x - self.scroll_x,
                bounds.top() + pos.y - self.scroll_y + self.last_line_height * 1.3,
            );
            let idx = self.byte_offset_for_mouse(target);
            self.select_to(idx, window, cx);
        }
    }

    fn select_word_left(&mut self, _: &SelectWordLeft, window: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.previous_word_boundary(self.cursor_offset()), window, cx);
    }

    fn select_word_right(&mut self, _: &SelectWordRight, window: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.next_word_boundary(self.cursor_offset()), window, cx);
    }

    fn select_all(&mut self, _: &SelectAll, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(0, window, cx);
        self.select_to(self.content.len(), window, cx);
    }

    fn home(&mut self, _: &Home, window: &mut Window, cx: &mut Context<Self>) {
        let target = if self.multiline {
            self.line_start(self.cursor_offset())
        } else {
            0
        };
        self.move_to(target, window, cx);
    }

    fn end(&mut self, _: &End, window: &mut Window, cx: &mut Context<Self>) {
        let target = if self.multiline {
            self.line_end(self.cursor_offset())
        } else {
            self.content.len()
        };
        self.move_to(target, window, cx);
    }

    fn select_home(&mut self, _: &SelectHome, window: &mut Window, cx: &mut Context<Self>) {
        let target = if self.multiline {
            self.line_start(self.cursor_offset())
        } else {
            0
        };
        self.select_to(target, window, cx);
    }

    fn select_end(&mut self, _: &SelectEnd, window: &mut Window, cx: &mut Context<Self>) {
        let target = if self.multiline {
            self.line_end(self.cursor_offset())
        } else {
            self.content.len()
        };
        self.select_to(target, window, cx);
    }

    fn backspace(&mut self, _: &Backspace, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            let prev = self.previous_boundary(self.cursor_offset());
            if prev == self.cursor_offset() {
                return;
            }
            self.select_to(prev, window, cx);
        }
        self.replace_text_in_range(None, "", window, cx);
    }

    fn delete(&mut self, _: &Delete, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            let next = self.next_boundary(self.cursor_offset());
            if next == self.cursor_offset() {
                return;
            }
            self.select_to(next, window, cx);
        }
        self.replace_text_in_range(None, "", window, cx);
    }

    fn delete_word_back(&mut self, _: &DeleteWordBack, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            let prev = self.previous_word_boundary(self.cursor_offset());
            if prev == self.cursor_offset() {
                return;
            }
            self.select_to(prev, window, cx);
        }
        self.replace_text_in_range(None, "", window, cx);
    }

    fn undo(&mut self, _: &Undo, window: &mut Window, cx: &mut Context<Self>) {
        let Some((prev_text, prev_sel)) = self.undo_stack.pop() else {
            return;
        };
        self.redo_stack
            .push((self.content.clone(), self.selected_range.clone()));
        self.content = prev_text;
        self.selected_range = prev_sel;
        self.selection_reversed = false;
        window.notify_text_input_changed(&self.focus_handle);
        cx.emit(TextInputEvent::Change(self.content.clone()));
        cx.notify();
    }

    fn redo(&mut self, _: &Redo, window: &mut Window, cx: &mut Context<Self>) {
        let Some((next_text, next_sel)) = self.redo_stack.pop() else {
            return;
        };
        self.undo_stack
            .push((self.content.clone(), self.selected_range.clone()));
        self.content = next_text;
        self.selected_range = next_sel;
        self.selection_reversed = false;
        window.notify_text_input_changed(&self.focus_handle);
        cx.emit(TextInputEvent::Change(self.content.clone()));
        cx.notify();
    }

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if !self.selected_range.is_empty() && !self.masked {
            cx.write_to_clipboard(ClipboardItem::new_string(
                self.content[self.selected_range.clone()].to_string(),
            ));
        }
    }

    fn cut(&mut self, _: &Cut, window: &mut Window, cx: &mut Context<Self>) {
        if !self.selected_range.is_empty() && !self.masked {
            cx.write_to_clipboard(ClipboardItem::new_string(
                self.content[self.selected_range.clone()].to_string(),
            ));
            self.replace_text_in_range(None, "", window, cx);
        }
    }

    fn paste(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(item) = cx.read_from_clipboard() {
            // Check for clipboard image first (screenshot paste!).
            for entry in item.entries() {
                if let ClipboardEntry::Image(img) = entry {
                    let bytes = img.bytes().to_vec();
                    if !bytes.is_empty() {
                        cx.emit(TextInputEvent::PasteImage(bytes));
                        return;
                    }
                }
            }
            if let Some(text) = item.text() {
                let cleaned = if self.multiline {
                    text.replace("\r\n", "\n")
                } else {
                    text.replace(['\r', '\n'], " ")
                };
                self.replace_text_in_range(None, &cleaned, window, cx);
                return;
            }
        }
        // Let parent try native Wayland/X11 `wl-paste`/`xclip` image fallback.
        cx.emit(TextInputEvent::PasteFallback);
    }

    fn enter(&mut self, _: &Enter, window: &mut Window, cx: &mut Context<Self>) {
        if self.enter_submits || !self.multiline {
            cx.emit(TextInputEvent::Submit);
        } else {
            self.replace_text_in_range(None, "\n", window, cx);
        }
    }

    fn shift_enter(&mut self, _: &ShiftEnter, window: &mut Window, cx: &mut Context<Self>) {
        if self.multiline {
            self.replace_text_in_range(None, "\n", window, cx);
        } else {
            cx.emit(TextInputEvent::Submit);
        }
    }

    fn ctrl_enter(&mut self, _: &CtrlEnter, _window: &mut Window, cx: &mut Context<Self>) {
        cx.emit(TextInputEvent::SubmitSecondary);
    }

    fn escape(&mut self, _: &Escape, _window: &mut Window, cx: &mut Context<Self>) {
        cx.emit(TextInputEvent::Escape);
    }

    fn tab(&mut self, _: &Tab, _window: &mut Window, cx: &mut Context<Self>) {
        cx.emit(TextInputEvent::Tab);
    }

    fn on_mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus_handle, cx);
        self.is_selecting = true;
        let idx = self.byte_offset_for_mouse(event.position);
        if event.click_count == 2 {
            let range = word_bounds(&self.content, idx);
            self.selected_range = range;
            self.selection_reversed = false;
            self.is_selecting = false;
            window.notify_text_selection_changed(&self.focus_handle);
            cx.notify();
            return;
        }
        if event.click_count >= 3 {
            let start = self.line_start(idx);
            let end = self.line_end(idx);
            self.selected_range = start..end;
            self.selection_reversed = false;
            self.is_selecting = false;
            window.notify_text_selection_changed(&self.focus_handle);
            cx.notify();
            return;
        }
        if event.modifiers.shift {
            self.select_to(idx, window, cx);
        } else {
            self.move_to(idx, window, cx);
        }
    }

    fn on_mouse_up(&mut self, _: &MouseUpEvent, _window: &mut Window, _: &mut Context<Self>) {
        self.is_selecting = false;
    }

    fn on_mouse_move(&mut self, event: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_selecting {
            let idx = self.byte_offset_for_mouse(event.position);
            self.select_to(idx, window, cx);
        }
    }

    fn on_scroll_wheel(&mut self, event: &ScrollEvent, _window: &mut Window, cx: &mut Context<Self>) {
        if !self.multiline {
            return;
        }
        let Some(bounds) = self.last_bounds else {
            return;
        };
        let max_scroll = (self.last_total_height - bounds.size.height).max(px(0.0));
        if max_scroll <= px(0.5) {
            return;
        }
        let dy = match event.delta {
            ScrollDelta::Lines(l) => -l.y * self.last_line_height * 1.5,
            ScrollDelta::Pixels(p) => -p.y,
        };
        let next = (self.scroll_y + dy).clamp(px(0.0), max_scroll);
        if (next - self.scroll_y).abs() > px(0.25) {
            self.scroll_y = next;
            self.follow_caret = false;
            cx.notify();
        }
    }
}

impl EntityInputHandler for TextInput {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        actual_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.range_from_utf16(&range_utf16);
        actual_range.replace(self.range_to_utf16(&range));
        Some(self.content[range].to_string())
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.range_to_utf16(&self.selected_range),
            reversed: self.selection_reversed,
        })
    }

    fn set_selected_text_range(
        &mut self,
        range_utf16: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.selected_range = self.range_from_utf16(&range_utf16);
        self.selection_reversed = false;
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify();
    }

    fn text_length_utf16(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> Option<usize> {
        Some(self.content.encode_utf16().count())
    }

    fn marked_text_range(&self, _window: &mut Window, _cx: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked_range.as_ref().map(|r| self.range_to_utf16(r))
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.marked_range = None;
        window.notify_text_input_changed(&self.focus_handle);
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let filtered = if self.multiline {
            new_text.replace("\r\n", "\n")
        } else {
            new_text.replace(['\r', '\n'], "")
        };
        let range = range_utf16
            .as_ref()
            .map(|r| self.range_from_utf16(r))
            .or(self.marked_range.clone())
            .unwrap_or(self.selected_range.clone());
        let start = self.clamp_char_boundary(range.start);
        let end = self.clamp_char_boundary(range.end);
        self.push_undo();
        self.content = format!(
            "{}{}{}",
            &self.content[..start],
            filtered,
            &self.content[end..]
        );
        let caret = start + filtered.len();
        self.selected_range = caret..caret;
        self.selection_reversed = false;
        self.marked_range = None;
        self.follow_caret = true;
        window.notify_text_input_changed(&self.focus_handle);
        cx.emit(TextInputEvent::Change(self.content.clone()));
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range_utf16
            .as_ref()
            .map(|r| self.range_from_utf16(r))
            .or(self.marked_range.clone())
            .unwrap_or(self.selected_range.clone());
        let start = self.clamp_char_boundary(range.start);
        let end = self.clamp_char_boundary(range.end);
        self.content = format!(
            "{}{}{}",
            &self.content[..start],
            new_text,
            &self.content[end..]
        );
        self.marked_range = if new_text.is_empty() {
            None
        } else {
            Some(start..start + new_text.len())
        };
        let ins_start_u16 = self.offset_to_utf16(start);
        let ins_len_u16 = new_text.encode_utf16().count();
        self.selected_range = new_selected_range_utf16
            .map(|sel| {
                self.range_from_utf16(
                    &(ins_start_u16 + sel.start.min(ins_len_u16)
                        ..ins_start_u16 + sel.end.min(ins_len_u16)),
                )
            })
            .unwrap_or(start + new_text.len()..start + new_text.len());
        self.selection_reversed = false;
        window.notify_text_input_changed(&self.focus_handle);
        cx.emit(TextInputEvent::Change(self.content.clone()));
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let range = self.range_from_utf16(&range_utf16);
        let p0 = self.position_for_byte_offset(range.start);
        let p1 = self.position_for_byte_offset(range.end);
        Some(Bounds::from_corners(
            point(
                bounds.left() + p0.x - self.scroll_x,
                bounds.top() + p0.y - self.scroll_y,
            ),
            point(
                bounds.left() + p1.x - self.scroll_x,
                bounds.top() + p1.y - self.scroll_y + self.last_line_height,
            ),
        ))
    }

    fn selection_bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Bounds<Pixels>> {
        self.bounds_for_range(range_utf16, bounds, window, cx)
            .into_iter()
            .collect()
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        let idx = self.byte_offset_for_mouse(point);
        Some(self.offset_to_utf16(idx))
    }
}

struct TextElement {
    input: Entity<TextInput>,
}

struct TextPrepaint {
    line_height: Pixels,
    total_height: Pixels,
    selections: Vec<PaintQuad>,
    cursor: Option<PaintQuad>,
    scroll_x: Pixels,
    scroll_y: Pixels,
}

fn shape_paragraphs(
    display_text: &str,
    font_size: Pixels,
    line_height: Pixels,
    font: gpui::Font,
    color: Hsla,
    marked: Option<Range<usize>>,
    wrap_width: Option<Pixels>,
    window: &mut Window,
) -> (Vec<ShapedPara>, Pixels) {
    let mut paras = Vec::new();
    let mut y = px(0.0);
    let mut start = 0usize;
    let raw_parts: Vec<&str> = display_text.split('\n').collect();
    for (i, part) in raw_parts.iter().enumerate() {
        let part_len = part.len();
        let part_end = start + part_len;
        let run = TextRun {
            len: part_len,
            font: font.clone(),
            color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let runs: Vec<TextRun> = if part_len == 0 {
            vec![TextRun {
                len: 1,
                ..run
            }]
        } else if let Some(ref m) = marked {
            if m.end > start && m.start < part_end {
                let ms = m.start.saturating_sub(start).min(part_len);
                let me = m.end.saturating_sub(start).min(part_len);
                vec![
                    TextRun { len: ms, ..run.clone() },
                    TextRun {
                        len: me.saturating_sub(ms),
                        underline: Some(UnderlineStyle {
                            color: Some(color),
                            thickness: px(1.0),
                            wavy: false,
                        }),
                        ..run.clone()
                    },
                    TextRun { len: part_len.saturating_sub(me), ..run },
                ]
                .into_iter()
                .filter(|r| r.len > 0)
                .collect()
            } else {
                vec![run]
            }
        } else {
            vec![run]
        };
        let shaped_text: SharedString = if part_len == 0 {
            SharedString::from(" ")
        } else {
            SharedString::from((*part).to_string())
        };
        let wrapped = window
            .text_system()
            .shape_text(shaped_text, font_size, &runs, wrap_width, None)
            .ok()
            .and_then(|mut v| v.pop());
        if let Some(line) = wrapped {
            let h = line.size(line_height).height.max(line_height);
            paras.push(ShapedPara {
                start_byte: start,
                len_bytes: part_len,
                y_offset: y,
                line,
            });
            y += h;
        } else {
            y += line_height;
        }
        start = part_end + usize::from(i + 1 < raw_parts.len());
    }
    (paras, y.max(line_height))
}

impl Element for TextElement {
    type RequestLayoutState = ();
    type PrepaintState = TextPrepaint;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let t = theme();
        let input = self.input.read(cx);
        let multiline = input.multiline;
        let monospace = input.monospace;
        let is_empty = input.content.is_empty();
        let font_size = spx(input.font_size);
        let line_height = px((sc(input.font_size) * input.line_height_mult).round());
        let min_h = line_height * input.min_lines as f32;
        let max_h = line_height * input.max_lines as f32;
        let text_for_measure = if is_empty {
            input.placeholder.to_string()
        } else if input.masked {
            "•".repeat(input.content.chars().count())
        } else {
            input.content.clone()
        };
        let marked = if is_empty {
            None
        } else {
            input.marked_range.clone()
        };
        let color = if is_empty { t.faint } else { t.ink };
        let layout_cache = input.layout_cache.clone();
        let mut style = Style::default();
        style.size.width = relative(1.0).into();
        if !multiline {
            style.size.height = line_height.into();
            return (window.request_layout(style, [], cx), ());
        }
        let font = window.text_style().font();
        let lid = window.request_measured_layout(
            style,
            move |known: Size<Option<Pixels>>, avail: Size<AvailableSpace>, window, _cx| {
                let width = known
                    .width
                    .or(match avail.width {
                        AvailableSpace::Definite(w) => Some(w),
                        _ => None,
                    })
                    .unwrap_or(px(400.0))
                    .max(px(60.0));
                let wrap_w = Some(width.max(px(40.0)));
                let key = ShapeCacheKey::new(
                    &text_for_measure,
                    font_size,
                    line_height,
                    wrap_w,
                    monospace,
                    marked.clone(),
                    color,
                );
                let mut cache = layout_cache.borrow_mut();
                if cache.key.as_ref() != Some(&key) {
                    let (paras, content_h) = shape_paragraphs(
                        &text_for_measure,
                        font_size,
                        line_height,
                        font.clone(),
                        color,
                        marked.clone(),
                        wrap_w,
                        window,
                    );
                    cache.key = Some(key);
                    cache.paras = paras;
                    cache.total_height = content_h;
                }
                size(width, cache.total_height.clamp(min_h, max_h))
            },
        );
        (lid, ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let t = theme();
        let scale = ui_scale();
        let input = self.input.read(cx);
        let is_empty = input.content.is_empty();
        let multiline = input.multiline;
        let monospace = input.monospace;
        let font_size = spx(input.font_size);
        let line_height = px((sc(input.font_size) * input.line_height_mult).round());
        let display_text = if is_empty {
            input.placeholder.to_string()
        } else if input.masked {
            "•".repeat(input.content.chars().count())
        } else {
            input.content.clone()
        };
        let color = if is_empty { t.faint } else { t.ink };
        let marked = if is_empty {
            None
        } else {
            input.marked_range.clone()
        };
        let font = window.text_style().font();
        let wrap_w = if multiline {
            Some(bounds.size.width.max(px(40.0)))
        } else {
            None
        };
        let key = ShapeCacheKey::new(
            &display_text,
            font_size,
            line_height,
            wrap_w,
            monospace,
            marked.clone(),
            color,
        );
        let layout_cache = input.layout_cache.clone();
        {
            let mut cache = layout_cache.borrow_mut();
            if cache.key.as_ref() != Some(&key) {
                let (paras, total_h) = shape_paragraphs(
                    &display_text,
                    font_size,
                    line_height,
                    font,
                    color,
                    marked,
                    wrap_w,
                    window,
                );
                cache.key = Some(key);
                cache.paras = paras;
                cache.total_height = total_h;
            }
        }
        let cache = layout_cache.borrow();
        let paras = &cache.paras;
        let total_h = cache.total_height;

        let pos_of = |offset: usize| -> Point<Pixels> {
            if is_empty {
                return point(px(0.0), px(0.0));
            }
            for p in paras {
                if offset >= p.start_byte && offset <= p.start_byte + p.len_bytes {
                    let local = offset - p.start_byte;
                    let pt = p
                        .line
                        .position_for_index(local, line_height)
                        .unwrap_or(point(px(0.0), px(0.0)));
                    return point(pt.x, p.y_offset + pt.y);
                }
            }
            point(px(0.0), px(0.0))
        };

        let caret_pt = pos_of(input.cursor_offset());
        let mut scroll_x = if multiline { px(0.0) } else { input.scroll_x };
        if !multiline {
            let vw = bounds.size.width;
            if caret_pt.x - scroll_x > vw - px(4.0) {
                scroll_x = (caret_pt.x - vw + px(12.0)).max(px(0.0));
            } else if caret_pt.x < scroll_x {
                scroll_x = (caret_pt.x - px(8.0)).max(px(0.0));
            }
        }
        let max_scroll_y = (total_h - bounds.size.height).max(px(0.0));
        let mut scroll_y = if multiline {
            input.scroll_y.clamp(px(0.0), max_scroll_y)
        } else {
            px(0.0)
        };
        if multiline && input.follow_caret {
            let vh = bounds.size.height;
            if caret_pt.y + line_height - scroll_y > vh {
                scroll_y = (caret_pt.y + line_height - vh).clamp(px(0.0), max_scroll_y);
            } else if caret_pt.y < scroll_y {
                scroll_y = caret_pt.y.clamp(px(0.0), max_scroll_y);
            }
        }

        let mut selections = Vec::new();
        let cursor = if input.selected_range.is_empty() {
            Some(fill(
                Bounds::new(
                    point(
                        bounds.left() + caret_pt.x - scroll_x,
                        bounds.top() + caret_pt.y - scroll_y + px(1.5 * scale),
                    ),
                    size(
                        px((1.75 * scale).max(1.5)),
                        (line_height - px(3.0 * scale)).max(px(10.0)),
                    ),
                ),
                t.link,
            ))
        } else if !is_empty {
            let sel = input.selected_range.clone();
            let to_display_offset = |raw_off: usize| -> usize {
                if input.masked {
                    let chars = input.content[..input.clamp_char_boundary(raw_off)]
                        .chars()
                        .count();
                    chars * "•".len()
                } else {
                    raw_off
                }
            };
            let sel_start = to_display_offset(sel.start);
            let sel_end = to_display_offset(sel.end);
            for p in paras {
                let p_end = p.start_byte + p.len_bytes;
                if sel_end <= p.start_byte || sel_start > p_end {
                    continue;
                }
                // Empty blank line inside a multi-line selection
                if p.len_bytes == 0 {
                    if sel_start <= p.start_byte && sel_end > p.start_byte {
                        let y0 = bounds.top() + p.y_offset - scroll_y;
                        selections.push(fill(
                            Bounds::from_corners(
                                point(bounds.left(), y0),
                                point((bounds.left() + px(6.0)).min(bounds.right()), y0 + line_height),
                            ),
                            t.select,
                        ));
                    }
                    continue;
                }
                let s0 = sel_start.saturating_sub(p.start_byte).min(p.len_bytes);
                let s1 = sel_end.saturating_sub(p.start_byte).min(p.len_bytes);
                let unwrapped = &p.line.unwrapped_layout;
                let wraps = p.line.wrap_boundaries();
                let n_rows = wraps.len() + 1;
                for row_ix in 0..n_rows {
                    let (r_start, r_start_x) = if row_ix == 0 {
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
                    let (r_end, r_end_x) = if row_ix < wraps.len() {
                        let b = wraps[row_ix];
                        unwrapped
                            .runs
                            .get(b.run_ix)
                            .and_then(|r| r.glyphs.get(b.glyph_ix))
                            .map(|g| (g.index, g.position.x))
                            .unwrap_or((p.len_bytes, unwrapped.width))
                    } else {
                        (p.len_bytes, unwrapped.width)
                    };
                    let seg_lo = s0.max(r_start);
                    let seg_hi = s1.min(r_end);
                    if seg_lo >= seg_hi {
                        continue;
                    }
                    let row_w = (r_end_x - r_start_x).max(px(0.0));
                    let x0_rel = if seg_lo <= r_start {
                        px(0.0)
                    } else {
                        (unwrapped.x_for_index(seg_lo) - r_start_x).clamp(px(0.0), row_w)
                    };
                    let mut x1_rel = if seg_hi >= r_end {
                        row_w
                    } else {
                        (unwrapped.x_for_index(seg_hi) - r_start_x).clamp(x0_rel, row_w)
                    };
                    if row_ix + 1 == n_rows && sel_end > p_end {
                        x1_rel += px(5.0);
                    }
                    let y0 = bounds.top() + p.y_offset + line_height * row_ix as f32 - scroll_y;
                    selections.push(fill(
                        Bounds::from_corners(
                            point(bounds.left() + x0_rel - scroll_x, y0),
                            point(bounds.left() + x1_rel - scroll_x, y0 + line_height),
                        ),
                        t.select,
                    ));
                }
            }
            None
        } else {
            None
        };

        TextPrepaint {
            line_height,
            total_height: total_h,
            selections,
            cursor,
            scroll_x,
            scroll_y,
        }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let (focus_handle, layout_cache) = {
            let r = self.input.read(cx);
            (r.focus_handle.clone(), r.layout_cache.clone())
        };
        window.handle_input(
            &focus_handle,
            ElementInputHandler::new(bounds, self.input.clone()),
            cx,
        );
        let scroll_x = prepaint.scroll_x;
        let scroll_y = prepaint.scroll_y;
        let line_height = prepaint.line_height;
        let total_height = prepaint.total_height;
        window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
            for sel in prepaint.selections.drain(..) {
                window.paint_quad(sel);
            }
            let cache = layout_cache.borrow();
            for p in &cache.paras {
                let origin = point(bounds.left() - scroll_x, bounds.top() + p.y_offset - scroll_y);
                let _ = p
                    .line
                    .paint(origin, line_height, TextAlign::Left, None, window, cx);
            }
            if focus_handle.is_focused(window) {
                if let Some(cursor) = prepaint.cursor.take() {
                    window.paint_quad(cursor);
                }
            }
        });

        self.input.update(cx, |input, _| {
            input.last_bounds = Some(bounds);
            input.last_line_height = line_height;
            input.last_total_height = total_height;
            input.scroll_x = scroll_x;
            input.scroll_y = scroll_y;
        });

        // Window-level drag tracking while actively selecting so dragging past the edges
        // of the TextInput continues extending selection smoothly and MouseUp anywhere ends drag.
        if self.input.read(cx).is_selecting {
            let input_move = self.input.clone();
            window.on_mouse_event(move |ev: &MouseMoveEvent, phase, window, cx| {
                if phase != DispatchPhase::Bubble {
                    return;
                }
                input_move.update(cx, |input, cx| {
                    if input.is_selecting {
                        let idx = input.byte_offset_for_mouse(ev.position);
                        input.select_to(idx, window, cx);
                    }
                });
            });
            let input_up = self.input.clone();
            window.on_mouse_event(move |ev: &MouseUpEvent, phase, _, cx| {
                if phase != DispatchPhase::Capture || ev.button != MouseButton::Left {
                    return;
                }
                input_up.update(cx, |input, _| {
                    input.is_selecting = false;
                });
            });
        }
    }
}

impl Render for TextInput {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let fam = if self.monospace { MONO_FONT } else { UI_FONT };
        div()
            .w_full()
            .flex()
            .items_center()
            .font_family(fam)
            .text_size(spx(self.font_size))
            .key_context("TextInput")
            .track_focus(&self.focus_handle)
            .cursor(CursorStyle::IBeam)
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::delete_word_back))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::up))
            .on_action(cx.listener(Self::down))
            .on_action(cx.listener(Self::word_left))
            .on_action(cx.listener(Self::word_right))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::select_up))
            .on_action(cx.listener(Self::select_down))
            .on_action(cx.listener(Self::select_word_left))
            .on_action(cx.listener(Self::select_word_right))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::home))
            .on_action(cx.listener(Self::end))
            .on_action(cx.listener(Self::select_home))
            .on_action(cx.listener(Self::select_end))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::undo))
            .on_action(cx.listener(Self::redo))
            .on_action(cx.listener(Self::enter))
            .on_action(cx.listener(Self::shift_enter))
            .on_action(cx.listener(Self::ctrl_enter))
            .on_action(cx.listener(Self::escape))
            .on_action(cx.listener(Self::tab))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .on_scroll(cx.listener(Self::on_scroll_wheel))
            .child(TextElement {
                input: cx.entity().clone(),
            })
    }
}
