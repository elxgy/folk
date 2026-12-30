// Right workspace panel: flat compact T3-style tab strip (`Overview`, `Files`, `Changes`),
// matching panel controls (`Terminal`, `Panel`), and resizable borderless `t.side` rail.
pub(crate) mod changes;
pub(crate) mod files;
pub(crate) mod floating;
pub(crate) mod git_data;
pub(crate) mod goal;
pub(crate) mod overview;
pub(crate) mod subagents;
mod tasks;
mod session_file;
pub(crate) use session_file::SessionFile;
pub(crate) mod widget_render;
pub(crate) mod widget_ui;

use crate::gui::app::{FolkApp, RpTab};
use crate::gui::root::FolkRoot;
use crate::gui::theme::{icon, spx as px, Ico, Theme, T_MICRO, UI_FONT};
use crate::gui::ui_kit::{folk_tooltip, icon_btn, ScrollbarTarget};
use gpui::{div, prelude::*, AnyElement, Context, FontWeight, SharedString};

pub(crate) const RP_DEFAULT_W: f32 = 384.0;
pub(crate) const RP_MIN_W: f32 = 320.0;
pub(crate) const RP_MAX_W: f32 = 600.0;
pub(crate) const RP_FLOOR_W: f32 = 260.0;
pub(crate) const MIN_CHAT_W: f32 = 380.0;

#[allow(unused_imports)]
pub(crate) use git_data::{
    fetch_git_status, read_worktree_diff, run_list_command, scan_race_candidates,
    scan_session_worktrees, spawn_terminal_in, ChangedFile, GitStatusSnapshot, RaceCandidateItem,
    WorktreeItem,
};

impl FolkApp {
    pub(crate) const RP_DEFAULT_W: f32 = RP_DEFAULT_W;
    pub(crate) const RP_MIN_W: f32 = RP_MIN_W;
    pub(crate) const RP_MAX_W: f32 = RP_MAX_W;
    pub(crate) const RP_FLOOR_W: f32 = RP_FLOOR_W;
    pub(crate) const MIN_CHAT_W: f32 = MIN_CHAT_W;

    pub(crate) fn sidebar_width(&self, vw: f32) -> f32 {
        let width = self.side.width.clamp(240.0, 420.0);
        let workspace_fits = vw >= Self::MIN_CHAT_W + Self::RP_FLOOR_W;
        if !self.side.open || (self.rp.open && workspace_fits
            && vw - width < 480.0 + Self::RP_MIN_W)
        {
            0.0
        } else {
            width
        }
    }

    pub(crate) fn toggle_project_sidebar(&mut self, vw: f32) {
        self.side.open = self.sidebar_width(vw) == 0.0;
        self.side.dirty = true;
        if self.side.open && self.sidebar_width(vw) == 0.0 {
            self.rp.open = false;
            self.rp.dirty = true;
        }
    }

    pub(crate) fn rp_layout(&self, vw: f32) -> (bool, f32, f32, f32) {
        let side = self.sidebar_width(vw);
        let min_chat = if side > 0.0 { 480.0 } else { Self::MIN_CHAT_W };
        let avail = vw - side - min_chat;
        let shown = self.rp.open && avail >= Self::RP_FLOOR_W;
        let hi = Self::RP_MAX_W.min(avail).max(0.0);
        let lo = Self::RP_MIN_W.min(hi);
        let want = self
            .rp
            .width
            .unwrap_or(Self::RP_DEFAULT_W)
            .clamp(lo, hi.max(lo));
        (shown, lo, hi, want)
    }

    pub(crate) fn toggle_workspace_panel(&mut self, vw: f32) {
        let (shown, _, _, _) = self.rp_layout(vw);
        if shown {
            self.rp.open = false;
            self.rp.dirty = true;
            return;
        }
        self.rp.open = true;
        self.rp.dirty = true;
    }
}

impl FolkRoot {
    pub(crate) fn render_right_panel(
        &mut self,
        width: f32,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let tab = self.app.rp.tab;
        let chg_files = self
            .app
            .git
            .status
            .as_ref()
            .filter(|g| g.workdir == self.app.cfg.workdir)
            .map(|g| g.changed.len())
            .unwrap_or(0);
        let art_n = self
            .app
            .git
            .session_artifacts_cache
            .as_ref()
            .filter(|(sd, _, _, _)| self.app.cfg.session_dir.as_ref() == Some(sd))
            .map(|(_, _, wts, rcs)| wts.len() + rcs.len())
            .unwrap_or(0);
        let changes_badge = if self.app.no_project_active {
            0
        } else {
            chg_files + art_n
        };
        let widgets_unseen = self.app.rp.widgets_unseen;
        let show_icons = width >= 352.0;
        let show_term = width >= 310.0;

        let tab_btn = |id: &'static str,
                       label: &'static str,
                       ico: Ico,
                       count: Option<usize>,
                       unseen: bool,
                       active: bool,
                       target: RpTab,
                       cx: &mut Context<Self>| {
            let fg = if active { t.ink } else { t.muted };
            let ico_col = if active { t.ink } else { t.faint };
            let pad_x = if show_icons { 8.0 } else { 6.5 };
            div()
                .id(id)
                .h(px(28.0))
                .px(px(pad_x))
                .rounded(px(t.r_ctrl))
                .flex_shrink_0()
                .cursor_pointer()
                .bg(if active {
                    t.sel_side
                } else {
                    gpui::transparent_black()
                })
                .hover(move |s| {
                    s.bg(if active { t.sel_side } else { t.hover_side })
                        .text_color(t.ink)
                })
                .flex()
                .items_center()
                .gap(px(5.0))
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        this.app.set_rp_tab(target);
                        cx.notify();
                    }),
                )
                .when(show_icons, |d| d.child(icon(ico, 12.5, ico_col)))
                .child(
                    div()
                        .text_size(px(T_MICRO))
                        .font_weight(if active {
                            FontWeight::MEDIUM
                        } else {
                            FontWeight::NORMAL
                        })
                        .text_color(fg)
                        .child(label),
                )
                .when(unseen && !active, |d| {
                    d.child(div().size(px(4.5)).rounded(px(99.0)).bg(t.link))
                })
                .when_some(count.filter(|c| *c > 0), |d, c| {
                    d.child(
                        div()
                            .text_size(px(11.0))
                            .text_color(if active { t.soft } else { t.faint })
                            .child(SharedString::from(c.to_string())),
                    )
                })
        };

        let top_bar = div()
            .h(px(52.0))
            .px(px(12.0))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(if width < 330.0 { 6.0 } else { 10.0 }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(if width < 330.0 { 2.0 } else { 4.0 }))
                    .min_w_0()
                    .child(tab_btn(
                        "rp-t-ov",
                        "Overview",
                        Ico::LayoutGrid,
                        None,
                        widgets_unseen,
                        tab == RpTab::Overview,
                        RpTab::Overview,
                        cx,
                    ))
                    .child(tab_btn(
                        "rp-t-fi",
                        "Files",
                        Ico::Folder,
                        None,
                        false,
                        tab == RpTab::Files,
                        RpTab::Files,
                        cx,
                    ))
                    .child(tab_btn(
                        "rp-t-ch",
                        "Changes",
                        Ico::FileDiff,
                        Some(changes_badge),
                        false,
                        tab == RpTab::Changes,
                        RpTab::Changes,
                        cx,
                    )),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .flex_shrink_0()
                    .when(show_term, |d| {
                        let term_key = self.app.active_terminal_key();
                        let term_open = self.app.terminal.is_open(&term_key);
                        d.child(
                            icon_btn("rp-term", Ico::Terminal, 28.0, 14.5, term_open, false, t)
                                .tooltip(folk_tooltip("Toggle terminal drawer (Ctrl+J / Ctrl+`)"))
                                .on_mouse_down(
                                    gpui::MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.app.toggle_terminal();
                                        cx.notify();
                                    }),
                                ),
                        )
                    })
                    .child(
                        icon_btn("rp-hide", Ico::Panel, 28.0, 15.0, false, false, t)
                            .tooltip(folk_tooltip("Hide workspace panel (Ctrl+Shift+B)"))
                            .on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.app.rp.open = false;
                                    this.app.rp.dirty = true;
                                    cx.notify();
                                }),
                            ),
                    ),
            );

        let panel_body: AnyElement = if tab == RpTab::Files {
            div()
                .flex_1()
                .min_h_0()
                .child(self.render_rp_files(t, cx))
                .into_any_element()
        } else {
            let body = match tab {
                RpTab::Overview => self.render_rp_overview(t, cx),
                RpTab::Changes => self.render_rp_changes(t, cx),
                RpTab::Files => unreachable!(),
            };
            let (scroll_id, scroll_target, scroll) = if tab == RpTab::Changes {
                (
                    "rp-scroll-changes",
                    ScrollbarTarget::RightPanelChanges,
                    &self.scroll_rp_changes,
                )
            } else {
                (
                    "rp-scroll-overview",
                    ScrollbarTarget::RightPanel,
                    &self.scroll_rp,
                )
            };
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .child(
                    div()
                        .id(scroll_id)
                        .size_full()
                        .overflow_y_scroll()
                        .track_scroll(scroll)
                        .child(body),
                )
                .when_some(self.render_vscrollbar(scroll_target, t, cx), |d, sb| {
                    d.child(sb)
                })
                .into_any_element()
        };

        div()
            .relative()
            .w(px(width))
            .h_full()
            .flex_shrink_0()
            .bg(t.side)
            .border_l_1()
            .border_color(t.hair)
            .font_family(UI_FONT)
            .flex()
            .flex_col()
            .child(top_bar)
            .child(panel_body)
            .into_any_element()
    }
}
