// Empty-thread project heading trigger and searchable floating project picker popover.
use crate::gui::persistence::{ensure_project, project_name};
use crate::gui::theme::*;
use crate::gui::ui_kit;
use crate::gui::{AddProjectOrigin, FolkApp};
use eframe::egui::{self, Align2, CornerRadius, RichText, Sense, Vec2};
use std::path::PathBuf;

impl FolkApp {
    pub(crate) fn draft_project_heading(&mut self, ui: &mut egui::Ui) {
        let project = self
            .side.active_draft
            .and_then(|id| self.side.pending_drafts.iter().find(|d| d.id == id))
            .map(|d| d.project.clone())
            .unwrap_or_else(|| self.cfg.workdir.display().to_string());
        let name = project_name(Some(&project));
        let row_w = ui.available_width();
        let lead = "Start a thread in";
        let lead_font = f(24.0);
        let proj_font = fm(24.0);
        let lead_w = measure_text_w(ui, lead, lead_font.clone());
        let name_w = measure_text_w(ui, &name, proj_font.clone());
        let gap = 4.0;
        let chev_w = 18.0;
        let trig_w = 6.0 + name_w + 4.0 + chev_w + 6.0;
        let total = lead_w + gap + trig_w;
        let stacked = total > row_w - 8.0;
        let pad = if stacked { 8.0 } else { 6.0 };
        let inner_gap = if stacked { 6.0 } else { 4.0 };
        let (lead_font_draw, proj_font_draw, chev_size) = if stacked {
            (f(20.0), fm(22.0), 16.0)
        } else {
            (lead_font, proj_font, chev_w)
        };
        let (lead_w_s, trig_w_s) = if stacked {
            let lw = measure_text_w(ui, lead, lead_font_draw.clone());
            let nw = measure_text_w(ui, &name, proj_font_draw.clone());
            (lw, (pad * 2.0 + nw + inner_gap + chev_size).min(row_w))
        } else {
            (lead_w, trig_w)
        };
        let row_h = if stacked { 96.0 } else { 48.0 };
        let (rect, _) = ui.allocate_exact_size(Vec2::new(row_w, row_h), Sense::hover());
        let (lead_pos, trig_min) = if stacked {
            let lead_pos = egui::pos2(rect.center().x - lead_w_s / 2.0, rect.min.y + 18.0);
            let trig_min = egui::pos2(rect.center().x - trig_w_s / 2.0, rect.min.y + 42.0);
            (lead_pos, trig_min)
        } else {
            let x0 = rect.min.x + ((row_w - total) / 2.0).max(0.0);
            let cy = rect.center().y;
            (
                egui::pos2(x0, cy),
                egui::pos2(x0 + lead_w + gap, cy - 24.0),
            )
        };
        ui.painter().text(
            lead_pos,
            Align2::LEFT_CENTER,
            lead,
            lead_font_draw,
            theme().muted,
        );
        let trig = egui::Rect::from_min_size(trig_min, Vec2::new(trig_w_s, 48.0));
        if self.picker.open {
            self.picker.anchor = Some(trig);
        }
        let cy = trig.center().y;
        let cresp = ui
            .interact(
                trig,
                ui.make_persistent_id("hero-project-chip"),
                Sense::click(),
            )
            .on_hover_text("Switch project")
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        if cresp.hovered() || self.picker.open {
            ui.painter().rect_filled(
                trig,
                CornerRadius::same(theme().r_card),
                if self.picker.open {
                    theme().sel_side
                } else {
                    theme().hover_side
                },
            );
        }
        if cresp.has_focus() {
            focus_ring(ui, trig, theme().r_card);
        }
        ui.painter().text(
            egui::pos2(trig.min.x + pad, cy),
            Align2::LEFT_CENTER,
            ellipsize(
                ui.ctx(),
                &name,
                proj_font_draw.clone(),
                (trig.width() - pad * 2.0 - chev_size - inner_gap).max(40.0),
            ),
            proj_font_draw,
            theme().ink,
        );
        stroke_icon(
            ui.painter(),
            egui::pos2(trig.max.x - pad - chev_size / 2.0, cy),
            chev_size,
            Ico::ChevDown,
            theme().muted,
        );
        if cresp.clicked() {
            let next_open = !self.picker.open;
            self.close_all_popups();
            self.picker.open = next_open;
            self.picker.anchor = Some(trig);
            if self.picker.open {
                self.picker.query.clear();
                self.picker.sel = 0;
                self.picker.focus = true;
            }
        }
    }

    pub(crate) fn project_picker_popup(&mut self, ctx: &egui::Context) {
        if !self.picker.open {
            return;
        }
        let screen = ctx.viewport_rect();
        let w = 400.0f32.min((screen.width() - 24.0).max(240.0));
        let pos = if let Some(a) = self.picker.anchor {
            let x = (a.min.x + a.width() / 2.0 - w / 2.0).clamp(
                screen.min.x + 12.0,
                (screen.max.x - w - 12.0).max(screen.min.x + 12.0),
            );
            let y = (a.max.y + 8.0).min((screen.max.y - 160.0).max(screen.min.y + 64.0));
            egui::pos2(x, y)
        } else {
            egui::pos2(
                screen.center().x - w / 2.0,
                (screen.center().y - 60.0).max(64.0),
            )
        };
        let list_max_h = (screen.max.y - pos.y - 130.0).clamp(108.0, 324.0);
        let current = self.cfg.workdir.display().to_string();
        let all_projects = self.projects.clone();
        let q = self.picker.query.trim().to_lowercase();
        let projects: Vec<String> = all_projects
            .iter()
            .filter(|p| {
                q.is_empty()
                    || p.to_lowercase().contains(&q)
                    || project_name(Some(p)).to_lowercase().contains(&q)
            })
            .cloned()
            .collect();
        let mut pick: Option<String> = None;
        let mut add = false;
        let area = ui_kit::popover_card(
            ctx,
            "project-picker",
            pos,
            Align2::LEFT_TOP,
            w,
            8,
            true,
            false,
            |ui, inner_w| {
                ui.add_space(2.0);
                let sel_clamped = if projects.is_empty() {
                    0
                } else {
                    self.picker.sel.min(projects.len() - 1)
                };
                // Consume list navigation keys BEFORE search_bar so caret never jumps on Up/Down.
                let (up, down, enter) = ui.ctx().input_mut(|i| {
                    let u = i.modifiers.is_none()
                        && i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp);
                    let d = i.modifiers.is_none()
                        && i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown);
                    let e = i.modifiers.is_none()
                        && i.consume_key(egui::Modifiers::NONE, egui::Key::Enter);
                    (u, d, e)
                });
                if !projects.is_empty() {
                    if up {
                        self.picker.sel = if sel_clamped == 0 {
                            projects.len() - 1
                        } else {
                            sel_clamped - 1
                        };
                    }
                    if down {
                        self.picker.sel = (sel_clamped + 1) % projects.len();
                    }
                    if enter {
                        pick = Some(projects[sel_clamped].clone());
                    }
                }
                let search = ui_kit::search_bar(
                    ui,
                    "picker-projects",
                    &mut self.picker.query,
                    "Search projects",
                    inner_w,
                    34.0,
                    &mut self.picker.focus,
                    None,
                    true,
                );
                if search.response.changed() || search.cleared {
                    self.picker.sel = 0;
                }
                ui.add_space(6.0);
                let pointer_moved = ui.input(|i| i.pointer.delta().length_sq() > 0.25);
                let rows_h = projects.len() as f32 * 54.0;
                let need_scroll = rows_h > list_max_h;
                let mut draw_projects = |ui: &mut egui::Ui, rw: f32| {
                    ui.spacing_mut().item_spacing = Vec2::ZERO;
                    for (pi, p) in projects.iter().enumerate() {
                        let name = project_name(Some(p));
                        let is_cur = p == &current;
                        let (rect, presp) =
                            ui.allocate_exact_size(Vec2::new(rw, 54.0), Sense::click());
                        let hovered = presp.hovered();
                        if hovered && pointer_moved {
                            self.picker.sel = pi;
                        }
                        let is_sel = pi == self.picker.sel.min(projects.len().saturating_sub(1));
                        if hovered || is_sel || presp.has_focus() {
                            ui.painter().rect_filled(
                                rect,
                                CornerRadius::same(theme().r_ctrl),
                                if is_sel {
                                    theme().sel_side
                                } else {
                                    theme().hover_side
                                },
                            );
                        }
                        if presp.has_focus() {
                            focus_ring(ui, rect, theme().r_ctrl);
                        }
                        if need_scroll && is_sel && (up || down) {
                            ui.scroll_to_rect(rect, None);
                        }
                        let cy = rect.center().y;
                        let tile = egui::Rect::from_min_size(
                            egui::pos2(rect.min.x + 10.0, cy - 12.0),
                            Vec2::splat(24.0),
                        );
                        paint_monogram_tile(
                            ui.painter(),
                            tile,
                            &name,
                            T_MONOGRAM,
                            theme().r_chip,
                        );
                        ui.painter().text(
                            egui::pos2(rect.min.x + 44.0, cy - 9.0),
                            Align2::LEFT_CENTER,
                            ellipsize(ui.ctx(), &name, fm(T_SMALL), (rect.width() - 76.0).max(40.0)),
                            fm(T_SMALL),
                            theme().ink,
                        );
                        ui.painter().text(
                            egui::pos2(rect.min.x + 44.0, cy + 12.0),
                            Align2::LEFT_CENTER,
                            ellipsize(ui.ctx(), p, f(T_MICRO), (rect.width() - 76.0).max(40.0)),
                            f(T_MICRO),
                            theme().muted,
                        );
                        if is_cur {
                            stroke_icon(
                                ui.painter(),
                                egui::pos2(rect.max.x - 16.0, cy),
                                15.0,
                                Ico::Check,
                                theme().link_prose,
                            );
                        }
                        if presp
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            pick = Some(p.clone());
                        }
                    }
                };
                if need_scroll {
                    egui::ScrollArea::vertical()
                        .id_salt("picker-list-scroll")
                        .auto_shrink([false, false])
                        .min_scrolled_height(list_max_h)
                        .max_height(list_max_h)
                        .scroll_bar_visibility(
                            egui::containers::scroll_area::ScrollBarVisibility::VisibleWhenNeeded,
                        )
                        .show(ui, |ui| draw_projects(ui, (inner_w - 10.0).max(160.0)));
                } else {
                    draw_projects(ui, inner_w);
                }
                if projects.is_empty() {
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        ui.add_space(12.0);
                        ui.label(
                            RichText::new("No matching projects")
                                .font(f(T_SMALL))
                                .color(theme().muted),
                        );
                    });
                    ui.add_space(10.0);
                }
                ui.add_space(6.0);
                ui_kit::hairline(ui, 0.0);
                ui.add_space(6.0);
                let (rect, aresp) = ui.allocate_exact_size(
                    Vec2::new(ui.available_width(), 44.0),
                    Sense::click(),
                );
                let hovered = aresp.hovered() || aresp.has_focus();
                if hovered {
                    ui.painter().rect_filled(
                        rect,
                        CornerRadius::same(theme().r_ctrl),
                        theme().hover_side,
                    );
                }
                if aresp.has_focus() {
                    focus_ring(ui, rect, theme().r_ctrl);
                }
                stroke_icon(
                    ui.painter(),
                    egui::pos2(rect.min.x + 22.0, rect.center().y),
                    18.0,
                    Ico::FolderPlus,
                    if hovered { theme().ink } else { theme().muted },
                );
                ui.painter().text(
                    egui::pos2(rect.min.x + 44.0, rect.center().y),
                    Align2::LEFT_CENTER,
                    "Add project…",
                    fm(T_SMALL),
                    if hovered { theme().ink } else { theme().soft },
                );
                if aresp
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                {
                    add = true;
                }
            },
        );
        if let Some(p) = pick {
            self.save_current_input();
            if self.side.active_draft.is_some() {
                if let Some(id) = self.side.active_draft {
                    if let Some(d) = self.side.pending_drafts.iter_mut().find(|d| d.id == id) {
                        d.project = p.clone();
                    }
                    self.mark_drafts_dirty();
                }
                self.cfg.workdir = PathBuf::from(&p);
                self.default_project = p.clone();
                ensure_project(&mut self.projects, &p);
                self.side.expanded_projects.insert(p.clone());
                self.clear_project_caches();
                self.open_file = None;
                self.save_settings_live();
                self.composer.want_focus = true;
            } else {
                let _ = self.open_new_thread(&p);
            }
            self.picker.open = false;
        } else if add {
            self.picker.open = false;
            self.open_add_project(AddProjectOrigin::ProjectPicker);
        }
        let card_rect = area.response.rect;
        if ctx.input(|i| i.pointer.any_pressed()) {
            if let Some(p) =
                ctx.input(|i| i.pointer.interact_pos().or_else(|| i.pointer.press_origin()))
            {
                let on_anchor = self
                    .picker.anchor
                    .map(|a| a.contains(p))
                    .unwrap_or(false);
                if !card_rect.contains(p) && !on_anchor {
                    self.picker.open = false;
                }
            }
        }
    }
}
