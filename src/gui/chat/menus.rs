// Floating GPUI popovers: Multi-pass Loop switcher, Model & Basalt switcher, and Project Picker.
// Zero phantom scrollbars — lists only scroll when they actually exceed their cap.
use crate::gui::app::AddProjectOrigin;
use crate::gui::persistence::project_name;
use crate::gui::root::FolkRoot;
use crate::gui::theme::{
    icon, spx as px, with_alpha, Ico, Theme, T_CAPTION, T_MICRO, T_SMALL, UI_FONT,
};
use crate::gui::ui_kit::{
    btn_compact, hairline_h, monogram_tile, popover_card, ScrollbarTarget,
};
use folk::agent;
use gpui::{
    anchored, div, point, prelude::*, Anchor, AnyElement, Context, Edges, Focusable, FontWeight,
    SharedString,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum PickerEntry {
    NoProject,
    Project(String),
}

pub(crate) fn format_popover_slot_detail(
    obs_busy: Option<usize>,
    local_busy: usize,
    total_slots: usize,
) -> String {
    match obs_busy {
        Some(sb) => format!("{sb}/{total_slots} server busy · {local_busy} local busy"),
        None => format!("{local_busy} local busy · {total_slots} total"),
    }
}

impl FolkRoot {
    pub(crate) fn render_floating_popovers(
        &mut self,
        rp_shown: bool,
        rp_w: f32,
        vw: f32,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let any = self.app.composer.model_menu_open
            || self.app.composer.loop_menu_open
            || self.app.picker.open;
        if !any {
            return None;
        }

        let mut layer = div()
            .id("popover-backdrop")
            .absolute()
            .inset_0()
            .occlude()
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.app.close_all_popups();
                    cx.notify();
                }),
            );

        if self.app.composer.model_menu_open {
            layer = layer.child(self.render_model_popover(rp_shown, rp_w, t, cx));
        } else if self.app.composer.loop_menu_open {
            layer = layer.child(self.render_loop_popover(rp_shown, rp_w, vw, t, cx));
        } else if self.app.picker.open {
            layer = layer.child(self.render_project_picker_popover(rp_shown, rp_w, t, cx));
        }

        Some(layer.into_any_element())
    }

    fn render_model_popover(
        &mut self,
        rp_shown: bool,
        rp_w: f32,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_local = agent::is_local_url(&self.app.cfg.base_url);
        let h_opt = self.app.server.health.clone();
        let b_loading = h_opt.as_ref().map(|h| h.loading || h.starting).unwrap_or(false);
        let b_asleep = h_opt.as_ref().map(|h| h.asleep).unwrap_or(false);
        let b_is_basalt = h_opt.as_ref().map(|h| h.is_basalt).unwrap_or(false);
        let b_loaded = h_opt.as_ref().map(|h| h.loaded).unwrap_or(false);
        let b_unloaded = b_is_basalt && !b_loaded && !b_loading && !b_asleep;
        let b_pending = self.app.server.basalt_action_pending;
        let show_basalt = is_local && (self.app.server.basalt_bin_present || b_is_basalt);
        let probed = self.app.server.probed_models.clone();
        let presets = self.app.presets.clone();
        let cur_model = self.app.cfg.model.clone();
        let cur_base = self.app.cfg.base_url.clone();
        let wd = self.app.cfg.workdir.clone();
        let (cur_effort, _) = self.app.effective_reasoning_effort_for(&wd);

        let effort_items: Vec<(&'static str, &'static str)> =
            if self.app.server.probed_efforts.is_empty() {
                vec![
                    ("Default", ""),
                    ("Low", "low"),
                    ("High", "high"),
                    ("Max", "xhigh"),
                ]
            } else {
                let mut v = vec![("Default", "")];
                for (lbl, key) in [("Low", "low"), ("High", "high"), ("Max", "xhigh")] {
                    if self
                        .app
                        .server
                        .probed_efforts
                        .iter()
                        .any(|x| x.eq_ignore_ascii_case(key))
                    {
                        v.push((lbl, key));
                    }
                }
                v
            };

        let mut seg = div()
            .w_full()
            .h(px(32.0))
            .p(px(3.0))
            .rounded(px(t.r_ctrl))
            .bg(t.bg)
            .flex()
            .items_center()
            .gap(px(2.0));
        for (lbl, val) in effort_items {
            let active = cur_effort.eq_ignore_ascii_case(val);
            seg = seg.child(
                div()
                    .id(SharedString::from(format!("mm-eff-{lbl}")))
                    .flex_1()
                    .h_full()
                    .rounded(px(t.r_chip))
                    .cursor_pointer()
                    .bg(if active { t.sel_side } else { gpui::transparent_black() })
                    .hover(|s| s.bg(if active { t.sel_side } else { t.hover_side }))
                    .flex()
                    .items_center()
                    .justify_center()
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.app.set_active_reasoning_effort(val.to_string());
                            cx.notify();
                        }),
                    )
                    .child(
                        div()
                            .text_size(px(T_MICRO))
                            .font_weight(if active {
                                FontWeight::MEDIUM
                            } else {
                                FontWeight::NORMAL
                            })
                            .text_color(if active { t.ink } else { t.muted })
                            .child(lbl),
                    ),
            );
        }

        let mut card = popover_card(332.0, t)
            .id("model-popover-card")
            .p(px(12.0))
            .font_family(UI_FONT)
            .gap(px(8.0))
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                cx.stop_propagation();
            })
            .child(
                div()
                    .text_size(px(T_CAPTION))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(t.muted)
                    .child("Reasoning effort"),
            )
            .child(seg);

        if !probed.is_empty() {
            card = card.child(hairline_h(t)).child(
                div()
                    .text_size(px(T_CAPTION))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(t.muted)
                    .child("Models"),
            );
            let mut mlist = div().flex().flex_col().gap(px(2.0));
            for (mi, m) in probed.iter().enumerate() {
                let active = m.id == cur_model;
                let mid = m.id.clone();
                mlist = mlist.child(
                    div()
                        .id(SharedString::from(format!("mm-mod-{mi}")))
                        .h(px(30.0))
                        .px(px(8.0))
                        .rounded(px(t.r_ctrl))
                        .cursor_pointer()
                        .bg(if active { t.sel_side } else { gpui::transparent_black() })
                        .hover(|s| s.bg(if active { t.sel_side } else { t.hover_side }))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.app.cfg.model = mid.clone();
                                this.app.server.model = mid.clone();
                                this.app.settings.model_field = mid.clone();
                                this.app.composer.model_menu_open = false;
                                this.app.save_settings_live();
                                cx.notify();
                            }),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(T_SMALL))
                                .text_color(if active { t.ink } else { t.soft })
                                .child(SharedString::from(m.id.clone())),
                        )
                        .when(active, |d| d.child(icon(Ico::Check, 13.0, t.link_prose))),
                );
            }
            if probed.len() > 5 {
                card = card.child(
                    div()
                        .relative()
                        .w_full()
                        .child(
                            div()
                                .id("mm-models-scroll")
                                .max_h(px(160.0))
                                .overflow_y_scroll()
                                .track_scroll(&self.scroll_model_models)
                                .pr(px(10.0))
                                .child(mlist),
                        )
                        .when_some(
                            self.render_vscrollbar(ScrollbarTarget::ModelModels, t, cx),
                            |d, sb| d.child(sb),
                        ),
                );
            } else {
                card = card.child(mlist);
            }
        }

        if !presets.is_empty() {
            card = card.child(hairline_h(t)).child(
                div()
                    .text_size(px(T_CAPTION))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(t.muted)
                    .child("Presets"),
            );
            let mut plist = div().flex().flex_col().gap(px(2.0));
            for (pi, p) in presets.iter().enumerate() {
                let active = p.base_url == cur_base && p.model == cur_model;
                let preset = p.clone();
                let port = p
                    .base_url
                    .rsplit(':')
                    .next()
                    .and_then(|s| s.split('/').next())
                    .unwrap_or("");
                let label = if p.label.is_empty() {
                    format!("{} · {port}", p.model)
                } else {
                    p.label.clone()
                };
                plist = plist.child(
                    div()
                        .id(SharedString::from(format!("mm-pre-{pi}")))
                        .h(px(30.0))
                        .px(px(8.0))
                        .rounded(px(t.r_ctrl))
                        .cursor_pointer()
                        .bg(if active { t.sel_side } else { gpui::transparent_black() })
                        .hover(|s| s.bg(if active { t.sel_side } else { t.hover_side }))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.app.apply_preset_entry(&preset);
                                this.app.composer.model_menu_open = false;
                                cx.notify();
                            }),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(T_SMALL))
                                .text_color(if active { t.ink } else { t.soft })
                                .child(SharedString::from(label)),
                        )
                        .when(active, |d| d.child(icon(Ico::Check, 13.0, t.link_prose))),
                );
            }
            if presets.len() > 4 {
                card = card.child(
                    div()
                        .relative()
                        .w_full()
                        .child(
                            div()
                                .id("mm-presets-scroll")
                                .max_h(px(130.0))
                                .overflow_y_scroll()
                                .track_scroll(&self.scroll_model_presets)
                                .pr(px(10.0))
                                .child(plist),
                        )
                        .when_some(
                            self.render_vscrollbar(ScrollbarTarget::ModelPresets, t, cx),
                            |d, sb| d.child(sb),
                        ),
                );
            } else {
                card = card.child(plist);
            }
        }

        if show_basalt {
            let status_txt = if b_loading {
                match h_opt.as_ref().and_then(|h| h.percent) {
                    Some(pct) => format!("Basalt · Loading {pct}%…"),
                    None => "Basalt · Starting…".to_string(),
                }
            } else if b_asleep {
                "Basalt · Asleep".to_string()
            } else if b_unloaded {
                "Basalt · Unloaded".to_string()
            } else if self.app.server.ok {
                let (busy, total) = self.app.live_slot_usage();
                let slots_s = if total > 0 {
                    format!(
                        " · {}",
                        crate::gui::right_panel::overview::format_free_slots_label(busy, total)
                    )
                } else {
                    String::new()
                };
                format!("Basalt · Ready{slots_s}")
            } else {
                "Basalt · Stopped".to_string()
            };
            let mut brow = div().flex().flex_wrap().items_center().gap(px(8.0));
            if !self.app.server.ok && !b_loading && !b_asleep && !b_unloaded {
                brow = brow.child(
                    btn_compact(
                        "mm-b-start",
                        if b_pending { "Working…" } else { "Start Basalt" },
                        None,
                        true,
                        t,
                    )
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            cx.stop_propagation();
                            this.app.trigger_basalt_action("start");
                            cx.notify();
                        }),
                    ),
                );
            } else if b_asleep {
                brow = brow
                    .child(
                        btn_compact("mm-b-wake", "Wake", None, true, t).on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                cx.stop_propagation();
                                this.app.trigger_basalt_action("wake");
                                cx.notify();
                            }),
                        ),
                    )
                    .child(
                        btn_compact("mm-b-stop", "Stop", None, false, t).on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                cx.stop_propagation();
                                this.app.trigger_basalt_action("stop");
                                cx.notify();
                            }),
                        ),
                    );
            } else if b_unloaded {
                brow = brow
                    .child(
                        btn_compact("mm-b-load", "Load model", None, true, t).on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                cx.stop_propagation();
                                this.app.trigger_basalt_action("load");
                                cx.notify();
                            }),
                        ),
                    )
                    .child(
                        btn_compact("mm-b-stop", "Stop", None, false, t).on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                cx.stop_propagation();
                                this.app.trigger_basalt_action("stop");
                                cx.notify();
                            }),
                        ),
                    );
            } else if b_loading {
                brow = brow.child(
                    btn_compact("mm-b-stop", "Stop", None, false, t).on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            cx.stop_propagation();
                            this.app.trigger_basalt_action("stop");
                            cx.notify();
                        }),
                    ),
                );
            } else {
                if b_is_basalt {
                    brow = brow
                        .child(
                            btn_compact("mm-b-sleep", "Sleep", None, false, t).on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.app.trigger_basalt_action("sleep");
                                    cx.notify();
                                }),
                            ),
                        )
                        .child(
                            btn_compact("mm-b-unload", "Unload", None, false, t).on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.app.trigger_basalt_action("unload");
                                    cx.notify();
                                }),
                            ),
                        );
                }
                brow = brow.child(
                    btn_compact(
                        "mm-b-stop",
                        if b_pending { "Working…" } else { "Stop" },
                        None,
                        false,
                        t,
                    )
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            cx.stop_propagation();
                            this.app.trigger_basalt_action("stop");
                            cx.notify();
                        }),
                    ),
                );
            }
            card = card
                .child(hairline_h(t))
                .child(
                    div()
                        .text_size(px(T_CAPTION))
                        .text_color(t.muted)
                        .child(SharedString::from(status_txt)),
                )
                .child(brow);
        }

        let (obs_busy, local_busy, total_slots) = self.app.slot_telemetry();
        let timings = &self.app.last_timings;
        let kv_hit = (timings.cache_n + timings.prompt_n > 0).then(|| {
            let pct = (timings.cache_n as f64 * 100.0
                / (timings.cache_n + timings.prompt_n) as f64)
                .round() as u32;
            format!("{pct}%")
        });
        let speed = (timings.predicted_per_second > 0.5)
            .then(|| format!("{:.1} tok/s", timings.predicted_per_second));
        if total_slots > 0 || kv_hit.is_some() || speed.is_some() {
            let mut diag = div().flex().flex_col().gap(px(2.5));
            if total_slots > 0 {
                let slot_detail = format_popover_slot_detail(obs_busy, local_busy, total_slots);
                diag = diag.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .text_size(px(T_CAPTION))
                        .child(div().text_color(t.muted).child("Slots"))
                        .child(div().text_color(t.soft).child(SharedString::from(slot_detail))),
                );
            }
            if let Some(hit) = kv_hit {
                diag = diag.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .text_size(px(T_CAPTION))
                        .child(div().text_color(t.muted).child("KV cache hit"))
                        .child(div().text_color(t.ok).child(SharedString::from(hit))),
                );
            }
            if let Some(tps) = speed {
                diag = diag.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .text_size(px(T_CAPTION))
                        .child(div().text_color(t.muted).child("Throughput"))
                        .child(div().text_color(t.soft).child(SharedString::from(tps))),
                );
            }
            card = card.child(hairline_h(t)).child(diag);
        }

        card = card.child(hairline_h(t)).child(
            div()
                .id("mm-open-settings")
                .h(px(30.0))
                .px(px(8.0))
                .rounded(px(t.r_ctrl))
                .cursor_pointer()
                .hover(|s| s.bg(t.hover_side))
                .flex()
                .items_center()
                .gap(px(7.0))
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.app.composer.model_menu_open = false;
                        this.app.open_settings();
                        this.app.settings.tab = 0;
                        cx.notify();
                    }),
                )
                .child(icon(Ico::Gear, 14.0, t.muted))
                .child(
                    div()
                        .text_size(px(T_SMALL))
                        .text_color(t.soft)
                        .child("Model settings…"),
                ),
        );

        if let Some(target) = self.model_btn_bounds.get() {
            return anchored()
                .attach(target, Anchor::BottomRight)
                .anchor(Anchor::TopRight)
                .offset(point(px(0.0), px(6.0)))
                .snap_to_window_with_margin(Edges::all(px(12.0)))
                .child(card)
                .into_any_element();
        }
        let right_offset = if rp_shown { rp_w + 18.0 } else { 18.0 };
        div()
            .absolute()
            .top(px(52.0))
            .right(px(right_offset))
            .child(card)
            .into_any_element()
    }

    fn render_loop_popover(
        &mut self,
        rp_shown: bool,
        rp_w: f32,
        vw: f32,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let wd = self.app.cfg.workdir.clone();
        let (cur_mode, _) = self.app.effective_loop_mode_for(&wd);
        let (verify_lbl, verify_src) = self.app.effective_verify_for(&wd);
        let detected = (cur_mode != agent::LoopMode::Off)
            .then(|| {
                if verify_src == "off" {
                    Some("checks off".to_string())
                } else {
                    verify_lbl
                }
            })
            .flatten();

        let mut seg = div()
            .w_full()
            .h(px(32.0))
            .p(px(3.0))
            .rounded(px(t.r_ctrl))
            .bg(t.bg)
            .flex()
            .items_center()
            .gap(px(2.0));

        for m in agent::LoopMode::all() {
            let active = m == cur_mode;
            seg = seg.child(
                div()
                    .id(SharedString::from(format!("lm-{}", m.label())))
                    .flex_1()
                    .h_full()
                    .rounded(px(t.r_chip))
                    .cursor_pointer()
                    .bg(if active { t.sel_side } else { gpui::transparent_black() })
                    .hover(|s| s.bg(if active { t.sel_side } else { t.hover_side }))
                    .flex()
                    .items_center()
                    .justify_center()
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.app.set_active_loop_mode(m);
                            cx.notify();
                        }),
                    )
                    .child(
                        div()
                            .text_size(px(T_MICRO))
                            .font_weight(if active {
                                FontWeight::MEDIUM
                            } else {
                                FontWeight::NORMAL
                            })
                            .text_color(if active { t.ink } else { t.muted })
                            .child(m.label()),
                    ),
            );
        }

        let max_passes = self.app.cfg.loop_cfg.max_passes.clamp(2, 4);
        let passes_lbl = if cur_mode == agent::LoopMode::Race {
            "Candidates"
        } else {
            "Max passes"
        };
        let mut card = popover_card(324.0, t)
            .id("loop-popover-card")
            .p(px(12.0))
            .font_family(UI_FONT)
            .gap(px(8.0))
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                cx.stop_propagation();
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(T_CAPTION))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.muted)
                            .child("Multi-pass"),
                    )
                    .when_some(detected, |d, lbl| {
                        d.child(
                            div()
                                .text_size(px(T_CAPTION))
                                .text_color(t.faint)
                                .child(SharedString::from(lbl)),
                        )
                    }),
            )
            .child(seg)
            .child(
                div()
                    .min_h(px(46.0))
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(
                        div()
                            .text_size(px(T_SMALL))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.ink)
                            .child(cur_mode.label()),
                    )
                    .child(
                        div()
                            .text_size(px(T_CAPTION))
                            .line_height(px(16.5))
                            .text_color(t.muted)
                            .child(cur_mode.description()),
                    ),
            );

        if cur_mode != agent::LoopMode::Off {
            let mut p_row = div()
                .pt(px(2.0))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    div()
                        .text_size(px(T_CAPTION))
                        .text_color(t.muted)
                        .child(passes_lbl),
                );
            let mut pills = div()
                .h(px(28.0))
                .p(px(3.0))
                .rounded(px(t.r_ctrl))
                .bg(t.bg)
                .flex()
                .items_center()
                .gap(px(2.0));
            for n in [2usize, 3, 4] {
                let on = max_passes == n;
                pills = pills.child(
                    div()
                        .id(SharedString::from(format!("lm-pass-{n}")))
                        .w(px(28.0))
                        .h_full()
                        .rounded(px(t.r_chip))
                        .cursor_pointer()
                        .bg(if on { t.sel_side } else { gpui::transparent_black() })
                        .hover(|s| s.bg(if on { t.sel_side } else { t.hover_side }))
                        .flex()
                        .items_center()
                        .justify_center()
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.app.cfg.loop_cfg.max_passes = n;
                                this.app.save_settings_live();
                                cx.notify();
                            }),
                        )
                        .child(
                            div()
                                .text_size(px(T_CAPTION))
                                .font_weight(if on {
                                    FontWeight::MEDIUM
                                } else {
                                    FontWeight::NORMAL
                                })
                                .text_color(if on { t.ink } else { t.muted })
                                .child(SharedString::from(n.to_string())),
                        ),
                );
            }
            p_row = p_row.child(pills);
            card = card.child(p_row);
        }

        if let Some(target) = self.loop_btn_bounds.get() {
            return anchored()
                .attach(target, Anchor::TopLeft)
                .anchor(Anchor::BottomLeft)
                .offset(point(px(0.0), px(-6.0)))
                .snap_to_window_with_margin(Edges::all(px(12.0)))
                .child(card)
                .into_any_element();
        }
        let side_w = self.app.sidebar_width(vw);
        let center_w = (vw - side_w - if rp_shown { rp_w } else { 0.0 }).max(240.0);
        let pad_x = if vw < 640.0 { 14.0 } else { 28.0 };
        let lane_inner = (center_w - pad_x * 2.0).min(self.app.theme_ui.chat_max_w).max(200.0);
        let lane_left = side_w + (center_w - lane_inner) * 0.5;
        let max_left = (vw - 340.0).max(16.0);
        let left_offset = (lane_left + 32.0).clamp(16.0, max_left);
        div()
            .absolute()
            .bottom(px(92.0))
            .left(px(left_offset))
            .child(card)
            .into_any_element()
    }

    pub(crate) fn filtered_picker_entries(&self) -> Vec<PickerEntry> {
        let q = self.app.picker.query.trim().to_lowercase();
        let mut out = Vec::new();
        if q.is_empty()
            || "no project".contains(&q)
            || "without project".contains(&q)
            || "scratch".contains(&q)
            || "general".contains(&q)
        {
            out.push(PickerEntry::NoProject);
        }
        for p in &self.app.projects {
            if q.is_empty()
                || p.to_lowercase().contains(&q)
                || project_name(Some(p)).to_lowercase().contains(&q)
            {
                out.push(PickerEntry::Project(p.clone()));
            }
        }
        out
    }

    fn render_project_picker_popover(
        &mut self,
        rp_shown: bool,
        rp_w: f32,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let entries = self.filtered_picker_entries();
        let cur_wd = self.app.cfg.workdir.display().to_string();
        let no_proj_active = self.app.no_project_active;
        let sel = self
            .app
            .picker
            .sel
            .filter(|&idx| idx < entries.len());
        let has_projects_after_no_proj =
            entries.len() > 1 && matches!(entries.first(), Some(PickerEntry::NoProject));

        let mut list = div()
            .flex()
            .flex_col()
            .gap(px(2.0))
            .on_mouse_move(cx.listener(|this, _, _, cx| {
                if this.app.picker.sel.take().is_some() {
                    cx.notify();
                }
            }));

        if entries.is_empty() {
            list = list.child(
                div()
                    .py(px(14.0))
                    .flex()
                    .justify_center()
                    .text_size(px(T_CAPTION))
                    .text_color(t.faint)
                    .child("No matching projects"),
            );
        } else {
            for (i, entry) in entries.iter().enumerate() {
                let highlighted = sel == Some(i);
                match entry {
                    PickerEntry::NoProject => {
                        let active = no_proj_active;
                        list = list.child(
                            div()
                                .id("pp-row-none")
                                .w_full()
                                .px(px(10.0))
                                .py(px(7.0))
                                .rounded(px(t.r_ctrl))
                                .cursor_pointer()
                                .bg(if highlighted {
                                    t.sel_side
                                } else {
                                    gpui::transparent_black()
                                })
                                .hover(|s| {
                                    s.bg(if highlighted {
                                        t.sel_side
                                    } else {
                                        t.hover_side
                                    })
                                })
                                .flex()
                                .items_center()
                                .gap(px(10.0))
                                .on_mouse_down(
                                    gpui::MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.app.picker.open = false;
                                        this.app.picker.sel = None;
                                        let _ = this.app.open_new_no_project_thread();
                                        cx.notify();
                                    }),
                                )
                                .child(
                                    div()
                                        .size(px(22.0))
                                        .rounded(px(t.r_chip))
                                        .bg(t.chip_subtle)
                                        .flex_shrink_0()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .child(icon(
                                            Ico::CircleDot,
                                            12.5,
                                            if active { t.link_prose } else { t.muted },
                                        )),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .gap(px(1.5))
                                        .child(
                                            div()
                                                .truncate()
                                                .text_size(px(T_SMALL))
                                                .line_height(px(17.0))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(t.ink)
                                                .child("No project"),
                                        )
                                        .child(
                                            div()
                                                .truncate()
                                                .text_size(px(T_CAPTION))
                                                .line_height(px(15.0))
                                                .text_color(t.faint)
                                                .child("Quick chat without a workspace folder"),
                                        ),
                                )
                                .when(active, |d| d.child(icon(Ico::Check, 13.5, t.link_prose))),
                        );
                        if has_projects_after_no_proj {
                            list = list.child(div().py(px(3.0)).child(hairline_h(t)));
                        }
                    }
                    PickerEntry::Project(p) => {
                        let active = !no_proj_active && *p == cur_wd;
                        let pname = project_name(Some(p));
                        let path_pick = p.clone();
                        list = list.child(
                            div()
                                .id(SharedString::from(format!("pp-row-{i}")))
                                .w_full()
                                .px(px(10.0))
                                .py(px(7.0))
                                .rounded(px(t.r_ctrl))
                                .cursor_pointer()
                                .bg(if highlighted {
                                    t.sel_side
                                } else {
                                    gpui::transparent_black()
                                })
                                .hover(|s| {
                                    s.bg(if highlighted {
                                        t.sel_side
                                    } else {
                                        t.hover_side
                                    })
                                })
                                .flex()
                                .items_center()
                                .gap(px(10.0))
                                .on_mouse_down(
                                    gpui::MouseButton::Left,
                                    cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.app.picker.open = false;
                                        this.app.picker.sel = None;
                                        let _ = this.app.open_new_thread(&path_pick);
                                        cx.notify();
                                    }),
                                )
                                .child(monogram_tile(&pname, 22.0, t))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .gap(px(1.5))
                                        .child(
                                            div()
                                                .truncate()
                                                .text_size(px(T_SMALL))
                                                .line_height(px(17.0))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(t.ink)
                                                .child(SharedString::from(pname)),
                                        )
                                        .child(
                                            div()
                                                .truncate()
                                                .text_size(px(T_CAPTION))
                                                .line_height(px(15.0))
                                                .text_color(t.faint)
                                                .child(SharedString::from(p.clone())),
                                        ),
                                )
                                .when(active, |d| d.child(icon(Ico::Check, 13.5, t.link_prose))),
                        );
                    }
                }
            }
        }

        let card = popover_card(360.0, t)
            .id("project-picker-card")
            .p(px(10.0))
            .font_family(UI_FONT)
            .gap(px(8.0))
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                cx.stop_propagation();
            })
            .child(
                div()
                    .h(px(32.0))
                    .px(px(8.0))
                    .rounded(px(t.r_ctrl))
                    .bg(t.bg)
                    .border_1()
                    .border_color(with_alpha(
                        t.input_border,
                        if t.is_light { 135 } else { 90 },
                    ))
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(icon(Ico::Search, 13.0, t.faint))
                    .child(div().flex_1().min_w_0().child(self.picker_input.clone())),
            )
            .child(
                div()
                    .relative()
                    .w_full()
                    .child(
                        div()
                            .id("pp-scroll")
                            .max_h(px(268.0))
                            .overflow_y_scroll()
                            .track_scroll(&self.scroll_picker)
                            .child(list),
                    )
                    .when_some(
                        self.render_vscrollbar(ScrollbarTarget::ProjectPicker, t, cx),
                        |d, sb| d.child(sb),
                    ),
            )
            .child(hairline_h(t))
            .child(
                div()
                    .id("pp-add")
                    .h(px(32.0))
                    .px(px(10.0))
                    .rounded(px(t.r_ctrl))
                    .cursor_pointer()
                    .hover(|s| s.bg(t.hover_side))
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(|this, _, window, cx| {
                            cx.stop_propagation();
                            this.app.open_add_project(AddProjectOrigin::ProjectPicker);
                            let fh = this.add_project_input.read(cx).focus_handle(cx);
                            window.focus(&fh, cx);
                            cx.notify();
                        }),
                    )
                    .child(icon(Ico::FolderPlus, 14.0, t.muted))
                    .child(
                        div()
                            .text_size(px(T_SMALL))
                            .text_color(t.soft)
                            .child("Add project…"),
                    ),
            );

        if let Some(target) = self.picker_btn_bounds.get() {
            return anchored()
                .attach(target, Anchor::BottomLeft)
                .anchor(Anchor::TopLeft)
                .offset(point(px(0.0), px(8.0)))
                .snap_to_window_with_margin(Edges::all(px(12.0)))
                .child(card)
                .into_any_element();
        }
        let left_pad = self.app.sidebar_width(self.last_vw);
        let right_pad = if rp_shown { rp_w } else { 0.0 };
        div()
            .size_full()
            .pl(px(left_pad))
            .pr(px(right_pad))
            .flex()
            .items_center()
            .justify_center()
            .child(card)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::format_popover_slot_detail;

    #[test]
    fn popover_slot_details_explicitly_label_busy_slots() {
        assert_eq!(
            format_popover_slot_detail(Some(2), 1, 4),
            "2/4 server busy · 1 local busy"
        );
        assert_eq!(
            format_popover_slot_detail(None, 1, 4),
            "1 local busy · 4 total"
        );
    }
}
