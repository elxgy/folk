// Borderless 52px T3-inspired top chat header: clean project/thread breadcrumb on the left,
// compact context badge (when right panel hidden), Basalt/model switcher pill, and panel toggles.
use crate::gui::app::RpTab;
use crate::gui::persistence::{project_name, session_title};
use crate::gui::root::FolkRoot;
use crate::gui::theme::{
    collapse_ws, fmt_tokens_compact, icon, Ico, Theme, T_CAPTION, T_MICRO, T_SMALL, T_UI, UI_FONT,
};
use crate::gui::ui_kit::{arc_spinner, icon_btn, monogram_tile};
use gpui::{div, prelude::*, px, AnyElement, Context, FontWeight, SharedString};

impl FolkRoot {
    pub(crate) fn render_header(
        &mut self,
        rp_shown: bool,
        vw: f32,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let wd = self.app.cfg.workdir.display().to_string();
        let base_raw = project_name(Some(&wd));
        let raw_title = self
            .app
            .cfg
            .session_dir
            .clone()
            .and_then(|d| {
                let t_str = self
                    .app
                    .cached(format!("title:{d:?}"), || session_title(&d).unwrap_or_default());
                if t_str.is_empty() { None } else { Some(t_str) }
            })
            .or_else(|| {
                self.app
                    .lines
                    .iter()
                    .find_map(|l| l.strip_prefix("You: ").map(collapse_ws))
            })
            .unwrap_or_else(|| "New thread".to_string());

        let wd_eff = self.app.cfg.workdir.clone();
        let (eff_val, _) = self.app.effective_reasoning_effort_for(&wd_eff);
        let effort_tag = match eff_val.trim().to_ascii_lowercase().as_str() {
            "" => String::new(),
            "low" => " · Low".to_string(),
            "high" => " · High".to_string(),
            "xhigh" | "max" => " · Max".to_string(),
            other => format!(" · {other}"),
        };

        let h_opt = self.app.server.health.as_ref();
        let is_loading = h_opt.map(|h| h.loading || h.starting).unwrap_or(false);
        let is_asleep = h_opt.map(|h| h.asleep).unwrap_or(false);
        let is_unloaded = h_opt
            .map(|h| h.is_basalt && !h.loaded && !h.loading && !h.starting && !h.asleep)
            .unwrap_or(false);

        let (dot_color, model_pill_txt) = if is_loading {
            let txt = match h_opt.and_then(|h| h.percent) {
                Some(pct) => format!("Loading {pct}%…"),
                None => "Starting…".to_string(),
            };
            (t.warn, txt)
        } else if is_asleep {
            (t.warn, format!("{} · asleep", self.app.server.model))
        } else if is_unloaded {
            (t.muted, format!("{} · unloaded", self.app.server.model))
        } else if self.app.server.ok {
            (t.ok, format!("{}{}", self.app.server.model, effort_tag))
        } else if self.app.server.probed_once {
            (t.red, format!("{} · offline", self.app.server.model))
        } else {
            (t.muted, format!("{}{}", self.app.server.model, effort_tag))
        };

        let ctx_chip: Option<(String, gpui::Hsla)> = if self.app.server.ctx_window > 0 && !rp_shown {
            let ratio = (self.app.rp.ctx_tokens as f32 / self.app.server.ctx_window as f32)
                .clamp(0.0, 1.0);
            let pct = (ratio * 100.0).round() as u32;
            let col = if ratio >= 0.90 {
                t.red
            } else if ratio >= 0.80 {
                t.warn
            } else {
                t.muted
            };
            let lbl = if vw >= 920.0 {
                format!("{pct}% · {}", fmt_tokens_compact(self.app.rp.ctx_tokens))
            } else {
                format!("{pct}%")
            };
            Some((lbl, col))
        } else {
            None
        };

        let phase = self.spinner_phase();
        let side_w = if self.app.side.open { self.app.side.width } else { 0.0 };
        let rp_w = if rp_shown { self.app.rp.width.unwrap_or(384.0) } else { 0.0 };
        let center_w = (vw - side_w - rp_w).max(200.0);
        let pad_x = if center_w < 540.0 { 12.0 } else { 20.0 };

        let is_empty_draft = self.app.cfg.session_dir.is_none() && self.app.lines.is_empty();
        let proj_key = crate::gui::app::FolkApp::canonical_project_key(&self.app.cfg.workdir);

        // Left side: optional sidebar open button, clickable project crumb / thread title
        let left = div()
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(7.0))
            .when(!self.app.side.open, |d| {
                d.child(
                    icon_btn("hdr-sidebar", Ico::Sidebar, 28.0, 15.5, false, false, t)
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.app.side.open = true;
                                this.app.side.dirty = true;
                                cx.notify();
                            }),
                        ),
                )
            })
            .child(
                div()
                    .id("hdr-proj-crumb")
                    .cursor_pointer()
                    .rounded(px(t.r_chip))
                    .hover(|s| s.text_color(t.ink))
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            let _ = this.app.open_new_thread(&proj_key);
                            cx.notify();
                        }),
                    )
                    .child(monogram_tile(&base_raw, 20.0, t))
                    .when(center_w >= 480.0, |d| {
                        d.child(
                            div()
                                .max_w(px(160.0))
                                .truncate()
                                .text_size(px(T_SMALL))
                                .text_color(t.muted)
                                .child(SharedString::from(base_raw)),
                        )
                    }),
            )
            .when(center_w >= 480.0, |d| {
                d.child(div().text_size(px(T_SMALL)).text_color(t.faint).child("/"))
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(T_UI))
                    .font_weight(if is_empty_draft {
                        FontWeight::NORMAL
                    } else {
                        FontWeight::MEDIUM
                    })
                    .text_color(if is_empty_draft { t.muted } else { t.ink })
                    .child(SharedString::from(raw_title)),
            );

        // Right side: optional context chip, model switcher pill, right-panel toggle, optional settings
        let model_open = self.app.composer.model_menu_open;
        let mut right = div()
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(6.0));

        if let Some((lbl, col)) = ctx_chip {
            right = right.child(
                div()
                    .id("hdr-ctx-chip")
                    .h(px(26.0))
                    .px(px(8.0))
                    .rounded(px(t.r_ctrl))
                    .bg(t.raised)
                    .cursor_pointer()
                    .hover(|s| s.bg(t.hover_side))
                    .flex()
                    .items_center()
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            this.app.set_rp_tab(RpTab::Overview);
                            this.app.show_workspace_panel(vw);
                            cx.notify();
                        }),
                    )
                    .child(
                        div()
                            .text_size(px(T_CAPTION))
                            .text_color(col)
                            .child(SharedString::from(lbl)),
                    ),
            );
        }

        if !self.app.server.model.is_empty() {
            right = right.child(
                div()
                    .id("hdr-model-pill")
                    .h(px(28.0))
                    .max_w(px(240.0))
                    .px(px(10.0))
                    .rounded(px(t.r_ctrl))
                    .bg(if model_open { t.sel_side } else { t.raised })
                    .cursor_pointer()
                    .hover(|s| s.bg(if model_open { t.sel_side } else { t.hover_side }))
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            let next = !this.app.composer.model_menu_open;
                            this.app.close_all_popups();
                            this.app.composer.model_menu_open = next;
                            cx.notify();
                        }),
                    )
                    .child(if is_loading || self.app.server.basalt_action_pending {
                        arc_spinner(11.0, 1.5, phase, t.warn).into_any_element()
                    } else {
                        div()
                            .size(px(6.5))
                            .rounded(px(99.0))
                            .flex_shrink_0()
                            .bg(dot_color)
                            .into_any_element()
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(T_MICRO))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.ink)
                            .child(SharedString::from(model_pill_txt)),
                    )
                    .child(icon(Ico::ChevDown, 12.0, t.muted)),
            );
        }

        if !rp_shown {
            right = right.child(
                icon_btn("hdr-panel", Ico::Panel, 28.0, 15.0, false, false, t).on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        this.app.toggle_workspace_panel(vw);
                        cx.notify();
                    }),
                ),
            );
        }

        if !self.app.side.open {
            right = right.child(
                icon_btn(
                    "hdr-settings",
                    Ico::Gear,
                    28.0,
                    16.0,
                    self.app.settings.open,
                    false,
                    t,
                )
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
                ),
            );
        }

        div()
            .w_full()
            .h(px(52.0))
            .flex_shrink_0()
            .bg(t.bg)
            .px(px(pad_x))
            .font_family(UI_FONT)
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .child(left)
            .child(right)
            .into_any_element()
    }
}
