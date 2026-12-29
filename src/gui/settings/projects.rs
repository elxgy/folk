// Settings: Projects overview page (project list + default project card).
use crate::gui::persistence::project_name;
use crate::gui::theme::*;
use crate::gui::ui_kit;
use crate::gui::{AddProjectOrigin, FolkApp};
use eframe::egui::{self, Align, CornerRadius, Frame, Layout, Margin, RichText, Sense, Vec2};

impl FolkApp {
    pub(super) fn settings_page_projects(&mut self, ui: &mut egui::Ui, col: f32) {
        if let Some(proj) = self.settings.project.clone() {
            self.settings_page_project_detail(ui, col, &proj);
            return;
        }
        let text_cw = 360.0_f32.min((col * 0.45).max(160.0));
        let mut open_folder = false;
        let mut copy_path = false;
        let mut add_project = false;
        let default = self.default_project.clone();
        let mut new_thread_path: Option<String> = None;
        let mut configure_path: Option<String> = None;
        let projects = self.projects.clone();
        let session_dirs: Vec<std::path::PathBuf> =
            self.sessions.iter().map(|(d, _, _)| d.clone()).collect();
        let mut session_counts: std::collections::HashMap<String, usize> =
            std::collections::HashMap::new();
        for dir in &session_dirs {
            if let Some(cwd) = self.cached_session_cwd(dir) {
                *session_counts.entry(cwd).or_insert(0) += 1;
            }
        }
        let proj_checks: Vec<(String, Option<String>, &'static str, usize)> = projects
            .iter()
            .map(|p| {
                let (lbl, src) = self.effective_verify_for(std::path::Path::new(p));
                let cnt = session_counts.get(p).copied().unwrap_or(0);
                (p.clone(), lbl, src, cnt)
            })
            .collect();

        let (proj_jump_alpha, proj_need_scroll) = Self::settings_jump_check(ui, "Projects");
        let mut first_proj_rect: Option<egui::Rect> = None;

        ui_kit::section_card(
            ui,
            "Your projects",
            "Select a project to configure static checks, defaults, and repo files",
            |ui| {
                let clicked = Self::s_row(ui, "Add project", "", 150.0, |ui| {
                    ui_kit::button(ui, "add-project", "Add", Some(Ico::FolderPlus), false)
                });
                if clicked {
                    add_project = true;
                }
                for (p, check_lbl, check_src, count) in &proj_checks {
                    ui_kit::hairline(ui, 0.0);
                    let name = project_name(Some(p));
                    let is_default = p == &default;
                    let threads_part = if *count == 1 {
                        "1 thread".to_string()
                    } else {
                        format!("{count} threads")
                    };
                    let check_part = if *check_src == "off" {
                        " · checks off".to_string()
                    } else if let Some(lbl) = check_lbl {
                        format!(" · {lbl}")
                    } else {
                        String::new()
                    };
                    let desc = format!("{p} · {threads_part}{check_part}");
                    let mut p_new = false;
                    let mut p_cfg = false;
                    let ctrl_w = if is_default { 290.0 } else { 220.0 };
                    let w = ui.available_width();
                    let label_w = (w - ctrl_w - 16.0).max(100.0);
                    let bg_slot = ui.painter().add(egui::Shape::Noop);
                    let row_fr = Frame::new()
                        .inner_margin(Margin::symmetric(0, 12))
                        .show(ui, |ui| {
                            ui.set_width(w);
                            ui.horizontal(|ui| {
                                ui.set_width(w);
                                ui.allocate_ui_with_layout(
                                    Vec2::new(label_w, 42.0),
                                    Layout::left_to_right(Align::Center),
                                    |ui| {
                                        let (tile, _) = ui.allocate_exact_size(
                                            Vec2::splat(28.0),
                                            Sense::hover(),
                                        );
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
                                                    RichText::new(&desc)
                                                        .font(f(T_MICRO))
                                                        .color(theme().muted),
                                                )
                                                .truncate(),
                                            );
                                        });
                                    },
                                );
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.set_min_height(42.0);
                                    if ui_kit::button(
                                        ui,
                                        &format!("cfg-{p}"),
                                        "Configure",
                                        None,
                                        false,
                                    ) {
                                        p_cfg = true;
                                    }
                                    ui.add_space(6.0);
                                    if ui_kit::button(
                                        ui,
                                        &format!("new-{p}"),
                                        "New thread",
                                        None,
                                        false,
                                    ) {
                                        p_new = true;
                                    }
                                    if is_default {
                                        ui.add_space(6.0);
                                        ui_kit::subtle_chip(ui, "Default");
                                    }
                                });
                            });
                        });
                    if proj_jump_alpha > 0.01 {
                        let hl = row_fr.response.rect.expand2(Vec2::new(10.0, -2.0));
                        ui.painter().set(
                            bg_slot,
                            egui::Shape::rect_filled(
                                hl,
                                CornerRadius::same(theme().r_ctrl),
                                with_alpha(theme().link, (proj_jump_alpha * 34.0) as u8),
                            ),
                        );
                        if first_proj_rect.is_none() {
                            first_proj_rect = Some(row_fr.response.rect);
                        }
                    }
                    if p_cfg {
                        configure_path = Some(p.clone());
                    }
                    if p_new {
                        new_thread_path = Some(p.clone());
                    }
                }
            },
        );
        if proj_need_scroll {
            if let Some(r) = first_proj_rect {
                Self::mark_settings_jump_scrolled(ui, r);
            }
        }

        ui_kit::section_card(ui, "Default project", "", |ui| {
            let lost = Self::s_row(ui, "Project folder", "", text_cw, |ui| {
                ui_kit::text_input(
                    ui,
                    "workdir",
                    text_cw,
                    &mut self.settings.workdir_field,
                    "/path/to/project",
                    false,
                )
                .lost_focus()
            });
            if lost {
                self.commit_settings_fields();
            }
            ui_kit::hairline(ui, 0.0);
            Self::s_row(ui, "Actions", "", 264.0, |ui| {
                if ui_kit::button(ui, "open-folder", "Open folder", Some(Ico::FolderOpen), false) {
                    open_folder = true;
                }
                ui.add_space(8.0);
                if ui_kit::button(ui, "copy-path", "Copy path", Some(Ico::Copy), false) {
                    copy_path = true;
                }
            });
        });

        if open_folder {
            if let Err(e) = std::process::Command::new("xdg-open")
                .arg(&default)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
            {
                self.toast(&format!("Cannot open folder: {e}"), true);
            }
        }
        if copy_path {
            ui.ctx().copy_text(default);
            self.toast("Copied", false);
        }
        if add_project {
            self.commit_settings_fields();
            self.open_add_project(AddProjectOrigin::Settings);
        }
        if let Some(p) = configure_path {
            self.commit_settings_fields();
            self.select_settings_project(Some(p));
        }
        if let Some(p) = new_thread_path {
            self.commit_settings_fields();
            let _ = self.open_new_thread(&p);
        }
    }
}
