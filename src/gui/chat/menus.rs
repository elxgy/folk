// Floating GPUI popovers: Multi-pass Loop switcher, Model & Basalt switcher, and Project Picker.
// Zero phantom scrollbars — lists only scroll when they actually exceed their cap.
use crate::gui::app::AddProjectOrigin;
use crate::gui::persistence::project_name;
use crate::gui::root::FolkRoot;
use crate::gui::theme::{icon, Ico, Theme, T_CAPTION, T_MICRO, T_SMALL, UI_FONT};
use crate::gui::ui_kit::{btn_compact, hairline_h, monogram_tile, popover_card};
use folk::agent;
use gpui::{div, prelude::*, px, AnyElement, Context, FontWeight, SharedString};

impl FolkRoot {
    pub(crate) fn render_floating_popovers(
        &mut self,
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
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.app.close_all_popups();
                    cx.notify();
                }),
            );

        if self.app.composer.model_menu_open {
            layer = layer.child(self.render_model_popover(t, cx));
        } else if self.app.composer.loop_menu_open {
            layer = layer.child(self.render_loop_popover(t, cx));
        } else if self.app.picker.open {
            layer = layer.child(self.render_project_picker_popover(t, cx));
        }

        Some(layer.into_any_element())
    }

    fn render_model_popover(&mut self, t: Theme, cx: &mut Context<Self>) -> AnyElement {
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
            .h(px(30.0))
            .p(px(2.0))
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
                        .id("mm-models-scroll")
                        .max_h(px(160.0))
                        .overflow_y_scroll()
                        .child(mlist),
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
                        .id("mm-presets-scroll")
                        .max_h(px(130.0))
                        .overflow_y_scroll()
                        .child(plist),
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
                let slots_s = if self.app.server.slots > 0 {
                    format!(" · {} slots", self.app.server.slots)
                } else {
                    String::new()
                };
                format!("Basalt · Ready{slots_s}")
            } else {
                "Basalt · Stopped".to_string()
            };
            let mut brow = div().flex().items_center().gap(px(6.0));
            if !self.app.server.ok && !b_loading {
                brow = brow.child(
                    btn_compact("mm-b-start", "Start", None, true, t).on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            cx.stop_propagation();
                            this.app.trigger_basalt_action("start");
                            cx.notify();
                        }),
                    ),
                );
            } else {
                if b_asleep || b_unloaded {
                    brow = brow.child(
                        btn_compact("mm-b-wake", "Wake", None, true, t).on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                cx.stop_propagation();
                                this.app.trigger_basalt_action("wake");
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

        let right_offset = if self.app.rp.open {
            self.app.rp.width.unwrap_or(384.0) + 18.0
        } else {
            18.0
        };
        div()
            .absolute()
            .top(px(52.0))
            .right(px(right_offset))
            .child(card)
            .into_any_element()
    }

    fn render_loop_popover(&mut self, t: Theme, cx: &mut Context<Self>) -> AnyElement {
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
            .h(px(30.0))
            .p(px(2.0))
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
                            this.app.composer.loop_menu_open = false;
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

        let card = popover_card(324.0, t)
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
                            .text_color(t.muted)
                            .child(cur_mode.description()),
                    ),
            );

        let left_offset = if self.app.side.open {
            self.app.side.width + 64.0
        } else {
            64.0
        };
        div()
            .absolute()
            .bottom(px(92.0))
            .left(px(left_offset))
            .child(card)
            .into_any_element()
    }

    fn render_project_picker_popover(&mut self, t: Theme, cx: &mut Context<Self>) -> AnyElement {
        let q = self.app.picker.query.trim().to_lowercase();
        let projects: Vec<String> = self
            .app
            .projects
            .iter()
            .filter(|p| {
                q.is_empty()
                    || p.to_lowercase().contains(&q)
                    || project_name(Some(p)).to_lowercase().contains(&q)
            })
            .cloned()
            .collect();
        let cur_wd = self.app.cfg.workdir.display().to_string();

        let mut list = div().flex().flex_col().gap(px(2.0));
        for (i, p) in projects.iter().enumerate() {
            let active = *p == cur_wd;
            let pname = project_name(Some(p));
            let path_pick = p.clone();
            list = list.child(
                div()
                    .id(SharedString::from(format!("pp-row-{i}")))
                    .h(px(34.0))
                    .px(px(8.0))
                    .rounded(px(t.r_ctrl))
                    .cursor_pointer()
                    .bg(if active { t.sel_side } else { gpui::transparent_black() })
                    .hover(|s| s.bg(if active { t.sel_side } else { t.hover_side }))
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.app.picker.open = false;
                            let _ = this.app.open_new_thread(&path_pick);
                            cx.notify();
                        }),
                    )
                    .child(monogram_tile(&pname, 18.0, t))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(T_SMALL))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(t.ink)
                                    .child(SharedString::from(pname)),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(10.5))
                                    .text_color(t.faint)
                                    .child(SharedString::from(p.clone())),
                            ),
                    )
                    .when(active, |d| d.child(icon(Ico::Check, 13.0, t.link_prose))),
            );
        }

        let card = popover_card(340.0, t)
            .id("project-picker-card")
            .p(px(10.0))
            .font_family(UI_FONT)
            .gap(px(8.0))
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                cx.stop_propagation();
            })
            .child(
                div()
                    .h(px(30.0))
                    .px(px(8.0))
                    .rounded(px(t.r_ctrl))
                    .bg(t.bg)
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(icon(Ico::Search, 13.0, t.faint))
                    .child(div().flex_1().min_w_0().child(self.picker_input.clone())),
            )
            .child(
                div()
                    .id("pp-scroll")
                    .max_h(px(220.0))
                    .overflow_y_scroll()
                    .child(list),
            )
            .child(hairline_h(t))
            .child(
                div()
                    .id("pp-add")
                    .h(px(28.0))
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
                            this.app.open_add_project(AddProjectOrigin::ProjectPicker);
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

        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .child(card)
            .into_any_element()
    }
}
