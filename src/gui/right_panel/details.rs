use super::git_data::spawn_terminal_in;
use crate::gui::persistence::project_name;
use crate::gui::theme::*;
use crate::gui::ui_kit;
use crate::gui::FolkApp;
use eframe::egui::{self, Align2, CornerRadius, Frame, Margin, Sense, Vec2};
use folk::json::{self, Value};
use std::fs;
use std::time::{Duration, Instant};

impl FolkApp {
    pub(super) fn rp_workspace_menu(&mut self, ui: &mut egui::Ui, rect: egui::Rect) {
        let workdir = self.cfg.workdir.display().to_string();
        let branch = self
            .git.status
            .as_ref()
            .filter(|status| status.workdir == self.cfg.workdir && !status.branch.is_empty())
            .map(|status| status.branch.clone());

        ui_kit::popup_menu_at(
            ui,
            rect,
            "rp-workspace-menu",
            "Workspace actions",
            None,
            true,
            !self.any_modal_open,
            |ui| {
                ui.set_min_width(170.0);
                let text = project_name(Some(&workdir));
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(text)
                            .font(fm(T_CAPTION))
                            .color(theme().muted),
                    )
                    .truncate(),
                )
                .on_hover_text(&workdir);
                if ui.button("Copy workspace path").clicked() {
                    ui.ctx().copy_text(workdir.clone());
                    self.toast("Copied path", false);
                }
                if let Some(branch) = &branch {
                    if ui
                        .button("Copy branch name")
                        .on_hover_text(branch)
                        .clicked()
                    {
                        ui.ctx().copy_text(branch.clone());
                        self.toast("Copied branch", false);
                    }
                }
                if ui.button("Open terminal").clicked() {
                    if let Err(error) = spawn_terminal_in(&self.cfg.workdir) {
                        self.toast(&error, true);
                    }
                }
                if ui.button("Open project folder").clicked() {
                    if let Err(error) = std::process::Command::new("xdg-open")
                        .arg(&self.cfg.workdir)
                        .stdin(std::process::Stdio::null())
                        .stdout(std::process::Stdio::null())
                        .stderr(std::process::Stdio::null())
                        .spawn()
                    {
                        self.toast(&format!("Cannot open folder: {error}"), true);
                    }
                }
            },
        );
    }

    pub(super) fn current_session_plan(&mut self, ctx: &egui::Context) -> Vec<Value> {
        const COMPLETED_PLAN_GRACE_SECS: u64 = 15;
        let steps = self.plan_steps();
        if steps.is_empty() {
            if let Some(sd) = self.cfg.session_dir.as_ref() {
                self.rp.plan_completed_at.remove(sd);
            }
            return steps;
        }
        let total = steps.len();
        let done = steps
            .iter()
            .filter(|s| s.get_str("status") == Some("completed"))
            .count();
        let all_done = total > 0 && done == total;
        let is_running = self.active_is_running();
        let mut clear_plan_now = false;
        if let Some(sd) = self.cfg.session_dir.clone() {
            if all_done && !is_running {
                if !self.rp.plan_completed_at.contains_key(&sd) {
                    let disk_age_expired = fs::metadata(sd.join("plan.json"))
                        .and_then(|m| m.modified())
                        .ok()
                        .and_then(|t| t.elapsed().ok())
                        .map(|d| d.as_secs() >= COMPLETED_PLAN_GRACE_SECS)
                        .unwrap_or(false);
                    if disk_age_expired {
                        clear_plan_now = true;
                    } else {
                        self.rp.plan_completed_at.insert(sd.clone(), Instant::now());
                    }
                }
                if !clear_plan_now {
                    if let Some(first_seen) = self.rp.plan_completed_at.get(&sd) {
                        let elapsed = first_seen.elapsed();
                        if elapsed.as_secs() >= COMPLETED_PLAN_GRACE_SECS {
                            clear_plan_now = true;
                        } else {
                            let rem = Duration::from_secs(COMPLETED_PLAN_GRACE_SECS)
                                .saturating_sub(elapsed);
                            ctx.request_repaint_after(rem.min(Duration::from_secs(1)));
                        }
                    }
                }
            } else {
                self.rp.plan_completed_at.remove(&sd);
            }
        }
        if clear_plan_now {
            self.clear_active_plan();
            return Vec::new();
        }
        steps
    }

    pub(super) fn rp_tasks(&mut self, ui: &mut egui::Ui, steps: &[Value]) {
        let total = steps.len();
        let done = steps
            .iter()
            .filter(|s| s.get_str("status") == Some("completed"))
            .count();
        let all_done = total > 0 && done == total;
        let is_running = self.active_is_running();
        let w = ui.available_width();
        let mut toggle_clicked = false;
        let mut clear_clicked = false;

        Frame::new()
            .inner_margin(Margin::symmetric(4, 0))
            .show(ui, |ui| {
                let inner_w = (w - 8.0).max(120.0);
                ui.set_width(inner_w);
                ui.spacing_mut().item_spacing = Vec2::ZERO;

                let (hrect, _) = ui.allocate_exact_size(Vec2::new(inner_w, 26.0), Sense::hover());
                let hy = hrect.center().y;
                let clear_w = if all_done && !is_running { 26.0 } else { 0.0 };
                let header_hit = egui::Rect::from_min_max(
                    hrect.min,
                    egui::pos2(hrect.max.x - clear_w, hrect.max.y),
                );
                let hresp = ui
                    .interact(
                        header_hit,
                        ui.make_persistent_id("rp-tasks-hdr"),
                        Sense::click(),
                    )
                    .on_hover_text(if self.rp.tasks_collapsed {
                        "Expand tasks"
                    } else {
                        "Collapse tasks"
                    })
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                let active_th = hresp.hovered() || hresp.has_focus();
                if active_th {
                    ui.painter().rect_filled(
                        header_hit,
                        CornerRadius::same(theme().r_chip),
                        theme().hover_side,
                    );
                }
                if hresp.has_focus() {
                    ui_kit::focus_ring(ui, header_hit, theme().r_chip);
                }
                stroke_icon(
                    ui.painter(),
                    egui::pos2(header_hit.min.x + 8.0, hy),
                    13.0,
                    if self.rp.tasks_collapsed {
                        Ico::ChevRight
                    } else {
                        Ico::ChevDown
                    },
                    if active_th {
                        theme().ink
                    } else {
                        theme().muted
                    },
                );
                ui.painter().text(
                    egui::pos2(header_hit.min.x + 21.0, hy),
                    Align2::LEFT_CENTER,
                    "Tasks",
                    fm(T_CAPTION),
                    if active_th { theme().ink } else { theme().soft },
                );
                ui.painter().text(
                    egui::pos2(header_hit.max.x - 4.0, hy),
                    Align2::RIGHT_CENTER,
                    format!("{done}/{total}"),
                    f(T_CAPTION),
                    if all_done { theme().ok } else { theme().muted },
                );
                if hresp.clicked() {
                    toggle_clicked = true;
                }
                if all_done && !is_running {
                    let clr_r = egui::Rect::from_center_size(
                        egui::pos2(hrect.max.x - 11.0, hy),
                        Vec2::splat(22.0),
                    );
                    if ui_kit::icon_button_at(
                        ui,
                        clr_r,
                        "rp-tasks-clear",
                        Ico::X,
                        13.0,
                        false,
                        false,
                        true,
                        "Clear completed tasks",
                    ) {
                        clear_clicked = true;
                    }
                }

                ui.add_space(3.0);

                let draw_task_row =
                    |ui: &mut egui::Ui, idx: usize, goal: &str, status: &str, row_w: f32| {
                        let (rect, _) =
                            ui.allocate_exact_size(Vec2::new(row_w, 25.0), Sense::hover());
                        let cy = rect.center().y;
                        let ix = rect.min.x + 9.0;
                        match status {
                            "completed" => stroke_icon(
                                ui.painter(),
                                egui::pos2(ix, cy),
                                14.0,
                                Ico::Check,
                                theme().ok,
                            ),
                            "in_progress" => stroke_icon(
                                ui.painter(),
                                egui::pos2(ix, cy),
                                14.0,
                                Ico::CircleDot,
                                theme().link,
                            ),
                            _ => stroke_icon(
                                ui.painter(),
                                egui::pos2(ix, cy),
                                14.0,
                                Ico::Circle,
                                theme().faint,
                            ),
                        }
                        let col = match status {
                            "in_progress" => theme().ink,
                            "completed" => theme().faint,
                            _ => theme().soft,
                        };
                        ui.painter().text(
                            egui::pos2(rect.min.x + 24.0, cy),
                            Align2::LEFT_CENTER,
                            ellipsize(ui.ctx(), goal, f(T_MICRO), (row_w - 28.0).max(40.0)),
                            f(T_MICRO),
                            col,
                        );
                        ui.interact(
                            rect,
                            ui.make_persistent_id(("rp-task", idx)),
                            Sense::hover(),
                        )
                        .on_hover_text(goal.to_string());
                    };

                if self.rp.tasks_collapsed {
                    let cur = steps
                        .iter()
                        .find(|s| s.get_str("status") == Some("in_progress"))
                        .or_else(|| {
                            steps
                                .iter()
                                .find(|s| s.get_str("status") != Some("completed"))
                        });
                    if let Some(st) = cur {
                        draw_task_row(
                            ui,
                            0,
                            st.get_str("goal").unwrap_or(""),
                            st.get_str("status").unwrap_or("pending"),
                            inner_w,
                        );
                    } else {
                        let (rect, _) =
                            ui.allocate_exact_size(Vec2::new(inner_w, 24.0), Sense::hover());
                        stroke_icon(
                            ui.painter(),
                            egui::pos2(rect.min.x + 9.0, rect.center().y),
                            14.0,
                            Ico::Check,
                            theme().ok,
                        );
                        ui.painter().text(
                            egui::pos2(rect.min.x + 24.0, rect.center().y),
                            Align2::LEFT_CENTER,
                            "All tasks complete",
                            f(T_MICRO),
                            theme().ok,
                        );
                    }
                } else {
                    for (index, step) in steps.iter().enumerate() {
                        draw_task_row(
                            ui,
                            index,
                            step.get_str("goal").unwrap_or(""),
                            step.get_str("status").unwrap_or("pending"),
                            inner_w,
                        );
                    }
                }
            });

        if clear_clicked {
            self.clear_active_plan();
            ui.ctx().request_discard("rp-tasks-clear");
        } else if toggle_clicked {
            self.rp.tasks_collapsed = !self.rp.tasks_collapsed;
            ui.ctx().request_discard("rp-tasks-toggle");
        }
    }

    pub(super) fn plan_steps(&mut self) -> Vec<Value> {
        let sd = self.cfg.session_dir.clone();
        let plan_raw = self.cached(format!("plan:{sd:?}"), || {
            sd.as_ref()
                .and_then(|d| fs::read_to_string(d.join("plan.json")).ok())
                .unwrap_or_default()
        });
        match json::parse(&plan_raw) {
            Ok(v) => v.as_arr().unwrap_or(&[]).to_vec(),
            Err(_) => Vec::new(),
        }
    }

    pub(super) fn clear_active_plan(&mut self) {
        if let Some(sd) = self.cfg.session_dir.clone() {
            let _ = fs::remove_file(sd.join("plan.json"));
            self.rp.plan_completed_at.remove(&sd);
            self.caches.io.remove(&format!("plan:{:?}", Some(sd)));
        }
    }
}
