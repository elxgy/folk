// Left navigation sidebar: multi-project workspace tree, thread search, running spinners,
// unread indicators, hover Rename/Delete actions, Add Project, and Settings footer.
use crate::gui::app::{AddProjectOrigin, FolkApp};
use crate::gui::persistence::{project_name, session_title, NO_PROJECT_KEY};
use crate::gui::root::FolkRoot;
use crate::gui::theme::{
    collapse_ws, folk_mark, icon, spx as px, with_alpha, Ico, Theme, T_CAPTION, T_SMALL, UI_FONT,
};
use crate::gui::ui_kit::{
    btn_compact, folk_tooltip, icon_btn, monogram_tile, working_indicator, ScrollbarTarget,
};
use gpui::{div, prelude::*, AnyElement, Context, Focusable, FontWeight, SharedString};
use std::collections::HashMap;
use std::path::PathBuf;

const THREADS_PER_PROJECT_CAP: usize = 6;

impl FolkRoot {
    pub(crate) fn render_sidebar(&mut self, t: Theme, cx: &mut Context<Self>) -> AnyElement {
        let width = self.app.side.width.clamp(240.0, 420.0);
        let compact = self.app.theme_ui.density_compact;
        let row_h = if compact { 26.0 } else { 29.0 };
        let proj_h = if compact { 28.0 } else { 30.0 };
        let find_q = self.app.side.find_text.trim().to_lowercase();
        let active_sd = self.app.cfg.session_dir.clone();
        let active_draft = self.app.side.active_draft;
        let projects = self.app.projects.clone();

        // Group sessions by canonical project path or explicit NO_PROJECT_KEY (zero per-frame I/O).
        let sessions_snapshot = self.app.sessions.clone();
        let default_proj = self.app.default_project.clone();
        let mut by_proj: HashMap<String, Vec<(PathBuf, String, String)>> = HashMap::new();
        for (sd, title, mtime) in sessions_snapshot {
            let proj = self
                .app
                .cached_session_project_key(&sd)
                .unwrap_or_else(|| default_proj.clone());
            if !find_q.is_empty() {
                let p_low = if proj == NO_PROJECT_KEY {
                    "no project".to_string()
                } else {
                    project_name(Some(&proj)).to_lowercase()
                };
                let t_low = title.to_lowercase();
                if !t_low.contains(&find_q) && !p_low.contains(&find_q) {
                    continue;
                }
            }
            by_proj.entry(proj).or_default().push((sd, title, mtime));
        }

        // Top 52px brand + collapse bar (matching T3 SidebarChrome)
        let top_bar = div()
            .h(px(52.0))
            .px(px(12.0))
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(folk_mark(t, 22.0))
                    .child(
                        div()
                            .text_size(px(14.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.ink)
                            .child("folk"),
                    ),
            )
            .child(
                icon_btn("sb-hide", Ico::Sidebar, 28.0, 15.0, false, false, t)
                    .tooltip(folk_tooltip("Hide sidebar (Ctrl+B)"))
                    .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.app.side.open = false;
                        this.app.side.dirty = true;
                        cx.notify();
                    }),
                ),
            );

        // Search + New thread row (aligned on the same 12px horizontal rail grid)
        let has_find = !self.app.side.find_text.is_empty();
        let search_row = div()
            .px(px(12.0))
            .pb(px(10.0))
            .flex()
            .items_center()
            .gap(px(6.0))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h(px(30.0))
                    .px(px(9.0))
                    .rounded(px(t.r_ctrl))
                    .bg(t.bg)
                    .border_1()
                    .border_color(with_alpha(
                        t.input_border,
                        if t.is_light { 130 } else { 95 },
                    ))
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(icon(Ico::Search, 13.5, t.faint))
                    .child(div().flex_1().min_w_0().child(self.sidebar_search.clone()))
                    .when(has_find, |d| {
                        d.child(
                            div()
                                .id("sb-find-clear")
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
                                        this.app.side.find_text.clear();
                                        cx.notify();
                                    }),
                                )
                                .child(icon(Ico::X, 11.0, t.muted)),
                        )
                    }),
            )
            .child(
                icon_btn("sb-new-thread", Ico::SquarePen, 28.0, 15.0, false, false, t)
                    .tooltip(folk_tooltip("New thread (Ctrl+N)"))
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            if this.app.no_project_active || this.app.projects.is_empty() {
                                let _ = this.app.open_new_no_project_thread();
                            } else {
                                let p = FolkApp::canonical_project_key(&this.app.cfg.workdir);
                                let _ = this.app.open_new_thread(&p);
                            }
                            cx.notify();
                        }),
                    ),
            );

        // Projects subheader (placed inside the scroll list right below the "No project" section)
        let projects_hdr = div()
            .pl(px(6.0))
            .pr(px(4.0))
            .pt(px(6.0))
            .pb(px(2.0))
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .text_size(px(T_CAPTION))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(t.faint)
                    .child("Projects"),
            )
            .child(
                div()
                    .id("sb-add-proj")
                    .h(px(24.0))
                    .px(px(6.0))
                    .rounded(px(t.r_chip))
                    .cursor_pointer()
                    .tooltip(folk_tooltip("Add project folder"))
                    .hover(|s| s.bg(t.hover_side))
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(|this, _, window, cx| {
                            this.app.open_add_project(AddProjectOrigin::Sidebar);
                            let fh = this.add_project_input.read(cx).focus_handle(cx);
                            window.focus(&fh, cx);
                            cx.notify();
                        }),
                    )
                    .child(icon(Ico::Plus, 12.5, t.muted))
                    .child(
                        div()
                            .text_size(px(T_CAPTION))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.muted)
                            .child("Add"),
                    ),
            );

        // Scrollable workspace tree: dedicated "No project" section + "Projects" groups
        let pending_scroll_proj = self.app.side.scroll_to_project.take();
        let mut target_proj_item_idx: Option<usize> = None;
        let mut scroller = div()
            .id("sb-scroll")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll_sidebar)
            .flex()
            .flex_col()
            .gap(px(if compact { 4.0 } else { 5.0 }))
            .px(px(8.0))
            .pb(px(12.0));
        let mut scroller_item_idx = 0usize;

        // Dedicated "No project" section
        let np_key = NO_PROJECT_KEY.to_string();
        let np_sessions = by_proj.get(NO_PROJECT_KEY).cloned().unwrap_or_default();
        let np_drafts: Vec<_> = self
            .app
            .side
            .pending_drafts
            .iter()
            .filter(|d| d.project == NO_PROJECT_KEY && !d.text.trim().is_empty())
            .filter(|d| {
                find_q.is_empty()
                    || d.text.to_lowercase().contains(&find_q)
                    || "no project".contains(&find_q)
            })
            .cloned()
            .collect();
        let show_no_proj_section =
            find_q.is_empty() || !np_sessions.is_empty() || !np_drafts.is_empty() || "no project".contains(&find_q);

        if show_no_proj_section {
            let np_has_items = !np_sessions.is_empty() || !np_drafts.is_empty();
            let np_expanded = np_has_items
                && (!find_q.is_empty() || self.app.side.expanded_projects.contains(&np_key));
            let np_any_running = np_sessions.iter().any(|(sd, _, _)| self.app.runs.contains_key(sd));
            let np_any_unread = np_sessions
                .iter()
                .any(|(sd, _, _)| self.app.unread_sessions.contains(sd));
            let np_hidden_count = if !np_expanded { np_sessions.len() } else { 0 };
            let np_is_active_empty = self.app.no_project_active && active_sd.is_none();

            let np_header = div()
                .id("sb-no-proj-hdr")
                .group("sb-np-g")
                .h(px(proj_h))
                .px(px(6.0))
                .rounded(px(t.r_ctrl))
                .cursor_pointer()
                .bg(if np_is_active_empty && !np_has_items {
                    t.sel_side
                } else {
                    gpui::transparent_black()
                })
                .hover(|s| {
                    s.bg(if np_is_active_empty && !np_has_items {
                        t.sel_side
                    } else {
                        t.hover_side
                    })
                })
                .flex()
                .items_center()
                .gap(px(7.0))
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        if !np_has_items {
                            let _ = this.app.open_new_no_project_thread();
                        } else if this.app.side.expanded_projects.contains(NO_PROJECT_KEY) {
                            this.app.side.expanded_projects.remove(NO_PROJECT_KEY);
                        } else {
                            this.app
                                .side
                                .expanded_projects
                                .insert(NO_PROJECT_KEY.to_string());
                        }
                        cx.notify();
                    }),
                )
                .child(
                    div()
                        .size(px(18.0))
                        .rounded(px(t.r_chip))
                        .bg(t.chip_subtle)
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(icon(
                            Ico::CircleDot,
                            11.0,
                            if self.app.no_project_active {
                                t.link_prose
                            } else {
                                t.muted
                            },
                        )),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(T_SMALL))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(if self.app.no_project_active {
                            t.ink
                        } else {
                            t.soft
                        })
                        .child("No project"),
                )
                .when(!np_expanded && (np_any_running || np_any_unread), |d| {
                    d.child(if np_any_running {
                        working_indicator("sb-np-work", 12.0, t.link_prose).into_any_element()
                    } else {
                        div()
                            .size(px(6.0))
                            .rounded(px(99.0))
                            .bg(t.link)
                            .into_any_element()
                    })
                })
                .when(np_hidden_count > 0, |d| {
                    d.child(
                        div()
                            .text_size(px(T_CAPTION))
                            .text_color(t.faint)
                            .group_hover("sb-np-g", |s| s.w(px(0.0)).overflow_hidden())
                            .child(SharedString::from(np_hidden_count.to_string())),
                    )
                })
                .child(
                    div()
                        .flex()
                        .items_center()
                        .w(px(0.0))
                        .overflow_hidden()
                        .group_hover("sb-np-g", |s| s.w(px(22.0)))
                        .child(
                            div()
                                .id("sb-no-proj-new")
                                .size(px(22.0))
                                .rounded(px(t.r_chip))
                                .tooltip(folk_tooltip("New thread without project"))
                                .hover(|s| s.bg(t.hover_strong))
                                .flex()
                                .items_center()
                                .justify_center()
                                .on_mouse_down(
                                    gpui::MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        cx.stop_propagation();
                                        let _ = this.app.open_new_no_project_thread();
                                        cx.notify();
                                    }),
                                )
                                .child(icon(Ico::Plus, 13.0, t.muted)),
                        ),
                )
                .when(np_has_items, |d| {
                    d.child(icon(
                        if np_expanded {
                            Ico::ChevDown
                        } else {
                            Ico::ChevRight
                        },
                        12.0,
                        t.faint,
                    ))
                });

            let mut np_section = div().flex().flex_col().gap(px(2.0)).child(np_header);
            if np_expanded {
                let mut rows = div().pl(px(10.0)).flex().flex_col().gap(px(1.0));
                for d in &np_drafts {
                    let did = d.id;
                    let is_act = active_draft == Some(did) && active_sd.is_none();
                    let label = collapse_ws(&d.text);
                    let dgrp = SharedString::from(format!("sb-np-dg-{did}"));
                    rows = rows.child(
                        div()
                            .id(SharedString::from(format!("sb-np-draft-{did}")))
                            .group(dgrp.clone())
                            .h(px(row_h))
                            .px(px(8.0))
                            .rounded(px(t.r_ctrl))
                            .cursor_pointer()
                            .bg(if is_act { t.sel_side } else { gpui::transparent_black() })
                            .hover(|s| s.bg(if is_act { t.sel_side } else { t.hover_side }))
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    this.app.save_current_input();
                                    this.app.activate_draft_inner(did);
                                    cx.notify();
                                }),
                            )
                            .child(icon(
                                Ico::SquarePen,
                                12.0,
                                if is_act { t.ink } else { t.link },
                            ))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(T_SMALL))
                                    .font_weight(if is_act {
                                        FontWeight::MEDIUM
                                    } else {
                                        FontWeight::NORMAL
                                    })
                                    .text_color(if is_act { t.ink } else { t.soft })
                                    .child(SharedString::from(label)),
                            )
                            .child(
                                div()
                                    .id(SharedString::from(format!("sb-np-draft-del-{did}")))
                                    .size(px(20.0))
                                    .rounded(px(t.r_chip))
                                    .tooltip(folk_tooltip("Discard draft"))
                                    .hover(|s| s.bg(t.hover_strong))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .opacity(0.0)
                                    .group_hover(dgrp, |s| s.opacity(1.0))
                                    .on_mouse_down(
                                        gpui::MouseButton::Left,
                                        cx.listener(move |this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.app.discard_draft(did);
                                            cx.notify();
                                        }),
                                    )
                                    .child(icon(Ico::X, 11.0, t.muted)),
                            ),
                    );
                }

                let np_show_all =
                    !find_q.is_empty() || self.app.side.show_all_projects.contains(&np_key);
                let np_vis = if np_show_all {
                    np_sessions.len()
                } else {
                    np_sessions.len().min(THREADS_PER_PROJECT_CAP)
                };
                for (si, (sd, raw_title, mtime_str)) in
                    np_sessions.iter().take(np_vis).enumerate()
                {
                    let is_act = active_sd.as_ref() == Some(sd);
                    let is_run = self.app.runs.contains_key(sd);
                    let is_unread = self.app.unread_sessions.contains(sd);
                    let title = if raw_title.trim().is_empty() {
                        let cached = self.app.cached(format!("title:{sd:?}"), || {
                            session_title(sd).unwrap_or_default()
                        });
                        if cached.is_empty() {
                            "Untitled thread".to_string()
                        } else {
                            cached
                        }
                    } else {
                        raw_title.clone()
                    };
                    let time_short = mtime_str.clone();
                    let sd_open = sd.clone();
                    let sd_ren = sd.clone();
                    let sd_del = sd.clone();
                    let title_ren = title.clone();
                    let grp = SharedString::from(format!("sb-np-sg-{si}"));

                    rows = rows.child(
                        div()
                            .id(SharedString::from(format!("sb-np-s-{si}")))
                            .group(grp.clone())
                            .h(px(row_h))
                            .px(px(8.0))
                            .rounded(px(t.r_ctrl))
                            .cursor_pointer()
                            .bg(if is_act { t.sel_side } else { gpui::transparent_black() })
                            .hover(|s| s.bg(if is_act { t.sel_side } else { t.hover_side }))
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    this.app.open_session(&sd_open);
                                    cx.notify();
                                }),
                            )
                            .when(is_run || is_unread, |d| {
                                d.child(if is_run {
                                    working_indicator(
                                        SharedString::from(format!("sb-np-run-{si}")),
                                        12.5,
                                        t.link_prose,
                                    )
                                    .into_any_element()
                                } else {
                                    div()
                                        .size(px(6.0))
                                        .rounded(px(99.0))
                                        .bg(t.link)
                                        .into_any_element()
                                })
                            })
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(T_SMALL))
                                    .font_weight(if is_act || is_unread {
                                        FontWeight::MEDIUM
                                    } else {
                                        FontWeight::NORMAL
                                    })
                                    .text_color(if is_act {
                                        t.ink
                                    } else if is_unread || is_run {
                                        t.soft
                                    } else {
                                        t.muted
                                    })
                                    .child(SharedString::from(title)),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(2.0))
                                    .child(
                                        div()
                                            .text_size(px(T_CAPTION))
                                            .text_color(t.faint)
                                            .group_hover(grp.clone(), |s| s.w(px(0.0)).overflow_hidden())
                                            .child(SharedString::from(time_short)),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(4.0))
                                            .w(px(0.0))
                                            .overflow_hidden()
                                            .group_hover(grp, |s| s.w(px(48.0)))
                                            .child(
                                                div()
                                                    .id(SharedString::from(format!("sb-np-ren-{si}")))
                                                    .size(px(22.0))
                                                    .rounded(px(t.r_chip))
                                                    .tooltip(folk_tooltip("Rename thread"))
                                                    .hover(|s| s.bg(t.hover_strong))
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .on_mouse_down(
                                                        gpui::MouseButton::Left,
                                                        cx.listener(move |this, _, window, cx| {
                                                            cx.stop_propagation();
                                                            this.app.dialogs.rename_target =
                                                                Some(sd_ren.clone());
                                                            this.app.dialogs.rename_text =
                                                                title_ren.clone();
                                                            let fh = this.rename_input.read(cx).focus_handle(cx);
                                                            window.focus(&fh, cx);
                                                            cx.notify();
                                                        }),
                                                    )
                                                    .child(icon(Ico::Pencil, 11.5, t.muted)),
                                            )
                                            .child(
                                                div()
                                                    .id(SharedString::from(format!("sb-np-del-{si}")))
                                                    .size(px(22.0))
                                                    .rounded(px(t.r_chip))
                                                    .tooltip(folk_tooltip("Delete thread"))
                                                    .hover(|s| s.bg(t.err_bg))
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .on_mouse_down(
                                                        gpui::MouseButton::Left,
                                                        cx.listener(move |this, _, _, cx| {
                                                            cx.stop_propagation();
                                                            this.app.dialogs.confirm_delete =
                                                                Some(sd_del.clone());
                                                            cx.notify();
                                                        }),
                                                    )
                                                    .child(icon(Ico::Trash, 11.5, t.red)),
                                            ),
                                    ),
                            ),
                    );
                }

                if np_sessions.len() > THREADS_PER_PROJECT_CAP && find_q.is_empty() {
                    let extra = np_sessions.len() - THREADS_PER_PROJECT_CAP;
                    rows = rows.child(
                        div()
                            .id("sb-np-more")
                            .h(px(24.0))
                            .px(px(8.0))
                            .rounded(px(t.r_chip))
                            .cursor_pointer()
                            .hover(|s| s.bg(t.hover_side))
                            .flex()
                            .items_center()
                            .on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    if this.app.side.show_all_projects.contains(NO_PROJECT_KEY) {
                                        this.app.side.show_all_projects.remove(NO_PROJECT_KEY);
                                    } else {
                                        this.app
                                            .side
                                            .show_all_projects
                                            .insert(NO_PROJECT_KEY.to_string());
                                    }
                                    cx.notify();
                                }),
                            )
                            .child(
                                div()
                                    .text_size(px(T_CAPTION))
                                    .text_color(t.faint)
                                    .child(SharedString::from(if np_show_all {
                                        "Show less".to_string()
                                    } else {
                                        format!("Show {extra} more")
                                    })),
                            ),
                    );
                }
                np_section = np_section.child(rows);
            }
            if pending_scroll_proj.as_deref() == Some(NO_PROJECT_KEY) {
                target_proj_item_idx = Some(scroller_item_idx);
            }
            scroller = scroller.child(np_section);
            scroller_item_idx += 1;
        }

        scroller = scroller.child(projects_hdr);
        scroller_item_idx += 1;

        if projects.is_empty() {
            scroller = scroller.child(
                div()
                    .mx(px(4.0))
                    .mt(px(4.0))
                    .p(px(12.0))
                    .rounded(px(t.r_card))
                    .bg(t.bg)
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_size(px(T_CAPTION))
                            .text_color(t.muted)
                            .child("No projects yet"),
                    )
                    .child(
                        btn_compact("sb-empty-add-proj", "Add project", Some(Ico::FolderPlus), true, t)
                            .on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(|this, _, window, cx| {
                                    this.app.open_add_project(AddProjectOrigin::Sidebar);
                                    let fh = this.add_project_input.read(cx).focus_handle(cx);
                                    window.focus(&fh, cx);
                                    cx.notify();
                                }),
                            ),
                    ),
            );
            scroller_item_idx += 1;
        }

        for (pi, proj) in projects.iter().enumerate() {
            let pname = project_name(Some(proj));
            let expanded = !find_q.is_empty() || self.app.side.expanded_projects.contains(proj);
            let sessions = by_proj.get(proj).cloned().unwrap_or_default();
            // Only list non-empty unsent drafts in the sidebar (matching T3 SidebarDraftBlock).
            let drafts: Vec<_> = self
                .app
                .side
                .pending_drafts
                .iter()
                .filter(|d| d.project == *proj && !d.text.trim().is_empty())
                .filter(|d| {
                    find_q.is_empty()
                        || d.text.to_lowercase().contains(&find_q)
                        || pname.to_lowercase().contains(&find_q)
                })
                .cloned()
                .collect();

            if !find_q.is_empty() && sessions.is_empty() && drafts.is_empty() {
                continue;
            }

            let any_running = sessions.iter().any(|(sd, _, _)| self.app.runs.contains_key(sd));
            let any_unread = sessions
                .iter()
                .any(|(sd, _, _)| self.app.unread_sessions.contains(sd));
            let hidden_count = if !expanded { sessions.len() } else { 0 };

            let proj_toggle = proj.clone();
            let proj_new = proj.clone();
            let proj_cfg = proj.clone();
            let pg_grp = SharedString::from(format!("sb-pg-{pi}"));

            let header = div()
                .id(SharedString::from(format!("sb-proj-{pi}")))
                .group(pg_grp.clone())
                .h(px(proj_h))
                .px(px(6.0))
                .rounded(px(t.r_ctrl))
                .cursor_pointer()
                .hover(|s| s.bg(t.hover_side))
                .flex()
                .items_center()
                .gap(px(7.0))
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        if this.app.side.expanded_projects.contains(&proj_toggle) {
                            this.app.side.expanded_projects.remove(&proj_toggle);
                        } else {
                            this.app.side.expanded_projects.insert(proj_toggle.clone());
                        }
                        cx.notify();
                    }),
                )
                .child(monogram_tile(&pname, 18.0, t))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(T_SMALL))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(t.soft)
                        .child(SharedString::from(pname)),
                )
                .when(!expanded && (any_running || any_unread), |d| {
                    d.child(if any_running {
                        working_indicator(
                            SharedString::from(format!("sb-proj-work-{pi}")),
                            12.0,
                            t.link_prose,
                        )
                        .into_any_element()
                    } else {
                        div()
                            .size(px(6.0))
                            .rounded(px(99.0))
                            .bg(t.link)
                            .into_any_element()
                    })
                })
                .when(hidden_count > 0, |d| {
                    d.child(
                        div()
                            .text_size(px(T_CAPTION))
                            .text_color(t.faint)
                            .group_hover(pg_grp.clone(), |s| s.w(px(0.0)).overflow_hidden())
                            .child(SharedString::from(hidden_count.to_string())),
                    )
                })
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .w(px(0.0))
                        .overflow_hidden()
                        .group_hover(pg_grp, |s| s.w(px(48.0)))
                        .child(
                            div()
                                .id(SharedString::from(format!("sb-pnew-{pi}")))
                                .size(px(22.0))
                                .rounded(px(t.r_chip))
                                .tooltip(folk_tooltip("New thread in project"))
                                .hover(|s| s.bg(t.hover_strong))
                                .flex()
                                .items_center()
                                .justify_center()
                                .on_mouse_down(
                                    gpui::MouseButton::Left,
                                    cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        let _ = this.app.open_new_thread(&proj_new);
                                        cx.notify();
                                    }),
                                )
                                .child(icon(Ico::Plus, 13.0, t.muted)),
                        )
                        .child(
                            div()
                                .id(SharedString::from(format!("sb-pcfg-{pi}")))
                                .size(px(22.0))
                                .rounded(px(t.r_chip))
                                .tooltip(folk_tooltip("Project settings"))
                                .hover(|s| s.bg(t.hover_strong))
                                .flex()
                                .items_center()
                                .justify_center()
                                .on_mouse_down(
                                    gpui::MouseButton::Left,
                                    cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.app.open_project_settings(&proj_cfg);
                                        cx.notify();
                                    }),
                                )
                                .child(icon(Ico::Gear, 12.5, t.muted)),
                        ),
                )
                .child(icon(
                    if expanded { Ico::ChevDown } else { Ico::ChevRight },
                    12.0,
                    t.faint,
                ));

            let mut section = div().flex().flex_col().gap(px(2.0)).child(header);

            if expanded {
                let mut rows = div().pl(px(10.0)).flex().flex_col().gap(px(1.0));
                // Non-empty unsent drafts for this project
                for d in &drafts {
                    let did = d.id;
                    let is_act = active_draft == Some(did) && active_sd.is_none();
                    let label = collapse_ws(&d.text);
                    let dgrp = SharedString::from(format!("sb-dg-{did}"));
                    rows = rows.child(
                        div()
                            .id(SharedString::from(format!("sb-draft-{did}")))
                            .group(dgrp.clone())
                            .h(px(row_h))
                            .px(px(8.0))
                            .rounded(px(t.r_ctrl))
                            .cursor_pointer()
                            .bg(if is_act { t.sel_side } else { gpui::transparent_black() })
                            .hover(|s| s.bg(if is_act { t.sel_side } else { t.hover_side }))
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    this.app.save_current_input();
                                    this.app.activate_draft_inner(did);
                                    cx.notify();
                                }),
                            )
                            .child(icon(
                                Ico::SquarePen,
                                12.0,
                                if is_act { t.ink } else { t.link },
                            ))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(T_SMALL))
                                    .font_weight(if is_act {
                                        FontWeight::MEDIUM
                                    } else {
                                        FontWeight::NORMAL
                                    })
                                    .text_color(if is_act { t.ink } else { t.soft })
                                    .child(SharedString::from(label)),
                            )
                            .child(
                                div()
                                    .id(SharedString::from(format!("sb-draft-del-{did}")))
                                    .size(px(20.0))
                                    .rounded(px(t.r_chip))
                                    .tooltip(folk_tooltip("Discard draft"))
                                    .hover(|s| s.bg(t.hover_strong))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .opacity(0.0)
                                    .group_hover(dgrp, |s| s.opacity(1.0))
                                    .on_mouse_down(
                                        gpui::MouseButton::Left,
                                        cx.listener(move |this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.app.discard_draft(did);
                                            cx.notify();
                                        }),
                                    )
                                    .child(icon(Ico::X, 11.0, t.muted)),
                            ),
                    );
                }

                // Saved sessions
                let show_all = !find_q.is_empty() || self.app.side.show_all_projects.contains(proj);
                let visible_count = if show_all {
                    sessions.len()
                } else {
                    sessions.len().min(THREADS_PER_PROJECT_CAP)
                };
                for (si, (sd, raw_title, mtime_str)) in
                    sessions.iter().take(visible_count).enumerate()
                {
                    let is_act = active_sd.as_ref() == Some(sd);
                    let is_run = self.app.runs.contains_key(sd);
                    let is_unread = self.app.unread_sessions.contains(sd);
                    let title = if raw_title.trim().is_empty() {
                        let cached = self.app.cached(format!("title:{sd:?}"), || {
                            session_title(sd).unwrap_or_default()
                        });
                        if cached.is_empty() {
                            "Untitled thread".to_string()
                        } else {
                            cached
                        }
                    } else {
                        raw_title.clone()
                    };
                    let time_short = mtime_str.clone();
                    let sd_open = sd.clone();
                    let sd_ren = sd.clone();
                    let sd_del = sd.clone();
                    let title_ren = title.clone();
                    let grp = SharedString::from(format!("sb-sg-{pi}-{si}"));

                    rows = rows.child(
                        div()
                            .id(SharedString::from(format!("sb-s-{pi}-{si}")))
                            .group(grp.clone())
                            .h(px(row_h))
                            .px(px(8.0))
                            .rounded(px(t.r_ctrl))
                            .cursor_pointer()
                            .bg(if is_act { t.sel_side } else { gpui::transparent_black() })
                            .hover(|s| s.bg(if is_act { t.sel_side } else { t.hover_side }))
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    this.app.open_session(&sd_open);
                                    cx.notify();
                                }),
                            )
                            .when(is_run || is_unread, |d| {
                                d.child(if is_run {
                                    working_indicator(
                                        SharedString::from(format!("sb-s-run-{pi}-{si}")),
                                        12.5,
                                        t.link_prose,
                                    )
                                    .into_any_element()
                                } else {
                                    div()
                                        .size(px(6.0))
                                        .rounded(px(99.0))
                                        .bg(t.link)
                                        .into_any_element()
                                })
                            })
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(T_SMALL))
                                    .font_weight(if is_act || is_unread {
                                        FontWeight::MEDIUM
                                    } else {
                                        FontWeight::NORMAL
                                    })
                                    .text_color(if is_act {
                                        t.ink
                                    } else if is_unread || is_run {
                                        t.soft
                                    } else {
                                        t.muted
                                    })
                                    .child(SharedString::from(title)),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(2.0))
                                    .child(
                                        div()
                                            .text_size(px(T_CAPTION))
                                            .text_color(t.faint)
                                            .group_hover(grp.clone(), |s| s.w(px(0.0)).overflow_hidden())
                                            .child(SharedString::from(time_short)),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(4.0))
                                            .w(px(0.0))
                                            .overflow_hidden()
                                            .group_hover(grp, |s| s.w(px(48.0)))
                                            .child(
                                                div()
                                                    .id(SharedString::from(format!("sb-ren-{pi}-{si}")))
                                                    .size(px(22.0))
                                                    .rounded(px(t.r_chip))
                                                    .tooltip(folk_tooltip("Rename thread"))
                                                    .hover(|s| s.bg(t.hover_strong))
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .on_mouse_down(
                                                        gpui::MouseButton::Left,
                                                        cx.listener(move |this, _, window, cx| {
                                                            cx.stop_propagation();
                                                            this.app.dialogs.rename_target =
                                                                Some(sd_ren.clone());
                                                            this.app.dialogs.rename_text =
                                                                title_ren.clone();
                                                            let fh = this.rename_input.read(cx).focus_handle(cx);
                                                            window.focus(&fh, cx);
                                                            cx.notify();
                                                        }),
                                                    )
                                                    .child(icon(Ico::Pencil, 11.5, t.muted)),
                                            )
                                            .child(
                                                div()
                                                    .id(SharedString::from(format!("sb-del-{pi}-{si}")))
                                                    .size(px(22.0))
                                                    .rounded(px(t.r_chip))
                                                    .tooltip(folk_tooltip("Delete thread"))
                                                    .hover(|s| s.bg(t.err_bg))
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .on_mouse_down(
                                                        gpui::MouseButton::Left,
                                                        cx.listener(move |this, _, _, cx| {
                                                            cx.stop_propagation();
                                                            this.app.dialogs.confirm_delete =
                                                                Some(sd_del.clone());
                                                            cx.notify();
                                                        }),
                                                    )
                                                    .child(icon(Ico::Trash, 11.5, t.red)),
                                            ),
                                    ),
                            ),
                    );
                }

                if sessions.len() > THREADS_PER_PROJECT_CAP && find_q.is_empty() {
                    let proj_more = proj.clone();
                    let extra = sessions.len() - THREADS_PER_PROJECT_CAP;
                    rows = rows.child(
                        div()
                            .id(SharedString::from(format!("sb-more-{pi}")))
                            .h(px(24.0))
                            .px(px(8.0))
                            .rounded(px(t.r_chip))
                            .cursor_pointer()
                            .hover(|s| s.bg(t.hover_side))
                            .flex()
                            .items_center()
                            .on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    if this.app.side.show_all_projects.contains(&proj_more) {
                                        this.app.side.show_all_projects.remove(&proj_more);
                                    } else {
                                        this.app.side.show_all_projects.insert(proj_more.clone());
                                    }
                                    cx.notify();
                                }),
                            )
                            .child(
                                div()
                                    .text_size(px(T_CAPTION))
                                    .text_color(t.faint)
                                    .child(SharedString::from(if show_all {
                                        "Show less".to_string()
                                    } else {
                                        format!("Show {extra} more")
                                    })),
                            ),
                    );
                }
                section = section.child(rows);
            }
            if pending_scroll_proj.as_deref() == Some(proj.as_str()) {
                target_proj_item_idx = Some(scroller_item_idx);
            }
            scroller = scroller.child(section);
            scroller_item_idx += 1;
        }
        if let Some(ti) = target_proj_item_idx {
            self.cancel_smooth_scroll(ScrollbarTarget::Sidebar);
            self.scroll_sidebar.scroll_to_top_of_item(ti);
        }

        // Bottom footer: clean single full-width Settings action aligned to the 12px rail grid
        let footer = div()
            .border_t_1()
            .border_color(with_alpha(t.hair, 150))
            .px(px(8.0))
            .py(px(8.0))
            .child(
                div()
                    .id("sb-settings")
                    .w_full()
                    .h(px(32.0))
                    .px(px(6.0))
                    .rounded(px(t.r_ctrl))
                    .cursor_pointer()
                    .bg(if self.app.settings.open {
                        t.sel_side
                    } else {
                        gpui::transparent_black()
                    })
                    .hover(|s| s.bg(if self.app.settings.open { t.sel_side } else { t.hover_side }))
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            if this.app.settings.open {
                                this.app.close_settings();
                            } else {
                                this.app.open_settings();
                            }
                            cx.notify();
                        }),
                    )
                    .child(icon(
                        Ico::Gear,
                        14.5,
                        if self.app.settings.open { t.ink } else { t.muted },
                    ))
                    .child(
                        div()
                            .text_size(px(T_SMALL))
                            .font_weight(if self.app.settings.open {
                                FontWeight::MEDIUM
                            } else {
                                FontWeight::NORMAL
                            })
                            .text_color(if self.app.settings.open { t.ink } else { t.soft })
                            .child("Settings"),
                    ),
            );

        div()
            .w(px(width))
            .h_full()
            .flex_shrink_0()
            .bg(t.side)
            .border_r_1()
            .border_color(t.hair)
            .font_family(UI_FONT)
            .flex()
            .flex_col()
            .child(top_bar)
            .child(search_row)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(scroller)
                    .when_some(
                        self.render_vscrollbar(ScrollbarTarget::Sidebar, t, cx),
                        |d, sb| d.child(sb),
                    ),
            )
            .child(footer)
            .into_any_element()
    }
}
