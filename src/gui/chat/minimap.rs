// Left-edge fisheye prompt timeline minimap (T3 Code & classic Folk):
// turn extraction, markdown cleanup, rail math, click-to-jump, prev/next turn chevrons,
// and floating hover preview card.
use crate::gui::render::messages::strip_final_prefix;
use crate::gui::root::FolkRoot;
use crate::gui::theme::{
    collapse_ws, icon, spx as px, truncate, with_alpha, Ico, Theme, T_CAPTION, T_MICRO,
};
use crate::gui::ui_kit::{popup_shadows, ScrollbarTarget};
use gpui::{div, prelude::*, AnyElement, Context, FontWeight, SharedString};

pub(crate) const MINIMAP_MIN_ITEMS: usize = 2;
const MINIMAP_MIN_MARK_SPACING: f32 = 8.0;
const MINIMAP_PERSISTENT_GUTTER: f32 = 30.0;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MinimapTurn {
    pub(crate) line_idx: usize,
    pub(crate) user_text: String,
    pub(crate) assistant_text: Option<String>,
}

fn strip_markdown_links(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'[' {
            if let Some(close_br) = s[i + 1..].find(']') {
                let after_br = i + 1 + close_br + 1;
                if bytes.get(after_br) == Some(&b'(') {
                    if let Some(close_par) = s[after_br + 1..].find(')') {
                        let label = &s[i + 1..i + 1 + close_br];
                        out.push_str(label);
                        i = after_br + 1 + close_par + 1;
                        continue;
                    }
                }
            }
        }
        let ch = s[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

pub(crate) fn clean_minimap_markdown(raw: &str) -> String {
    let mut parts: Vec<String> = Vec::new();
    let mut in_fence = false;
    for raw_line in raw.lines() {
        let mut line = raw_line.trim();
        if line.starts_with("```") {
            in_fence = !in_fence;
            continue;
        }
        if in_fence || line.is_empty() || line == "---" || line == "***" || line == "___" {
            continue;
        }
        let hashes = line.chars().take_while(|&c| c == '#').count();
        if (1..=6).contains(&hashes) && line[hashes..].starts_with(' ') {
            line = line[hashes + 1..].trim();
        }
        while let Some(rest) = line.strip_prefix('>') {
            line = rest.trim();
        }
        if let Some(rest) = line
            .strip_prefix("- ")
            .or_else(|| line.strip_prefix("* "))
            .or_else(|| line.strip_prefix("+ "))
        {
            line = rest.trim();
        } else {
            let digits = line.chars().take_while(|c| c.is_ascii_digit()).count();
            if digits > 0 && digits <= 3 {
                if let Some(rest) = line[digits..].strip_prefix(". ") {
                    line = rest.trim();
                }
            }
        }
        let no_links = strip_markdown_links(line);
        let cleaned = no_links
            .replace("**", "")
            .replace("__", "")
            .replace("~~", "")
            .replace('`', "");
        let collapsed = collapse_ws(&cleaned);
        if !collapsed.is_empty() {
            parts.push(collapsed);
        }
    }
    collapse_ws(&parts.join(" "))
}

pub(crate) fn derive_minimap_turns(lines: &[String]) -> Vec<MinimapTurn> {
    let mut turns = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        if let Some(rest) = lines[i].strip_prefix("You: ") {
            let body = if let Some((first_line, tail)) = rest.split_once('\n') {
                if first_line.starts_with('[')
                    && first_line.ends_with(']')
                    && (first_line.contains("[IMG ")
                        || first_line.contains("[FILE ")
                        || first_line.contains("[PDF ")
                        || first_line.contains("[DOC "))
                    && !tail.trim().is_empty()
                {
                    tail
                } else {
                    rest
                }
            } else {
                rest
            };
            let user_text = {
                let c = collapse_ws(body);
                if c.is_empty() {
                    "User message".to_string()
                } else {
                    c
                }
            };
            let mut assistant_text: Option<String> = None;
            let mut j = i + 1;
            while j < lines.len() && !lines[j].starts_with("You: ") {
                if let Some(final_body) = strip_final_prefix(&lines[j]) {
                    let cleaned = clean_minimap_markdown(final_body);
                    if !cleaned.is_empty() {
                        assistant_text = Some(cleaned);
                    }
                }
                j += 1;
            }
            turns.push(MinimapTurn {
                line_idx: i,
                user_text,
                assistant_text,
            });
            i = j;
        } else {
            i += 1;
        }
    }
    turns
}

pub(crate) fn minimap_mark_count(item_count: usize, rail_height: f32) -> usize {
    if item_count == 0 {
        return 0;
    }
    if rail_height <= 0.0 {
        return item_count;
    }
    let capacity = (rail_height / MINIMAP_MIN_MARK_SPACING).floor() as usize + 1;
    item_count.min(capacity.max(2))
}

pub(crate) fn minimap_mark_index(item_index: usize, item_count: usize, mark_count: usize) -> usize {
    if mark_count >= item_count || item_count <= 1 || mark_count <= 1 {
        return item_index.min(mark_count.saturating_sub(1));
    }
    ((item_index as f32 / (item_count - 1) as f32) * (mark_count - 1) as f32).round() as usize
}

pub(crate) fn minimap_turn_for_mark(mark_index: usize, item_count: usize, mark_count: usize) -> usize {
    if mark_count >= item_count || mark_count <= 1 || item_count <= 1 {
        return mark_index.min(item_count.saturating_sub(1));
    }
    ((mark_index as f32 / (mark_count - 1) as f32) * (item_count - 1) as f32).round() as usize
}

pub(crate) fn minimap_fisheye_width(distance: Option<usize>) -> f32 {
    match distance {
        Some(0) => 24.0,
        Some(1) => 16.0,
        Some(2) => 10.0,
        _ => 8.0,
    }
}

impl FolkRoot {
    /// Render the T3-style left-edge fisheye prompt minimap and floating hover preview card
    /// over the transcript container.
    pub(crate) fn render_timeline_minimap(
        &self,
        center_w: f32,
        lane_w: f32,
        pad_x: f32,
        turns: &[MinimapTurn],
        turn_item_ranges: &[(usize, usize)],
        t: Theme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let overlay_blocking = self.app.has_any_modal()
            || self.app.composer.model_menu_open
            || self.app.composer.loop_menu_open
            || self.app.picker.open
            || self.app.composer.stash_popup_open;
        if overlay_blocking || turns.len() < MINIMAP_MIN_ITEMS {
            return None;
        }

        let vp = self.scroll_transcript.bounds();
        let vp_h: f32 = vp.size.height.into();
        let vp_top: f32 = vp.top().into();
        let vp_bot: f32 = vp.bottom().into();
        let off_y: f32 = self.scroll_transcript.offset().y.into();
        let max_y: f32 = self.scroll_transcript.max_offset().y.into();
        let at_bottom = (-off_y) >= (max_y - 4.0).max(0.0);

        let mut in_view: Vec<bool> = Vec::with_capacity(turns.len());
        let mut current_idx: Option<usize> = None;
        for (ti, &(start_ix, end_ix)) in turn_item_ranges.iter().enumerate() {
            let b0 = self.scroll_transcript.bounds_for_item(start_ix);
            let b1 = self.scroll_transcript.bounds_for_item(end_ix);
            if let (Some(a), Some(b)) = (b0, b1) {
                let y0 = f32::from(a.top()) + off_y;
                let y1 = f32::from(b.bottom()) + off_y;
                let iv = y1 > vp_top + 8.0 && y0 < vp_bot - 8.0;
                in_view.push(iv);
                if current_idx.is_none() && y1 > vp_top + 24.0 {
                    current_idx = Some(ti);
                }
            } else {
                in_view.push(false);
            }
        }
        let current_idx = current_idx.or_else(|| turns.len().checked_sub(1));
        let prev_item_idx = current_idx
            .and_then(|c| c.checked_sub(1))
            .and_then(|p| turn_item_ranges.get(p).map(|(s, _)| *s));
        let next_item_idx = if at_bottom {
            None
        } else {
            current_idx.and_then(|c| turn_item_ranges.get(c + 1).map(|(s, _)| *s))
        };

        let content_w = (center_w - pad_x * 2.0).max(120.0).min(lane_w);
        let left_gutter = ((center_w - content_w) * 0.5).max(pad_x);
        let has_gutter = left_gutter >= MINIMAP_PERSISTENT_GUTTER;
        let rail_hovered = self.minimap_rail_hovered || self.minimap_hover.is_some();
        let visible = has_gutter || rail_hovered;

        let n = turns.len();
        let avail_rail_h = if vp_h > 180.0 { vp_h - 140.0 } else { 220.0 };
        let mark_count = minimap_mark_count(n, avail_rail_h);
        let mut mark_in_view = vec![false; mark_count];
        for (ti, &iv) in in_view.iter().enumerate() {
            if iv {
                let mi = minimap_mark_index(ti, n, mark_count);
                if let Some(slot) = mark_in_view.get_mut(mi) {
                    *slot = true;
                }
            }
        }

        let hovered_turn = self.minimap_hover.filter(|&i| i < n);
        let active_mark = hovered_turn.map(|ti| minimap_mark_index(ti, n, mark_count));

        let mut rail_col = div()
            .id("chat-minimap-rail")
            .w(px(34.0))
            .py(px(8.0))
            .pl(px(8.0))
            .flex()
            .flex_col()
            .items_start()
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                this.minimap_rail_hovered = *hovered;
                if !*hovered {
                    this.minimap_hover = None;
                }
                cx.notify();
            }));

        // Previous turn chevron (appears cleanly on rail hover)
        if let Some(prev_ix) = prev_item_idx {
            rail_col = rail_col.child(
                div()
                    .id("minimap-prev")
                    .w(px(22.0))
                    .h(px(22.0))
                    .mb(px(4.0))
                    .ml(px(-5.0))
                    .rounded(px(t.r_chip))
                    .cursor_pointer()
                    .opacity(if rail_hovered { 1.0 } else { 0.0 })
                    .hover(|s| s.bg(t.hover_side))
                    .flex()
                    .items_center()
                    .justify_center()
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.cancel_smooth_scroll(ScrollbarTarget::Transcript);
                            this.app.follow = false;
                            this.transcript_layout = None;
                            this.scroll_transcript.scroll_to_top_of_item(prev_ix);
                            cx.notify();
                        }),
                    )
                    .child(icon(Ico::ChevUp, 13.0, t.muted)),
            );
        }

        // Fisheye horizontal tick rail
        for mi in 0..mark_count {
            let ti = minimap_turn_for_mark(mi, n, mark_count);
            let target_item = turn_item_ranges
                .get(ti)
                .map(|(s, _)| *s)
                .unwrap_or(0);
            let dist = active_mark.map(|am| am.abs_diff(mi));
            let bar_w = minimap_fisheye_width(dist);
            let iv = mark_in_view[mi];
            let bar_col = if dist == Some(0) {
                t.ink
            } else if iv {
                with_alpha(t.ink, if t.is_light { 165 } else { 160 })
            } else {
                with_alpha(t.muted, if t.is_light { 90 } else { 78 })
            };

            rail_col = rail_col.child(
                div()
                    .id(SharedString::from(format!("mm-tick-{mi}")))
                    .w(px(28.0))
                    .h(px(8.0))
                    .cursor_pointer()
                    .opacity(if visible { 1.0 } else { 0.0 })
                    .flex()
                    .items_center()
                    .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                        if *hovered {
                            this.minimap_hover = Some(ti);
                        } else if this.minimap_hover == Some(ti) {
                            this.minimap_hover = None;
                        }
                        cx.notify();
                    }))
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.cancel_smooth_scroll(ScrollbarTarget::Transcript);
                            this.app.follow = false;
                            this.transcript_layout = None;
                            this.scroll_transcript.scroll_to_top_of_item(target_item);
                            cx.notify();
                        }),
                    )
                    .child(div().w(px(bar_w)).h(px(2.0)).rounded_full().bg(bar_col)),
            );
        }

        // Next turn chevron
        if let Some(next_ix) = next_item_idx {
            rail_col = rail_col.child(
                div()
                    .id("minimap-next")
                    .w(px(22.0))
                    .h(px(22.0))
                    .mt(px(4.0))
                    .ml(px(-5.0))
                    .rounded(px(t.r_chip))
                    .cursor_pointer()
                    .opacity(if rail_hovered { 1.0 } else { 0.0 })
                    .hover(|s| s.bg(t.hover_side))
                    .flex()
                    .items_center()
                    .justify_center()
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.cancel_smooth_scroll(ScrollbarTarget::Transcript);
                            this.app.follow = false;
                            this.transcript_layout = None;
                            this.scroll_transcript.scroll_to_top_of_item(next_ix);
                            cx.notify();
                        }),
                    )
                    .child(icon(Ico::ChevDown, 13.0, t.muted)),
            );
        }

        let mut overlay = div()
            .absolute()
            .left(px(2.0))
            .top_0()
            .bottom_0()
            .flex()
            .items_center()
            .child(rail_col);

        // Floating hover preview card beside the rail
        if let Some(hi) = hovered_turn {
            if let Some(turn) = turns.get(hi) {
                let card_w = 310.0_f32.min((center_w - 64.0).max(180.0));
                let mut card = div()
                    .ml(px(6.0))
                    .w(px(card_w))
                    .rounded(px(t.r_card))
                    .bg(t.raised)
                    .border_1()
                    .border_color(with_alpha(
                        t.input_border,
                        if t.is_light { 150 } else { 115 },
                    ))
                    .shadow(popup_shadows(t))
                    .px(px(14.0))
                    .py(px(11.0))
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        div()
                            .w_full()
                            .truncate()
                            .text_size(px(T_MICRO))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.ink)
                            .child(SharedString::from(turn.user_text.clone())),
                    );
                if let Some(ref reply) = turn.assistant_text {
                    card = card.child(
                        div()
                            .w_full()
                            .text_size(px(T_CAPTION))
                            .line_height(px(16.5))
                            .text_color(t.muted)
                            .child(SharedString::from(truncate(reply, 170))),
                    );
                }
                overlay = overlay.child(card);
            }
        }

        Some(overlay.into_any_element())
    }
}
