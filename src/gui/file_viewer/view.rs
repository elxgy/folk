// Native GPUI File & Git-Diff Viewer: borderless breadcrumb header + hover Copy Path,
// Code/Diff segmented switch, Wrap toggle, Ctrl+F Find bar, and syntax-highlighted viewport.
use crate::gui::file_viewer::{build_display_lines_mode, file_lang, search_match_rows};
use crate::gui::render::styled_segments;
use crate::gui::root::FolkRoot;
use crate::gui::theme::{
    fmt_size, icon, with_alpha, Ico, Theme, MONO_FONT, T_CAPTION, T_MICRO, T_MONO, T_SMALL,
    UI_FONT,
};
use crate::gui::ui_kit::{btn_compact, icon_btn};
use gpui::{div, prelude::*, px, AnyElement, ClipboardItem, Context, FontWeight, SharedString};

impl FolkRoot {
    pub(crate) fn render_file_viewer(&mut self, t: Theme, cx: &mut Context<Self>) -> AnyElement {
        let Some(fv) = self.app.open_file.as_mut() else {
            return div().into_any_element();
        };
        let rel = fv.rel.clone();
        let full_path = fv.path.display().to_string();
        let is_diff = fv.is_diff;
        let has_diff = fv.diff_text.is_some();
        let is_virtual = fv.is_virtual_patch;
        let wrap = fv.wrap;
        let search_open = fv.search_open;
        let error = fv.error.clone();
        let bytes = fv.bytes;
        let line_count = fv.lines;
        let diff_counts = fv.diff_counts;
        let sel_range = fv.sel_range();
        let lang = file_lang(&fv.path);

        // Compute/cache display lines
        let bucket: u32 = if wrap { 100 } else { 0 };
        let need_rebuild = fv
            .wrapped_cache
            .as_ref()
            .map(|(b, w, d, _, _, _)| *b != bucket || *w != wrap || *d != is_diff)
            .unwrap_or(true);
        if need_rebuild {
            let src = if is_diff {
                fv.diff_text.as_deref().unwrap_or("")
            } else {
                &fv.text
            };
            let built = build_display_lines_mode(src, lang, wrap, 108, is_diff);
            let max_no = built.iter().filter_map(|l| l.line_no).max().unwrap_or(1);
            fv.wrapped_cache = Some((bucket, wrap, is_diff, built, 108, max_no));
            fv.search_cache = None;
        }
        let dlines = fv
            .wrapped_cache
            .as_ref()
            .map(|(_, _, _, l, _, _)| l.clone())
            .unwrap_or_default();

        // Compute search matches
        let q = fv.search_query.clone();
        let match_rows = if search_open && !q.trim().is_empty() {
            search_match_rows(&dlines, &q)
        } else {
            Vec::new()
        };
        let match_count = match_rows.len();
        let cur_match_row = if match_count > 0 {
            let idx = fv.search_idx.min(match_count - 1);
            Some(match_rows[idx])
        } else {
            None
        };
        let cur_idx_disp = if match_count > 0 {
            fv.search_idx.min(match_count - 1) + 1
        } else {
            0
        };

        // Header bar (borderless 44px)
        let copy_path_val = full_path.clone();
        let mut hdr = div()
            .w_full()
            .h(px(44.0))
            .flex_shrink_0()
            .px(px(14.0))
            .bg(t.bg)
            .border_b_1()
            .border_color(with_alpha(t.hair, 120))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(10.0))
            .child(
                div()
                    .group("fv-crumb-grp")
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        icon_btn("fv-back", Ico::ChevLeft, 26.0, 15.0, false, false, t)
                            .on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.app.open_file = None;
                                    cx.notify();
                                }),
                            ),
                    )
                    .child(icon(
                        if is_diff { Ico::FileDiff } else { Ico::FileText },
                        14.0,
                        t.link_prose,
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_family(MONO_FONT)
                            .text_size(px(T_MICRO))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.ink)
                            .child(SharedString::from(rel.clone())),
                    )
                    .child(
                        div()
                            .id("fv-copy-path")
                            .size(px(22.0))
                            .rounded(px(t.r_chip))
                            .cursor_pointer()
                            .opacity(0.0)
                            .group_hover("fv-crumb-grp", |s| s.opacity(1.0))
                            .hover(|s| s.bg(t.hover_side))
                            .flex()
                            .items_center()
                            .justify_center()
                            .on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(
                                        copy_path_val.clone(),
                                    ));
                                    this.app.toast("Path copied", false);
                                    cx.notify();
                                }),
                            )
                            .child(icon(Ico::Copy, 12.0, t.muted)),
                    ),
            );

        // Right controls: Code | Diff switch, diff stats, Send selection, Wrap, Find, Close
        let mut right = div().flex_shrink_0().flex().items_center().gap(px(6.0));

        if let Some((a, d)) = diff_counts {
            right = right.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .child(
                        div()
                            .font_family(MONO_FONT)
                            .text_size(px(T_CAPTION))
                            .text_color(t.ok)
                            .child(SharedString::from(format!("+{a}"))),
                    )
                    .child(
                        div()
                            .font_family(MONO_FONT)
                            .text_size(px(T_CAPTION))
                            .text_color(t.red)
                            .child(SharedString::from(format!("-{d}"))),
                    ),
            );
        } else if !is_virtual && error.is_none() {
            right = right.child(
                div()
                    .text_size(px(T_CAPTION))
                    .text_color(t.faint)
                    .child(SharedString::from(format!(
                        "{line_count} lines · {}",
                        fmt_size(bytes)
                    ))),
            );
        }

        if has_diff && !is_virtual {
            right = right.child(
                div()
                    .h(px(26.0))
                    .p(px(2.0))
                    .rounded(px(t.r_ctrl))
                    .bg(t.raised)
                    .flex()
                    .items_center()
                    .gap(px(2.0))
                    .child(
                        div()
                            .id("fv-mode-code")
                            .h_full()
                            .px(px(8.0))
                            .rounded(px(t.r_chip))
                            .cursor_pointer()
                            .bg(if !is_diff { t.bg } else { gpui::transparent_black() })
                            .flex()
                            .items_center()
                            .on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    if let Some(f) = this.app.open_file.as_mut() {
                                        f.is_diff = false;
                                        f.wrapped_cache = None;
                                    }
                                    cx.notify();
                                }),
                            )
                            .child(
                                div()
                                    .text_size(px(T_CAPTION))
                                    .text_color(if !is_diff { t.ink } else { t.muted })
                                    .child("Code"),
                            ),
                    )
                    .child(
                        div()
                            .id("fv-mode-diff")
                            .h_full()
                            .px(px(8.0))
                            .rounded(px(t.r_chip))
                            .cursor_pointer()
                            .bg(if is_diff { t.bg } else { gpui::transparent_black() })
                            .flex()
                            .items_center()
                            .on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    if let Some(f) = this.app.open_file.as_mut() {
                                        f.is_diff = true;
                                        f.wrapped_cache = None;
                                    }
                                    cx.notify();
                                }),
                            )
                            .child(
                                div()
                                    .text_size(px(T_CAPTION))
                                    .text_color(if is_diff { t.ink } else { t.muted })
                                    .child("Diff"),
                            ),
                    ),
            );
        }

        if let Some((a, b)) = sel_range {
            let rel_ref = rel.clone();
            right = right.child(
                btn_compact(
                    "fv-send-sel",
                    if a == b {
                        format!("Ask L{a}")
                    } else {
                        format!("Ask L{a}-{b}")
                    },
                    Some(Ico::Reply),
                    true,
                    t,
                )
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        let tag = if a == b {
                            format!("@{rel_ref}:{a} ")
                        } else {
                            format!("@{rel_ref}:{a}-{b} ")
                        };
                        this.app.composer.input.push_str(&tag);
                        this.app.composer.cursor_end = true;
                        this.app.composer.want_focus = true;
                        this.app.open_file = None;
                        cx.notify();
                    }),
                ),
            );
        }

        right = right
            .child(
                icon_btn("fv-wrap", Ico::Wrap, 26.0, 14.0, wrap, false, t).on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        if let Some(f) = this.app.open_file.as_mut() {
                            f.wrap = !f.wrap;
                            f.wrapped_cache = None;
                        }
                        cx.notify();
                    }),
                ),
            )
            .child(
                icon_btn("fv-find", Ico::Search, 26.0, 14.0, search_open, false, t).on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        if let Some(f) = this.app.open_file.as_mut() {
                            f.search_open = !f.search_open;
                            if !f.search_open {
                                f.search_query.clear();
                            }
                        }
                        cx.notify();
                    }),
                ),
            )
            .child(
                icon_btn("fv-close", Ico::X, 26.0, 14.0, false, false, t).on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.app.open_file = None;
                        cx.notify();
                    }),
                ),
            );

        hdr = hdr.child(right);

        let mut page = div()
            .flex_1()
            .min_h_0()
            .w_full()
            .bg(t.bg)
            .font_family(UI_FONT)
            .flex()
            .flex_col()
            .child(hdr);

        // Optional Find bar
        if search_open {
            page = page.child(
                div()
                    .px(px(16.0))
                    .py(px(6.0))
                    .bg(t.bg)
                    .border_b_1()
                    .border_color(with_alpha(t.hair, 100))
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(icon(Ico::Search, 13.0, t.muted))
                    .child(div().flex_1().max_w(px(320.0)).child(self.file_search_input.clone()))
                    .child(
                        div()
                            .font_family(MONO_FONT)
                            .text_size(px(T_CAPTION))
                            .text_color(if !q.is_empty() && match_count == 0 {
                                t.red
                            } else {
                                t.muted
                            })
                            .child(SharedString::from(if q.trim().is_empty() {
                                String::new()
                            } else {
                                format!("{cur_idx_disp}/{match_count}")
                            })),
                    )
                    .child(
                        icon_btn("fv-fprev", Ico::ChevUp, 22.0, 12.0, false, false, t)
                            .on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    if let Some(f) = this.app.open_file.as_mut() {
                                        if match_count > 0 {
                                            f.search_idx = if f.search_idx == 0 {
                                                match_count - 1
                                            } else {
                                                f.search_idx - 1
                                            };
                                        }
                                    }
                                    cx.notify();
                                }),
                            ),
                    )
                    .child(
                        icon_btn("fv-fnext", Ico::ChevDown, 22.0, 12.0, false, false, t)
                            .on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    if let Some(f) = this.app.open_file.as_mut() {
                                        if match_count > 0 {
                                            f.search_idx = (f.search_idx + 1) % match_count;
                                        }
                                    }
                                    cx.notify();
                                }),
                            ),
                    ),
            );
        }

        // Body
        if let Some(err) = error {
            page = page.child(
                div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_center()
                    .p(px(24.0))
                    .text_size(px(T_SMALL))
                    .text_color(t.muted)
                    .child(SharedString::from(err)),
            );
        } else {
            let mut rows_col = div()
                .w_full()
                .py(px(8.0))
                .flex()
                .flex_col();
            for (ri, dl) in dlines.iter().take(1500).enumerate() {
                let is_sel = match (dl.logical_line, sel_range) {
                    (Some(ln), Some((a, b))) => ln >= a && ln <= b,
                    _ => false,
                };
                let is_cur_match = cur_match_row == Some(ri);
                let is_any_match = !match_rows.is_empty() && match_rows.binary_search(&ri).is_ok();
                let bg = if is_cur_match {
                    with_alpha(t.find_active, 55)
                } else if is_any_match {
                    t.find_row_bg
                } else if is_sel {
                    t.sel_line_bg
                } else {
                    match dl.diff_kind {
                        1 => t.diff_add_bg,
                        -1 => t.diff_del_bg,
                        2 => t.diff_hunk_bg,
                        _ => gpui::transparent_black(),
                    }
                };
                let gutter_col = match dl.diff_kind {
                    1 => with_alpha(t.ok, 210),
                    -1 => with_alpha(t.red, 210),
                    2 => t.diff_mod,
                    _ => t.faint,
                };
                let lno_txt = if dl.show_line_no {
                    dl.line_no.map(|n| format!("{n:>4}")).unwrap_or_default()
                } else {
                    String::new()
                };
                let click_ln = dl.logical_line;

                rows_col = rows_col.child(
                    div()
                        .id(SharedString::from(format!("fv-r-{ri}")))
                        .w_full()
                        .min_h(px(20.0))
                        .px(px(14.0))
                        .bg(bg)
                        .flex()
                        .items_start()
                        .gap(px(12.0))
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                                if let (Some(ln), Some(f)) = (click_ln, this.app.open_file.as_mut())
                                {
                                    if ev.modifiers.shift && f.sel_start.is_some() {
                                        f.sel_end = Some(ln);
                                    } else {
                                        f.sel_start = Some(ln);
                                        f.sel_end = Some(ln);
                                    }
                                    cx.notify();
                                }
                            }),
                        )
                        .child(
                            div()
                                .w(px(38.0))
                                .flex_shrink_0()
                                .cursor_pointer()
                                .font_family(MONO_FONT)
                                .text_size(px(T_CAPTION))
                                .text_color(gutter_col)
                                .child(SharedString::from(lno_txt)),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .font_family(MONO_FONT)
                                .text_size(px(T_MONO))
                                .line_height(px(20.0))
                                .text_color(t.ink)
                                .child(styled_segments(&dl.segs, t)),
                        ),
                );
            }
            page = page.child(
                div()
                    .id("fv-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll_file)
                    .child(rows_col),
            );
        }

        page.into_any_element()
    }
}
