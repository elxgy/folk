use crate::gui::theme::{spx as px, Theme, MONO_FONT, T_CAPTION};
use crate::gui::ui_kit::{SelectableText, SelectableTextCtx};
use gpui::{
    canvas, div, prelude::*, App, Hitbox, HitboxBehavior, ScrollHandle, SharedString, StyledText,
    Window,
};
use std::cell::RefCell;
use std::rc::Rc;

#[derive(gpui::IntoElement)]
pub(super) struct ToolOutput {
    pub(super) id: u64,
    pub(super) text: SharedString,
    pub(super) selection: SelectableTextCtx,
    pub(super) regions: Rc<RefCell<Vec<Hitbox>>>,
    pub(super) theme: Theme,
}

impl RenderOnce for ToolOutput {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let key = SharedString::from(format!("tool-output-{}", self.id));
        let state_key = SharedString::from(format!("tool-output-scroll-{}", self.id));
        let state = window.use_keyed_state(state_key, cx, |_, _| ScrollHandle::new());
        let scroll = state.read(cx).clone();
        let bubble_scroll = scroll.clone();
        let regions = self.regions;
        let t = self.theme;

        div()
            .relative()
            .ml(px(18.0))
            .rounded(px(t.r_chip))
            .bg(t.code_bg)
            .overflow_hidden()
            .child(
                div()
                    .id(key)
                    .max_h(px(240.0))
                    .overflow_y_scroll()
                    .track_scroll(&scroll)
                    .on_scroll(move |_, _, cx| {
                        if bubble_scroll.max_offset().y > gpui::px(0.0) {
                            cx.stop_propagation();
                        }
                    })
                    .child(
                        div()
                            .px(px(10.0))
                            .py(px(6.0))
                            .font_family(MONO_FONT)
                            .text_size(px(T_CAPTION))
                            .text_color(t.muted)
                            .child(SelectableText::new(
                                self.id,
                                self.text.clone(),
                                StyledText::new(self.text),
                                self.selection,
                            )),
                    ),
            )
            .child(
                canvas(
                    |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
                    move |_, hitbox, _, _| {
                        if scroll.max_offset().y > gpui::px(0.0) {
                            regions.borrow_mut().push(hitbox);
                        }
                    },
                )
                .absolute()
                .inset_0(),
            )
    }
}
