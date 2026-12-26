// Resizable left sidebar: search (title + project + transcript content), drafts, projects, running dots.
use super::persistence::{load_session_search_text, project_name, session_cwd, session_title};
use super::theme::*;
use super::{AddProjectOrigin, FolkApp, ProjectDraft};
use eframe::egui::{self, Align, Align2, CornerRadius, Frame, Margin, RichText, Sense, Stroke, Vec2};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Extract a compact excerpt around the first case-insensitive match of `needle`.
fn match_excerpt(hay: &str, needle: &str) -> Option<String> {
    let low = hay.to_lowercase();
    let idx = low.find(needle)?;
    let prefix_chars = low[..idx].chars().count();
    let start_char = prefix_chars.saturating_sub(24);
    let end_char = (prefix_chars + needle.chars().count() + 44).min(hay.chars().count());
    let mut s: String = hay
        .chars()
        .skip(start_char)
        .take(end_char.saturating_sub(start_char))
        .collect();
    if start_char > 0 {
        s.insert(0, '…');
    }
    if end_char < hay.chars().count() {
        s.push('…');
    }
    Some(s)
}

impl FolkApp {
    pub(crate) const FOOTER_H: f32 = 44.0;

    pub(crate) fn sidebar(&mut self, ui: &mut egui::Ui) {
        let resp = egui::Panel::left("side")
            .resizable(true)
            .show_separator_line(false)
            .default_size(self.sidebar_w)
            .size_range(egui::Rangef::new(260.0, 420.0))
            .frame(
                Frame::new()
                    .fill(theme().side)
                    .inner_margin(Margin::same(12)),
            )
            .show(ui, |ui| {
                let pr = ui.max_rect().expand(12.0);
                ui.painter().line_segment(
                    [
                        egui::pos2(pr.max.x - 0.5, pr.min.y),
                        egui::pos2(pr.max.x - 0.5, pr.max.y),
                    ],
                    Stroke::new(1.0, theme().hair),
                );
                ui.spacing_mut().item_spacing = Vec2::new(0.0, 4.0);
                // Folk brand header row (aligned to sidebar 20px icon / 42px text grid)
                let t = theme();
                let (bh_rect, _) =
                    ui.allocate_exact_size(Vec2::new(ui.available_width(), 28.0), Sense::hover());
                let mark_rect = egui::Rect::from_center_size(
                    egui::pos2(bh_rect.min.x + 20.0, bh_rect.center().y),
                    Vec2::splat(20.0),
                );
                paint_folk_mark(ui.painter(), mark_rect, t);
                let folk_w = Self::text_w(ui, "folk", fb(T_UI));
                ui.painter().text(
                    egui::pos2(bh_rect.min.x + 42.0, bh_rect.center().y),
                    Align2::LEFT_CENTER,
                    "folk",
                    fb(T_UI),
                    t.ink,
                );
                let mode_name = self
                    .themes
                    .iter()
                    .find(|x| x.id == self.theme_id)
                    .map(|x| x.display_name(self.appearance))
                    .unwrap_or("Storm Slate");
                let mode_max = (bh_rect.width() - (42.0 + folk_w + 14.0)).max(0.0);
                if mode_max >= 36.0 {
                    ui.painter().text(
                        egui::pos2(bh_rect.max.x - 4.0, bh_rect.center().y),
                        Align2::RIGHT_CENTER,
                        ellipsize(ui.ctx(), mode_name, f(T_CAPTION), mode_max),
                        f(T_CAPTION),
                        t.muted,
                    );
                }
                ui.add_space(4.0);
                self.sidebar_search_row(ui);
                ui.add_space(2.0);
                self.sidebar_conversations(ui);
                let avail = ui.available_height();
                if avail > Self::FOOTER_H + 8.0 {
                    ui.add_space(avail - Self::FOOTER_H);
                } else {
                    ui.add_space(8.0);
                }
                let foot_w = ui.available_width();
                let (rect, _) =
                    ui.allocate_exact_size(Vec2::new(foot_w, Self::FOOTER_H), Sense::hover());
                ui.painter().line_segment(
                    [
                        egui::pos2(rect.min.x, rect.min.y - 4.0),
                        egui::pos2(rect.max.x, rect.min.y - 4.0),
                    ],
                    Stroke::new(1.0, theme().hair),
                );
                let resp = ui
                    .interact(rect, ui.make_persistent_id("settings-footer"), Sense::click())
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                let hovered = resp.hovered() || resp.has_focus();
                let active = self.show_settings;
                let fill = if active {
                    Some(theme().sel_side)
                } else if hovered {
                    Some(theme().hover_side)
                } else {
                    None
                };
                if let Some(f) = fill {
                    ui.painter().rect(
                        rect,
                        CornerRadius::same(theme().r_ctrl),
                        f,
                        Stroke::NONE,
                        egui::StrokeKind::Inside,
                    );
                }
                let cy = rect.center().y;
                stroke_icon(
                    ui.painter(),
                    egui::pos2(rect.min.x + 20.0, cy),
                    20.0,
                    Ico::Gear,
                    if hovered || active { theme().ink } else { theme().muted },
                );
                ui.painter().text(
                    egui::pos2(rect.min.x + 42.0, cy),
                    Align2::LEFT_CENTER,
                    "Settings",
                    fm(T_UI),
                    if hovered || active { theme().ink } else { theme().soft },
                );
                if resp.has_focus() {
                    focus_ring(ui, rect, theme().r_ctrl);
                }
                if resp.clicked() {
                    if self.show_settings {
                        self.close_settings();
                    } else {
                        self.open_settings();
                    }
                }
            });
        let w = resp.response.rect.width();
        if ui.ctx().input(|i| i.pointer.primary_down()) && (w - self.sidebar_w).abs() > 0.5 {
            self.sidebar_w = w.clamp(260.0, 420.0);
            self.side_dirty = true;
        }
    }

    fn sidebar_search_row(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(4.0, 0.0);
            let total_w = ui.available_width();
            let btn_w = 36.0;
            let search_w = (total_w - btn_w - 4.0).max(80.0);
            let row_h = 38.0;
            let rect = egui::Rect::from_min_size(ui.cursor().min, Vec2::new(search_w, row_h));
            let search_id = ui.make_persistent_id("side-search");
            let focused = ui.memory(|m| m.has_focus(search_id));
            let hovered = ui.rect_contains_pointer(rect);
            let fill = if focused {
                theme().bg
            } else {
                theme().raised
            };
            let stroke_col = if focused {
                theme().link
            } else if hovered {
                theme().hover_strong
            } else {
                theme().hair
            };
            Frame::new()
                .fill(fill)
                .stroke(Stroke::new(if focused { 1.5 } else { 1.0 }, stroke_col))
                .corner_radius(CornerRadius::same(theme().r_ctrl))
                .inner_margin(Margin {
                    left: 10,
                    right: 10,
                    top: 0,
                    bottom: 0,
                })
                .show(ui, |ui| {
                    ui.set_width((search_w - 20.0).max(40.0));
                    ui.set_min_height(row_h);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::ZERO;
                        let (ir, _) =
                            ui.allocate_exact_size(Vec2::new(20.0, row_h), Sense::hover());
                        stroke_icon(
                            ui.painter(),
                            ir.center(),
                            18.0,
                            Ico::Search,
                            if focused { theme().soft } else { theme().muted },
                        );
                        ui.add_space(10.0);
                        let clear_w = if self.find_text.is_empty() { 0.0 } else { 26.0 };
                        let te_w = (ui.available_width() - clear_w).max(20.0);
                        let resp = ui.add(
                            egui::TextEdit::singleline(&mut self.find_text)
                                .id(search_id)
                                .hint_text(RichText::new("Search").font(f(T_SMALL)).color(theme().faint))
                                .font(f(T_SMALL))
                                .frame(Frame::NONE)
                                .desired_width(te_w),
                        );
                        if !self.find_text.is_empty() {
                            let (slot, _) =
                                ui.allocate_exact_size(Vec2::new(26.0, 26.0), Sense::hover());
                            let cr = egui::Rect::from_center_size(slot.center(), Vec2::splat(26.0));
                            let cresp = ui
                                .interact(
                                    cr,
                                    ui.make_persistent_id("side-search-clear"),
                                    Sense::click(),
                                )
                                .on_hover_text("Clear search")
                                .on_hover_cursor(egui::CursorIcon::PointingHand);
                            if cresp.hovered() || cresp.has_focus() {
                                ui.painter().rect(
                                    cr,
                                    CornerRadius::same(theme().r_ctrl),
                                    theme().press_side,
                                    Stroke::NONE,
                                    egui::StrokeKind::Inside,
                                );
                            }
                            stroke_icon(
                                ui.painter(),
                                cr.center(),
                                15.0,
                                Ico::X,
                                if cresp.hovered() || cresp.has_focus() {
                                    theme().ink
                                } else {
                                    theme().muted
                                },
                            );
                            if cresp.has_focus() {
                                focus_ring(ui, cr, theme().r_ctrl);
                            }
                            if cresp.clicked() {
                                self.find_text.clear();
                                resp.request_focus();
                            }
                        }
                    });
                });
            let has_projects = !self.projects.is_empty();
            let target_name = project_name(Some(&self.cfg.workdir.display().to_string()));
            let (brect, bresp) = ui.allocate_exact_size(Vec2::new(36.0, 36.0), Sense::click());
            let bhover = ui.rect_contains_pointer(brect);
            if bhover || bresp.has_focus() {
                ui.painter().rect(
                    brect,
                    CornerRadius::same(theme().r_ctrl),
                    theme().hover_side,
                    Stroke::NONE,
                    egui::StrokeKind::Inside,
                );
            }
            let bcol = if !has_projects {
                theme().faint
            } else if bhover || bresp.has_focus() {
                theme().ink
            } else {
                theme().muted
            };
            stroke_icon(ui.painter(), brect.center(), 20.0, Ico::SquarePen, bcol);
            if bresp.has_focus() {
                focus_ring(ui, brect, theme().r_ctrl);
            }
            let tip = if has_projects {
                format!("New thread in {} (Ctrl+N)", target_name)
            } else {
                "Add a project first".to_string()
            };
            let bresp = bresp
                .on_hover_text(tip)
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            if bresp.clicked() {
                if has_projects {
                    let p = self.cfg.workdir.display().to_string();
                    let _ = self.open_new_thread(&p);
                } else {
                    self.open_add_project(AddProjectOrigin::Sidebar);
                }
            }
        });
    }

    fn sidebar_outline_button(ui: &mut egui::Ui, label: &str, icon: Ico) -> bool {
        let font = fm(T_SMALL);
        let text_w = Self::text_w(ui, label, font.clone());
        let bw = text_w + 42.0 + 14.0;
        let (rect, _) = ui.allocate_exact_size(Vec2::new(bw, 38.0), Sense::hover());
        let resp = ui
            .interact(
                rect,
                ui.make_persistent_id(("outline-btn", label)),
                Sense::click(),
            )
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let hovered = resp.hovered() || resp.has_focus();
        ui.painter().rect(
            rect,
            CornerRadius::same(theme().r_ctrl),
            if hovered {
                theme().hover_side
            } else {
                theme().surface_ctrl
            },
            Stroke::new(1.0, if hovered { theme().hover_strong } else { theme().input_border }),
            egui::StrokeKind::Inside,
        );
        stroke_icon(
            ui.painter(),
            egui::pos2(rect.min.x + 20.0, rect.center().y),
            18.0,
            icon,
            if hovered { theme().ink } else { theme().muted },
        );
        ui.painter().text(
            egui::pos2(rect.min.x + 42.0, rect.center().y),
            Align2::LEFT_CENTER,
            label,
            font,
            if hovered { theme().ink } else { theme().soft },
        );
        if resp.has_focus() {
            focus_ring(ui, rect, theme().r_ctrl);
        }
        resp.clicked()
    }

    fn sidebar_add_project_row(ui: &mut egui::Ui) -> bool {
        let w = ui.available_width();
        let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 44.0), Sense::hover());
        let resp = ui
            .interact(
                rect,
                ui.make_persistent_id("add-project-row"),
                Sense::click(),
            )
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let hovered = resp.hovered() || resp.has_focus();
        if hovered {
            ui.painter().rect(
                rect,
                CornerRadius::same(theme().r_ctrl),
                theme().hover_side,
                Stroke::NONE,
                egui::StrokeKind::Inside,
            );
        }
        let cy = rect.center().y;
        stroke_icon(
            ui.painter(),
            egui::pos2(rect.min.x + 20.0, cy),
            20.0,
            Ico::FolderPlus,
            if hovered { theme().ink } else { theme().muted },
        );
        ui.painter().text(
            egui::pos2(rect.min.x + 42.0, cy),
            Align2::LEFT_CENTER,
            "Add project",
            fm(T_UI),
            if hovered { theme().ink } else { theme().soft },
        );
        if resp.has_focus() {
            focus_ring(ui, rect, theme().r_ctrl);
        }
        resp.clicked()
    }

    fn reveal_row(ui: &mut egui::Ui, key: &str, label: &str, icon: Ico) -> bool {
        let w = ui.available_width();
        let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 40.0), Sense::hover());
        let resp = ui
            .interact(
                rect,
                ui.make_persistent_id(("reveal", key)),
                Sense::click(),
            )
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let active = resp.hovered() || resp.has_focus();
        if active {
            ui.painter().rect(
                rect,
                CornerRadius::same(theme().r_ctrl),
                theme().hover_side,
                Stroke::NONE,
                egui::StrokeKind::Inside,
            );
        }
        let cy = rect.center().y;
        stroke_icon(
            ui.painter(),
            egui::pos2(rect.min.x + 20.0, cy),
            18.0,
            icon,
            if active { theme().soft } else { theme().muted },
        );
        ui.painter().text(
            egui::pos2(rect.min.x + 42.0, cy),
            Align2::LEFT_CENTER,
            label,
            f(T_SMALL),
            if active { theme().ink } else { theme().muted },
        );
        if resp.has_focus() {
            focus_ring(ui, rect, theme().r_ctrl);
        }
        resp.clicked()
    }

    fn draft_card(&mut self, ui: &mut egui::Ui, d: &ProjectDraft) {
        let w = ui.available_width();
        let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 68.0), Sense::hover());
        let is_active = self.active_draft == Some(d.id);
        let name = project_name(Some(&d.project));
        let preview = d
            .text
            .lines()
            .find(|l| !l.trim().is_empty())
            .map(collapse_ws)
            .unwrap_or_default();
        let row_resp = ui
            .interact(
                rect,
                ui.make_persistent_id(("draft-card", d.id)),
                Sense::click(),
            )
            .on_hover_text(preview.as_str())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let cy1 = rect.min.y + 18.0;
        let xzone =
            egui::Rect::from_center_size(egui::pos2(rect.max.x - 18.0, cy1), Vec2::splat(28.0));
        let xresp = ui
            .interact(
                xzone,
                ui.make_persistent_id(("draft-discard", d.id)),
                Sense::click(),
            )
            .on_hover_text("Discard draft")
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let hovered = row_resp.hovered() || xresp.hovered() || row_resp.has_focus();
        let fill = if is_active {
            theme().sel_side
        } else if hovered {
            theme().hover_side
        } else {
            theme().draft_tint
        };
        ui.painter().rect(
            rect,
            CornerRadius::same(theme().r_ctrl),
            fill,
            Stroke::new(1.0, theme().hair),
            egui::StrokeKind::Inside,
        );
        stroke_icon(
            ui.painter(),
            egui::pos2(rect.min.x + 20.0, cy1),
            16.0,
            Ico::SquarePen,
            if is_active { theme().soft } else { theme().muted },
        );
        let tile =
            egui::Rect::from_min_size(egui::pos2(rect.min.x + 32.0, cy1 - 10.0), Vec2::splat(20.0));
        paint_monogram_tile(ui.painter(), tile, &name, T_CAPTION, theme().r_chip);
        let label_max = (rect.width() - 58.0 - 34.0).max(40.0);
        ui.painter().text(
            egui::pos2(rect.min.x + 58.0, cy1),
            Align2::LEFT_CENTER,
            ellipsize(ui.ctx(), &name, fm(T_MICRO), label_max),
            fm(T_MICRO),
            theme().muted,
        );
        ui.painter().text(
            egui::pos2(rect.min.x + 12.0, rect.min.y + 46.0),
            Align2::LEFT_CENTER,
            ellipsize(ui.ctx(), &preview, fm(T_SMALL), (rect.width() - 24.0).max(40.0)),
            fm(T_SMALL),
            if is_active { theme().ink } else { theme().soft },
        );
        if row_resp.has_focus() {
            focus_ring(ui, rect, theme().r_ctrl);
        }
        if hovered || xresp.hovered() || xresp.has_focus() || is_active {
            if xresp.hovered() || xresp.has_focus() {
                ui.painter().rect(
                    xzone,
                    CornerRadius::same(theme().r_ctrl),
                    theme().hover_strong,
                    Stroke::NONE,
                    egui::StrokeKind::Inside,
                );
            }
            stroke_icon(
                ui.painter(),
                xzone.center(),
                15.0,
                Ico::X,
                if xresp.hovered() || xresp.has_focus() {
                    theme().red
                } else {
                    theme().muted
                },
            );
        }
        if xresp.has_focus() {
            focus_ring(ui, xzone, theme().r_ctrl);
        }
        if xresp.clicked() {
            self.discard_draft(d.id);
        } else if row_resp.clicked() {
            self.activate_draft(d.id);
        }
    }

    fn sidebar_conversations(&mut self, ui: &mut egui::Ui) {
        let list_h = (ui.available_height() - Self::FOOTER_H - 4.0).max(80.0);
        self.sync_active_draft_text();
        let sessions = self.sessions.clone();
        let current_session = self.cfg.session_dir.clone();
        let projects = self.projects.clone();
        let current_draft_project = self
            .active_draft
            .and_then(|id| self.pending_drafts.iter().find(|d| d.id == id))
            .map(|d| d.project.clone());
        let current_project = self.cfg.workdir.display().to_string();
        let mut entries: Vec<(PathBuf, String, String, Option<String>)> =
            Vec::with_capacity(sessions.len());
        for (d, label, meta) in sessions {
            let cwd = self.cached(format!("cwd:{d:?}"), || {
                session_cwd(&d).unwrap_or_default()
            });
            let cwd_opt = if cwd.is_empty() { None } else { Some(cwd) };
            if let Some(c) = &cwd_opt {
                if !projects.iter().any(|p| p == c) {
                    continue;
                }
            }
            entries.push((d, label, meta, cwd_opt));
        }
        let needle = self.find_text.trim().to_lowercase();
        if !needle.is_empty() {
            let mut rows: Vec<(PathBuf, String, String, Option<String>)> = Vec::new();
            for (d, label, meta, cwd) in entries {
                let title_hit = label.to_lowercase().contains(&needle);
                let proj_hit = project_name(cwd.as_deref()).to_lowercase().contains(&needle);
                let excerpt = if !title_hit && !proj_hit {
                    let tx_mt = super::mtime_of(&d.join("transcript.json"));
                    let hit_entry = self.search_cache.get(&d).and_then(|(mt, txt)| {
                        if *mt == tx_mt {
                            Some(txt.clone())
                        } else {
                            None
                        }
                    });
                    let body = match hit_entry {
                        Some(t) => t,
                        None => {
                            let loaded = load_session_search_text(&d);
                            self.search_cache.insert(d.clone(), (tx_mt, loaded.clone()));
                            loaded
                        }
                    };
                    match_excerpt(&body, &needle)
                } else {
                    None
                };
                if title_hit || proj_hit || excerpt.is_some() {
                    let sub = match excerpt {
                        Some(ex) => format!("{} · {}", project_name(cwd.as_deref()), ex),
                        None => format!("{} · {}", project_name(cwd.as_deref()), meta),
                    };
                    rows.push((d, label, sub, cwd));
                }
            }
            egui::ScrollArea::vertical()
                .id_salt("conv-search-scroll")
                .scroll_bar_visibility(
                    egui::containers::scroll_area::ScrollBarVisibility::VisibleWhenNeeded,
                )
                .max_height(list_h)
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing = Vec2::ZERO;
                    if rows.is_empty() {
                        ui.add_space(24.0);
                        ui.vertical_centered(|ui| {
                            ui.label(
                                RichText::new("No threads found")
                                    .font(f(T_SMALL))
                                    .color(theme().faint),
                            );
                        });
                    }
                    for (dir, label, sub, _) in rows {
                        self.session_row(ui, &dir, &label, &sub, current_session.as_deref(), true);
                    }
                });
            return;
        }
        let mut by_project: HashMap<String, Vec<(PathBuf, String, String)>> = HashMap::new();
        let mut no_project: Vec<(PathBuf, String, String)> = Vec::new();
        for (d, label, meta, cwd) in entries {
            match cwd {
                Some(c) => by_project.entry(c).or_default().push((d, label, meta)),
                None => no_project.push((d, label, meta)),
            }
        }
        let mut drafts: Vec<ProjectDraft> = self
            .pending_drafts
            .iter()
            .filter(|d| !d.text.trim().is_empty())
            .cloned()
            .collect();
        drafts.sort_by_key(|a| std::cmp::Reverse(a.created_seq));
        let scroll_to = self.scroll_to_project.clone();
        if scroll_to.is_some() {
            self.scroll_to_project = None;
        }
        egui::ScrollArea::vertical()
            .id_salt("conv-scroll")
            .scroll_bar_visibility(
                egui::containers::scroll_area::ScrollBarVisibility::VisibleWhenNeeded,
            )
            .max_height(list_h)
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = Vec2::new(0.0, 2.0);
                if !drafts.is_empty() {
                    for d in &drafts {
                        self.draft_card(ui, d);
                    }
                    ui.add_space(6.0);
                }
                if projects.is_empty() {
                    ui.add_space(28.0);
                    ui.vertical_centered(|ui| {
                        ui.label(
                            RichText::new("No projects yet")
                                .font(f(T_SMALL))
                                .color(theme().faint),
                        );
                        ui.add_space(8.0);
                        if Self::sidebar_outline_button(ui, "Add project", Ico::Plus) {
                            self.open_add_project(AddProjectOrigin::Sidebar);
                        }
                    });
                }
                for proj in &projects {
                    let members = by_project.remove(proj).unwrap_or_default();
                    self.project_group(
                        ui,
                        Some(proj),
                        &members,
                        current_session.as_deref(),
                        proj == &current_project
                            || current_draft_project.as_deref() == Some(proj.as_str()),
                        scroll_to.as_deref() == Some(proj.as_str()),
                    );
                }
                if !no_project.is_empty() {
                    self.project_group(ui, None, &no_project, current_session.as_deref(), false, false);
                }
                if !projects.is_empty() {
                    ui.add_space(6.0);
                    if Self::sidebar_add_project_row(ui) {
                        self.open_add_project(AddProjectOrigin::Sidebar);
                    }
                }
            });
    }

    fn project_group(
        &mut self,
        ui: &mut egui::Ui,
        cwd: Option<&str>,
        members: &[(PathBuf, String, String)],
        current_session: Option<&Path>,
        is_current_project: bool,
        scroll_here: bool,
    ) {
        let key = cwd.unwrap_or("").to_string();
        let name = project_name(cwd);
        let expanded = self.expanded_projects.contains(&key);
        let row_w = ui.available_width();
        let (rect, _) = ui.allocate_exact_size(Vec2::new(row_w, 44.0), Sense::hover());
        if scroll_here {
            ui.scroll_to_rect(rect, Some(Align::Center));
        }
        let cy = rect.center().y;
        let head_resp = ui
            .interact(rect, ui.make_persistent_id(("proj", &key)), Sense::click())
            .on_hover_text(cwd.unwrap_or("Threads without a project"))
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let plus_id = ui.make_persistent_id(("proj-new", &key));
        let gear_id = ui.make_persistent_id(("proj-cfg", &key));
        let zone =
            egui::Rect::from_center_size(egui::pos2(rect.max.x - 46.0, cy), Vec2::splat(28.0));
        let gear_zone =
            egui::Rect::from_center_size(egui::pos2(rect.max.x - 74.0, cy), Vec2::splat(28.0));
        let presp_opt = cwd.map(|_| {
            ui.interact(zone, plus_id, Sense::click())
                .on_hover_text(format!("New thread in {}", name))
                .on_hover_cursor(egui::CursorIcon::PointingHand)
        });
        let gresp_opt = cwd.map(|_| {
            ui.interact(gear_zone, gear_id, Sense::click())
                .on_hover_text(format!("Project settings for {}", name))
                .on_hover_cursor(egui::CursorIcon::PointingHand)
        });
        let plus_focus = presp_opt.as_ref().map(|r| r.has_focus()).unwrap_or(false);
        let plus_hovered = presp_opt.as_ref().map(|r| r.hovered()).unwrap_or(false);
        let gear_focus = gresp_opt.as_ref().map(|r| r.has_focus()).unwrap_or(false);
        let gear_hovered = gresp_opt.as_ref().map(|r| r.hovered()).unwrap_or(false);
        let hovered =
            head_resp.hovered() || plus_hovered || gear_hovered || head_resp.has_focus();
        if hovered {
            ui.painter().rect(
                rect,
                CornerRadius::same(theme().r_ctrl),
                theme().hover_side,
                Stroke::NONE,
                egui::StrokeKind::Inside,
            );
        }
        let tile =
            egui::Rect::from_min_size(egui::pos2(rect.min.x + 8.0, cy - 12.0), Vec2::splat(24.0));
        paint_monogram_tile(ui.painter(), tile, &name, T_MONOGRAM, theme().r_ctrl);
        let chev_cx = rect.max.x - 18.0;
        let has_actions = cwd.is_some() && (hovered || plus_focus || gear_focus);
        let show_count = !expanded && !members.is_empty() && !has_actions;
        let count_txt = members.len().to_string();
        let count_w = if show_count {
            Self::text_w(ui, &count_txt, f(T_MICRO))
        } else {
            0.0
        };
        let right_pad = if has_actions {
            94.0
        } else if show_count {
            44.0 + count_w
        } else {
            32.0
        };
        let name_max = (row_w - 42.0 - right_pad).max(40.0);
        let shown = ellipsize(ui.ctx(), &name, fm(T_UI), name_max);
        ui.painter().text(
            egui::pos2(rect.min.x + 42.0, cy),
            Align2::LEFT_CENTER,
            shown,
            fm(T_UI),
            if is_current_project { theme().ink } else { theme().soft },
        );
        stroke_icon(
            ui.painter(),
            egui::pos2(chev_cx, cy),
            16.0,
            if expanded {
                Ico::ChevDown
            } else {
                Ico::ChevRight
            },
            theme().muted,
        );
        if show_count {
            ui.painter().text(
                egui::pos2(rect.max.x - 36.0, cy),
                Align2::RIGHT_CENTER,
                &count_txt,
                f(T_MICRO),
                theme().muted,
            );
        }
        let mut gear_clicked = false;
        if let Some(gresp) = gresp_opt {
            if has_actions {
                if gresp.hovered() || gresp.has_focus() {
                    ui.painter().rect(
                        gear_zone,
                        CornerRadius::same(theme().r_ctrl),
                        theme().press_side,
                        Stroke::NONE,
                        egui::StrokeKind::Inside,
                    );
                }
                stroke_icon(
                    ui.painter(),
                    gear_zone.center(),
                    14.0,
                    Ico::Gear,
                    if gresp.hovered() || gresp.has_focus() {
                        theme().ink
                    } else {
                        theme().muted
                    },
                );
            }
            if gresp.has_focus() {
                focus_ring(ui, gear_zone, theme().r_ctrl);
            }
            if gresp.clicked() {
                gear_clicked = true;
            }
        }
        let mut plus_clicked = false;
        if let Some(presp) = presp_opt {
            if has_actions {
                if presp.hovered() || presp.has_focus() {
                    ui.painter().rect(
                        zone,
                        CornerRadius::same(theme().r_ctrl),
                        theme().press_side,
                        Stroke::NONE,
                        egui::StrokeKind::Inside,
                    );
                }
                stroke_icon(
                    ui.painter(),
                    zone.center(),
                    17.0,
                    Ico::Plus,
                    if presp.hovered() || presp.has_focus() {
                        theme().ink
                    } else {
                        theme().muted
                    },
                );
            }
            if presp.has_focus() {
                focus_ring(ui, zone, theme().r_ctrl);
            }
            if presp.clicked() {
                plus_clicked = true;
            }
        }
        if head_resp.has_focus() {
            focus_ring(ui, rect, theme().r_ctrl);
        }
        if gear_clicked {
            if let Some(c) = cwd {
                self.open_project_settings(c);
            }
            return;
        }
        if plus_clicked {
            if let Some(c) = cwd {
                let _ = self.open_new_thread(c);
            }
            return;
        }
        if head_resp.clicked() {
            if expanded {
                self.expanded_projects.remove(&key);
            } else {
                self.expanded_projects.insert(key.clone());
            }
            return;
        }
        if !expanded {
            return;
        }
        let n = members.len();
        let show_all = self.show_all_projects.contains(&key);
        let mut visible: Vec<usize> = Vec::new();
        if show_all {
            visible.extend(0..n);
        } else {
            let base = n.min(6);
            visible.extend(0..base);
            if let Some(cur) = current_session {
                if let Some(pos) = members.iter().position(|(d, _, _)| d == cur) {
                    if pos >= base {
                        visible.push(pos);
                    }
                }
            }
        }
        for idx in &visible {
            let (dir, label, meta) = &members[*idx];
            self.session_row(ui, dir, label, meta, current_session, false);
        }
        let hidden = n.saturating_sub(visible.len());
        if show_all && n > 6 {
            if Self::reveal_row(ui, &key, "Show less", Ico::ChevUp) {
                self.show_all_projects.remove(&key);
            }
        } else if hidden > 0
            && Self::reveal_row(ui, &key, &format!("Show {} more", hidden), Ico::ChevDown)
        {
            self.show_all_projects.insert(key.clone());
        }
    }

    fn session_row(
        &mut self,
        ui: &mut egui::Ui,
        dir: &Path,
        label: &str,
        sub_meta: &str,
        current: Option<&Path>,
        two_line: bool,
    ) {
        let row_w = ui.available_width();
        let h = if two_line { 62.0 } else { 44.0 };
        let (rect, _) = ui.allocate_exact_size(Vec2::new(row_w, h), Sense::hover());
        let dir_key = dir.display().to_string();
        let pen_id = ui.make_persistent_id(("sess-ren", &dir_key));
        let del_id = ui.make_persistent_id(("sess-del", &dir_key));
        let resp = ui
            .interact(rect, ui.make_persistent_id(("sess", &dir_key)), Sense::click())
            .on_hover_text(label.to_string())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let actions_focused = ui.memory(|m| m.has_focus(pen_id) || m.has_focus(del_id));
        let hovered = resp.hovered() || actions_focused || (!two_line && ui.rect_contains_pointer(rect));
        let show_actions = !two_line && (hovered || resp.has_focus() || actions_focused);
        let is_current = current == Some(dir);
        let is_running = self.runs.contains_key(dir);
        let needs_input = self
            .runs
            .get(dir)
            .map(|r| r.pending_question.is_some() || r.pending_oracle.is_some())
            .unwrap_or(false);
        let is_unread = !is_running && !is_current && self.unread_sessions.contains(dir);
        let fill = if is_current {
            Some(theme().sel_side)
        } else if hovered || resp.has_focus() {
            Some(theme().hover_side)
        } else {
            None
        };
        if let Some(fill) = fill {
            ui.painter().rect(
                rect,
                CornerRadius::same(theme().r_ctrl),
                fill,
                Stroke::NONE,
                egui::StrokeKind::Inside,
            );
        }
        let title_color = if is_current || hovered || resp.has_focus() {
            theme().ink
        } else {
            theme().soft
        };
        if two_line {
            let dot = needs_input || is_running || is_unread;
            let tx = rect.min.x + if dot { 26.0 } else { 12.0 };
            let tmax = (rect.max.x - 12.0 - tx).max(40.0);
            if needs_input {
                ui.painter()
                    .circle_filled(egui::pos2(rect.min.x + 14.0, rect.min.y + 20.0), 3.5, theme().warn);
            } else if is_running {
                ui.painter()
                    .circle_filled(egui::pos2(rect.min.x + 14.0, rect.min.y + 20.0), 3.5, theme().link);
            } else if is_unread {
                ui.painter()
                    .circle_filled(egui::pos2(rect.min.x + 14.0, rect.min.y + 20.0), 3.5, theme().ok);
            }
            ui.painter().text(
                egui::pos2(tx, rect.min.y + 20.0),
                Align2::LEFT_CENTER,
                ellipsize(ui.ctx(), label, fm(T_UI), tmax),
                fm(T_UI),
                title_color,
            );
            ui.painter().text(
                egui::pos2(tx, rect.min.y + 45.0),
                Align2::LEFT_CENTER,
                ellipsize(ui.ctx(), sub_meta, f(T_MICRO), tmax),
                f(T_MICRO),
                theme().muted,
            );
        } else {
            if needs_input {
                ui.painter()
                    .circle_filled(egui::pos2(rect.min.x + 20.0, rect.center().y), 3.5, theme().warn);
            } else if is_running {
                ui.painter()
                    .circle_filled(egui::pos2(rect.min.x + 20.0, rect.center().y), 3.5, theme().link);
            } else if is_unread {
                ui.painter()
                    .circle_filled(egui::pos2(rect.min.x + 20.0, rect.center().y), 3.5, theme().ok);
            }
            let right_reserve = if show_actions { 64.0 } else { 52.0 };
            let tmax = (row_w - 42.0 - right_reserve).max(40.0);
            let title_font = if is_current { fm(T_UI) } else { f(T_UI) };
            ui.painter().text(
                egui::pos2(rect.min.x + 42.0, rect.center().y),
                Align2::LEFT_CENTER,
                ellipsize(ui.ctx(), label, title_font.clone(), tmax),
                title_font,
                title_color,
            );
            if !show_actions {
                ui.painter().text(
                    egui::pos2(rect.max.x - 14.0, rect.center().y),
                    Align2::RIGHT_CENTER,
                    sub_meta,
                    f(T_MICRO),
                    theme().muted,
                );
            }
        }
        if resp.has_focus() {
            focus_ring(ui, rect, theme().r_ctrl);
        }
        if show_actions {
            let cy = rect.center().y;
            let pen_zone =
                egui::Rect::from_center_size(egui::pos2(rect.max.x - 44.0, cy), Vec2::splat(28.0));
            let del_zone =
                egui::Rect::from_center_size(egui::pos2(rect.max.x - 16.0, cy), Vec2::splat(28.0));
            let presp = ui
                .interact(pen_zone, pen_id, Sense::click())
                .on_hover_text("Rename thread")
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            let dresp = ui
                .interact(del_zone, del_id, Sense::click())
                .on_hover_text("Delete thread")
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            for (zone, r, icon, danger) in [
                (pen_zone, &presp, Ico::Pencil, false),
                (del_zone, &dresp, Ico::Trash, true),
            ] {
                if r.hovered() || r.has_focus() {
                    ui.painter().rect(
                        zone,
                        CornerRadius::same(theme().r_ctrl),
                        theme().hover_strong,
                        Stroke::NONE,
                        egui::StrokeKind::Inside,
                    );
                }
                stroke_icon(
                    ui.painter(),
                    zone.center(),
                    16.0,
                    icon,
                    if danger && (r.hovered() || r.has_focus()) {
                        theme().red
                    } else if r.hovered() || r.has_focus() {
                        theme().ink
                    } else {
                        theme().muted
                    },
                );
                if r.has_focus() {
                    focus_ring(ui, zone, theme().r_ctrl);
                }
            }
            if presp.clicked() {
                self.rename_target = Some(dir.to_path_buf());
                self.rename_text = session_title(dir).unwrap_or_else(|| label.to_string());
                self.rename_focus = true;
            }
            if dresp.clicked() {
                self.confirm_delete = Some(dir.to_path_buf());
            }
        }
        let pointer_over_actions = show_actions
            && ui
                .ctx()
                .pointer_interact_pos()
                .map(|pt| pt.x > rect.max.x - 60.0)
                .unwrap_or(false);
        if resp.clicked() && !pointer_over_actions {
            self.open_session(dir);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn match_excerpt_handles_unicode_safely() {
        let hay = "prefix café — résumé über needle suffix";
        let ex = match_excerpt(hay, "needle").expect("should find needle");
        assert!(ex.contains("needle"));
        assert!(match_excerpt("Straße und café", "ß").is_some());
        assert!(match_excerpt("hello world", "absent").is_none());
    }
}
