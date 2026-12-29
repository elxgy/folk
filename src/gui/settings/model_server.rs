// Settings: Model & server page (Server endpoint/model/presets/Basalt/Advanced + Multi-pass + Oracle).
use crate::gui::persistence::{load_pi_presets, pi_models_file, PresetEntry};
use crate::gui::theme::*;
use crate::gui::ui_kit;
use crate::gui::FolkApp;
use eframe::egui::{self, Align, Align2, CornerRadius, Layout, Sense, Vec2};
use folk::agent::LoopMode;

impl FolkApp {
    pub(super) fn settings_page_model(&mut self, ui: &mut egui::Ui, col: f32) {
        let text_cw = 360.0_f32.min((col * 0.45).max(160.0));
        let chip_cw = 420.0_f32.min((col * 0.52).max(170.0));
        let probing = self.server.probe_pending;
        let probing_explicit = self.server.probe_explicit;
        let mut detect = false;
        let mut apply_preset: Option<PresetEntry> = None;
        let mut remove_preset: Option<usize> = None;
        let mut save_current_preset = false;
        let mut import_pi = false;
        let mut pick_model: Option<String> = None;
        let mut adv_open = self.settings.advanced_open.contains("server-adv");

        ui_kit::section_card(ui, "Server", "", |ui| {
            let lost = Self::s_row(ui, "Base URL", "", text_cw, |ui| {
                ui_kit::text_input(
                    ui,
                    "base-url",
                    text_cw,
                    &mut self.settings.base_url_field,
                    "http://127.0.0.1:8082/v1",
                    false,
                )
                .lost_focus()
            });
            if lost {
                self.commit_settings_fields();
            }
            ui_kit::hairline(ui, 0.0);

            let lost = Self::s_row(ui, "Model", "", text_cw, |ui| {
                ui_kit::text_input(
                    ui,
                    "model",
                    text_cw,
                    &mut self.settings.model_field,
                    "Qwen4-35B-A3B",
                    false,
                )
                .lost_focus()
            });
            if lost {
                self.commit_settings_fields();
            }
            if self.server.probed_models.len() > 1 {
                ui.add_space(4.0);
                let items: Vec<(&str, &str)> = self
                    .server.probed_models
                    .iter()
                    .map(|m| (m.id.as_str(), m.id.as_str()))
                    .collect();
                let avail_w = ui.available_width();
                if let Some(m) = ui_kit::chip_flow(
                    ui,
                    "model-picker",
                    &items,
                    Some(self.cfg.model.as_str()),
                    avail_w,
                    false,
                ) {
                    pick_model = Some(m.to_string());
                }
                ui.add_space(6.0);
            }
            ui_kit::hairline(ui, 0.0);

            let current_effort = self.settings.reasoning_effort_field.trim().to_string();
            let effort_items: Vec<(&str, &str)> = if self.server.probed_efforts.is_empty() {
                vec![
                    ("Default", ""),
                    ("Low", "low"),
                    ("High", "high"),
                    ("Max", "xhigh"),
                ]
            } else {
                let mut v: Vec<(&str, &str)> = vec![("Default", "")];
                for (lbl, key) in [("Low", "low"), ("High", "high"), ("Max", "xhigh")] {
                    if self
                        .server.probed_efforts
                        .iter()
                        .any(|x| x.eq_ignore_ascii_case(key))
                    {
                        v.push((lbl, key));
                    }
                }
                v
            };
            let picked = Self::s_row(
                ui,
                "Reasoning effort",
                "Default for new threads. Projects can override it.",
                chip_cw,
                |ui| {
                    ui_kit::chip_flow(
                        ui,
                        "effort",
                        &effort_items,
                        Some(current_effort.as_str()),
                        chip_cw,
                        true,
                    )
                },
            );
            if let Some(v) = picked {
                if self.settings.reasoning_effort_field != v {
                    self.settings.reasoning_effort_field = v.to_string();
                    self.commit_settings_fields();
                }
            }
            ui_kit::hairline(ui, 0.0);

            let h_opt = self.server.health.clone();
            let b_loading = h_opt.as_ref().map(|h| h.loading || h.starting).unwrap_or(false);
            let b_asleep = h_opt.as_ref().map(|h| h.asleep).unwrap_or(false);
            let b_is_basalt = h_opt.as_ref().map(|h| h.is_basalt).unwrap_or(false);
            let b_loaded = h_opt.as_ref().map(|h| h.loaded).unwrap_or(false);
            let b_unloaded = b_is_basalt && !b_loaded && !b_loading && !b_asleep;
            let is_local = folk::agent::is_local_url(&self.cfg.base_url);
            let desc = if b_loading {
                match h_opt.as_ref().and_then(|h| h.percent) {
                    Some(p) => format!("Basalt loading model ({p}%)…"),
                    None => "Basalt starting…".to_string(),
                }
            } else if b_asleep {
                format!("{} · asleep (VRAM freed)", self.server.model)
            } else if b_unloaded {
                format!("{} · unloaded (VRAM free)", self.server.model)
            } else if self.server.ok {
                if self.server.slots > 0 {
                    format!(
                        "{} · {} tok · {} slot{}",
                        self.server.model,
                        fmt_k(self.server.ctx_window),
                        self.server.slots,
                        if self.server.slots == 1 { "" } else { "s" }
                    )
                } else {
                    format!("{} · {} tok", self.server.model, fmt_k(self.server.ctx_window))
                }
            } else {
                String::new()
            };
            let (dot_col, state_txt, state_col) = if b_loading {
                (theme().warn, "Loading…".to_string(), theme().warn)
            } else if b_asleep {
                (theme().warn, "Asleep".to_string(), theme().warn)
            } else if b_unloaded {
                (theme().warn, "Unloaded".to_string(), theme().warn)
            } else if probing {
                (theme().faint, "Probing…".to_string(), theme().muted)
            } else if self.server.ok {
                (theme().ok, "Connected".to_string(), theme().soft)
            } else {
                (theme().red, "Offline".to_string(), theme().red)
            };
            let mut basalt_settings_act: Option<&'static str> = None;
            let b_pending = self.server.basalt_action_pending;
            let b_has_bin = self.server.basalt_bin_present;
            let clicked = Self::s_row(ui, "Connection", &desc, chip_cw, |ui| {
                if is_local && (b_has_bin || b_is_basalt) {
                    ui.add_enabled_ui(!b_pending, |ui| {
                        if !self.server.ok && !b_loading && b_has_bin {
                            if ui_kit::button(ui, "st-b-start", "Start", None, false) {
                                basalt_settings_act = Some("start");
                            }
                            ui.add_space(6.0);
                        } else if b_asleep {
                            if ui_kit::button(ui, "st-b-wake", "Wake", None, false) {
                                basalt_settings_act = Some("wake");
                            }
                            ui.add_space(6.0);
                        } else if b_unloaded {
                            if ui_kit::button(ui, "st-b-load", "Load", None, false) {
                                basalt_settings_act = Some("load");
                            }
                            ui.add_space(6.0);
                        } else if self.server.ok && b_is_basalt {
                            if ui_kit::button(ui, "st-b-sleep", "Sleep", None, false) {
                                basalt_settings_act = Some("sleep");
                            }
                            ui.add_space(6.0);
                        }
                    });
                }
                let d_click = ui
                    .add_enabled_ui(!probing_explicit, |ui| {
                        ui_kit::button(ui, "detect", "Detect", Some(Ico::Refresh), false)
                    })
                    .inner;
                ui.add_space(12.0);
                let label_w = measure_text_w(ui, &state_txt, f(T_SMALL));
                let (rect, _) = ui.allocate_exact_size(
                    Vec2::new(12.0 + 8.0 + label_w, 24.0),
                    Sense::hover(),
                );
                ui.painter()
                    .circle_filled(egui::pos2(rect.min.x + 5.0, rect.center().y), 3.5, dot_col);
                ui.painter().text(
                    egui::pos2(rect.min.x + 18.0, rect.center().y),
                    Align2::LEFT_CENTER,
                    &state_txt,
                    f(T_SMALL),
                    state_col,
                );
                d_click
            });
            if let Some(act) = basalt_settings_act {
                self.trigger_basalt_action(act);
            }
            // Allow an explicit Detect click to supersede a background/blur probe.
            if clicked && !probing_explicit {
                detect = true;
            }
            ui_kit::hairline(ui, 0.0);

            let pi_exists = pi_models_file().exists();
            let presets = self.presets.clone();
            let cur_base = self.cfg.base_url.clone();
            let cur_model = self.cfg.model.clone();
            Self::s_row(ui, "Presets", "", chip_cw, |ui| {
                ui.allocate_ui_with_layout(
                    Vec2::new(chip_cw, 0.0),
                    Layout::left_to_right(Align::Center).with_main_wrap(true),
                    |ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                        let max_chip_w = (chip_cw - 4.0).max(120.0);
                        for (idx, p) in presets.iter().enumerate() {
                            let is_cur = p.base_url == cur_base && p.model == cur_model;
                            let tw = measure_text_w(ui, &p.label, fm(T_MICRO));
                            let chip_w = (tw + 38.0).min(max_chip_w);
                            let (r, _) =
                                ui.allocate_exact_size(Vec2::new(chip_w, 34.0), Sense::hover());
                            let apply_zone = egui::Rect::from_min_max(
                                r.min,
                                egui::pos2(r.max.x - 24.0, r.max.y),
                            );
                            let rm_zone = egui::Rect::from_min_max(
                                egui::pos2(r.max.x - 24.0, r.min.y),
                                r.max,
                            );
                            let aresp = ui
                                .interact(
                                    apply_zone,
                                    ui.make_persistent_id(("preset-apply", idx)),
                                    Sense::click(),
                                )
                                .on_hover_text(format!("{} @ {}", p.model, p.base_url))
                                .on_hover_cursor(egui::CursorIcon::PointingHand);
                            let rresp = ui
                                .interact(
                                    rm_zone,
                                    ui.make_persistent_id(("preset-rm", idx)),
                                    Sense::click(),
                                )
                                .on_hover_text("Remove preset")
                                .on_hover_cursor(egui::CursorIcon::PointingHand);
                            let a_act = aresp.hovered() || aresp.has_focus();
                            let r_act = rresp.hovered() || rresp.has_focus();
                            let fill = if is_cur {
                                theme().sel_side
                            } else if a_act || r_act {
                                theme().hover_side
                            } else {
                                theme().chip_subtle
                            };
                            ui.painter().rect_filled(
                                r,
                                CornerRadius::same(theme().r_ctrl),
                                fill,
                            );
                            let disp = ellipsize(
                                ui.ctx(),
                                &p.label,
                                if is_cur { fm(T_MICRO) } else { f(T_MICRO) },
                                (chip_w - 36.0).max(32.0),
                            );
                            ui.painter().text(
                                egui::pos2(r.min.x + 10.0, r.center().y),
                                Align2::LEFT_CENTER,
                                disp,
                                if is_cur { fm(T_MICRO) } else { f(T_MICRO) },
                                if is_cur || a_act {
                                    theme().ink
                                } else {
                                    theme().soft
                                },
                            );
                            if r_act {
                                ui.painter().rect_filled(
                                    rm_zone.shrink(3.0),
                                    CornerRadius::same(theme().r_chip),
                                    with_alpha(theme().red, 30),
                                );
                            }
                            stroke_icon(
                                ui.painter(),
                                rm_zone.center(),
                                14.0,
                                Ico::X,
                                if r_act { theme().red } else { theme().muted },
                            );
                            if aresp.has_focus() {
                                ui_kit::focus_ring(ui, apply_zone, theme().r_ctrl);
                            }
                            if rresp.has_focus() {
                                ui_kit::focus_ring(ui, rm_zone.shrink(2.0), theme().r_chip);
                            }
                            if aresp.clicked() && !probing_explicit {
                                apply_preset = Some(p.clone());
                            }
                            if rresp.clicked() {
                                remove_preset = Some(idx);
                            }
                        }
                        if ui_kit::button(ui, "preset-save", "Save current", Some(Ico::Plus), false)
                        {
                            save_current_preset = true;
                        }
                        if pi_exists
                            && ui_kit::button(ui, "preset-pi", "Import from Pi", None, false)
                        {
                            import_pi = true;
                        }
                    },
                );
            });

            ui_kit::advanced_fold(ui, "server-adv", "Advanced", &mut adv_open, |ui| {
                let lost = Self::s_row(ui, "API key", "Optional Bearer token", text_cw, |ui| {
                    ui_kit::text_input(
                        ui,
                        "api-key",
                        text_cw,
                        &mut self.settings.api_key_field,
                        "optional",
                        true,
                    )
                    .lost_focus()
                });
                if lost {
                    self.commit_settings_fields();
                }
                ui_kit::hairline(ui, 0.0);

                let lost = Self::s_row(ui, "Max tokens", "", text_cw, |ui| {
                    ui_kit::text_input(
                        ui,
                        "max-tokens",
                        text_cw,
                        &mut self.settings.max_tokens_field,
                        "16384",
                        false,
                    )
                    .lost_focus()
                });
                if lost {
                    self.commit_settings_fields();
                }
                ui_kit::hairline(ui, 0.0);

                let lost = Self::s_row(ui, "Max turns", "", text_cw, |ui| {
                    ui_kit::text_input(
                        ui,
                        "max-turns",
                        text_cw,
                        &mut self.settings.max_turns_field,
                        "50",
                        false,
                    )
                    .lost_focus()
                });
                if lost {
                    self.commit_settings_fields();
                }
                ui_kit::hairline(ui, 0.0);

                let lost = Self::s_row(ui, "Temperature", "", text_cw, |ui| {
                    ui_kit::text_input(
                        ui,
                        "temperature",
                        text_cw,
                        &mut self.settings.temperature_field,
                        "0.2",
                        false,
                    )
                    .lost_focus()
                });
                if lost {
                    self.commit_settings_fields();
                }
                ui_kit::hairline(ui, 0.0);

                let toggle = Self::s_row(
                    ui,
                    "Auto-compact",
                    "Summarize older turns near limit",
                    180.0,
                    |ui| {
                        ui_kit::chip_flow(
                            ui,
                            "auto-compact",
                            &[("On", true), ("Off", false)],
                            Some(self.cfg.compact),
                            180.0,
                            true,
                        )
                    },
                );
                if let Some(b) = toggle {
                    if b != self.cfg.compact {
                        self.cfg.compact = b;
                        self.save_settings_live();
                    }
                }
                ui_kit::hairline(ui, 0.0);

                let lost = Self::s_row(
                    ui,
                    "Compact threshold",
                    "0 = auto (window - 16,384)",
                    text_cw,
                    |ui| {
                        ui_kit::text_input(
                            ui,
                            "compact-threshold",
                            text_cw,
                            &mut self.settings.compact_threshold_field,
                            "0",
                            false,
                        )
                        .lost_focus()
                    },
                );
                if lost {
                    self.commit_settings_fields();
                }
            });
        });
        if adv_open {
            self.settings.advanced_open.insert("server-adv".to_string());
        } else {
            self.settings.advanced_open.remove("server-adv");
        }

        ui_kit::section_card(
            ui,
            "Multi-pass",
            "Background harness passes that re-approach the task from different angles, plus static checks on edits",
            |ui| {
                let modes: [(&str, LoopMode); 4] = [
                    ("Single", LoopMode::Off),
                    ("Auto", LoopMode::Auto),
                    ("Critique", LoopMode::Deep),
                    ("Parallel", LoopMode::Race),
                ];
                let picked_mode = Self::s_row(
                    ui,
                    "Pass mode",
                    "Auto statically checks touched files and opens a fresh-context second look on substantial work. Projects can override it.",
                    chip_cw,
                    |ui| {
                        ui_kit::chip_flow(
                            ui,
                            "loop-mode",
                            &modes,
                            Some(self.cfg.loop_cfg.mode),
                            chip_cw,
                            true,
                        )
                    },
                );
                if let Some(m) = picked_mode {
                    if m != self.cfg.loop_cfg.mode {
                        self.cfg.loop_cfg.mode = m;
                        self.save_settings_live();
                    }
                }
                ui_kit::hairline(ui, 0.0);
                let passes: [(&str, usize); 3] = [("2×", 2), ("3×", 3), ("4×", 4)];
                let picked_passes = Self::s_row(
                    ui,
                    "Max passes",
                    "Upper bound on background retry or parallel worktree passes",
                    chip_cw,
                    |ui| {
                        ui_kit::chip_flow(
                            ui,
                            "loop-passes",
                            &passes,
                            Some(self.cfg.loop_cfg.max_passes.clamp(2, 4)),
                            chip_cw,
                            true,
                        )
                    },
                );
                if let Some(p) = picked_passes {
                    if p != self.cfg.loop_cfg.max_passes {
                        self.cfg.loop_cfg.max_passes = p;
                        self.save_settings_live();
                    }
                }
            },
        );

        self.settings_oracle_section(ui, text_cw, chip_cw);

        ui_kit::section_card(
            ui,
            "Web research",
            "Built-in web_fetch and web_search tools for the agent and subagents (clean HTML-to-Markdown + research search)",
            |ui| {
                let providers: [(&str, &str); 5] = [
                    ("Auto (open)", ""),
                    ("SearXNG", "searxng"),
                    ("Brave", "brave"),
                    ("Tavily", "tavily"),
                    ("Exa", "exa"),
                ];
                let cur_prov = self.cfg.search_provider.clone();
                let active_sel = if cur_prov == "auto" {
                    ""
                } else {
                    cur_prov.as_str()
                };
                let picked_prov = Self::s_row(
                    ui,
                    "Search provider",
                    "Auto uses GitHub, Stack Overflow, Hacker News, Wikipedia & crates.io with zero setup. Select SearXNG or an API for full-web search.",
                    chip_cw,
                    |ui| {
                        ui_kit::chip_flow(
                            ui,
                            "search-provider",
                            &providers,
                            Some(active_sel),
                            chip_cw,
                            true,
                        )
                    },
                );
                if let Some(p) = picked_prov {
                    if p != active_sel {
                        self.cfg.search_provider = p.to_string();
                        self.save_settings_live();
                    }
                }
                if active_sel == "searxng" {
                    ui_kit::hairline(ui, 0.0);
                    let r = Self::s_row(
                        ui,
                        "SearXNG URL",
                        "Self-hosted SearXNG base URL with JSON format enabled",
                        text_cw,
                        |ui| {
                            ui_kit::text_input(
                                ui,
                                "s-search-url",
                                text_cw,
                                &mut self.settings.search_url_field,
                                "http://localhost:8080",
                                false,
                            )
                        },
                    );
                    if r.lost_focus() {
                        self.commit_settings_fields();
                    }
                } else if matches!(active_sel, "brave" | "tavily" | "exa") {
                    ui_kit::hairline(ui, 0.0);
                    let r = Self::s_row(
                        ui,
                        "Search API key",
                        "Stored locally in ~/.folk/settings.json (or set FOLK_BRAVE_API_KEY / FOLK_TAVILY_API_KEY / FOLK_EXA_API_KEY)",
                        text_cw,
                        |ui| {
                            ui_kit::text_input(
                                ui,
                                "s-search-key",
                                text_cw,
                                &mut self.settings.search_api_key_field,
                                "API key",
                                true,
                            )
                        },
                    );
                    if r.lost_focus() {
                        self.commit_settings_fields();
                    }
                }
            },
        );

        if let Some(m) = pick_model {
            self.cfg.model = m.clone();
            self.settings.model_field = m;
            self.server.model = self.cfg.model.clone();
            self.save_settings_live();
            self.toast("Model switched", false);
        }
        if detect {
            self.start_probe(&self.settings.base_url_field.clone(), true, "Detect");
        }
        if let Some(p) = apply_preset {
            self.apply_preset_entry(&p);
        }
        if let Some(idx) = remove_preset {
            if idx < self.presets.len() {
                self.presets.remove(idx);
                self.save_settings_live();
            }
        }
        if save_current_preset {
            let port_tag = self
                .cfg
                .base_url
                .rsplit(':')
                .next()
                .and_then(|r| r.split('/').next())
                .unwrap_or("");
            let label = if !port_tag.is_empty() && port_tag.chars().all(|c| c.is_ascii_digit()) {
                format!("{} · {}", self.cfg.model, port_tag)
            } else {
                self.cfg.model.clone()
            };
            if !self
                .presets
                .iter()
                .any(|p| p.base_url == self.cfg.base_url && p.model == self.cfg.model)
            {
                self.presets.push(PresetEntry {
                    label,
                    base_url: self.cfg.base_url.clone(),
                    model: self.cfg.model.clone(),
                });
                self.save_settings_live();
                self.toast("Preset saved", false);
            } else {
                self.toast("Preset already exists", false);
            }
        }
        if import_pi {
            let imported = load_pi_presets();
            let mut added = 0usize;
            for p in imported {
                if !self
                    .presets
                    .iter()
                    .any(|e| e.base_url == p.base_url && e.model == p.model)
                {
                    self.presets.push(p);
                    added += 1;
                }
            }
            if added > 0 {
                self.save_settings_live();
                self.toast(&format!("Imported {added} preset(s) from Pi"), false);
            } else {
                self.toast(
                    "No new HTTP presets found in ~/.pi/agent/models.json",
                    false,
                );
            }
        }
    }
}
