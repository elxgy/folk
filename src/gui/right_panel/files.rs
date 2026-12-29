// Right panel Files tab: filtered workspace file browser opening the native File Viewer.
use crate::gui::root::FolkRoot;
use crate::gui::theme::{icon, Ico, Theme, MONO_FONT, T_CAPTION, T_MICRO};
use gpui::{div, prelude::*, px, AnyElement, Context, SharedString};
use std::path::Path;

impl FolkRoot {
    pub(crate) fn render_rp_files(&mut self, t: Theme, cx: &mut Context<Self>) -> AnyElement {
        self.app.ensure_file_index();
        let filter = self.app.rp.files_filter.trim().to_lowercase();
        let has_filter = !filter.is_empty();
        let active_rel = self.app.open_file.as_ref().map(|fv| fv.rel.clone());

        let matches: Vec<String> = self
            .app
            .rp
            .file_index
            .iter()
            .filter(|rel| filter.is_empty() || rel.to_lowercase().contains(&filter))
            .take(180)
            .cloned()
            .collect();

        let search = div()
            .h(px(30.0))
            .px(px(8.0))
            .rounded(px(t.r_ctrl))
            .bg(t.bg)
            .flex()
            .items_center()
            .gap(px(6.0))
            .child(icon(Ico::Search, 13.0, t.faint))
            .child(div().flex_1().min_w_0().child(self.rp_files_filter.clone()))
            .when(has_filter, |d| {
                d.child(
                    div()
                        .id("rp-files-clear")
                        .size(px(18.0))
                        .rounded(px(t.r_chip))
                        .cursor_pointer()
                        .hover(|s| s.bg(t.hover_side))
                        .flex()
                        .items_center()
                        .justify_center()
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.app.rp.files_filter.clear();
                                cx.notify();
                            }),
                        )
                        .child(icon(Ico::X, 11.0, t.muted)),
                )
            });

        let mut list = div().flex().flex_col().gap(px(1.0));
        if matches.is_empty() {
            list = list.child(
                div()
                    .py(px(16.0))
                    .flex()
                    .justify_center()
                    .text_size(px(T_CAPTION))
                    .text_color(t.faint)
                    .child("No matching files"),
            );
        } else {
            for (i, rel) in matches.into_iter().enumerate() {
                let is_open = active_rel.as_deref() == Some(rel.as_str());
                let p = Path::new(&rel);
                let fname = p
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| rel.clone());
                let dir = p
                    .parent()
                    .map(|d| d.display().to_string())
                    .filter(|s| !s.is_empty());
                let rel_open = rel.clone();

                list = list.child(
                    div()
                        .id(SharedString::from(format!("rp-file-{i}")))
                        .h(px(27.0))
                        .px(px(7.0))
                        .rounded(px(t.r_chip))
                        .cursor_pointer()
                        .bg(if is_open { t.sel_side } else { gpui::transparent_black() })
                        .hover(|s| s.bg(if is_open { t.sel_side } else { t.hover_side }))
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                let full = this.app.cfg.workdir.join(&rel_open);
                                this.app.open_file_view(&full, &rel_open);
                                cx.notify();
                            }),
                        )
                        .child(icon(Ico::FileText, 12.5, if is_open { t.link_prose } else { t.faint }))
                        .child(
                            div()
                                .text_size(px(T_MICRO))
                                .text_color(if is_open { t.ink } else { t.soft })
                                .flex_shrink_0()
                                .child(SharedString::from(fname)),
                        )
                        .when_some(dir, |d, dp| {
                            d.child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .font_family(MONO_FONT)
                                    .text_size(px(10.5))
                                    .text_color(t.faint)
                                    .child(SharedString::from(dp)),
                            )
                        }),
                );
            }
        }

        div()
            .w_full()
            .px(px(12.0))
            .pb(px(16.0))
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(search)
            .child(list)
            .into_any_element()
    }
}
