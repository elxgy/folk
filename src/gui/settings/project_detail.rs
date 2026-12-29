// Settings: Per-project detail page (overview, static check / pass mode / effort defaults, repo files, danger zone).
use crate::gui::persistence::project_name;
use crate::gui::theme::*;
use crate::gui::ui_kit;
use crate::gui::FolkApp;
use eframe::egui::{self, Align, Align2, CornerRadius, Frame, Layout, Margin, RichText, Sense, Vec2};
use folk::agent::{self, LoopMode};
use std::fs;

impl FolkApp {
    pub(super) fn settings_page_project_detail(&mut self, ui: &mut egui::Ui, col: f32, proj: &str) {
        let text_cw = 360.0_f32.min((col * 0.45).max(160.0));
        let chip_cw = 420.0_f32.min((col * 0.52).max(170.0));
        let proj_path = std::path::PathBuf::from(proj);
        let name = project_name(Some(proj));
        let is_default = proj == self.default_project;
        let is_active = proj == Self::canonical_project_key(&self.cfg.workdir);

        let pf = self.cached_project_file(&proj_path);
        let auto_lbl = self.cached_auto_check_label(&proj_path);
        let local_cfg = self.project_settings.get(proj).cloned().unwrap_or_default();
        let (eff_lbl, eff_src) = agent::effective_verify_summary(
            &proj_path,
            local_cfg.verify_cmd.as_deref(),
            pf.as_ref(),
            auto_lbl.as_deref(),
        );

        let mut go_back = false;
        let mut new_thread = false;
        let mut open_folder = false;
        let mut copy_path = false;
        let mut set_default = false;
        let mut do_remove = false;
        let mut reset_verify = false;
        let mut open_file_req: Option<(std::path::PathBuf, &'static str, bool)> = None;

        // Back link row
        ui.horizontal(|ui| {
            let txt = "All projects";
            let tw = measure_text_w(ui, txt, fm(T_SMALL));
            let (r, _) = ui.allocate_exact_size(Vec2::new(tw + 26.0, 30.0), Sense::hover());
            let resp = ui
                .interact(r, ui.make_persistent_id("pd-back"), Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            let active = resp.hovered() || resp.has_focus();
            if active {
                ui.painter().rect_filled(
                    r,
                    CornerRadius::same(theme().r_ctrl),
                    theme().hover_side,
                );
            }
            let fg = if active { theme().ink } else { theme().muted };
            stroke_icon(
                ui.painter(),
                egui::pos2(r.min.x + 11.0, r.center().y),
                16.0,
                Ico::ChevLeft,
                fg,
            );
            ui.painter().text(
                egui::pos2(r.min.x + 22.0, r.center().y),
                Align2::LEFT_CENTER,
                txt,
                fm(T_SMALL),
                fg,
            );
            if resp.has_focus() {
                ui_kit::focus_ring(ui, r, theme().r_ctrl);
            }
            if resp.clicked() {
                go_back = true;
            }
        });
        ui.add_space(16.0);

        // Overview card
        ui_kit::section_card(ui, "Project", "", |ui| {
            let w = ui.available_width();
            let ctrl_w = 300.0_f32.min((col * 0.45).max(190.0));
            let label_w = (w - ctrl_w - 16.0).max(100.0);
            Frame::new()
                .inner_margin(Margin::symmetric(0, 12))
                .show(ui, |ui| {
                    ui.set_width(w);
                    ui.horizontal(|ui| {
                        ui.set_width(w);
                        ui.allocate_ui_with_layout(
                            Vec2::new(label_w, 44.0),
                            Layout::left_to_right(Align::Center),
                            |ui| {
                                let (tile, _) =
                                    ui.allocate_exact_size(Vec2::splat(28.0), Sense::hover());
                                ui_kit::paint_monogram_tile(
                                    ui.painter(),
                                    tile,
                                    &name,
                                    T_CAPTION,
                                    theme().r_chip,
                                );
                                ui.add_space(10.0);
                                ui.vertical(|ui| {
                                    ui.spacing_mut().item_spacing = Vec2::new(0.0, 2.0);
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&name)
                                                .font(fm(T_UI))
                                                .color(theme().ink),
                                        )
                                        .truncate(),
                                    );
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(proj)
                                                .font(f(T_CAPTION))
                                                .color(theme().muted),
                                        )
                                        .truncate(),
                                    );
                                });
                            },
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.set_min_height(44.0);
                            if ui_kit::button(ui, "pd-new", "New thread", None, false) {
                                new_thread = true;
                            }
                            ui.add_space(6.0);
                            if ui_kit::button(ui, "pd-open", "Open", Some(Ico::FolderOpen), false) {
                                open_folder = true;
                            }
                            ui.add_space(6.0);
                            if ui_kit::button(ui, "pd-copy", "Copy", Some(Ico::Copy), false) {
                                copy_path = true;
                            }
                        });
                    });
                });
            ui_kit::hairline(ui, 0.0);
            Self::s_row(
                ui,
                "Default project",
                "Used when opening Folk without a specific thread",
                180.0,
                |ui| {
                    if is_default {
                        ui_kit::subtle_chip(ui, "Default");
                    } else if ui_kit::button(ui, "pd-default", "Set as default", None, false) {
                        set_default = true;
                    }
                },
            );
        });

        // Defaults card (Static check, Loop mode, Reasoning effort)
        let mut updated_cfg = local_cfg.clone();
        let mut cfg_changed = false;

        ui_kit::section_card(
            ui,
            "Defaults",
            "Inherits global settings unless overridden here or in folk.json",
            |ui| {
                let verify_desc = match eff_src {
                    "off" => {
                        if local_cfg.verify_cmd.as_deref() == Some("off") {
                            "Disabled for this project (local override)".to_string()
                        } else {
                            "Disabled by folk.json".to_string()
                        }
                    }
                    "override" => format!(
                        "Custom override: {}",
                        local_cfg.verify_cmd.as_deref().unwrap_or("")
                    ),
                    "folk.json" => format!(
                        "From folk.json: {}",
                        pf.as_ref()
                            .and_then(|p| p.verify_cmd.as_deref())
                            .unwrap_or("")
                    ),
                    "auto" => format!(
                        "Auto-detected static check: {}",
                        eff_lbl.as_deref().unwrap_or("none")
                    ),
                    _ => "Auto-detects static checks on edited files".to_string(),
                };
                let auto_chip_lbl = match auto_lbl.as_deref() {
                    Some(l) if l.chars().count() <= 14 => format!("Auto ({l})"),
                    _ => "Auto".to_string(),
                };
                let selected_vmode: u8 = if self.settings.project_custom_verify {
                    1
                } else {
                    match local_cfg.verify_cmd.as_deref() {
                        Some("off") => 2,
                        Some("auto") => 0,
                        Some(_) => 1,
                        None => match eff_src {
                            "off" => 2,
                            "folk.json" => 1,
                            _ => 0,
                        },
                    }
                };
                let v_items: [(&str, u8); 3] = [
                    (auto_chip_lbl.as_str(), 0),
                    ("Custom", 1),
                    ("Off", 2),
                ];
                let picked_vmode = Self::s_row(ui, "Static check", &verify_desc, chip_cw, |ui| {
                    let chosen = ui_kit::chip_flow(
                        ui,
                        "pd-verify-mode",
                        &v_items,
                        Some(selected_vmode),
                        if local_cfg.verify_cmd.is_some() {
                            (chip_cw - 40.0).max(120.0)
                        } else {
                            chip_cw
                        },
                        true,
                    );
                    if local_cfg.verify_cmd.is_some() {
                        ui.add_space(6.0);
                        if ui_kit::icon_button(
                            ui,
                            "pd-verify-reset",
                            Ico::Refresh,
                            32.0,
                            17.0,
                            false,
                            false,
                            true,
                            "Reset to inherited default",
                        ) {
                            reset_verify = true;
                        }
                    }
                    chosen
                });
                if let Some(vm) = picked_vmode {
                    match vm {
                        0 => {
                            let pf_has_verify = pf
                                .as_ref()
                                .and_then(|p| p.verify_cmd.as_ref())
                                .is_some();
                            updated_cfg.verify_cmd = if pf_has_verify {
                                Some("auto".to_string())
                            } else {
                                None
                            };
                            self.settings.project_custom_verify = false;
                            self.settings.project_verify_field.clear();
                            cfg_changed = true;
                        }
                        1 => {
                            self.settings.project_custom_verify = true;
                            if self.settings.project_verify_field.trim().is_empty() {
                                let seed = local_cfg
                                    .verify_cmd
                                    .as_deref()
                                    .filter(|s| *s != "auto" && *s != "off")
                                    .or_else(|| {
                                        pf.as_ref()
                                            .and_then(|p| p.verify_cmd.as_deref())
                                            .filter(|s| *s != "auto" && *s != "off")
                                    })
                                    .unwrap_or("");
                                self.settings.project_verify_field = seed.to_string();
                            }
                        }
                        _ => {
                            updated_cfg.verify_cmd = Some("off".to_string());
                            self.settings.project_custom_verify = false;
                            self.settings.project_verify_field.clear();
                            cfg_changed = true;
                        }
                    }
                }
                let show_custom_cmd = self.settings.project_custom_verify
                    || matches!(
                        local_cfg.verify_cmd.as_deref(),
                        Some(s) if s != "auto" && s != "off"
                    );
                if show_custom_cmd {
                    ui_kit::hairline(ui, 0.0);
                    let lost = Self::s_row(
                        ui,
                        "Command",
                        "Static check run after edits (compile, typecheck, vet, or lint)",
                        text_cw,
                        |ui| {
                            ui_kit::text_input(
                                ui,
                                "pd-verify-cmd",
                                text_cw,
                                &mut self.settings.project_verify_field,
                                "cargo clippy --tests",
                                false,
                            )
                            .lost_focus()
                        },
                    );
                    if lost {
                        let parsed =
                            agent::parse_verify_cmd_value(&self.settings.project_verify_field);
                        if parsed != updated_cfg.verify_cmd {
                            updated_cfg.verify_cmd = parsed;
                            cfg_changed = true;
                        }
                        if matches!(
                            updated_cfg.verify_cmd.as_deref(),
                            None | Some("auto") | Some("off")
                        ) {
                            self.settings.project_custom_verify = false;
                        }
                    }
                }
                if reset_verify {
                    updated_cfg.verify_cmd = None;
                    self.settings.project_custom_verify = false;
                    self.settings.project_verify_field.clear();
                    cfg_changed = true;
                }

                ui_kit::hairline(ui, 0.0);
                let pf_loop = pf.as_ref().and_then(|p| p.loop_mode);
                let loop_desc = if local_cfg.loop_mode.is_some() {
                    "Overridden for this project".to_string()
                } else if let Some(m) = pf_loop {
                    format!("From folk.json ({})", m.label())
                } else {
                    format!("Inheriting global ({})", self.cfg.loop_cfg.mode.label())
                };
                let cur_loop_opt = local_cfg.loop_mode;
                let loop_items: [(&str, Option<LoopMode>); 5] = [
                    ("Inherit", None),
                    ("Single", Some(LoopMode::Off)),
                    ("Auto", Some(LoopMode::Auto)),
                    ("Critique", Some(LoopMode::Deep)),
                    ("Parallel", Some(LoopMode::Race)),
                ];
                let picked_loop = Self::s_row(ui, "Pass mode", &loop_desc, chip_cw, |ui| {
                    ui_kit::chip_flow(
                        ui,
                        "pd-loop",
                        &loop_items,
                        Some(cur_loop_opt),
                        chip_cw,
                        true,
                    )
                });
                if let Some(lm) = picked_loop {
                    if lm != updated_cfg.loop_mode {
                        updated_cfg.loop_mode = lm;
                        cfg_changed = true;
                    }
                }

                ui_kit::hairline(ui, 0.0);
                fn eff_display(s: &str) -> &str {
                    match s.trim().to_ascii_lowercase().as_str() {
                        "" => "Default",
                        "low" => "Low",
                        "high" => "High",
                        "xhigh" | "max" => "Max",
                        _ => s.trim(),
                    }
                }
                let pf_eff = pf.as_ref().and_then(|p| p.reasoning_effort.as_deref());
                let eff_desc = if local_cfg.reasoning_effort.is_some() {
                    "Overridden for this project".to_string()
                } else if let Some(e) = pf_eff {
                    format!("From folk.json ({})", eff_display(e))
                } else {
                    format!(
                        "Inheriting global ({})",
                        eff_display(&self.cfg.reasoning_effort)
                    )
                };
                let cur_eff_key = local_cfg
                    .reasoning_effort
                    .as_deref()
                    .unwrap_or("__inherit__");
                let eff_items: [(&str, &str); 5] = [
                    ("Inherit", "__inherit__"),
                    ("Default", ""),
                    ("Low", "low"),
                    ("High", "high"),
                    ("Max", "xhigh"),
                ];
                let picked_eff = Self::s_row(ui, "Reasoning effort", &eff_desc, chip_cw, |ui| {
                    ui_kit::chip_flow(
                        ui,
                        "pd-effort",
                        &eff_items,
                        Some(cur_eff_key),
                        chip_cw,
                        true,
                    )
                });
                if let Some(ev) = picked_eff {
                    let next = if ev == "__inherit__" {
                        None
                    } else {
                        Some(ev.to_string())
                    };
                    if next != updated_cfg.reasoning_effort {
                        updated_cfg.reasoning_effort = next;
                        cfg_changed = true;
                    }
                }
            },
        );

        if cfg_changed {
            if updated_cfg.is_empty() {
                self.project_settings.remove(proj);
            } else {
                self.project_settings
                    .insert(proj.to_string(), updated_cfg.clone());
            }
            self.invalidate_project_caches();
            self.save_settings_live();
        }

        // Project files card (AGENTS.md & folk.json)
        let agents_path = proj_path.join("AGENTS.md");
        let agents_exists = agents_path.is_file();
        let folk_json_path = proj_path.join(agent::PROJECT_CONFIG_FILE);
        let folk_json_exists = folk_json_path.is_file();
        ui_kit::section_card(
            ui,
            "Project files",
            "Optional checked-in files the agent reads and can update for you",
            |ui| {
                if Self::s_row(
                    ui,
                    "AGENTS.md",
                    "Repository conventions loaded into the system prompt",
                    140.0,
                    |ui| {
                        ui_kit::button(
                            ui,
                            "pd-agents",
                            if agents_exists { "Open" } else { "Create" },
                            Some(Ico::FileText),
                            false,
                        )
                    },
                ) {
                    open_file_req = Some((agents_path.clone(), "AGENTS.md", !agents_exists));
                }
                ui_kit::hairline(ui, 0.0);
                if Self::s_row(
                    ui,
                    "folk.json",
                    "Checked-in config for verify_cmd, loop_mode, reasoning_effort",
                    140.0,
                    |ui| {
                        ui_kit::button(
                            ui,
                            "pd-folk-json",
                            if folk_json_exists { "Open" } else { "Create" },
                            Some(Ico::FileText),
                            false,
                        )
                    },
                ) {
                    open_file_req = Some((
                        folk_json_path.clone(),
                        agent::PROJECT_CONFIG_FILE,
                        !folk_json_exists,
                    ));
                }
            },
        );

        if !is_default && !is_active {
            ui_kit::section_card(ui, "Danger zone", "", |ui| {
                if Self::s_row(
                    ui,
                    "Remove project",
                    "Removes from Folk's list; files on disk are untouched",
                    140.0,
                    |ui| ui_kit::button_destructive(ui, "rm-proj-detail", "Remove"),
                ) {
                    do_remove = true;
                }
            });
        }

        if go_back {
            self.select_settings_project(None);
        } else if new_thread {
            self.commit_settings_fields();
            let _ = self.open_new_thread(proj);
        } else if open_folder {
            if let Err(e) = std::process::Command::new("xdg-open")
                .arg(proj)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
            {
                self.toast(&format!("Cannot open folder: {e}"), true);
            }
        } else if copy_path {
            ui.ctx().copy_text(proj.to_string());
            self.toast("Copied", false);
        } else if set_default {
            match self.set_default_project(proj) {
                Ok(_) => self.toast("Default project updated", false),
                Err(e) => self.toast(&format!("Cannot set default project: {e}"), true),
            }
        } else if do_remove {
            self.remove_project(proj);
        } else if let Some((path, rel, create)) = open_file_req {
            if create {
                let starter = if rel == "AGENTS.md" {
                    "# Project instructions\n\n".to_string()
                } else if !updated_cfg.is_empty() {
                    format!("{}\n", updated_cfg.to_value().to_json())
                } else {
                    "{\n}\n".to_string()
                };
                if let Err(e) = fs::write(&path, starter) {
                    self.toast(&format!("Could not create {rel}: {e}"), true);
                    return;
                }
                self.invalidate_project_caches();
            }
            self.open_file_view(&path, rel);
        }
    }
}
