// Scrollable chat transcript view and floating Ctrl+F Find-in-Thread bar.
use crate::gui::root::FolkRoot;
use crate::gui::theme::{icon, Ico, Theme, T_CAPTION, UI_FONT};
use crate::gui::ui_kit::popup_shadows;
use gpui::{div, prelude::*, px, AnyElement, Context, SharedString};

impl FolkRoot {
    pub(crate) fn render_transcript(
        &mut self,
        vw: f32,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.app.scroll_to_bottom_now {
            self.scroll_transcript.scroll_to_bottom();
            self.app.scroll_to_bottom_now = false;
        }
        let lane_w = self.app.theme_ui.chat_max_w;
        let pad_x = if vw < 640.0 { 14.0 } else { 28.0 };
        let items = self.render_transcript_items(t, cx);

        let mut container = div()
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .bg(t.bg)
            .font_family(UI_FONT)
            .flex()
            .flex_col();

        // Optional Ctrl+F Find-in-Thread bar
        if self.app.thread_find.open {
            let q = self.app.thread_find.query.trim().to_lowercase();
            let matches = if q.is_empty() {
                0
            } else {
                self.app
                    .lines
                    .iter()
                    .filter(|l| l.to_lowercase().contains(&q))
                    .count()
            };
            let count_txt = if q.is_empty() {
                String::new()
            } else if matches == 0 {
                "No matches".to_string()
            } else {
                format!("{} matches", matches)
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
                            .shadow(popup_shadows(t))
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(icon(Ico::Search, 14.0, t.muted))
                            .child(div().flex_1().min_w_0().child(self.thread_find_input.clone()))
                            .when(!count_txt.is_empty(), |d| {
                                d.child(
                                    div()
                                        .text_size(px(T_CAPTION))
                                        .text_color(if matches == 0 { t.red } else { t.muted })
                                        .child(SharedString::from(count_txt)),
                                )
                            })
                            .child(
                                div()
                                    .id("tf-close")
                                    .size(px(22.0))
                                    .rounded(px(t.r_chip))
                                    .cursor_pointer()
                                    .hover(|s| s.bg(t.hover_side))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .on_mouse_down(
                                        gpui::MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            this.app.thread_find.open = false;
                                            this.app.thread_find.query.clear();
                                            cx.notify();
                                        }),
                                    )
                                    .child(icon(Ico::X, 13.0, t.muted)),
                            ),
                    ),
            );
        }

        container = container.child(
            div()
                .id("chat-transcript-scroll")
                .flex_1()
                .min_h_0()
                .w_full()
                .overflow_y_scroll()
                .track_scroll(&self.scroll_transcript)
                .px(px(pad_x))
                .pt(px(8.0))
                .pb(px(18.0))
                .flex()
                .flex_col()
                .items_center()
                .child(
                    div()
                        .w_full()
                        .max_w(px(lane_w))
                        .flex()
                        .flex_col()
                        .children(items),
                ),
        );

        container.into_any_element()
    }
}
