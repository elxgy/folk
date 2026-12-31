// Settings: Model & server page (separated into Server, Multi-pass, Oracle, and Web research
// section cards matching classic Folk and T3 Settings).
use super::{field_box, oracle_variant_label, section_card, seg_pill, seg_track, settings_row};
use crate::gui::persistence::{load_pi_presets, PresetEntry};
use crate::gui::root::FolkRoot;
use crate::gui::theme::{
    fmt_k, icon, spx as px, with_alpha, Ico, Theme, MONO_FONT, T_CAPTION, T_MICRO, T_SMALL,
};
use crate::gui::ui_kit::{arc_spinner, bounds_probe, btn, btn_destructive, hairline_h};
use folk::agent;
use gpui::{div, prelude::*, AnyElement, Context, Focusable, FontWeight, SharedString};

impl FolkRoot {
    pub(super) fn render_settings_model(
        &mut self,
        content_w: f32,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let input_w = if content_w < 580.0 { 220.0 } else { 300.0 };
        let probe_pending = self.app.server.probe_pending;
        let phase = self.spinner_phase();
        let adv_open = self.app.settings.advanced_open.contains("server-adv");
        let api_revealed = self.app.settings.oracle_revealed;

        self.set_api_key
            .update(cx, |inp, cx| inp.set_masked(!api_revealed, cx));
        self.set_search_key
            .update(cx, |inp, cx| inp.set_masked(!api_revealed, cx));

        // --- Section 1: Server ---
        let mut server_card = div()
            .child(settings_row(
                "Base URL",
                "",
                field_box(self.set_base_url.clone(), input_w, t).into_any_element(),
                t,
            ))
            .child(hairline_h(t))
            .child(settings_row(
                "Model",
                "",
                field_box(self.set_model.clone(), input_w, t).into_any_element(),
                t,
            ));

        if self.app.server.probed_models.len() > 1 {
            let models: Vec<String> = self
                .app
                .server
                .probed_models
                .iter()
                .map(|m| m.id.clone())
                .collect();
            let mut mrow = div()
                .mt(px(-4.0))
                .pb(px(12.0))
                .flex()
                .flex_wrap()
                .justify_end()
                .gap(px(6.0));
            for (mi, mid) in models.into_iter().enumerate() {
                let active = self.app.cfg.model == mid;
                let pick = mid.clone();
                mrow = mrow.child(
                    div()
                        .id(SharedString::from(format!("set-pm-{mi}")))
                        .h(px(26.0))
                        .px(px(9.0))
                        .rounded(px(t.r_chip))
                        .cursor_pointer()
                        .bg(if active { t.sel_side } else { t.bg })
                        .hover(move |s| s.bg(if active { t.sel_side } else { t.hover_side }))
                        .flex()
                        .items_center()
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                this.app.cfg.model = pick.clone();
                                this.app.settings.model_field = pick.clone();
                                this.app.server.model = pick.clone();
                                this.app.save_settings_live();
                                this.app.toast("Model switched", false);
                                cx.notify();
                            }),
                        )
                        .child(
                            div()
                                .font_family(MONO_FONT)
                                .text_size(px(T_CAPTION))
                                .text_color(if active { t.ink } else { t.muted })
                                .child(SharedString::from(mid)),
                        ),
                );
            }
            server_card = server_card.child(mrow);
        }

        // Reasoning effort
        let cur_effort = self.app.settings.reasoning_effort_field.trim().to_string();
        let effort_opts: Vec<(&'static str, &'static str)> =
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
        let mut eff_seg = seg_track(t);
        for (lbl, val) in effort_opts {
            let active = cur_effort.eq_ignore_ascii_case(val);
            eff_seg = eff_seg.child(
                seg_pill(
                    SharedString::from(format!("set-eff-{lbl}")),
                    lbl,
                    active,
                    None,
                    t,
                )
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        this.app.settings.reasoning_effort_field = val.to_string();
                        this.app.commit_settings_fields();
                        cx.notify();
                    }),
                ),
            );
        }
        server_card = server_card.child(hairline_h(t)).child(settings_row(
            "Reasoning effort",
            "Default for new threads. Projects can override it.",
            eff_seg.into_any_element(),
            t,
        ));

        // Connection + Basalt lifecycle
        let h_opt = self.app.server.health.clone();
        let b_loading = h_opt.as_ref().is_some_and(|h| h.loading || h.starting);
        let b_asleep = h_opt.as_ref().is_some_and(|h| h.asleep);
        let b_is_basalt = h_opt.as_ref().is_some_and(|h| h.is_basalt);
        let b_loaded = h_opt.as_ref().is_some_and(|h| h.loaded);
        let b_unloaded = b_is_basalt && !b_loaded && !b_loading && !b_asleep;
        let is_local = agent::is_local_url(&self.app.cfg.base_url);
        let conn_desc = if b_loading {
            match h_opt.as_ref().and_then(|h| h.percent) {
                Some(p) => format!("Basalt loading model ({p}%)…"),
                None => "Basalt starting…".to_string(),
            }
        } else if b_asleep {
            format!("{} · asleep (VRAM freed)", self.app.server.model)
        } else if b_unloaded {
            format!("{} · unloaded (VRAM free)", self.app.server.model)
        } else if self.app.server.ok {
            let mut parts = vec![self.app.server.model.clone()];
            if self.app.server.ctx_window > 0 {
                parts.push(format!("{} tok", fmt_k(self.app.server.ctx_window)));
            }
            let (busy, total) = self.app.live_slot_usage();
            if total > 0 {
                if busy > 0 {
                    parts.push(format!("{}/{total} slots free", total.saturating_sub(busy)));
                } else {
                    parts.push(format!("{total} slot{}", if total == 1 { "" } else { "s" }));
                }
            }
            parts.join(" · ")
        } else {
            String::new()
        };
        let (dot_col, state_txt, state_col) = if b_loading {
            (t.warn, "Loading…", t.warn)
        } else if b_asleep {
            (t.warn, "Asleep", t.warn)
        } else if b_unloaded {
            (t.warn, "Unloaded", t.warn)
        } else if probe_pending {
            (t.link, "Probing…", t.muted)
        } else if self.app.server.ok {
            (t.ok, "Connected", t.soft)
        } else {
            (t.red, "Offline", t.red)
        };

        let mut conn_ctrl = div().flex().items_center().gap(px(10.0)).child(
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .child(if probe_pending {
                    arc_spinner(12.0, 1.5, phase, t.muted).into_any_element()
                } else {
                    div()
                        .size(px(7.0))
                        .rounded_full()
                        .bg(dot_col)
                        .into_any_element()
                })
                .child(
                    div()
                        .text_size(px(T_MICRO))
                        .text_color(state_col)
                        .child(state_txt),
                ),
        );

        let b_pending = self.app.server.basalt_action_pending;
        if is_local && (self.app.server.basalt_bin_present || b_is_basalt) {
            let act_opt: Option<(&'static str, &'static str)> = if !self.app.server.ok
                && !b_loading
                && !b_asleep
                && !b_unloaded
                && self.app.server.basalt_bin_present
            {
                Some(("Start", "start"))
            } else if b_asleep {
                Some(("Wake", "wake"))
            } else if b_unloaded {
                Some(("Load", "load"))
            } else if self.app.server.ok && b_is_basalt {
                Some(("Sleep", "sleep"))
            } else {
                None
            };
            if let Some((lbl, act)) = act_opt {
                conn_ctrl = conn_ctrl.child(
                    btn(
                        SharedString::from(format!("set-basalt-{act}")),
                        lbl,
                        None,
                        false,
                        !b_pending,
                        t,
                    )
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            this.app.trigger_basalt_action(act);
                            cx.notify();
                        }),
                    ),
                );
            }
        }
        conn_ctrl = conn_ctrl.child(
            btn(
                "set-detect",
                "Detect",
                Some(Ico::Refresh),
                false,
                !self.app.server.probe_explicit,
                t,
            )
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.app.commit_settings_fields();
                    let base = this.app.cfg.base_url.clone();
                    this.app.start_probe(&base, true, "Connection checked");
                    cx.notify();
                }),
            ),
        );
        server_card = server_card.child(hairline_h(t)).child(settings_row(
            "Connection",
            conn_desc,
            conn_ctrl.into_any_element(),
            t,
        ));

        // Presets
        let presets = self.app.presets.clone();
        let pi_exists = self.app.settings.pi_presets_available;
        let mut preset_ctrl = div().flex().flex_wrap().items_center().justify_end().gap(px(8.0));
        for (pi, p) in presets.into_iter().enumerate() {
            let active_p = p.base_url == self.app.cfg.base_url && p.model == self.app.cfg.model;
            let p_apply = p.clone();
            preset_ctrl = preset_ctrl.child(
                div()
                    .id(SharedString::from(format!("set-pre-{pi}")))
                    .h(px(32.0))
                    .pl(px(10.0))
                    .pr(px(5.0))
                    .rounded(px(t.r_ctrl))
                    .cursor_pointer()
                    .bg(if active_p { t.sel_side } else { t.bg })
                    .hover(move |s| s.bg(if active_p { t.sel_side } else { t.hover_side }))
                    .flex()
                    .items_center()
                    .gap(px(5.0))
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            this.app.apply_preset_entry(&p_apply);
                            cx.notify();
                        }),
                    )
                    .child(
                        div()
                            .text_size(px(T_CAPTION))
                            .font_weight(if active_p {
                                FontWeight::MEDIUM
                            } else {
                                FontWeight::NORMAL
                            })
                            .text_color(if active_p { t.ink } else { t.soft })
                            .child(SharedString::from(p.label)),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("set-pre-del-{pi}")))
                            .size(px(18.0))
                            .rounded(px(t.r_chip))
                            .hover(|s| s.bg(with_alpha(t.red, 36)))
                            .flex()
                            .items_center()
                            .justify_center()
                            .on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    if pi < this.app.presets.len() {
                                        this.app.presets.remove(pi);
                                        this.app.save_settings_live();
                                        this.app.toast("Preset removed", false);
                                        cx.notify();
                                    }
                                }),
                            )
                            .child(icon(Ico::X, 10.5, t.muted)),
                    ),
            );
        }
        preset_ctrl = preset_ctrl.child(
            btn("set-save-preset", "Save", None, false, true, t).on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.app.commit_settings_fields();
                    let port_tag = this
                        .app
                        .cfg
                        .base_url
                        .rsplit(':')
                        .next()
                        .and_then(|r| r.split('/').next())
                        .unwrap_or("");
                    let label =
                        if !port_tag.is_empty() && port_tag.chars().all(|c| c.is_ascii_digit()) {
                            format!("{} · {}", this.app.cfg.model, port_tag)
                        } else {
                            this.app.cfg.model.clone()
                        };
                    let entry = PresetEntry {
                        label,
                        base_url: this.app.cfg.base_url.clone(),
                        model: this.app.cfg.model.clone(),
                    };
                    if !this
                        .app
                        .presets
                        .iter()
                        .any(|e| e.base_url == entry.base_url && e.model == entry.model)
                    {
                        this.app.presets.push(entry);
                        this.app.save_settings_live();
                        this.app.toast("Preset saved", false);
                    } else {
                        this.app.toast("Preset already exists", false);
                    }
                    cx.notify();
                }),
            ),
        );
        if pi_exists {
            preset_ctrl = preset_ctrl.child(
                btn("set-import-pi", "Import Pi", None, false, true, t).on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        let imported = load_pi_presets();
                        let mut added = 0usize;
                        for p in imported {
                            if !this
                                .app
                                .presets
                                .iter()
                                .any(|e| e.base_url == p.base_url && e.model == p.model)
                            {
                                this.app.presets.push(p);
                                added += 1;
                            }
                        }
                        if added > 0 {
                            this.app.save_settings_live();
                            this.app
                                .toast(&format!("Imported {added} preset(s) from Pi"), false);
                        } else {
                            this.app
                                .toast("No new presets found in ~/.pi/agent/models.json", false);
                        }
                        cx.notify();
                    }),
                ),
            );
        }

        server_card = server_card.child(hairline_h(t)).child(settings_row(
            "Presets",
            "",
            preset_ctrl.into_any_element(),
            t,
        ));

        // Advanced disclosure row inside Server card
        server_card = server_card.child(hairline_h(t)).child(
            div()
                .w_full()
                .py(px(10.0))
                .flex()
                .items_center()
                .child(
                    div()
                        .id("set-adv-toggle")
                        .h(px(28.0))
                        .px(px(8.0))
                        .ml(px(-8.0))
                        .rounded(px(t.r_ctrl))
                        .cursor_pointer()
                        .hover(|s| s.bg(t.hover_side))
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                if this.app.settings.advanced_open.contains("server-adv") {
                                    this.app.settings.advanced_open.remove("server-adv");
                                } else {
                                    this.app.settings.advanced_open.insert("server-adv".into());
                                }
                                cx.notify();
                            }),
                        )
                        .child(icon(
                            if adv_open { Ico::ChevDown } else { Ico::ChevRight },
                            13.0,
                            if adv_open { t.ink } else { t.muted },
                        ))
                        .child(
                            div()
                                .text_size(px(T_MICRO))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(if adv_open { t.ink } else { t.muted })
                                .child("Advanced"),
                        ),
                ),
        );

        if adv_open {
            let compact_on = self.app.cfg.compact;
            let key_w = (input_w - 72.0).max(140.0);
            let compact_seg = seg_track(t)
                .child(
                    seg_pill("set-cmp-on", "On", compact_on, Some(54.0), t).on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.app.cfg.compact = true;
                            this.app.save_settings_live();
                            cx.notify();
                        }),
                    ),
                )
                .child(
                    seg_pill("set-cmp-off", "Off", !compact_on, Some(54.0), t).on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.app.cfg.compact = false;
                            this.app.save_settings_live();
                            cx.notify();
                        }),
                    ),
                );
            server_card = server_card
                .child(hairline_h(t))
                .child(settings_row(
                    "API key",
                    "Optional bearer token for remote endpoints",
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(field_box(self.set_api_key.clone(), key_w, t))
                        .child(
                            btn(
                                "set-key-reveal",
                                if api_revealed { "Hide" } else { "Show" },
                                None,
                                false,
                                true,
                                t,
                            )
                            .on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.app.settings.oracle_revealed =
                                        !this.app.settings.oracle_revealed;
                                    cx.notify();
                                }),
                            ),
                        )
                        .into_any_element(),
                    t,
                ))
                .child(hairline_h(t))
                .child(settings_row(
                    "Max tokens",
                    "",
                    field_box(self.set_max_tokens.clone(), input_w, t).into_any_element(),
                    t,
                ))
                .child(hairline_h(t))
                .child(settings_row(
                    "Max turns",
                    "",
                    field_box(self.set_max_turns.clone(), input_w, t).into_any_element(),
                    t,
                ))
                .child(hairline_h(t))
                .child(settings_row(
                    "Temperature",
                    "",
                    field_box(self.set_temperature.clone(), input_w, t).into_any_element(),
                    t,
                ))
                .child(hairline_h(t))
                .child(settings_row(
                    "Auto-compact",
                    "Summarize older turns near context limit",
                    compact_seg.into_any_element(),
                    t,
                ))
                .child(hairline_h(t))
                .child(settings_row(
                    "Compact threshold",
                    "0 = auto (adaptive, ~85% of window)",
                    field_box(self.set_compact_threshold.clone(), input_w, t).into_any_element(),
                    t,
                ));
        }

        let server_section = section_card("Server", "", server_card, t);

        // --- Section 2: Multi-pass ---
        let cur_mode = self.app.cfg.loop_cfg.mode;
        let mut loop_seg = seg_track(t);
        for (lbl, mode) in [
            ("Single", agent::LoopMode::Off),
            ("Auto", agent::LoopMode::Auto),
            ("Critique", agent::LoopMode::Deep),
            ("Parallel", agent::LoopMode::Race),
        ] {
            let active = cur_mode == mode;
            loop_seg = loop_seg.child(
                seg_pill(
                    SharedString::from(format!("set-lm-{lbl}")),
                    lbl,
                    active,
                    None,
                    t,
                )
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        this.app.cfg.loop_cfg.mode = mode;
                        this.app.save_settings_live();
                        cx.notify();
                    }),
                ),
            );
        }

        let cur_passes = self.app.cfg.loop_cfg.max_passes.clamp(2, 4);
        let mut passes_seg = seg_track(t);
        for (lbl, count) in [("2×", 2usize), ("3×", 3), ("4×", 4)] {
            let active = cur_passes == count;
            passes_seg = passes_seg.child(
                seg_pill(
                    SharedString::from(format!("set-lp-{count}")),
                    lbl,
                    active,
                    Some(46.0),
                    t,
                )
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        this.app.cfg.loop_cfg.max_passes = count;
                        this.app.save_settings_live();
                        cx.notify();
                    }),
                ),
            );
        }

        let multipass_section = section_card(
            "Multi-pass",
            "Background harness passes and automatic static checks on edits",
            div()
                .child(settings_row(
                    "Pass mode",
                    "Auto statically checks touched files and opens a fresh-context second look on substantial work.",
                    loop_seg.into_any_element(),
                    t,
                ))
                .child(hairline_h(t))
                .child(settings_row(
                    "Max passes",
                    "Upper bound on background retry or parallel worktree passes",
                    passes_seg.into_any_element(),
                    t,
                )),
            t,
        );

        // --- Section 3: Oracle ---
        let oracle_mode = self.app.cfg.oracle.mode.clone();
        let oracle_probing = self.app.oracle.probe_pending;
        let oracle_err = self.app.oracle.probe_error.clone();
        let oracle_cat = self.app.oracle.catalog.clone();
        let oracle_status = if oracle_probing {
            "Probing OpenCode CLI…".to_string()
        } else if let Some(ref cat) = oracle_cat {
            let n = cat.models.len();
            if cat.version.is_empty() {
                format!("{n} model{}", if n == 1 { "" } else { "s" })
            } else {
                format!(
                    "v{} · {n} model{}",
                    cat.version,
                    if n == 1 { "" } else { "s" }
                )
            }
        } else if let Some(ref err) = oracle_err {
            err.lines().next().unwrap_or(err.as_str()).trim().to_string()
        } else {
            "Not probed yet".to_string()
        };

        let oracle_model_val = self.app.cfg.oracle.model.clone();
        let (oracle_base, oracle_variant) = agent::split_oracle_model_variant(&oracle_model_val);
        let oracle_base_owned = oracle_base.to_string();
        let oracle_variant_owned = oracle_variant.map(str::to_string);
        let oracle_default_slug = oracle_cat.as_ref().and_then(|c| c.default_model.clone());
        let oracle_matched = oracle_cat.as_ref().and_then(|c| {
            let target = if !oracle_base_owned.is_empty() {
                oracle_base_owned.as_str()
            } else {
                c.default_model.as_deref()?
            };
            c.models.iter().find(|m| m.slug == target).cloned()
        });
        let oracle_variants: Vec<String> = oracle_matched
            .as_ref()
            .map(|m| m.variants.clone())
            .unwrap_or_default();
        let oracle_agents: Vec<agent::OpenCodeAgentInfo> = oracle_cat
            .as_ref()
            .map(|c| c.agents.clone())
            .unwrap_or_default();
        let oracle_agent_val = self.app.cfg.oracle.agent.clone();

        let mut or_seg = seg_track(t);
        for (lbl, val) in [("Off", "off"), ("Confirm", "confirm"), ("Auto", "auto")] {
            let active = oracle_mode == val;
            or_seg = or_seg.child(
                seg_pill(
                    SharedString::from(format!("set-or-{val}")),
                    lbl,
                    active,
                    Some(68.0),
                    t,
                )
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        this.app.cfg.oracle.mode = val.to_string();
                        if val == "off" {
                            this.app.oracle.picker_open = false;
                            this.app.oracle.filter.clear();
                        }
                        this.app.save_settings_live();
                        if val != "off" && !this.app.oracle.probed_once {
                            this.app.start_oracle_probe(false);
                        }
                        cx.notify();
                    }),
                ),
            );
        }

        let mut oracle_card = div().child(settings_row(
            "Oracle mode",
            "Confirm shows an inline approval card before spending tokens",
            or_seg.into_any_element(),
            t,
        ));

        if oracle_mode != "off" {
            let (or_dot, or_state, or_state_col) = if oracle_probing {
                (t.link, "Probing…", t.muted)
            } else if oracle_cat.is_some() {
                (t.ok, "Ready", t.soft)
            } else if oracle_err.is_some() {
                (t.red, "Unavailable", t.red)
            } else {
                (t.faint, "Idle", t.muted)
            };

            oracle_card = oracle_card
                .child(hairline_h(t))
                .child(settings_row(
                    "OpenCode",
                    oracle_status,
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.0))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .child(if oracle_probing {
                                    arc_spinner(12.0, 1.5, phase, t.muted).into_any_element()
                                } else {
                                    div()
                                        .size(px(7.0))
                                        .rounded_full()
                                        .bg(or_dot)
                                        .into_any_element()
                                })
                                .child(
                                    div()
                                        .text_size(px(T_MICRO))
                                        .text_color(or_state_col)
                                        .child(or_state),
                                ),
                        )
                        .child(
                            btn(
                                "set-or-probe",
                                "Refresh",
                                Some(Ico::Refresh),
                                false,
                                !oracle_probing,
                                t,
                            )
                            .on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.app.start_oracle_probe(true);
                                    cx.notify();
                                }),
                            ),
                        )
                        .into_any_element(),
                    t,
                ));

            // Oracle model dropdown trigger (replaces open text box + chip pile)
            let picker_open = self.app.oracle.picker_open;
            let model_desc = if oracle_base_owned.is_empty() {
                if let Some(ref def_slug) = oracle_default_slug {
                    format!("Using OpenCode default ({def_slug})")
                } else {
                    "Using OpenCode's default model".to_string()
                }
            } else if let Some(ref m) = oracle_matched {
                format!("{} · {}", m.provider, m.slug)
            } else if oracle_cat.as_ref().is_some_and(|c| !c.models.is_empty()) {
                "Custom slug — click to pick from OpenCode".to_string()
            } else {
                "Configured OpenCode model slug".to_string()
            };
            let model_label = if oracle_base_owned.is_empty() {
                if let Some(ref dm) = oracle_matched {
                    if let Some(ref var) = oracle_variant_owned {
                        format!("Default ({}) · {}", dm.name, oracle_variant_label(var))
                    } else {
                        format!("Default ({})", dm.name)
                    }
                } else {
                    "OpenCode default".to_string()
                }
            } else if let Some(ref m) = oracle_matched {
                if let Some(ref var) = oracle_variant_owned {
                    format!("{} · {}", m.name, oracle_variant_label(var))
                } else {
                    m.name.clone()
                }
            } else {
                oracle_model_val.clone()
            };

            let model_trigger = div()
                .id("oracle-model-trigger")
                .relative()
                .w(px(input_w))
                .h(px(34.0))
                .px(px(11.0))
                .rounded(px(t.r_ctrl))
                .bg(if picker_open { t.sel_side } else { t.bg })
                .cursor_pointer()
                .hover(move |s| s.bg(if picker_open { t.sel_side } else { t.hover_side }))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(|this, _, window, cx| {
                        cx.stop_propagation();
                        let next = !this.app.oracle.picker_open;
                        this.app.oracle.picker_open = next;
                        this.app.oracle.filter.clear();
                        this.app.oracle.picker_sel = if next {
                            this.initial_oracle_picker_sel()
                        } else {
                            0
                        };
                        if next {
                            if !this.app.oracle.probed_once && !this.app.oracle.probe_pending {
                                this.app.start_oracle_probe(false);
                            }
                            let fh = this.set_oracle_filter.read(cx).focus_handle(cx);
                            window.focus(&fh, cx);
                        }
                        cx.notify();
                    }),
                )
                .child(bounds_probe(self.oracle_btn_bounds.clone()))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(T_SMALL))
                        .font_weight(if picker_open {
                            FontWeight::MEDIUM
                        } else {
                            FontWeight::NORMAL
                        })
                        .text_color(t.ink)
                        .child(SharedString::from(model_label)),
                )
                .child(icon(
                    if picker_open {
                        Ico::ChevUp
                    } else {
                        Ico::ChevDown
                    },
                    13.0,
                    t.muted,
                ));

            oracle_card = oracle_card.child(hairline_h(t)).child(settings_row(
                "Oracle model",
                model_desc,
                model_trigger.into_any_element(),
                t,
            ));

            // Oracle reasoning variant selector (shown when the chosen model advertises variants)
            if !oracle_variants.is_empty() {
                let cur_var = oracle_variant_owned.as_deref().unwrap_or("");
                let mut var_seg = seg_track(t);
                let mut var_opts: Vec<(String, String)> =
                    vec![("Default".to_string(), String::new())];
                for v in &oracle_variants {
                    var_opts.push((oracle_variant_label(v), v.clone()));
                }
                for (vi, (lbl, vval)) in var_opts.into_iter().enumerate() {
                    let active = cur_var.eq_ignore_ascii_case(&vval);
                    let target_base = if !oracle_base_owned.is_empty() {
                        oracle_base_owned.clone()
                    } else {
                        oracle_default_slug.clone().unwrap_or_default()
                    };
                    let keep_empty_base = oracle_base_owned.is_empty();
                    var_seg = var_seg.child(
                        seg_pill(
                            SharedString::from(format!("set-or-var-{vi}")),
                            lbl,
                            active,
                            None,
                            t,
                        )
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                let next = if vval.is_empty() {
                                    if keep_empty_base {
                                        String::new()
                                    } else {
                                        target_base.clone()
                                    }
                                } else if !target_base.is_empty() {
                                    agent::format_oracle_model_variant(&target_base, Some(&vval))
                                } else {
                                    String::new()
                                };
                                this.app.cfg.oracle.model = next.clone();
                                this.app.oracle.model_field = next;
                                this.app.save_settings_live();
                                cx.notify();
                            }),
                        ),
                    );
                }
                oracle_card = oracle_card.child(hairline_h(t)).child(settings_row(
                    "Oracle reasoning",
                    "Reasoning effort variant sent to OpenCode",
                    var_seg.into_any_element(),
                    t,
                ));
            }

            // Read-only agent: clean segmented selector when OpenCode lists agents, else text field
            let ro_agents: Vec<&agent::OpenCodeAgentInfo> =
                oracle_agents.iter().filter(|a| a.read_only).collect();
            let active_is_non_ro = !oracle_agent_val.is_empty()
                && !oracle_agents.is_empty()
                && !ro_agents.iter().any(|a| a.id == oracle_agent_val);
            if !ro_agents.is_empty() || (!oracle_agents.is_empty() && !oracle_agent_val.is_empty()) {
                let mut agent_opts: Vec<(String, String)> =
                    vec![("Default".to_string(), String::new())];
                for a in &ro_agents {
                    let lbl = if a.name.chars().all(|c| !c.is_uppercase()) {
                        let mut chs = a.name.chars();
                        match chs.next() {
                            Some(first) => first.to_uppercase().collect::<String>() + chs.as_str(),
                            None => a.name.clone(),
                        }
                    } else {
                        a.name.clone()
                    };
                    agent_opts.push((lbl, a.id.clone()));
                }
                if !oracle_agent_val.is_empty()
                    && !ro_agents.iter().any(|a| a.id == oracle_agent_val)
                {
                    agent_opts.push((oracle_agent_val.clone(), oracle_agent_val.clone()));
                }
                let mut ag_seg = seg_track(t);
                for (ai, (lbl, aval)) in agent_opts.into_iter().enumerate() {
                    let active = oracle_agent_val == aval;
                    ag_seg = ag_seg.child(
                        seg_pill(
                            SharedString::from(format!("set-or-ag-{ai}")),
                            lbl,
                            active,
                            None,
                            t,
                        )
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                this.app.cfg.oracle.agent = aval.clone();
                                this.app.oracle.agent_field = aval.clone();
                                this.app.save_settings_live();
                                cx.notify();
                            }),
                        ),
                    );
                }
                let ag_desc = if active_is_non_ro {
                    "Selected agent may edit files — prefer Plan"
                } else {
                    "Read-only OpenCode agent used for consultations"
                };
                oracle_card = oracle_card.child(hairline_h(t)).child(settings_row(
                    "Read-only agent",
                    ag_desc,
                    ag_seg.into_any_element(),
                    t,
                ));
            } else {
                oracle_card = oracle_card.child(hairline_h(t)).child(settings_row(
                    "Read-only agent",
                    "Optional OpenCode agent name (e.g. plan)",
                    field_box(self.set_oracle_agent.clone(), input_w, t).into_any_element(),
                    t,
                ));
            }

            oracle_card = oracle_card.child(hairline_h(t)).child(settings_row(
                "Max calls / run",
                "Budget cap for automatic advisor escalations",
                field_box(self.set_oracle_max_calls.clone(), 120.0, t).into_any_element(),
                t,
            ));
        }

        let oracle_section = section_card(
            "Oracle",
            "Optional read-only advisor via OpenCode CLI",
            oracle_card,
            t,
        );

        // --- Section 4: Web research ---
        let cur_prov = self.app.cfg.search_provider.clone();
        let active_prov = match cur_prov.trim() {
            "" | "auto" | "searxng" => "searxng",
            other => other,
        };
        let mut ws_seg = seg_track(t);
        for (lbl, val) in [
            ("SearXNG", "searxng"),
            ("Brave", "brave"),
            ("Tavily", "tavily"),
            ("Exa", "exa"),
        ] {
            let active = active_prov == val;
            ws_seg = ws_seg.child(
                seg_pill(
                    SharedString::from(format!("set-ws-{lbl}")),
                    lbl,
                    active,
                    None,
                    t,
                )
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        if this.app.cfg.search_provider != val {
                            this.app.cfg.search_api_key.clear();
                            this.app.settings.search_api_key_field.clear();
                            this.app.cfg.search_provider = val.to_string();
                            this.app.cfg.apply_search_env(|key| match key {
                                "BRAVE_API_KEY" | "TAVILY_API_KEY" | "EXA_API_KEY" => agent::env_var(key),
                                _ => None,
                            });
                            this.app.settings.search_api_key_field = this.app.cfg.search_api_key.clone();
                        }
                        if val == "searxng" && this.app.cfg.search_url.trim().is_empty() {
                            this.app.cfg.search_url = agent::DEFAULT_SEARXNG_URL.to_string();
                            this.app.settings.search_url_field = this.app.cfg.search_url.clone();
                        }
                        this.app.save_settings_live();
                        if val == "searxng" && !this.app.demo.mode {
                            this.app.start_searxng_probe();
                        }
                        cx.notify();
                    }),
                ),
            );
        }

        let prov_desc = if active_prov == "searxng" {
            "Folk-managed local SearXNG metasearch (default). Auto-starts on first search with zero API keys."
        } else {
            "External search API backend (requires an API key below)."
        };
        let mut web_card = div().child(settings_row(
            "Search provider",
            prov_desc,
            ws_seg.into_any_element(),
            t,
        ));

        if active_prov == "searxng" {
            let sx_url = agent::normalized_searxng_url(&self.app.cfg.search_url);
            let sx_local = agent::is_local_searxng_url(&sx_url);
            let sx_pending = self.app.searxng.action_pending;
            let sx_probing = self.app.searxng.probe_pending;
            let sx_status = self.app.searxng.status.as_ref().filter(|s| s.url == sx_url);
            let (sx_installed, sx_running, sx_pid) = match sx_status {
                Some(ref st) => (st.installed, st.running, st.managed_pid),
                None => (false, false, None),
            };

            let (dot_col, status_line) = if let Some(act) = sx_pending {
                let msg = match act {
                    "install" => "Installing managed SearXNG into ~/.folk/searxng…",
                    "start" => "Starting managed SearXNG…",
                    "stop" => "Stopping managed SearXNG…",
                    "remove" => "Removing managed SearXNG…",
                    _ => "Working…",
                };
                (t.warn, msg.to_string())
            } else if sx_probing && sx_status.is_none() {
                (t.muted, format!("Checking {sx_url}…"))
            } else if sx_running {
                let suffix = sx_pid.map(|p| format!(" (PID {p})")).unwrap_or_default();
                (t.ok, format!("Running at {sx_url}{suffix}"))
            } else if !sx_local {
                (
                    if self.app.searxng.probed_once {
                        t.red
                    } else {
                        t.muted
                    },
                    if sx_probing {
                        format!("Checking {sx_url}…")
                    } else {
                        format!("Remote endpoint {sx_url} not reachable")
                    },
                )
            } else if sx_installed {
                (
                    t.muted,
                    "Installed in ~/.folk/searxng · stopped (auto-starts on web_search)"
                        .to_string(),
                )
            } else {
                (
                    t.faint,
                    "Not installed yet · auto-installs in ~/.folk/searxng on first search"
                        .to_string(),
                )
            };

            let sx_controls: AnyElement = if let Some(act) = sx_pending {
                let lbl = match act {
                    "install" => "Installing…",
                    "start" => "Starting…",
                    "stop" => "Stopping…",
                    "remove" => "Removing…",
                    _ => "Working…",
                };
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(arc_spinner(12.0, 1.5, phase, t.muted))
                    .child(
                        div()
                            .text_size(px(T_MICRO))
                            .text_color(t.muted)
                            .child(lbl),
                    )
                    .into_any_element()
            } else if !sx_local || (sx_running && sx_pid.is_none()) || (sx_probing && sx_status.is_none()) {
                btn("set-sx-check", "Check", Some(Ico::Refresh), false, true, t)
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.app.commit_settings_fields();
                            this.app.start_searxng_probe();
                            cx.notify();
                        }),
                    )
                    .into_any_element()
            } else if sx_running {
                btn("set-sx-stop", "Stop", None, false, true, t)
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.app.trigger_searxng_action("stop");
                            cx.notify();
                        }),
                    )
                    .into_any_element()
            } else if sx_installed {
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        btn("set-sx-start", "Start", None, false, true, t).on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.app.commit_settings_fields();
                                this.app.trigger_searxng_action("start");
                                cx.notify();
                            }),
                        ),
                    )
                    .child(
                        btn_destructive("set-sx-rm", "Remove", t).on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.app.trigger_searxng_action("remove");
                                cx.notify();
                            }),
                        ),
                    )
                    .into_any_element()
            } else {
                btn("set-sx-install", "Install & Start", None, true, true, t)
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.app.commit_settings_fields();
                            this.app.trigger_searxng_action("install");
                            cx.notify();
                        }),
                    )
                    .into_any_element()
            };

            web_card = web_card
                .child(hairline_h(t))
                .child(
                    div()
                        .w_full()
                        .py(px(13.0))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(16.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(7.0))
                                        .child(
                                            div()
                                                .text_size(px(T_SMALL))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(t.ink)
                                                .child(if sx_local {
                                                    "Managed SearXNG"
                                                } else {
                                                    "SearXNG status"
                                                }),
                                        )
                                        .child(if sx_pending.is_some() || sx_probing {
                                            arc_spinner(10.5, 1.4, phase, t.muted).into_any_element()
                                        } else {
                                            div()
                                                .size(px(6.5))
                                                .rounded(px(99.0))
                                                .bg(dot_col)
                                                .into_any_element()
                                        }),
                                )
                                .child(
                                    div()
                                        .text_size(px(T_CAPTION))
                                        .text_color(t.muted)
                                        .child(SharedString::from(status_line)),
                                ),
                        )
                        .child(div().flex_shrink_0().child(sx_controls)),
                )
                .child(hairline_h(t))
                .child(settings_row(
                    "SearXNG URL",
                    "Localhost URL is managed by Folk; set a remote URL to use an external instance",
                    field_box(self.set_search_url.clone(), input_w, t).into_any_element(),
                    t,
                ));
        } else if matches!(active_prov, "brave" | "tavily" | "exa") {
            let key_w = (input_w - 72.0).max(140.0);
            web_card = web_card.child(hairline_h(t)).child(settings_row(
                "Search API key",
                "Stored locally in ~/.folk/settings.json",
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(field_box(self.set_search_key.clone(), key_w, t))
                    .child(
                        btn(
                            "set-ws-reveal",
                            if api_revealed { "Hide" } else { "Show" },
                            None,
                            false,
                            true,
                            t,
                        )
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.app.settings.oracle_revealed =
                                    !this.app.settings.oracle_revealed;
                                cx.notify();
                            }),
                        ),
                    )
                    .into_any_element(),
                t,
            ));
        }

        let web_section = section_card(
            "Web research",
            "Built-in web_fetch and web_search tools for the agent and subagents",
            web_card,
            t,
        );

        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(22.0))
            .child(server_section)
            .child(multipass_section)
            .child(oracle_section)
            .child(web_section)
            .into_any_element()
    }
}
