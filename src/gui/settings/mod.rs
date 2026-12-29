// Complete 5-tab GPUI Settings modal: Model & server (Basalt, Presets, Oracle, Web Search),
// Projects, Appearance (live 4 dual-mode themes + custom themes), Keyboard, and About.
use crate::gui::app::{dir_usage, AddProjectOrigin, FolkApp};
use crate::gui::persistence::{project_name, PresetEntry};
use crate::gui::root::FolkRoot;
use crate::gui::theme::{
    fmt_size, folk_mark, icon, with_alpha, Appearance, Ico, Theme, MONO_FONT, T_CAPTION, T_MICRO,
    T_SMALL, T_TITLE, T_UI, UI_FONT,
};
use crate::gui::ui_kit::{
    arc_spinner, btn, btn_compact, checkbox_box, hairline_h, icon_btn, modal_card, section_label,
};
use folk::agent;
use gpui::{div, prelude::*, px, AnyElement, Context, Entity, FontWeight, SharedString};
use crate::gui::ui_kit::TextInput;

impl FolkRoot {
    pub(crate) fn render_settings_modal(&mut self, t: Theme, cx: &mut Context<Self>) -> AnyElement {
        let tab = self.app.settings.tab;
        let tabs: [(u8, &'static str, Ico); 5] = [
            (0, "Model & server", Ico::Server),
            (1, "Projects", Ico::Folder),
            (2, "Appearance", Ico::Sliders),
            (3, "Keyboard", Ico::Keyboard),
            (4, "About", Ico::Info),
        ];

        let mut rail = div()
            .w(px(184.0))
            .flex_shrink_0()
            .pr(px(12.0))
            .border_r_1()
            .border_color(t.hair)
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(
                div()
                    .h(px(30.0))
                    .mb(px(6.0))
                    .px(px(8.0))
                    .rounded(px(t.r_ctrl))
                    .bg(t.bg)
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(icon(Ico::Search, 12.5, t.faint))
                    .child(div().flex_1().min_w_0().child(self.settings_search_input.clone())),
            );

        for (idx, lbl, ico) in tabs {
            let active = tab == idx;
            rail = rail.child(
                div()
                    .id(SharedString::from(format!("set-tab-{idx}")))
                    .h(px(32.0))
                    .px(px(9.0))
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
                            this.app.settings.tab = idx;
                            cx.notify();
                        }),
                    )
                    .child(icon(ico, 14.0, if active { t.ink } else { t.muted }))
                    .child(
                        div()
                            .text_size(px(T_SMALL))
                            .font_weight(if active {
                                FontWeight::MEDIUM
                            } else {
                                FontWeight::NORMAL
                            })
                            .text_color(if active { t.ink } else { t.soft })
                            .child(lbl),
                    ),
            );
        }

        let body = match tab {
            0 => self.render_settings_model(t, cx),
            1 => self.render_settings_projects(t, cx),
            2 => self.render_settings_appearance(t, cx),
            3 => self.render_settings_keyboard(t),
            _ => self.render_settings_about(t),
        };

        modal_card(760.0, t)
            .id("settings-modal")
            .h(px(600.0))
            .max_h(px(640.0))
            .p(px(18.0))
            .gap(px(12.0))
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(T_UI))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.ink)
                            .child("Settings"),
                    )
                    .child(
                        icon_btn("set-close", Ico::X, 26.0, 14.0, false, false, t).on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.app.close_settings();
                                cx.notify();
                            }),
                        ),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .gap(px(16.0))
                    .child(rail)
                    .child(
                        div()
                            .id("set-body-scroll")
                            .flex_1()
                            .min_w_0()
                            .min_h_0()
                            .overflow_y_scroll()
                            .track_scroll(&self.scroll_settings)
                            .pr(px(4.0))
                            .child(body),
                    ),
            )
            .into_any_element()
    }

    fn field_row(&self, label: &'static str, input: Entity<TextInput>, t: Theme) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(div().text_size(px(T_CAPTION)).text_color(t.muted).child(label))
            .child(
                div()
                    .h(px(32.0))
                    .px(px(9.0))
                    .rounded(px(t.r_ctrl))
                    .bg(t.bg)
                    .flex()
                    .items_center()
                    .child(input),
            )
            .into_any_element()
    }

    fn render_settings_model(&mut self, t: Theme, cx: &mut Context<Self>) -> AnyElement {
        let probe_pending = self.app.server.probe_pending;
        let phase = self.spinner_phase();
        let status_txt = if probe_pending {
            "Probing server…".to_string()
        } else if self.app.server.ok {
            let sl = if self.app.server.slots > 0 {
                format!(" · {} slots", self.app.server.slots)
            } else {
                String::new()
            };
            format!("Connected{sl}")
        } else {
            "Offline".to_string()
        };
        let adv_open = self.app.settings.advanced_open.contains("server-adv");
        let oracle_mode = self.app.cfg.oracle.mode.clone();
        let search_prov = self.app.cfg.search_provider.clone();
        let presets = self.app.presets.clone();

        let mut col = div().w_full().flex().flex_col().gap(px(12.0));

        // Local/Remote server fields
        col = col
            .child(section_label("Inference server", t))
            .child(self.field_row("Base URL", self.set_base_url.clone(), t))
            .child(self.field_row("Model", self.set_model.clone(), t))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(if probe_pending {
                                arc_spinner(12.0, 1.5, phase, t.link).into_any_element()
                            } else {
                                div()
                                    .size(px(7.0))
                                    .rounded(px(99.0))
                                    .bg(if self.app.server.ok { t.ok } else { t.red })
                                    .into_any_element()
                            })
                            .child(
                                div()
                                    .text_size(px(T_CAPTION))
                                    .text_color(t.muted)
                                    .child(SharedString::from(status_txt)),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                btn_compact("set-save-preset", "Save preset", None, false, t)
                                    .on_mouse_down(
                                        gpui::MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            this.app.commit_settings_fields();
                                            let label = this.app.cfg.model.clone();
                                            let entry = PresetEntry {
                                                label,
                                                base_url: this.app.cfg.base_url.clone(),
                                                model: this.app.cfg.model.clone(),
                                            };
                                            if !this.app.presets.contains(&entry) {
                                                this.app.presets.push(entry);
                                                this.app.save_settings_live();
                                                this.app.toast("Preset saved", false);
                                            }
                                            cx.notify();
                                        }),
                                    ),
                            )
                            .child(
                                btn_compact("set-test-srv", "Test connection", Some(Ico::Refresh), true, t)
                                    .on_mouse_down(
                                        gpui::MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            this.app.commit_settings_fields();
                                            let base = this.app.cfg.base_url.clone();
                                            this.app.start_probe(&base, true, "Connection checked");
                                            cx.notify();
                                        }),
                                    ),
                            ),
                    ),
            );

        // Saved presets chips
        if !presets.is_empty() {
            let mut prow = div().flex().flex_wrap().gap(px(5.0));
            for (pi, p) in presets.into_iter().enumerate() {
                let p_apply = p.clone();
                prow = prow.child(
                    div()
                        .id(SharedString::from(format!("set-pre-{pi}")))
                        .h(px(26.0))
                        .px(px(8.0))
                        .rounded(px(t.r_chip))
                        .bg(t.bg)
                        .cursor_pointer()
                        .hover(|s| s.bg(t.hover_side))
                        .flex()
                        .items_center()
                        .gap(px(6.0))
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
                                .text_color(t.soft)
                                .child(SharedString::from(p.label)),
                        ),
                );
            }
            col = col.child(prow);
        }

        // Advanced server parameters disclosure
        col = col.child(
            div()
                .id("set-adv-toggle")
                .cursor_pointer()
                .flex()
                .items_center()
                .gap(px(5.0))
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
                    12.0,
                    t.muted,
                ))
                .child(div().text_size(px(T_CAPTION)).text_color(t.muted).child("Advanced parameters")),
        );

        if adv_open {
            let compact_on = self.app.cfg.compact;
            col = col
                .child(self.field_row("API key", self.set_api_key.clone(), t))
                .child(
                    div()
                        .flex()
                        .gap(px(8.0))
                        .child(div().flex_1().child(self.field_row("Max tokens", self.set_max_tokens.clone(), t)))
                        .child(div().flex_1().child(self.field_row("Max turns", self.set_max_turns.clone(), t)))
                        .child(div().flex_1().child(self.field_row("Temperature", self.set_temperature.clone(), t))),
                )
                .child(
                    div()
                        .id("set-compact-toggle")
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.app.cfg.compact = !this.app.cfg.compact;
                                this.app.save_settings_live();
                                cx.notify();
                            }),
                        )
                        .child(checkbox_box(compact_on, t))
                        .child(div().text_size(px(T_SMALL)).text_color(t.soft).child("Auto-compact context")),
                );
        }

        // Oracle section
        let mut or_seg = div()
            .h(px(30.0))
            .p(px(2.0))
            .rounded(px(t.r_ctrl))
            .bg(t.bg)
            .flex()
            .gap(px(2.0));
        for (lbl, val) in [("Off", "off"), ("Confirm", "confirm"), ("Auto", "auto")] {
            let active = oracle_mode == val;
            or_seg = or_seg.child(
                div()
                    .id(SharedString::from(format!("set-or-{val}")))
                    .flex_1()
                    .h_full()
                    .rounded(px(t.r_chip))
                    .cursor_pointer()
                    .bg(if active { t.sel_side } else { gpui::transparent_black() })
                    .flex()
                    .items_center()
                    .justify_center()
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            this.app.cfg.oracle.mode = val.to_string();
                            this.app.save_settings_live();
                            cx.notify();
                        }),
                    )
                    .child(
                        div()
                            .text_size(px(T_MICRO))
                            .text_color(if active { t.ink } else { t.muted })
                            .child(lbl),
                    ),
            );
        }

        col = col
            .child(hairline_h(t))
            .child(section_label("Oracle escalation (read-only)", t))
            .child(or_seg)
            .when(oracle_mode != "off", |d| {
                d.child(self.field_row("Oracle model", self.set_oracle_model.clone(), t))
                    .child(
                        div()
                            .flex()
                            .gap(px(8.0))
                            .child(div().flex_1().child(self.field_row("Agent", self.set_oracle_agent.clone(), t)))
                            .child(div().w(px(120.0)).child(self.field_row("Max calls", self.set_oracle_max_calls.clone(), t))),
                    )
            });

        // Web search section (enabled by default; configure optional provider)
        let mut ws_seg = div()
            .h(px(30.0))
            .p(px(2.0))
            .rounded(px(t.r_ctrl))
            .bg(t.bg)
            .flex()
            .gap(px(2.0));
        for (lbl, val) in [
            ("Auto", ""),
            ("SearXNG", "searxng"),
            ("Brave", "brave"),
            ("Tavily", "tavily"),
            ("Exa", "exa"),
        ] {
            let active = search_prov == val;
            ws_seg = ws_seg.child(
                div()
                    .id(SharedString::from(format!("set-ws-{lbl}")))
                    .flex_1()
                    .h_full()
                    .rounded(px(t.r_chip))
                    .cursor_pointer()
                    .bg(if active { t.sel_side } else { gpui::transparent_black() })
                    .flex()
                    .items_center()
                    .justify_center()
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            this.app.cfg.search_provider = val.to_string();
                            this.app.save_settings_live();
                            cx.notify();
                        }),
                    )
                    .child(
                        div()
                            .text_size(px(T_CAPTION))
                            .text_color(if active { t.ink } else { t.muted })
                            .child(lbl),
                    ),
            );
        }

        col = col
            .child(hairline_h(t))
            .child(section_label("Web search provider", t))
            .child(ws_seg)
            .when(search_prov == "searxng" || search_prov.is_empty(), |d| {
                d.child(self.field_row("SearXNG URL (optional)", self.set_search_url.clone(), t))
            })
            .when(matches!(search_prov.as_str(), "brave" | "tavily" | "exa"), |d| {
                d.child(self.field_row("Search API key", self.set_search_key.clone(), t))
            });

        col.into_any_element()
    }

    fn render_settings_projects(&mut self, t: Theme, cx: &mut Context<Self>) -> AnyElement {
        let projects = self.app.projects.clone();
        let def = self.app.default_project.clone();
        let selected = self.app.settings.project.clone();

        let mut col = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(section_label("Workspace projects", t))
                    .child(
                        btn_compact("set-add-p", "Add project", Some(Ico::FolderPlus), true, t)
                            .on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.app.open_add_project(AddProjectOrigin::Settings);
                                    cx.notify();
                                }),
                            ),
                    ),
            );

        for (i, p) in projects.into_iter().enumerate() {
            let is_def = p == def;
            let is_sel = selected.as_deref() == Some(p.as_str());
            let p_sel = p.clone();
            let p_rm = p.clone();
            let pname = project_name(Some(&p));
            col = col.child(
                div()
                    .id(SharedString::from(format!("set-proj-{i}")))
                    .px(px(10.0))
                    .py(px(8.0))
                    .rounded(px(t.r_ctrl))
                    .bg(if is_sel { t.sel_side } else { t.bg })
                    .cursor_pointer()
                    .hover(|s| s.bg(if is_sel { t.sel_side } else { t.hover_side }))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            this.app.select_settings_project(Some(p_sel.clone()));
                            cx.notify();
                        }),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(
                                        div()
                                            .text_size(px(T_SMALL))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(t.ink)
                                            .child(SharedString::from(pname)),
                                    )
                                    .when(is_def, |d| {
                                        d.child(
                                            div()
                                                .px(px(5.0))
                                                .py(px(0.5))
                                                .rounded(px(3.0))
                                                .bg(with_alpha(t.link, 28))
                                                .text_size(px(10.0))
                                                .text_color(t.link_prose)
                                                .child("Default"),
                                        )
                                    }),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .font_family(MONO_FONT)
                                    .text_size(px(10.5))
                                    .text_color(t.faint)
                                    .child(SharedString::from(p.clone())),
                            ),
                    )
                    .when(!is_def, |d| {
                        d.child(
                            icon_btn(
                                SharedString::from(format!("set-prm-{i}")),
                                Ico::Trash,
                                24.0,
                                12.5,
                                false,
                                true,
                                t,
                            )
                            .on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.app.remove_project(&p_rm);
                                    cx.notify();
                                }),
                            ),
                        )
                    }),
            );
        }

        if let Some(proj) = selected {
            let p_verify = proj.clone();
            col = col
                .child(hairline_h(t))
                .child(section_label(
                    format!("Project overrides · {}", project_name(Some(&proj))),
                    t,
                ))
                .child(self.field_row("Static check command", self.set_project_verify.clone(), t))
                .child(
                    div().flex().justify_end().child(
                        btn("set-p-save", "Save override", Some(Ico::Check), true, true, t)
                            .on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    let vc = this.app.settings.project_verify_field.trim().to_string();
                                    let entry = this
                                        .app
                                        .project_settings
                                        .entry(p_verify.clone())
                                        .or_default();
                                    entry.verify_cmd = (!vc.is_empty()).then_some(vc);
                                    this.app.save_settings_live();
                                    this.app.toast("Project override saved", false);
                                    cx.notify();
                                }),
                            ),
                    ),
                );
        }

        col.into_any_element()
    }

    fn render_settings_appearance(&self, t: Theme, cx: &mut Context<Self>) -> AnyElement {
        let app_mode = self.app.theme_ui.appearance;
        let cur_id = self.app.theme_ui.theme_id.clone();
        let themes = self.app.theme_ui.themes.clone();
        let compact = self.app.theme_ui.density_compact;
        let scale_pct = (self.app.theme_ui.ui_scale * 100.0).round() as i32;

        let mode_seg = div()
            .h(px(32.0))
            .p(px(2.0))
            .rounded(px(t.r_ctrl))
            .bg(t.bg)
            .flex()
            .gap(px(2.0))
            .child(
                div()
                    .id("set-app-dark")
                    .flex_1()
                    .h_full()
                    .rounded(px(t.r_chip))
                    .cursor_pointer()
                    .bg(if app_mode == Appearance::Dark { t.sel_side } else { gpui::transparent_black() })
                    .flex()
                    .items_center()
                    .justify_center()
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            let id = this.app.theme_ui.theme_id.clone();
                            this.app.apply_theme(&id, Appearance::Dark, true);
                            cx.notify();
                        }),
                    )
                    .child(div().text_size(px(T_SMALL)).text_color(t.ink).child("Dark")),
            )
            .child(
                div()
                    .id("set-app-light")
                    .flex_1()
                    .h_full()
                    .rounded(px(t.r_chip))
                    .cursor_pointer()
                    .bg(if app_mode == Appearance::Light { t.sel_side } else { gpui::transparent_black() })
                    .flex()
                    .items_center()
                    .justify_center()
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            let id = this.app.theme_ui.theme_id.clone();
                            this.app.apply_theme(&id, Appearance::Light, true);
                            cx.notify();
                        }),
                    )
                    .child(div().text_size(px(T_SMALL)).text_color(t.ink).child("Light")),
            );

        let mut grid = div().w_full().flex().flex_col().gap(px(8.0));
        for chunk in themes.chunks(2) {
            let mut row = div().w_full().flex().gap(px(8.0));
            for th in chunk {
                let active = th.id == cur_id;
                let preview = th.for_appearance(app_mode);
                let tid = th.id.clone();
                row = row.child(
                    div()
                        .id(SharedString::from(format!("set-th-{}", th.id)))
                        .flex_1()
                        .p(px(10.0))
                        .rounded(px(t.r_card))
                        .bg(if active { t.sel_side } else { t.bg })
                        .cursor_pointer()
                        .hover(|s| s.bg(if active { t.sel_side } else { t.hover_side }))
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                let mode = this.app.theme_ui.appearance;
                                this.app.apply_theme(&tid, mode, true);
                                cx.notify();
                            }),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .text_size(px(T_SMALL))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(t.ink)
                                        .child(SharedString::from(th.display_name(app_mode).to_string())),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(4.0))
                                        .child(div().size(px(11.0)).rounded(px(99.0)).bg(preview.bg).border_1().border_color(t.hair))
                                        .child(div().size(px(11.0)).rounded(px(99.0)).bg(preview.side))
                                        .child(div().size(px(11.0)).rounded(px(99.0)).bg(preview.link)),
                                ),
                        )
                        .child(
                            div()
                                .text_size(px(T_CAPTION))
                                .text_color(t.muted)
                                .truncate()
                                .child(SharedString::from(th.subtitle.clone())),
                        ),
                );
            }
            grid = grid.child(row);
        }

        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(section_label("Appearance", t))
            .child(mode_seg)
            .child(section_label("Theme palette", t))
            .child(grid)
            .child(hairline_h(t))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(div().text_size(px(T_SMALL)).text_color(t.soft).child(SharedString::from(format!("UI scale ({scale_pct}%)"))))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(btn_compact("sc-dn", "−", None, false, t).on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.app.adjust_ui_scale(Some(-0.05));
                                    cx.notify();
                                }),
                            ))
                            .child(btn_compact("sc-rst", "100%", None, false, t).on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.app.adjust_ui_scale(None);
                                    cx.notify();
                                }),
                            ))
                            .child(btn_compact("sc-up", "+", None, false, t).on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.app.adjust_ui_scale(Some(0.05));
                                    cx.notify();
                                }),
                            )),
                    ),
            )
            .child(
                div()
                    .id("set-density")
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.app.theme_ui.density_compact = !this.app.theme_ui.density_compact;
                            this.app.save_settings_live();
                            cx.notify();
                        }),
                    )
                    .child(checkbox_box(compact, t))
                    .child(div().text_size(px(T_SMALL)).text_color(t.soft).child("Compact layout density")),
            )
            .into_any_element()
    }

    fn render_settings_keyboard(&self, t: Theme) -> AnyElement {
        let keys = [
            ("Ctrl+K", "Open command palette"),
            ("Ctrl+N", "New thread in active project"),
            ("Ctrl+B", "Toggle left sidebar"),
            ("Ctrl+Shift+B", "Toggle right workspace panel"),
            ("Ctrl+,", "Open settings"),
            ("Ctrl+F", "Find in thread or open file"),
            ("Shift+Enter", "Insert newline in composer"),
            ("Ctrl+V", "Paste text or clipboard screenshot"),
            ("Ctrl++ / Ctrl+- / Ctrl+0", "Adjust or reset UI scale"),
            ("Esc", "Dismiss popup, modal, find bar, or stop active run"),
        ];
        let mut col = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(section_label("Keyboard shortcuts", t));
        for (k, desc) in keys {
            col = col.child(
                div()
                    .h(px(30.0))
                    .px(px(10.0))
                    .rounded(px(t.r_ctrl))
                    .bg(t.bg)
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(div().text_size(px(T_SMALL)).text_color(t.soft).child(desc))
                    .child(
                        div()
                            .px(px(7.0))
                            .py(px(2.0))
                            .rounded(px(t.r_chip))
                            .bg(t.side)
                            .font_family(MONO_FONT)
                            .text_size(px(T_CAPTION))
                            .text_color(t.ink)
                            .child(k),
                    ),
            );
        }
        col.into_any_element()
    }

    fn render_settings_about(&self, t: Theme) -> AnyElement {
        let home = agent::folk_home_dir();
        let (files, bytes) = dir_usage(&home);
        let _ = (FolkApp::RP_DEFAULT_W, UI_FONT);
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.0))
                    .child(folk_mark(t, 40.0))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .text_size(px(T_TITLE))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(t.ink)
                                    .child("folk"),
                            )
                            .child(
                                div()
                                    .text_size(px(T_CAPTION))
                                    .text_color(t.muted)
                                    .child(format!(
                                        "v{} · Native GPUI 0.3.0 hardware-accelerated desktop",
                                        env!("CARGO_PKG_VERSION")
                                    )),
                            ),
                    ),
            )
            .child(
                div()
                    .text_size(px(T_SMALL))
                    .text_color(t.soft)
                    .child("Local-first AI coding workspace built for local OpenAI-compatible servers (Basalt, llama.cpp, Ollama) with parallel subagents, autonomous verified /goal worktrees, and customizable GPU-rendered widgets."),
            )
            .child(hairline_h(t))
            .child(
                div()
                    .rounded(px(t.r_ctrl))
                    .bg(t.bg)
                    .p(px(10.0))
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        div()
                            .font_family(MONO_FONT)
                            .text_size(px(T_CAPTION))
                            .text_color(t.muted)
                            .child(SharedString::from(home.display().to_string())),
                    )
                    .child(
                        div()
                            .text_size(px(T_CAPTION))
                            .text_color(t.faint)
                            .child(SharedString::from(format!(
                                "{files} files · {} · {} saved threads",
                                fmt_size(bytes as usize),
                                self.app.sessions.len()
                            ))),
                    ),
            )
            .into_any_element()
    }
}
