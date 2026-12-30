// Scrollable chat transcript view with direct-child turn indexing, left-edge fisheye
// prompt minimap, slim T3 floating scrollbar, Ctrl+F Find-in-Thread navigation, and Scroll-to-end pill.
use crate::gui::chat::derive_minimap_turns;
use crate::gui::render::hash_str;
use crate::gui::root::FolkRoot;
use crate::gui::theme::{
    icon, spx as px, with_alpha, Ico, Theme, MONO_FONT, T_CAPTION, T_SMALL, UI_FONT,
};
use crate::gui::ui_kit::{folk_tooltip, icon_btn, popup_shadows, scroll_metrics, ScrollbarTarget};
use gpui::{div, prelude::*, AnyElement, Context, ScrollEvent, SharedString};

pub(crate) fn thread_find_matches(lines: &[String], query: &str) -> Vec<usize> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return Vec::new();
    }
    lines
        .iter()
        .enumerate()
        .filter_map(|(i, line)| {
            let text = [
                "You: ", "--- final ---\n", "Final: ", "$ ", "> ", "Tool: ",
                "thinking: ", "@thought ", "@tool ", "@step ", "@loop ", "@preamble ",
                "@turn ", "@summary ", "@note ", "@steer ", "@oracle ", "@subagent ",
                "@error ", "ERROR: ", "Error: ",
            ]
            .into_iter()
            .find_map(|prefix| line.strip_prefix(prefix))
            .unwrap_or(line);
            text.to_lowercase().contains(&q).then_some(i)
        })
        .collect()
}

impl FolkRoot {
    pub(crate) fn render_transcript(
        &mut self,
        _vw: f32,
        center_w: f32,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let find_open = self.app.thread_find.open;
        let find_matches = if find_open {
            thread_find_matches(&self.app.lines, &self.app.thread_find.query)
        } else {
            Vec::new()
        };
        let match_count = find_matches.len();
        let active_find_line = if match_count > 0 {
            let clamped = self.app.thread_find.idx % match_count;
            self.app.thread_find.idx = clamped;
            Some(find_matches[clamped])
        } else {
            self.app.thread_find.idx = 0;
            None
        };

        let lane_w = self.app.theme_ui.chat_max_w;
        let pad_x = if center_w < 640.0 { 16.0 } else { 38.0 };
        let compact = self.app.theme_ui.density_compact;
        // Reuse measured offscreen heights only while text wrapping and row order are stable.
        let layout = (
            px((center_w - 2.0 * pad_x).min(lane_w)),
            px(16.0),
            compact,
            self.app.cfg.session_dir.clone(),
        );
        let windowed = self.app.lines.len() > 64
            && !find_open && !self.app.scroll_to_bottom_now
            && self.text_selection.borrow().anchor.is_none()
            && self.transcript_layout.as_ref() == Some(&layout);
        self.transcript_layout = Some(layout);
        let (items, line_to_item) = self.render_transcript_items(active_find_line, windowed, t, cx);
        let item_count = items.len();
        let active_find_item = active_find_line.and_then(|target| {
            line_to_item
                .iter()
                .rev()
                .find_map(|(line, item)| (*line <= target).then_some(*item))
        });

        // Honor Find-in-Thread jump target OR auto-follow scroll-to-bottom
        if std::mem::take(&mut self.app.thread_find.scroll_to) {
            if let Some(target_item) = active_find_item {
                self.cancel_smooth_scroll(ScrollbarTarget::Transcript);
                self.app.follow = false;
                self.scroll_transcript.scroll_to_top_of_item(target_item);
            }
        } else if self.app.scroll_to_bottom_now || (self.app.follow && self.app.active_is_running())
        {
            self.cancel_smooth_scroll(ScrollbarTarget::Transcript);
            self.scroll_transcript.scroll_to_bottom();
            self.app.scroll_to_bottom_now = false;
        }

        // Derive & cache prompt minimap turns (only recomputed when `lines` actually changes)
        let total_bytes: usize = self.app.lines.iter().map(String::len).sum();
        let edge_hash = hash_str(
            self.app.lines.first().map(String::as_str).unwrap_or(""),
            self.app.lines.last().map(String::as_str).unwrap_or(""),
        );
        let sig = (self.app.lines.len(), total_bytes, edge_hash);
        if self.minimap_cache_sig != sig {
            self.minimap_cache_turns = derive_minimap_turns(&self.app.lines);
            self.minimap_cache_sig = sig;
        }
        let minimap_turns = self.minimap_cache_turns.clone();
        let mut turn_item_ranges: Vec<(usize, usize)> = Vec::with_capacity(minimap_turns.len());
        let item_for_line = |target| {
            let ix = line_to_item.partition_point(|(line, _)| *line < target);
            line_to_item.get(ix).map_or(item_count, |(_, item)| *item)
        };
        for (ti, turn) in minimap_turns.iter().enumerate() {
            let start_ix = item_for_line(turn.line_idx);
            let next_start = minimap_turns.get(ti + 1)
                .map_or(item_count, |next| item_for_line(next.line_idx));
            turn_item_ranges.push((start_ix, next_start.saturating_sub(1).max(start_ix)));
        }

        let mut container = div()
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .bg(t.bg)
            .font_family(UI_FONT)
            .flex()
            .flex_col();

        // Optional Ctrl+F Find-in-Thread bar with 1/N index and prev/next jump controls
        if find_open {
            let q_trimmed = self.app.thread_find.query.trim();
            let count_txt = if q_trimmed.is_empty() {
                String::new()
            } else if match_count == 0 {
                "0/0".to_string()
            } else {
                format!("{}/{}", self.app.thread_find.idx + 1, match_count)
            };
            container = container.child(
                div()
                    .w_full()
                    .px(px(pad_x))
                    .pb(px(6.0))
                    .flex()
                    .justify_center()
                    .child(
                        div()
                            .w_full()
                            .max_w(px(lane_w))
                            .h(px(34.0))
                            .px(px(10.0))
                            .rounded(px(t.r_card))
                            .bg(t.raised)
                            .border_1()
                            .border_color(with_alpha(
                                t.input_border,
                                if t.is_light { 155 } else { 120 },
                            ))
                            .shadow(popup_shadows(t))
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(icon(Ico::Search, 14.0, t.muted))
                            .child(div().flex_1().min_w_0().child(self.thread_find_input.clone()))
                            .when(!count_txt.is_empty(), |d| {
                                d.child(
                                    div()
                                        .font_family(MONO_FONT)
                                        .text_size(px(T_CAPTION))
                                        .text_color(if match_count == 0 { t.red } else { t.muted })
                                        .child(SharedString::from(count_txt)),
                                )
                            })
                            .child(
                                icon_btn("tf-prev", Ico::ChevUp, 22.0, 12.0, false, false, t)
                                    .tooltip(folk_tooltip("Previous match (Shift+Enter)"))
                                    .on_mouse_down(
                                        gpui::MouseButton::Left,
                                        cx.listener(move |this, _, _, cx| {
                                            if match_count > 0 {
                                                this.app.thread_find.idx =
                                                    if this.app.thread_find.idx == 0 {
                                                        match_count - 1
                                                    } else {
                                                        this.app.thread_find.idx - 1
                                                    };
                                                this.app.thread_find.scroll_to = true;
                                                cx.notify();
                                            }
                                        }),
                                    ),
                            )
                            .child(
                                icon_btn("tf-next", Ico::ChevDown, 22.0, 12.0, false, false, t)
                                    .tooltip(folk_tooltip("Next match (Enter)"))
                                    .on_mouse_down(
                                        gpui::MouseButton::Left,
                                        cx.listener(move |this, _, _, cx| {
                                            if match_count > 0 {
                                                this.app.thread_find.idx =
                                                    (this.app.thread_find.idx + 1) % match_count;
                                                this.app.thread_find.scroll_to = true;
                                                cx.notify();
                                            }
                                        }),
                                    ),
                            )
                            .child(
                                icon_btn("tf-close", Ico::X, 22.0, 13.0, false, false, t)
                                    .tooltip(folk_tooltip("Close find (Esc)"))
                                    .on_mouse_down(
                                        gpui::MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            this.app.thread_find.open = false;
                                            this.app.thread_find.query.clear();
                                            cx.notify();
                                        }),
                                    ),
                            ),
                    ),
            );
        }

        // Scrollable lane where each item is a direct child so ScrollHandle tracks exact item bounds
        let mut scroller = div()
            .id("chat-transcript-scroll")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll_transcript)
            .px(px(pad_x))
            .pt(px(if compact { 6.0 } else { 12.0 }))
            .pb(px(if compact { 12.0 } else { 20.0 }))
            .flex()
            .flex_col()
            .items_center()
            .on_scroll(cx.listener(|this, ev: &ScrollEvent, _, cx| {
                let dy: f32 = ev.delta.pixel_delta(gpui::px(20.0)).y.into();
                if dy > 0.5 {
                    this.app.follow = false;
                } else if let Some(m) = scroll_metrics(&this.scroll_transcript) {
                    if m.cur_y >= m.max_y - 12.0 {
                        this.app.follow = true;
                    }
                }
                cx.notify();
            }));

        for (index, el) in items.into_iter().enumerate() {
            scroller = scroller.child(
                div()
                    .relative()
                    .w_full()
                    .max_w(px(lane_w))
                    .flex_shrink_0()
                    .when(active_find_item == Some(index), |item| {
                        item.child(
                            div()
                                .absolute()
                                .left(px(-8.0))
                                .top(px(4.0))
                                .bottom(px(4.0))
                                .w(px(2.0))
                                .rounded(px(1.0))
                                .bg(t.find_active),
                        )
                    })
                    .child(el),
            );
        }

        let scroll_state = scroll_metrics(&self.scroll_transcript);
        let show_jump_bottom = !self.app.has_any_modal()
            && scroll_state
                .as_ref()
                .is_some_and(|m| m.max_y > 8.0 && m.cur_y < m.max_y - 24.0);

        let mut scroll_wrap = div()
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .child(scroller);

        // Left-edge fisheye prompt minimap
        if let Some(mm) = self.render_timeline_minimap(
            center_w,
            lane_w,
            pad_x,
            &minimap_turns,
            &turn_item_ranges,
            t,
            cx,
        ) {
            scroll_wrap = scroll_wrap.child(mm);
        }

        // Slim T3 floating pill scrollbar
        if let Some(sb) = self.render_vscrollbar(ScrollbarTarget::Transcript, t, cx) {
            scroll_wrap = scroll_wrap.child(sb);
        }

        // Floating "Scroll to end" pill when scrolled up
        if show_jump_bottom {
            scroll_wrap = scroll_wrap.child(
                div()
                    .absolute()
                    .bottom(px(10.0))
                    .left_0()
                    .right_0()
                    .flex()
                    .justify_center()
                    .child(
                        div()
                            .id("chat-scroll-to-end")
                            .h(px(32.0))
                            .px(px(14.0))
                            .rounded(px(t.r_card))
                            .bg(t.raised)
                            .border_1()
                            .border_color(with_alpha(
                                t.input_border,
                                if t.is_light { 155 } else { 120 },
                            ))
                            .shadow(popup_shadows(t))
                            .cursor_pointer()
                            .hover(|s| s.bg(t.hover_side))
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.cancel_smooth_scroll(ScrollbarTarget::Transcript);
                                    this.app.follow = true;
                                    this.app.scroll_to_bottom_now = true;
                                    this.scroll_transcript.scroll_to_bottom();
                                    cx.notify();
                                }),
                            )
                            .child(icon(Ico::ChevDown, 14.0, t.soft))
                            .child(
                                div()
                                    .text_size(px(T_SMALL))
                                    .text_color(t.soft)
                                    .child("Scroll to end"),
                            ),
                    ),
            );
        }

        container.child(scroll_wrap).into_any_element()
    }
}
