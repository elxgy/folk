// Native GPUI File & Git-Diff Viewer: borderless breadcrumb header + hover Copy Path,
// Code/Diff segmented switch, Wrap toggle, Ctrl+F Find bar, and syntax-highlighted viewport.
use crate::gui::file_viewer::{build_display_lines_mode, file_lang, search_match_rows};
use crate::gui::render::styled_segments;
use crate::gui::root::FolkRoot;
use crate::gui::theme::{
    fmt_size, icon, spx as px, with_alpha, Ico, Theme, MONO_FONT, T_CAPTION, T_MICRO, T_MONO,
    T_SMALL, UI_FONT,
};
use crate::gui::ui_kit::{btn_compact, folk_tooltip, icon_btn, ScrollbarTarget};
use gpui::{
    div, prelude::*, uniform_list, AnyElement, ClipboardItem, Context, Focusable, FontWeight,
    ListHorizontalSizingBehavior, ScrollStrategy, SharedString,
};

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
        let sel_is_deleted = fv.sel_is_deleted;
        let lang = file_lang(&fv.path);

        // Compute/cache display lines and widest row index (for accurate horizontal scroll)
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
            let longest_row_idx = built
                .iter()
                .enumerate()
                .max_by_key(|(_, dl)| dl.segs.iter().map(|(s, _)| s.chars().count()).sum::<usize>())
                .map(|(i, _)| i)
                .unwrap_or(0);
            let max_no = built.iter().filter_map(|l| l.line_no).max().unwrap_or(1);
            fv.wrapped_cache = Some((bucket, wrap, is_diff, built, longest_row_idx, max_no));
            fv.search_cache = None;
        }
        let (dlines_len, longest_row_idx) = fv
            .wrapped_cache
            .as_ref()
            .map(|(_, _, _, l, longest, _)| (l.len(), *longest))
            .unwrap_or((0, 0));

        // Compute / cache search matches without cloning `dlines`
        let q = fv.search_query.clone();
        let match_rows: Vec<usize> = if search_open && !q.trim().is_empty() {
            let hit = fv
                .search_cache
                .as_ref()
                .filter(|(b, w, d, sq, _, _)| *b == bucket && *w == wrap && *d == is_diff && *sq == q)
                .map(|(_, _, _, _, rows, _)| rows.clone());
            if let Some(rows) = hit {
                rows
            } else {
                let rows = fv
                    .wrapped_cache
                    .as_ref()
                    .map(|(_, _, _, l, _, _)| search_match_rows(l, &q))
                    .unwrap_or_default();
                let set = rows.iter().copied().collect();
                fv.search_cache = Some((bucket, wrap, is_diff, q.clone(), rows.clone(), set));
                rows
            }
        } else {
            fv.search_cache = None;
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

        // Honor pending line-jump or search-match scroll targets
        let pending_line = fv.pending_scroll_logical.take();
        let scroll_to_match = std::mem::take(&mut fv.search_scroll_to);
        let jump_row = if let Some(target_ln) = pending_line {
            fv.wrapped_cache
                .as_ref()
                .and_then(|(_, _, _, l, _, _)| l.iter().position(|dl| dl.logical_line == Some(target_ln)))
        } else if scroll_to_match {
            cur_match_row
        } else {
            None
        };
        if let Some(row_i) = jump_row {
            self.cancel_smooth_scroll(ScrollbarTarget::FileViewer);
            self.scroll_file
                .scroll_to_item(row_i.saturating_sub(4), ScrollStrategy::Top);
        }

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
                    .gap(px(8.0))
                    .child(
                        icon_btn("fv-back", Ico::ChevLeft, 26.0, 15.0, false, false, t)
                            .tooltip(folk_tooltip("Back to chat (Esc)"))
                            .on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.app.open_file = None;
                                    cx.notify();
                                }),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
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
                            ),
                    )
                    .child(
                        div()
                            .id("fv-copy-path")
                            .size(px(22.0))
                            .rounded(px(t.r_chip))
                            .cursor_pointer()
                            .tooltip(folk_tooltip("Copy path"))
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
        let mut right = div().flex_shrink_0().flex().items_center().gap(px(8.0));

        if let Some((a, d)) = diff_counts {
            right = right.child(
                div()
                    .mr(px(6.0))
                    .flex()
                    .items_center()
                    .gap(px(5.0))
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
            let rel_rev = rel.clone();
            let rev_status = self
                .app
                .git
                .status
                .as_ref()
                .filter(|g| g.workdir == self.app.cfg.workdir)
                .and_then(|g| g.changed.iter().find(|c| c.rel == rel_rev))
                .map(|c| c.status.clone())
                .unwrap_or_else(|| "M".to_string());
            right = right.child(
                btn_compact("fv-revert", "Revert", None, false, t)
                    .tooltip(folk_tooltip("Revert changes to this file (saves checkpoint)"))
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            this.app.dialogs.confirm_revert =
                                Some((rel_rev.clone(), rev_status.clone()));
                            cx.notify();
                        }),
                    ),
            );
            right = right.child(
                div()
                    .h(px(28.0))
                    .p(px(3.0))
                    .rounded(px(t.r_ctrl))
                    .bg(t.raised)
                    .flex()
                    .items_center()
                    .gap(px(2.0))
                    .child(
                        div()
                            .id("fv-mode-code")
                            .h_full()
                            .px(px(9.0))
                            .rounded(px(t.r_chip))
                            .cursor_pointer()
                            .bg(if !is_diff {
                                t.sel_side
                            } else {
                                gpui::transparent_black()
                            })
                            .hover(|s| s.bg(if !is_diff { t.sel_side } else { t.hover_side }))
                            .flex()
                            .items_center()
                            .on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    if let Some(f) = this.app.open_file.as_mut() {
                                        f.is_diff = false;
                                        f.wrapped_cache = None;
                                        if f.sel_is_deleted {
                                            f.sel_start = None;
                                            f.sel_end = None;
                                            f.sel_is_deleted = false;
                                        }
                                    }
                                    cx.notify();
                                }),
                            )
                            .child(
                                div()
                                    .text_size(px(T_CAPTION))
                                    .font_weight(if !is_diff {
                                        FontWeight::MEDIUM
                                    } else {
                                        FontWeight::NORMAL
                                    })
                                    .text_color(if !is_diff { t.ink } else { t.muted })
                                    .child("Code"),
                            ),
                    )
                    .child(
                        div()
                            .id("fv-mode-diff")
                            .h_full()
                            .px(px(9.0))
                            .rounded(px(t.r_chip))
                            .cursor_pointer()
                            .bg(if is_diff {
                                t.sel_side
                            } else {
                                gpui::transparent_black()
                            })
                            .hover(|s| s.bg(if is_diff { t.sel_side } else { t.hover_side }))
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
                                    .font_weight(if is_diff {
                                        FontWeight::MEDIUM
                                    } else {
                                        FontWeight::NORMAL
                                    })
                                    .text_color(if is_diff { t.ink } else { t.muted })
                                    .child("Diff"),
                            ),
                    ),
            );
        }

        if let Some((a, b)) = sel_range.filter(|_| !(is_diff && sel_is_deleted)) {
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
                .tooltip(folk_tooltip("Cite selected lines in composer (Ctrl+C copies lines)"))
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
                icon_btn("fv-wrap", Ico::Wrap, 26.0, 14.0, wrap, false, t)
                    .tooltip(folk_tooltip(if wrap {
                        "Disable line wrap"
                    } else {
                        "Wrap long lines"
                    }))
                    .on_mouse_down(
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
                icon_btn("fv-find", Ico::Search, 26.0, 14.0, search_open, false, t)
                    .tooltip(folk_tooltip("Find in file (Ctrl+F)"))
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(|this, _, window, cx| {
                            let mut should_focus = false;
                            if let Some(f) = this.app.open_file.as_mut() {
                                f.search_open = !f.search_open;
                                if f.search_open {
                                    should_focus = true;
                                } else {
                                    f.search_query.clear();
                                }
                            }
                            if should_focus {
                                let fh = this.file_search_input.read(cx).focus_handle(cx);
                                window.focus(&fh, cx);
                            }
                            cx.notify();
                        }),
                    ),
            )
            .child(
                icon_btn("fv-copy-body", Ico::Copy, 26.0, 14.0, false, false, t)
                    .tooltip(folk_tooltip(if is_diff {
                        "Copy diff"
                    } else {
                        "Copy file text"
                    }))
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            if let Some(f) = this.app.open_file.as_ref() {
                                let body = if f.is_diff {
                                    f.diff_text.clone().unwrap_or_default()
                                } else {
                                    f.text.clone()
                                };
                                cx.write_to_clipboard(ClipboardItem::new_string(body));
                                this.app.toast(
                                    if f.is_diff { "Diff copied" } else { "File copied" },
                                    false,
                                );
                                cx.notify();
                            }
                        }),
                    ),
            )
            .child(
                icon_btn("fv-close", Ico::X, 26.0, 14.0, false, false, t)
                    .tooltip(folk_tooltip("Close file viewer (Esc)"))
                    .on_mouse_down(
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

        // Optional Find bar (matches chat Ctrl+F Find surface with explicit close button)
        if search_open {
            page = page.child(
                div()
                    .px(px(14.0))
                    .py(px(7.0))
                    .bg(t.bg)
                    .border_b_1()
                    .border_color(with_alpha(t.hair, 110))
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex_1()
                            .max_w(px(340.0))
                            .h(px(30.0))
                            .px(px(9.0))
                            .rounded(px(t.r_ctrl))
                            .bg(t.raised)
                            .border_1()
                            .border_color(with_alpha(
                                t.input_border,
                                if t.is_light { 145 } else { 105 },
                            ))
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(icon(Ico::Search, 13.0, t.muted))
                            .child(div().flex_1().min_w_0().child(self.file_search_input.clone())),
                    )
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
                        icon_btn("fv-fprev", Ico::ChevUp, 24.0, 12.0, false, false, t)
                            .tooltip(folk_tooltip("Previous match"))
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
                                            f.search_scroll_to = true;
                                        }
                                    }
                                    cx.notify();
                                }),
                            ),
                    )
                    .child(
                        icon_btn("fv-fnext", Ico::ChevDown, 24.0, 12.0, false, false, t)
                            .tooltip(folk_tooltip("Next match (Enter)"))
                            .on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    if let Some(f) = this.app.open_file.as_mut() {
                                        if match_count > 0 {
                                            f.search_idx = (f.search_idx + 1) % match_count;
                                            f.search_scroll_to = true;
                                        }
                                    }
                                    cx.notify();
                                }),
                            ),
                    )
                    .child(
                        icon_btn("fv-fclose", Ico::X, 24.0, 13.0, false, false, t)
                            .tooltip(folk_tooltip("Close find (Esc)"))
                            .on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    if let Some(f) = this.app.open_file.as_mut() {
                                        f.search_open = false;
                                        f.search_query.clear();
                                    }
                                    cx.notify();
                                }),
                            ),
                    ),
            );
        }

        // Virtualized O(visible-rows) body via GPUI `uniform_list`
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
            let list = uniform_list(
                "fv-scroll",
                dlines_len,
                cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                    let Some(fv) = this.app.open_file.as_ref() else {
                        return Vec::new();
                    };
                    let Some((_, _, _, ref dlines, _, _)) = fv.wrapped_cache else {
                        return Vec::new();
                    };
                    let match_set = fv.search_cache.as_ref().map(|(_, _, _, _, _, s)| s);
                    let mut out = Vec::with_capacity(range.len());
                    for ri in range {
                        let Some(dl) = dlines.get(ri) else {
                            continue;
                        };
                        let is_sel = fv.line_is_selected(dl);
                        let is_cur_match = cur_match_row == Some(ri);
                        let is_any_match = match_set.is_some_and(|s| s.contains(&ri));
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
                        let click_del = dl.diff_kind == -1;

                        let code_cell = div()
                            .when(wrap, |d| d.flex_1().min_w_0().overflow_hidden())
                            .when(!wrap, |d| d.flex_shrink_0().pr(px(28.0)))
                            .whitespace_nowrap()
                            .font_family(MONO_FONT)
                            .text_size(px(T_MONO))
                            .line_height(px(20.0))
                            .text_color(t.ink)
                            .child(styled_segments(&dl.segs, t));

                        out.push(
                            div()
                                .id(SharedString::from(format!("fv-r-{ri}")))
                                .min_w_full()
                                .h(px(20.0))
                                .px(px(14.0))
                                .bg(bg)
                                .flex()
                                .items_center()
                                .gap(px(12.0))
                                .on_mouse_down(
                                    gpui::MouseButton::Left,
                                    cx.listener(move |this, ev: &gpui::MouseDownEvent, window, cx| {
                                        window.focus(&this.focus_handle, cx);
                                        if let (Some(ln), Some(f)) =
                                            (click_ln, this.app.open_file.as_mut())
                                        {
                                            f.select_line(ln, click_del, ev.modifiers.shift);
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
                                .child(code_cell),
                        );
                    }
                    out
                }),
            )
            .with_horizontal_sizing_behavior(if wrap {
                ListHorizontalSizingBehavior::FitList
            } else {
                ListHorizontalSizingBehavior::Unconstrained
            })
            .with_width_from_item((!wrap).then_some(longest_row_idx))
            .track_scroll(&self.scroll_file)
            .size_full()
            .py(px(8.0));

            page = page.child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(list)
                    .when_some(
                        self.render_vscrollbar(ScrollbarTarget::FileViewer, t, cx),
                        |d, sb| d.child(sb),
                    ),
            );
        }

        page.into_any_element()
    }
}
