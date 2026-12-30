// Borderless 52px T3-inspired top chat header: clean project/thread breadcrumb on the left,
// compact context badge (when right panel hidden), Basalt/model switcher pill, and panel toggles.
use crate::gui::app::RpTab;
use crate::gui::persistence::{project_name, session_title};
use crate::gui::root::FolkRoot;
use crate::gui::theme::{
    collapse_ws, fmt_tokens_compact, icon, spx as px, Ico, Theme, T_CAPTION, T_MICRO, T_SMALL,
    T_UI, UI_FONT,
};
use crate::gui::ui_kit::{arc_spinner, bounds_probe, folk_tooltip, icon_btn, monogram_tile};
use gpui::{div, prelude::*, AnyElement, Context, FontWeight, SharedString};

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

        let (dot_color, model_pill_txt, model_tip) = if is_loading {
            let txt = match h_opt.and_then(|h| h.percent) {
                Some(pct) => format!("Loading {pct}%…"),
                None => "Starting…".to_string(),
            };
            (t.warn, txt, "Model server is loading")
        } else if is_asleep {
            (
                t.warn,
                format!("{} · asleep", self.app.server.model),
                "Basalt is asleep (VRAM freed) — click to wake",
            )
        } else if is_unloaded {
            (
                t.muted,
                format!("{} · unloaded", self.app.server.model),
                "No model loaded — click to load",
            )
        } else if self.app.server.ok {
            (
                t.ok,
                format!("{}{}", self.app.server.model, effort_tag),
                "Switch model, reasoning effort, or Basalt state",
            )
        } else if self.app.server.probed_once {
            (
                t.red,
                format!("{}{}", self.app.server.model, effort_tag),
                "Server offline — click to start Basalt or configure",
            )
        } else {
            (
                t.muted,
                format!("{}{}", self.app.server.model, effort_tag),
                "Switch model, reasoning effort, or Basalt state",
            )
        };

        let ctx_chip: Option<(String, gpui::Hsla, String)> = if self.app.server.ctx_window > 0 && !rp_shown {
            let ratio = (self.app.rp.ctx_tokens as f32 / self.app.server.ctx_window as f32)
                .clamp(0.0, 1.0);
            let pct = (ratio * 100.0).round() as u32;
            let col = if ratio >= 0.90 {
                t.red
            } else if ratio >= 0.75 {
                t.warn
            } else {
                t.muted
            };
            let est = if self.app.rp.ctx_tokens > 0 && !self.app.rp.ctx_measured {
                "~"
            } else {
                ""
            };
            let lbl = if vw >= 920.0 {
                format!("{est}{pct}% · {}", fmt_tokens_compact(self.app.rp.ctx_tokens))
            } else {
                format!("{est}{pct}%")
            };
            let budget = folk::agent::ContextBudget::new(
                &self.app.cfg,
                self.app.server.ctx_window,
            );
            let tooltip = crate::gui::right_panel::overview::format_context_tooltip(
                self.app.rp.ctx_tokens,
                self.app.server.ctx_window,
                self.app.rp.ctx_measured,
                self.app.rp.last_prompt_tokens,
                self.app.rp.ctx_breakdown,
                Some(budget),
                self.app.cfg.compact,
            );
            Some((lbl, col, tooltip))
        } else {
            None
        };

        let phase = self.spinner_phase();
        let side_w = self.app.sidebar_width(vw);
        let rp_w = if rp_shown { self.app.rp_layout(vw).3 } else { 0.0 };
        let center_w = (vw - side_w - rp_w).max(200.0);
        let pad_x = if center_w < 540.0 { 12.0 } else { 20.0 };

        let is_empty_draft = self.app.cfg.session_dir.is_none() && self.app.lines.is_empty();
        let no_proj = self.app.no_project_active;
        let wd_proj = self.app.cfg.workdir.clone();
        let proj_key = self.app.cached_project_key(&wd_proj);
        let crumb_label = if no_proj {
            "No project".to_string()
        } else {
            base_raw.clone()
        };

        // Left side: optional sidebar open button, clickable project crumb / thread title
        let left = div()
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(7.0))
            .when(side_w == 0.0, |d| {
                d.child(
                    icon_btn("hdr-sidebar", Ico::Sidebar, 28.0, 15.5, false, false, t)
                        .tooltip(folk_tooltip("Show sidebar (Ctrl+B)"))
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                this.app.toggle_project_sidebar(vw);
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
                            if no_proj {
                                let _ = this.app.open_new_no_project_thread();
                            } else {
                                let _ = this.app.open_new_thread(&proj_key);
                            }
                            cx.notify();
                        }),
                    )
                    .child(if no_proj {
                        div()
                            .size(px(20.0))
                            .rounded(px(t.r_chip))
                            .bg(t.chip_subtle)
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(icon(Ico::CircleDot, 11.5, t.muted))
                            .into_any_element()
                    } else {
                        monogram_tile(&base_raw, 20.0, t).into_any_element()
                    })
                    .when(center_w >= 480.0, |d| {
                        d.child(
                            div()
                                .max_w(px(160.0))
                                .truncate()
                                .text_size(px(T_SMALL))
                                .text_color(t.muted)
                                .child(SharedString::from(crumb_label)),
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

        if let Some((lbl, col, tooltip)) = ctx_chip {
            right = right.child(
                div()
                    .id("hdr-ctx-chip")
                    .h(px(26.0))
                    .px(px(8.0))
                    .rounded(px(t.r_ctrl))
                    .bg(t.raised)
                    .cursor_pointer()
                    .tooltip(folk_tooltip(tooltip))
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
                    .relative()
                    .h(px(28.0))
                    .max_w(px(240.0))
                    .px(px(9.0))
                    .rounded(px(t.r_ctrl))
                    .bg(if model_open {
                        t.sel_side
                    } else {
                        gpui::transparent_black()
                    })
                    .cursor_pointer()
                    .tooltip(folk_tooltip(model_tip))
                    .hover(|s| s.bg(if model_open { t.sel_side } else { t.hover_side }))
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            cx.stop_propagation();
                            let next = !this.app.composer.model_menu_open;
                            this.app.close_all_popups();
                            this.app.composer.model_menu_open = next;
                            cx.notify();
                        }),
                    )
                    .child(bounds_probe(self.model_btn_bounds.clone()))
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
            let term_key = self.app.active_terminal_key();
            let term_open = self.app.terminal.is_open(&term_key);
            right = right
                .child(
                    icon_btn("hdr-term", Ico::Terminal, 28.0, 14.5, term_open, false, t)
                        .tooltip(folk_tooltip("Toggle terminal drawer (Ctrl+J / Ctrl+`)"))
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.app.toggle_terminal();
                                cx.notify();
                            }),
                        ),
                )
                .child(
                    icon_btn("hdr-panel", Ico::Panel, 28.0, 15.0, false, false, t)
                        .tooltip(folk_tooltip("Show workspace panel (Ctrl+Shift+B)"))
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                this.app.toggle_workspace_panel(vw);
                                cx.notify();
                            }),
                        ),
                );
        }

        if side_w == 0.0 {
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
                .tooltip(folk_tooltip("Settings (Ctrl+,)"))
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
