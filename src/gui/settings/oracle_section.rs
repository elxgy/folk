// Settings: Oracle (bigger model) section and variant label formatting.
use crate::gui::theme::*;
use crate::gui::ui_kit;
use crate::gui::FolkApp;
use eframe::egui::{self, Align2, CornerRadius, Sense, Vec2};
use folk::agent;

impl FolkApp {
    pub(super) fn settings_oracle_section(
        &mut self,
        ui: &mut egui::Ui,
        text_cw: f32,
        chip_cw: f32,
    ) {
        let mut oracle_refresh = false;
        let mut oracle_auto_probe = false;
        let mut oracle_toggle_picker = false;
        let mut oracle_variant_pick: Option<String> = None;
        let mut oracle_agent_pick: Option<String> = None;

        let oracle_pending = self.oracle.probe_pending;
        let oracle_probed_once = self.oracle.probed_once;
        let oracle_cat = self.oracle.catalog.clone();
        let oracle_err = self.oracle.probe_error.clone();
        let oracle_model_val = self.cfg.oracle.model.clone();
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
        let oracle_agent_val = self.cfg.oracle.agent.clone();
        let oracle_agents: Vec<agent::OpenCodeAgentInfo> = oracle_cat
            .as_ref()
            .map(|c| c.agents.clone())
            .unwrap_or_default();

        ui_kit::section_card(
            ui,
            "Oracle (bigger model)",
            "Optional read-only advisor via OpenCode CLI",
            |ui| {
                let prev_mode = self.cfg.oracle.mode.clone();
                let mode_val = Self::s_row(
                    ui,
                    "Oracle mode",
                    "Confirm shows an inline approval card before spending tokens",
                    chip_cw,
                    |ui| {
                        ui_kit::chip_flow(
                            ui,
                            "oracle-mode",
                            &[("Off", "off"), ("Confirm", "confirm"), ("Auto", "auto")],
                            Some(prev_mode.as_str()),
                            chip_cw,
                            true,
                        )
                    },
                );
                if let Some(m) = mode_val {
                    if m != prev_mode {
                        self.cfg.oracle.mode = m.to_string();
                        if m == "off" {
                            self.settings.oracle_revealed = false;
                            self.oracle.picker_open = false;
                            self.oracle.filter.clear();
                        }
                        self.save_settings_live();
                        if prev_mode == "off"
                            && m != "off"
                            && !oracle_probed_once
                            && !oracle_pending
                        {
                            oracle_auto_probe = true;
                        }
                    }
                }
                if self.cfg.oracle.mode != "off" || self.settings.oracle_revealed {
                    ui_kit::hairline(ui, 0.0);
                    let status_desc = if oracle_pending {
                        "Probing OpenCode CLI…".to_string()
                    } else if let Some(ref cat) = oracle_cat {
                        let n = cat.models.len();
                        if cat.version.is_empty() {
                            format!("{} model{}", n, if n == 1 { "" } else { "s" })
                        } else {
                            format!(
                                "v{} · {} model{}",
                                cat.version,
                                n,
                                if n == 1 { "" } else { "s" }
                            )
                        }
                    } else if let Some(ref err) = oracle_err {
                        let first = err.lines().next().unwrap_or(err.as_str()).trim();
                        if first.chars().count() > 90 {
                            format!("{}…", first.chars().take(89).collect::<String>())
                        } else {
                            first.to_string()
                        }
                    } else {
                        "Not checked yet".to_string()
                    };
                    let (dot_col, state_txt, state_col) = if oracle_pending {
                        (theme().faint, "Probing…", theme().muted)
                    } else if oracle_cat.is_some() {
                        (theme().ok, "Ready", theme().soft)
                    } else if oracle_err.is_some() {
                        (theme().red, "Unavailable", theme().red)
                    } else {
                        (theme().faint, "Idle", theme().muted)
                    };
                    let refresh_clicked = Self::s_row(ui, "OpenCode", &status_desc, 250.0, |ui| {
                        let r_click = ui
                            .add_enabled_ui(!oracle_pending, |ui| {
                                ui_kit::button(
                                    ui,
                                    "oracle-refresh",
                                    "Refresh",
                                    Some(Ico::Refresh),
                                    false,
                                )
                            })
                            .inner;
                        ui.add_space(12.0);
                        let label_w = measure_text_w(ui, state_txt, f(T_SMALL));
                        let (rect, _) = ui.allocate_exact_size(
                            Vec2::new(12.0 + 8.0 + label_w, 24.0),
                            Sense::hover(),
                        );
                        ui.painter().circle_filled(
                            egui::pos2(rect.min.x + 5.0, rect.center().y),
                            3.5,
                            dot_col,
                        );
                        ui.painter().text(
                            egui::pos2(rect.min.x + 18.0, rect.center().y),
                            Align2::LEFT_CENTER,
                            state_txt,
                            f(T_SMALL),
                            state_col,
                        );
                        r_click
                    });
                    if refresh_clicked && !oracle_pending {
                        oracle_refresh = true;
                    }

                    ui_kit::hairline(ui, 0.0);
                    let model_desc = if oracle_base_owned.is_empty() {
                        if let Some(ref def_slug) = oracle_default_slug {
                            format!("Using OpenCode default ({def_slug})")
                        } else {
                            "Using OpenCode's default model".to_string()
                        }
                    } else if let Some(ref m) = oracle_matched {
                        format!("{} · {}", m.provider, m.slug)
                    } else if oracle_cat
                        .as_ref()
                        .map(|c| !c.models.is_empty())
                        .unwrap_or(false)
                    {
                        "Not in OpenCode's current model list — click to pick".to_string()
                    } else {
                        "Configured OpenCode model slug".to_string()
                    };
                    let model_label = if oracle_base_owned.is_empty() {
                        if let Some(ref dm) = oracle_matched {
                            if let Some(ref var) = oracle_variant_owned {
                                format!(
                                    "Default ({}) · {}",
                                    dm.name,
                                    Self::oracle_variant_label(var)
                                )
                            } else {
                                format!("Default ({})", dm.name)
                            }
                        } else {
                            "OpenCode default".to_string()
                        }
                    } else if let Some(ref m) = oracle_matched {
                        if let Some(ref var) = oracle_variant_owned {
                            format!("{} · {}", m.name, Self::oracle_variant_label(var))
                        } else {
                            m.name.clone()
                        }
                    } else {
                        oracle_model_val.clone()
                    };
                    let picker_open = self.oracle.picker_open;
                    let mut picker_rect = None;
                    let mut picker_visible = true;
                    let picker_clicked =
                        Self::s_row(ui, "Oracle model", &model_desc, text_cw, |ui| {
                            let (rect, _) =
                                ui.allocate_exact_size(Vec2::new(text_cw, 34.0), Sense::hover());
                            let resp = ui
                                .interact(
                                    rect,
                                    ui.make_persistent_id("oracle-model-trigger"),
                                    Sense::click(),
                                )
                                .on_hover_cursor(egui::CursorIcon::PointingHand);
                            picker_rect = Some(rect);
                            picker_visible = ui.clip_rect().intersects(rect);
                            let active = picker_open || resp.hovered() || resp.has_focus();
                            ui.painter().rect_filled(
                                rect,
                                CornerRadius::same(theme().r_ctrl),
                                if picker_open {
                                    theme().sel_side
                                } else if active {
                                    theme().hover_side
                                } else {
                                    theme().bg
                                },
                            );
                            let text_max = (rect.width() - 40.0).max(40.0);
                            let disp = ellipsize(ui.ctx(), &model_label, f(T_SMALL), text_max);
                            ui.painter().text(
                                egui::pos2(rect.min.x + 12.0, rect.center().y),
                                Align2::LEFT_CENTER,
                                disp,
                                f(T_SMALL),
                                theme().ink,
                            );
                            stroke_icon(
                                ui.painter(),
                                egui::pos2(rect.max.x - 16.0, rect.center().y),
                                16.0,
                                if picker_open {
                                    Ico::ChevUp
                                } else {
                                    Ico::ChevDown
                                },
                                if active { theme().ink } else { theme().muted },
                            );
                            if resp.has_focus() {
                                ui_kit::focus_ring(ui, rect, theme().r_ctrl);
                            }
                            resp.clicked()
                        });
                    if let Some(r) = picker_rect {
                        self.oracle.picker_anchor = Some(r);
                    }
                    if !picker_visible && self.oracle.picker_open {
                        self.oracle.picker_open = false;
                        self.oracle.filter.clear();
                    }
                    if picker_clicked {
                        oracle_toggle_picker = true;
                    }

                    if !oracle_variants.is_empty() {
                        ui_kit::hairline(ui, 0.0);
                        let var_labels: Vec<(String, String)> =
                            std::iter::once(("Default".to_string(), String::new()))
                                .chain(
                                    oracle_variants
                                        .iter()
                                        .map(|v| (Self::oracle_variant_label(v), v.clone())),
                                )
                                .collect();
                        let var_refs: Vec<(&str, &str)> = var_labels
                            .iter()
                            .map(|(lbl, id)| (lbl.as_str(), id.as_str()))
                            .collect();
                        let cur_var = oracle_variant_owned.as_deref().unwrap_or("");
                        let picked_var = Self::s_row(
                            ui,
                            "Oracle reasoning",
                            "Variant sent as provider/model#variant",
                            chip_cw,
                            |ui| {
                                ui_kit::chip_flow(
                                    ui,
                                    "oracle-variant",
                                    &var_refs,
                                    Some(cur_var),
                                    chip_cw,
                                    true,
                                )
                            },
                        );
                        if let Some(v) = picked_var {
                            if v != cur_var {
                                oracle_variant_pick = Some(v.to_string());
                            }
                        }
                    }

                    ui_kit::hairline(ui, 0.0);
                    let ro_agents: Vec<&agent::OpenCodeAgentInfo> =
                        oracle_agents.iter().filter(|a| a.read_only).collect();
                    let active_is_non_ro = !oracle_agent_val.is_empty()
                        && !oracle_agents.is_empty()
                        && !ro_agents.iter().any(|a| a.id == oracle_agent_val);
                    if !ro_agents.is_empty()
                        || !oracle_agents.is_empty() && !oracle_agent_val.is_empty()
                    {
                        let mut agent_items: Vec<(String, String)> =
                            vec![("Default".to_string(), String::new())];
                        for a in &ro_agents {
                            let lbl = if a.name.chars().all(|c| !c.is_uppercase()) {
                                let mut chs = a.name.chars();
                                match chs.next() {
                                    Some(first) => {
                                        first.to_uppercase().collect::<String>() + chs.as_str()
                                    }
                                    None => a.name.clone(),
                                }
                            } else {
                                a.name.clone()
                            };
                            agent_items.push((lbl, a.id.clone()));
                        }
                        if !oracle_agent_val.is_empty()
                            && !ro_agents.iter().any(|a| a.id == oracle_agent_val)
                        {
                            agent_items.push((oracle_agent_val.clone(), oracle_agent_val.clone()));
                        }
                        let agent_refs: Vec<(&str, &str)> = agent_items
                            .iter()
                            .map(|(lbl, id)| (lbl.as_str(), id.as_str()))
                            .collect();
                        let agent_desc = if active_is_non_ro {
                            "Selected agent may edit files — prefer Plan"
                        } else {
                            "Primary read-only OpenCode agent for consultations"
                        };
                        let picked_agent = Self::s_row(
                            ui,
                            "Read-only agent",
                            agent_desc,
                            chip_cw,
                            |ui| {
                                ui_kit::chip_flow(
                                    ui,
                                    "oracle-agent-chips",
                                    &agent_refs,
                                    Some(oracle_agent_val.as_str()),
                                    chip_cw,
                                    true,
                                )
                            },
                        );
                        if let Some(a) = picked_agent {
                            if a != oracle_agent_val {
                                oracle_agent_pick = Some(a.to_string());
                            }
                        }
                    } else {
                        let lost = Self::s_row(
                            ui,
                            "Read-only agent",
                            "Optional OpenCode agent name (e.g. plan)",
                            text_cw,
                            |ui| {
                                ui_kit::text_input(
                                    ui,
                                    "oracle-agent",
                                    text_cw,
                                    &mut self.oracle.agent_field,
                                    "default (e.g. plan)",
                                    false,
                                )
                                .lost_focus()
                            },
                        );
                        if lost {
                            self.commit_settings_fields();
                        }
                    }

                    ui_kit::hairline(ui, 0.0);
                    let lost = Self::s_row(
                        ui,
                        "Max calls / run",
                        "Per-task consultation budget",
                        text_cw,
                        |ui| {
                            ui_kit::text_input(
                                ui,
                                "oracle-max-calls",
                                text_cw,
                                &mut self.oracle.max_calls_field,
                                "3",
                                false,
                            )
                            .lost_focus()
                        },
                    );
                    if lost {
                        self.commit_settings_fields();
                    }
                }
            },
        );

        if oracle_refresh {
            self.start_oracle_probe(true);
        } else if oracle_auto_probe {
            self.start_oracle_probe(false);
        }
        if oracle_toggle_picker {
            let next_open = !self.oracle.picker_open;
            self.oracle.picker_open = next_open;
            if next_open {
                self.oracle.filter.clear();
                self.oracle.focus_search = true;
                ui.data_mut(|d| {
                    d.insert_temp(egui::Id::unique("oracle-picker-sel"), 0usize);
                });
                if !self.oracle.probed_once && !self.oracle.probe_pending {
                    self.start_oracle_probe(false);
                }
            }
        }
        if let Some(var) = oracle_variant_pick {
            let target_base = if !oracle_base_owned.is_empty() {
                oracle_base_owned.as_str()
            } else {
                oracle_default_slug.as_deref().unwrap_or("")
            };
            self.cfg.oracle.model = if var.is_empty() {
                if oracle_base_owned.is_empty() {
                    String::new()
                } else {
                    oracle_base_owned.clone()
                }
            } else if !target_base.is_empty() {
                agent::format_oracle_model_variant(target_base, Some(&var))
            } else {
                String::new()
            };
            self.oracle.model_field = self.cfg.oracle.model.clone();
            self.save_settings_live();
        }
        if let Some(a) = oracle_agent_pick {
            self.cfg.oracle.agent = a.clone();
            self.oracle.agent_field = a;
            self.save_settings_live();
        }
    }

    pub(crate) fn oracle_variant_label(raw: &str) -> String {
        let t = raw.trim();
        if t.eq_ignore_ascii_case("xhigh") {
            return "Extra High".to_string();
        }
        t.split(['-', '_', '/'])
            .filter(|seg| !seg.is_empty())
            .map(|seg| {
                let mut chs = seg.chars();
                match chs.next() {
                    Some(first) => first.to_uppercase().collect::<String>() + chs.as_str(),
                    None => String::new(),
                }
            })
            .collect::<Vec<_>>()
            .join(" ")
    }
}
