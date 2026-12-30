// Right panel Changes tab: contextual +N -M / Commit / Refresh bar, flat diff rows with
// hover Revert, session Worktrees (wt-goal Diff/Apply/Discard), and Race candidates.
use crate::gui::right_panel::git_data::{read_worktree_diff, remove_git_worktree};
use crate::gui::root::FolkRoot;
use crate::gui::theme::{icon, spx as px, truncate, with_alpha, Ico, Theme, MONO_FONT, T_CAPTION, T_MICRO};
use crate::gui::ui_kit::{btn_compact, folk_tooltip, icon_btn};
use folk::agent::GOAL_WORKTREE_NAME;
use gpui::{div, prelude::*, AnyElement, Context, FontWeight, SharedString};
use std::path::Path;

impl FolkRoot {
    pub(crate) fn render_rp_changes(&mut self, t: Theme, cx: &mut Context<Self>) -> AnyElement {
        if self.app.no_project_active {
            return div()
                .w_full()
                .px(px(20.0))
                .py(px(36.0))
                .flex()
                .flex_col()
                .items_center()
                .gap(px(6.0))
                .child(icon(Ico::CircleDot, 18.0, t.faint))
                .child(
                    div()
                        .text_size(px(T_MICRO))
                        .text_color(t.muted)
                        .child("No project selected"),
                )
                .child(
                    div()
                        .text_size(px(T_CAPTION))
                        .text_color(t.faint)
                        .child("Git changes appear when working in a project."),
                )
                .into_any_element();
        }
        if let Some(sd) = self.app.cfg.session_dir.clone() {
            self.app.request_worktrees_refresh(&sd, false);
        }

        let snap = self
            .app
            .git
            .status
            .as_ref()
            .filter(|g| g.workdir == self.app.cfg.workdir)
            .cloned();
        let changed = snap.as_ref().map(|g| g.changed.clone()).unwrap_or_default();
        let total_add: usize = changed.iter().map(|c| c.added).sum();
        let total_del: usize = changed.iter().map(|c| c.removed).sum();

        let (worktrees, candidates) = self
            .app
            .git
            .session_artifacts_cache
            .as_ref()
            .filter(|(sd, _, _, _)| self.app.cfg.session_dir.as_ref() == Some(sd))
            .map(|(_, _, wts, rcs)| (wts.clone(), rcs.clone()))
            .unwrap_or_default();

        // Contextual sub-bar (clean T3 secondary Commit + Refresh, clear of top tabs & scrollbar)
        let files_lbl = if changed.is_empty() {
            String::new()
        } else {
            format!(
                "{} file{}",
                changed.len(),
                if changed.len() == 1 { "" } else { "s" }
            )
        };
        let top_bar = div()
            .h(px(30.0))
            .px(px(2.0))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(10.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .when(!files_lbl.is_empty(), |d| {
                        d.child(
                            div()
                                .text_size(px(T_CAPTION))
                                .text_color(t.muted)
                                .child(SharedString::from(files_lbl)),
                        )
                    })
                    .when(total_add > 0 || total_del > 0, |d| {
                        d.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(5.0))
                                .when(total_add > 0, |c| {
                                    c.child(
                                        div()
                                            .font_family(MONO_FONT)
                                            .text_size(px(T_CAPTION))
                                            .text_color(t.ok)
                                            .child(SharedString::from(format!("+{total_add}"))),
                                    )
                                })
                                .when(total_del > 0, |c| {
                                    c.child(
                                        div()
                                            .font_family(MONO_FONT)
                                            .text_size(px(T_CAPTION))
                                            .text_color(t.red)
                                            .child(SharedString::from(format!("-{total_del}"))),
                                    )
                                }),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .when(!changed.is_empty(), |d| {
                        d.child(
                            btn_compact("rp-chg-commit", "Commit", None, false, t)
                                .on_mouse_down(
                                    gpui::MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.app.open_commit_modal();
                                        cx.notify();
                                    }),
                                ),
                        )
                    })
                    .child(
                        icon_btn("rp-chg-refresh", Ico::Refresh, 26.0, 13.5, false, false, t)
                            .tooltip(folk_tooltip("Refresh git changes & worktrees"))
                            .on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.app.request_git_refresh(true);
                                    if let Some(sd) = this.app.cfg.session_dir.clone() {
                                        this.app.request_worktrees_refresh(&sd, true);
                                    }
                                    cx.notify();
                                }),
                            ),
                    ),
            );

        let mut col = div()
            .w_full()
            .pl(px(12.0))
            .pr(px(16.0))
            .pt(px(8.0))
            .pb(px(16.0))
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(top_bar);

        // Changed files flat list
        if changed.is_empty() {
            col = col.child(
                div()
                    .py(px(12.0))
                    .flex()
                    .justify_center()
                    .text_size(px(T_CAPTION))
                    .text_color(t.faint)
                    .child("Working tree clean"),
            );
        } else {
            let mut flist = div().flex().flex_col().gap(px(1.0));
            for (i, cf) in changed.iter().enumerate() {
                let p = Path::new(&cf.rel);
                let fname = p
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| cf.rel.clone());
                let st_col = match cf.status.as_str() {
                    "A" | "?" => t.ok,
                    "D" => t.red,
                    _ => t.muted,
                };
                let rel_diff = cf.rel.clone();
                let rel_rev = cf.rel.clone();
                let st_rev = cf.status.clone();
                let grp = SharedString::from(format!("chg-g-{i}"));

                flist = flist.child(
                    div()
                        .id(SharedString::from(format!("chg-row-{i}")))
                        .group(grp.clone())
                        .h(px(28.0))
                        .px(px(6.0))
                        .rounded(px(t.r_chip))
                        .cursor_pointer()
                        .hover(|s| s.bg(t.hover_side))
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                this.app.open_diff_view(&rel_diff);
                                cx.notify();
                            }),
                        )
                        .child(
                            div()
                                .w(px(13.0))
                                .font_family(MONO_FONT)
                                .text_size(px(T_CAPTION))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(st_col)
                                .child(SharedString::from(cf.status.clone())),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(T_MICRO))
                                .text_color(t.ink)
                                .child(SharedString::from(fname)),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .gap(px(5.0))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(4.0))
                                        .group_hover(grp.clone(), |s| s.w(px(0.0)).overflow_hidden())
                                        .when(cf.added > 0, |d| {
                                            d.child(
                                                div()
                                                    .font_family(MONO_FONT)
                                                    .text_size(px(T_CAPTION))
                                                    .text_color(t.ok)
                                                    .child(SharedString::from(format!("+{}", cf.added))),
                                            )
                                        })
                                        .when(cf.removed > 0, |d| {
                                            d.child(
                                                div()
                                                    .font_family(MONO_FONT)
                                                    .text_size(px(T_CAPTION))
                                                    .text_color(t.red)
                                                    .child(SharedString::from(format!("-{}", cf.removed))),
                                            )
                                        }),
                                )
                                .child(
                                    div()
                                        .id(SharedString::from(format!("chg-rev-{i}")))
                                        .h(px(20.0))
                                        .w(px(0.0))
                                        .overflow_hidden()
                                        .group_hover(grp, |s| s.w(px(48.0)))
                                        .rounded(px(3.0))
                                        .hover(|s| s.bg(t.err_bg))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .on_mouse_down(
                                            gpui::MouseButton::Left,
                                            cx.listener(move |this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.app.dialogs.confirm_revert =
                                                    Some((rel_rev.clone(), st_rev.clone()));
                                                cx.notify();
                                            }),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(10.5))
                                                .text_color(t.red)
                                                .child("Revert"),
                                        ),
                                ),
                        ),
                );
            }
            col = col.child(flist);
        }

        // Session Worktrees (including wt-goal)
        if !worktrees.is_empty() {
            let mut wsec = div().flex().flex_col().gap(px(6.0)).child(
                div()
                    .px(px(2.0))
                    .text_size(px(T_CAPTION))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(t.muted)
                    .child("Worktrees"),
            );
            for (wi, wt) in worktrees.into_iter().enumerate() {
                let wt_diff_p = wt.path.clone();
                let wt_diff_n = wt.name.clone();
                let is_goal = wt.name == GOAL_WORKTREE_NAME;
                let wt_rm_p = wt.path.clone();
                wsec = wsec.child(
                    div()
                        .rounded(px(t.r_card))
                        .bg(t.bg)
                        .border_1()
                        .border_color(with_alpha(t.hair, if t.is_light { 195 } else { 150 }))
                        .px(px(10.0))
                        .py(px(8.0))
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(
                            div()
                                .w_full()
                                .min_w_0()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .items_center()
                                        .gap(px(5.0))
                                        .child(icon(Ico::GitBranch, 12.5, t.link_prose))
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .truncate()
                                                .font_family(MONO_FONT)
                                                .text_size(px(T_MICRO))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(t.ink)
                                                .child(SharedString::from(wt.name.clone())),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex_shrink_0()
                                        .text_size(px(T_CAPTION))
                                        .text_color(t.muted)
                                        .child(SharedString::from(format!(
                                            "{} file{}",
                                            wt.changed_files,
                                            if wt.changed_files == 1 { "" } else { "s" }
                                        ))),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    btn_compact(
                                        SharedString::from(format!("wt-diff-{wi}")),
                                        "Diff",
                                        Some(Ico::FileDiff),
                                        false,
                                        t,
                                    )
                                    .on_mouse_down(
                                        gpui::MouseButton::Left,
                                        cx.listener(move |this, _, _, cx| {
                                            match read_worktree_diff(&wt_diff_p) {
                                                Ok(d) if d.trim().is_empty() => {
                                                    this.app.toast("Worktree has no diff", false);
                                                }
                                                Ok(d) => this.app.open_patch_view(&wt_diff_n, d),
                                                Err(err) => this.app.toast(&err, true),
                                            }
                                            cx.notify();
                                        }),
                                    ),
                                )
                                .when(is_goal, |d| {
                                    d.child(
                                        btn_compact(
                                            SharedString::from(format!("wt-apply-{wi}")),
                                            "Apply",
                                            Some(Ico::Check),
                                            true,
                                            t,
                                        )
                                        .on_mouse_down(
                                            gpui::MouseButton::Left,
                                            cx.listener(|this, _, _, cx| {
                                                this.app.apply_active_goal_worktree();
                                                cx.notify();
                                            }),
                                        ),
                                    )
                                })
                                .child(
                                    btn_compact(
                                        SharedString::from(format!("wt-rm-{wi}")),
                                        "Discard",
                                        None,
                                        false,
                                        t,
                                    )
                                    .on_mouse_down(
                                        gpui::MouseButton::Left,
                                        cx.listener(move |this, _, _, cx| {
                                            remove_git_worktree(&this.app.cfg.workdir, &wt_rm_p);
                                            this.app.git.session_artifacts_cache = None;
                                            this.app.toast("Worktree discarded", false);
                                            cx.notify();
                                        }),
                                    ),
                                ),
                        ),
                );
            }
            col = col.child(wsec);
        }

        // Race candidates
        if !candidates.is_empty() {
            let mut rsec = div().flex().flex_col().gap(px(6.0)).child(
                div()
                    .px(px(2.0))
                    .text_size(px(T_CAPTION))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(t.muted)
                    .child("Race candidates"),
            );
            for (ci, rc) in candidates.into_iter().enumerate() {
                let patch = rc.patch_path.clone();
                let cidx = rc.idx;
                rsec = rsec.child(
                    div()
                        .rounded(px(t.r_card))
                        .bg(t.bg)
                        .px(px(10.0))
                        .py(px(8.0))
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(6.0))
                                        .child(
                                            div()
                                                .text_size(px(T_MICRO))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(t.ink)
                                                .child(SharedString::from(format!(
                                                    "Candidate #{}",
                                                    rc.idx + 1
                                                ))),
                                        )
                                        .when(rc.winner, |d| {
                                            d.child(
                                                div()
                                                    .px(px(5.0))
                                                    .py(px(0.5))
                                                    .rounded(px(3.0))
                                                    .bg(with_alpha(t.ok, 28))
                                                    .text_size(px(10.0))
                                                    .text_color(t.ok)
                                                    .child("Winner"),
                                            )
                                        }),
                                )
                                .when_some(patch, |d, pp| {
                                    d.child(
                                        btn_compact(
                                            SharedString::from(format!("rc-diff-{ci}")),
                                            "Diff",
                                            None,
                                            false,
                                            t,
                                        )
                                        .on_mouse_down(
                                            gpui::MouseButton::Left,
                                            cx.listener(move |this, _, _, cx| {
                                                if let Ok(text) = std::fs::read_to_string(&pp) {
                                                    this.app.open_patch_view(
                                                        &format!("candidate #{}", cidx + 1),
                                                        text,
                                                    );
                                                    cx.notify();
                                                }
                                            }),
                                        ),
                                    )
                                }),
                        )
                        .when(!rc.summary.is_empty(), |d| {
                            d.child(
                                div()
                                    .text_size(px(T_CAPTION))
                                    .text_color(t.muted)
                                    .child(SharedString::from(truncate(&rc.summary, 110))),
                            )
                        }),
                );
            }
            col = col.child(rsec);
        }

        col.into_any_element()
    }
}
