// Resizable left sidebar: search (title + project + transcript content), drafts, projects, running dots.
use super::persistence::{load_session_search_text, project_name, session_cwd, session_title};
use super::theme::*;
use super::{AddProjectOrigin, FolkApp, ProjectDraft};
use eframe::egui::{
    self, Align, Align2, CornerRadius, Frame, Layout, Margin, RichText, Sense, Stroke, Vec2,
};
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
    pub(crate) const FOOTER_H: f32 = 38.0;

    pub(crate) fn sidebar(&mut self, ui: &mut egui::Ui) {
        let viewport = ui.ctx().viewport_rect();
        let resize_id = ui.make_persistent_id("left-sidebar-resize");
        let mut width = self.sidebar_w.clamp(240.0, 420.0);
        if let Some(prev) = ui.read_response(resize_id) {
            if prev.double_clicked() {
                width = 320.0;
                self.sidebar_w = width;
                self.side_dirty = true;
            } else if prev.dragged() || prev.drag_stopped() {
                if let Some(pos) = prev
                    .interact_pointer_pos()
                    .or_else(|| ui.ctx().pointer_latest_pos())
                {
                    let next = (pos.x - viewport.min.x).clamp(240.0, 420.0);
                    width = next;
                    self.sidebar_w = next;
                    self.side_dirty = true;
                }
            }
        }
        let resp = egui::Panel::left("side")
            .resizable(false)
            .show_separator_line(false)
            .exact_size(width)
            .frame(Frame::new().fill(theme().side).inner_margin(Margin {
                left: 10,
                right: 10,
                top: 0,
                bottom: 8,
            }))
            .show(ui, |ui| {
                let pr = egui::Rect::from_min_max(
                    egui::pos2(ui.max_rect().min.x - 10.0, ui.max_rect().min.y),
                    egui::pos2(ui.max_rect().max.x + 10.0, ui.max_rect().max.y + 8.0),
                );
                ui.spacing_mut().item_spacing = Vec2::new(0.0, 2.0);
                // Folk brand header row: 56px height matches Panel::top("head") (10+36+10).
                let t = theme();
                let (bh_rect, _) =
                    ui.allocate_exact_size(Vec2::new(ui.available_width(), 56.0), Sense::hover());
                let mark_rect = egui::Rect::from_center_size(
                    egui::pos2(bh_rect.min.x + 18.0, bh_rect.center().y),
                    Vec2::splat(20.0),
                );
                paint_folk_mark(ui.painter(), mark_rect, t);
                ui.painter().text(
                    egui::pos2(bh_rect.min.x + 36.0, bh_rect.center().y),
                    Align2::LEFT_CENTER,
                    "folk",
                    fb(T_SMALL),
                    t.ink,
                );
                self.sidebar_search_row(ui);
                ui.add_space(6.0);
                self.sidebar_conversations(ui);
                let avail = ui.available_height();
                let reserve = Self::FOOTER_H + 6.0;
                if avail > reserve {
                    ui.add_space(avail - reserve);
                }
                let line_y = ui.cursor().min.y + 0.5;
                ui.painter().line_segment(
                    [egui::pos2(pr.min.x, line_y), egui::pos2(pr.max.x, line_y)],
                    Stroke::new(1.0, theme().hair),
                );
                ui.add_space(5.0);
                let foot_w = ui.available_width();
                let (rect, _) = ui.allocate_exact_size(Vec2::new(foot_w, 34.0), Sense::hover());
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
                    egui::pos2(rect.min.x + 18.0, cy),
                    18.0,
                    Ico::Gear,
                    if hovered || active { theme().ink } else { theme().muted },
                );
                ui.painter().text(
                    egui::pos2(rect.min.x + 36.0, cy),
                    Align2::LEFT_CENTER,
                    "Settings",
                    f(T_SMALL),
                    if hovered || active { theme().ink } else { theme().muted },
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
        let panel_rect = resp.response.rect;
        let grab_rect = egui::Rect::from_min_max(
            egui::pos2(panel_rect.max.x - 4.0, panel_rect.min.y),
            egui::pos2(panel_rect.max.x + 4.0, panel_rect.max.y),
        );
        let hresp = ui.interact(grab_rect, resize_id, Sense::click_and_drag());
        if hresp.hovered() || hresp.dragged() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
        }
        if hresp.double_clicked() {
            self.sidebar_w = 320.0;
            self.side_dirty = true;
            ui.ctx().request_repaint();
        } else if hresp.dragged() || hresp.drag_stopped() {
            if let Some(pos) = hresp
                .interact_pointer_pos()
                .or_else(|| ui.ctx().pointer_latest_pos())
            {
                let next = (pos.x - viewport.min.x).clamp(240.0, 420.0);
                if (next - width).abs() > 0.25 {
                    self.sidebar_w = next;
                    self.side_dirty = true;
                    ui.ctx().request_repaint();
                }
            }
        }
        let border_x = panel_rect.max.x - 0.5;
        let (stroke_w, stroke_col) = if hresp.dragged() {
            (2.0, with_alpha(theme().link, 190))
        } else if hresp.hovered() {
            (2.0, theme().hover_strong)
        } else {
            (1.0, theme().hair)
        };
        ui.ctx()
            .layer_painter(egui::LayerId::new(egui::Order::Middle, resize_id))
            .line_segment(
                [
                    egui::pos2(border_x, panel_rect.min.y),
                    egui::pos2(border_x, panel_rect.max.y),
                ],
                Stroke::new(stroke_w, stroke_col),
            );
    }

    fn sidebar_search_row(&mut self, ui: &mut egui::Ui) {
        let total_w = ui.available_width();
        let row_h = 34.0;
        let btn_w = 34.0;
        let (full_rect, _) = ui.allocate_exact_size(Vec2::new(total_w, row_h), Sense::hover());
        let btn_rect = egui::Rect::from_min_max(
            egui::pos2((full_rect.max.x - btn_w).max(full_rect.min.x), full_rect.min.y),
            full_rect.max,
        );
        let rect = egui::Rect::from_min_max(
            full_rect.min,
            egui::pos2(
                (btn_rect.min.x - 4.0).max(full_rect.min.x + 80.0),
                full_rect.max.y,
            ),
        );
        let search_id = ui.make_persistent_id("side-search");
        let focused = ui.memory(|m| m.has_focus(search_id));
        let hovered = ui.rect_contains_pointer(rect);
        let has_text = !self.find_text.is_empty();
        let fill = if focused {
            theme().bg
        } else if hovered || has_text {
            theme().hover_side
        } else {
            egui::Color32::TRANSPARENT
        };
        let stroke = if focused {
            Stroke::new(1.0, theme().link)
        } else if has_text {
            Stroke::new(1.0, theme().hair)
        } else {
            Stroke::NONE
        };
        ui.painter().rect(
            rect,
            CornerRadius::same(theme().r_ctrl),
            fill,
            stroke,
            egui::StrokeKind::Inside,
        );
        stroke_icon(
            ui.painter(),
            egui::pos2(rect.min.x + 18.0, rect.center().y),
            17.0,
            Ico::Search,
            if focused || hovered { theme().soft } else { theme().muted },
        );
        let right_pad = if !has_text { 8.0 } else { 30.0 };
        let te_rect = egui::Rect::from_min_max(
            egui::pos2(rect.min.x + 36.0, rect.min.y),
            egui::pos2(rect.max.x - right_pad, rect.max.y),
        );
        let resp = ui
            .scope_builder(
                egui::UiBuilder::new()
                    .max_rect(te_rect)
                    .layout(Layout::left_to_right(Align::Center)),
                |ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.find_text)
                            .id(search_id)
                            .hint_text(
                                RichText::new("Search")
                                    .font(f(T_SMALL))
                                    .color(theme().muted),
                            )
                            .font(f(T_SMALL))
                            .text_color(theme().ink)
                            .align(Align2::LEFT_CENTER)
                            .min_size(Vec2::new(te_rect.width(), row_h))
                            .desired_width(te_rect.width())
                            .frame(Frame::NONE),
                    )
                },
            )
            .inner;
        if has_text {
            let cr = egui::Rect::from_center_size(
                egui::pos2(rect.max.x - 16.0, rect.center().y),
                Vec2::splat(24.0),
            );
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
                14.0,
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
        let has_projects = !self.projects.is_empty();
        let target_name = project_name(Some(&self.cfg.workdir.display().to_string()));
        let bresp = ui.interact(
            btn_rect,
            ui.make_persistent_id("side-new-thread"),
            Sense::click(),
        );
        let bhover = bresp.hovered() || ui.rect_contains_pointer(btn_rect);
        if bhover || bresp.has_focus() {
            ui.painter().rect(
                btn_rect,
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
        stroke_icon(ui.painter(), btn_rect.center(), 19.0, Ico::SquarePen, bcol);
        if bresp.has_focus() {
            focus_ring(ui, btn_rect, theme().r_ctrl);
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
    }

    fn sidebar_outline_button(ui: &mut egui::Ui, label: &str, icon: Ico) -> bool {
        let font = fm(T_SMALL);
        let text_w = Self::text_w(ui, label, font.clone());
        let bw = text_w + 36.0 + 14.0;
        let (rect, _) = ui.allocate_exact_size(Vec2::new(bw, 34.0), Sense::hover());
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
            egui::pos2(rect.min.x + 16.0, rect.center().y),
            15.0,
            icon,
            if hovered { theme().ink } else { theme().muted },
        );
        ui.painter().text(
            egui::pos2(rect.min.x + 36.0, rect.center().y),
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
        let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 32.0), Sense::hover());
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
            egui::pos2(rect.min.x + 18.0, cy),
            17.0,
            Ico::Plus,
            if hovered { theme().ink } else { theme().muted },
        );
        ui.painter().text(
            egui::pos2(rect.min.x + 36.0, cy),
            Align2::LEFT_CENTER,
            "Add project",
            f(T_MICRO),
            if hovered { theme().ink } else { theme().muted },
        );
        if resp.has_focus() {
            focus_ring(ui, rect, theme().r_ctrl);
        }
        resp.clicked()
    }

    fn reveal_row(ui: &mut egui::Ui, key: &str, label: &str, icon: Ico) -> bool {
        let w = ui.available_width();
        let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 30.0), Sense::hover());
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
            egui::pos2(rect.min.x + 18.0, cy),
            15.0,
            icon,
            if active { theme().soft } else { theme().muted },
        );
        ui.painter().text(
            egui::pos2(rect.min.x + 36.0, cy),
            Align2::LEFT_CENTER,
            label,
            f(T_CAPTION),
            if active { theme().ink } else { theme().muted },
        );
        if resp.has_focus() {
            focus_ring(ui, rect, theme().r_ctrl);
        }
        resp.clicked()
    }

    fn draft_card(&mut self, ui: &mut egui::Ui, d: &ProjectDraft) {
        let w = ui.available_width();
        let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 54.0), Sense::hover());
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
        let cy1 = rect.min.y + 16.0;
        let xzone =
            egui::Rect::from_center_size(egui::pos2(rect.max.x - 16.0, cy1), Vec2::splat(24.0));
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
        ui.painter().rect_filled(
            rect,
            CornerRadius::same(theme().r_ctrl),
            fill,
        );
        stroke_icon(
            ui.painter(),
            egui::pos2(rect.min.x + 16.0, cy1),
            15.0,
            Ico::SquarePen,
            if is_active { theme().soft } else { theme().muted },
        );
        let tile =
            egui::Rect::from_min_size(egui::pos2(rect.min.x + 28.0, cy1 - 8.0), Vec2::splat(16.0));
        paint_monogram_tile(ui.painter(), tile, &name, T_CAPTION, theme().r_chip);
        let label_max = (rect.width() - 50.0 - 30.0).max(40.0);
        ui.painter().text(
            egui::pos2(rect.min.x + 50.0, cy1),
            Align2::LEFT_CENTER,
            ellipsize(ui.ctx(), &name, fm(T_CAPTION), label_max),
            fm(T_CAPTION),
            theme().muted,
        );
        ui.painter().text(
            egui::pos2(rect.min.x + 12.0, rect.min.y + 37.0),
            Align2::LEFT_CENTER,
            ellipsize(ui.ctx(), &preview, f(T_SMALL), (rect.width() - 24.0).max(40.0)),
            f(T_SMALL),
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
                13.0,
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
        let list_h = (ui.available_height() - Self::FOOTER_H - 6.0).max(80.0);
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
                        self.session_row(
                            ui,
                            &dir,
                            &label,
                            &sub,
                            current_session.as_deref(),
                            true,
                            false,
                        );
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
                for (proj_idx, proj) in projects.iter().enumerate() {
                    if proj_idx > 0 {
                        ui.add_space(8.0);
                    }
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
                    if !projects.is_empty() {
                        ui.add_space(8.0);
                    }
                    self.project_group(ui, None, &no_project, current_session.as_deref(), false, false);
                }
                if !projects.is_empty() {
                    ui.add_space(8.0);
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
        let (rect, _) = ui.allocate_exact_size(Vec2::new(row_w, 34.0), Sense::hover());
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
            egui::Rect::from_center_size(egui::pos2(rect.max.x - 36.0, cy), Vec2::splat(24.0));
        let gear_zone =
            egui::Rect::from_center_size(egui::pos2(rect.max.x - 62.0, cy), Vec2::splat(24.0));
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
        let tile = egui::Rect::from_center_size(
            egui::pos2(rect.min.x + 18.0, cy),
            Vec2::splat(18.0),
        );
        paint_monogram_tile(ui.painter(), tile, &name, T_CAPTION, theme().r_chip);
        let chev_cx = rect.max.x - 14.0;
        let has_actions = cwd.is_some() && (hovered || plus_focus || gear_focus);
        let show_count = !expanded && !members.is_empty() && !has_actions;
        let collapsed_dot = if show_count {
            let mut any_input = false;
            let mut any_run = false;
            let mut any_unread = false;
            for (dir, _, _) in members {
                if let Some(run) = self.runs.get(dir) {
                    any_run = true;
                    if run.pending_question.is_some()
                        || run.pending_oracle.is_some()
                        || run.pending_bash.is_some()
                    {
                        any_input = true;
                    }
                } else if current_session != Some(dir.as_path())
                    && self.unread_sessions.contains(dir)
                {
                    any_unread = true;
                }
            }
            if any_input {
                Some(theme().warn)
            } else if any_run {
                Some(theme().link)
            } else if any_unread {
                Some(theme().ok)
            } else {
                None
            }
        } else {
            None
        };
        let count_txt = members.len().to_string();
        let count_w = if show_count {
            Self::text_w(ui, &count_txt, f(T_CAPTION))
        } else {
            0.0
        };
        let dot_w = if collapsed_dot.is_some() { 14.0 } else { 0.0 };
        let right_pad = if has_actions {
            78.0
        } else if show_count {
            36.0 + count_w + dot_w
        } else {
            28.0
        };
        let name_max = (row_w - 36.0 - right_pad).max(40.0);
        let shown = ellipsize(ui.ctx(), &name, fm(T_SMALL), name_max);
        ui.painter().text(
            egui::pos2(rect.min.x + 36.0, cy),
            Align2::LEFT_CENTER,
            shown,
            fm(T_SMALL),
            if is_current_project { theme().ink } else { theme().soft },
        );
        stroke_icon(
            ui.painter(),
            egui::pos2(chev_cx, cy),
            15.0,
            if expanded {
                Ico::ChevDown
            } else {
                Ico::ChevRight
            },
            theme().muted,
        );
        if show_count {
            if let Some(dcol) = collapsed_dot {
                ui.painter().circle_filled(
                    egui::pos2(rect.max.x - 28.0 - count_w - 8.0, cy),
                    3.0,
                    dcol,
                );
            }
            ui.painter().text(
                egui::pos2(rect.max.x - 28.0, cy),
                Align2::RIGHT_CENTER,
                &count_txt,
                f(T_CAPTION),
                theme().faint,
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
                    15.0,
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
                    16.0,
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
            self.session_row(ui, dir, label, meta, current_session, false, true);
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
        show_rail: bool,
    ) {
        let row_w = ui.available_width();
        let h = if two_line { 52.0 } else { 34.0 };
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
            .map(|r| {
                r.pending_question.is_some()
                    || r.pending_oracle.is_some()
                    || r.pending_bash.is_some()
            })
            .unwrap_or(false);
        let is_unread = !is_running && !is_current && self.unread_sessions.contains(dir);
        let dot_col = if needs_input {
            Some(theme().warn)
        } else if is_running {
            Some(theme().link)
        } else if is_unread {
            Some(theme().ok)
        } else {
            None
        };
        let fill = if is_current {
            Some(theme().sel_side)
        } else if hovered || resp.has_focus() {
            Some(theme().hover_side)
        } else {
            None
        };
        // Draw folder rail behind the row pill so active/hover highlights never get sliced.
        if !two_line && show_rail {
            let rail_x = rect.min.x + 18.0;
            let cy = rect.center().y;
            let rail_col = with_alpha(theme().muted, 42);
            let y0 = rect.min.y;
            let y1 = rect.max.y + 1.0;
            if dot_col.is_some() {
                if cy - 6.0 > y0 {
                    ui.painter().line_segment(
                        [egui::pos2(rail_x, y0), egui::pos2(rail_x, cy - 6.0)],
                        Stroke::new(1.0, rail_col),
                    );
                }
                if y1 > cy + 6.0 {
                    ui.painter().line_segment(
                        [egui::pos2(rail_x, cy + 6.0), egui::pos2(rail_x, y1)],
                        Stroke::new(1.0, rail_col),
                    );
                }
            } else {
                ui.painter().line_segment(
                    [egui::pos2(rail_x, y0), egui::pos2(rail_x, y1)],
                    Stroke::new(1.0, rail_col),
                );
            }
        }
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
            let tx = rect.min.x + if dot_col.is_some() { 26.0 } else { 12.0 };
            let tmax = (rect.max.x - 12.0 - tx).max(40.0);
            if let Some(dcol) = dot_col {
                ui.painter()
                    .circle_filled(egui::pos2(rect.min.x + 14.0, rect.min.y + 17.0), 3.0, dcol);
            }
            ui.painter().text(
                egui::pos2(tx, rect.min.y + 17.0),
                Align2::LEFT_CENTER,
                ellipsize(ui.ctx(), label, fm(T_SMALL), tmax),
                fm(T_SMALL),
                title_color,
            );
            ui.painter().text(
                egui::pos2(tx, rect.min.y + 37.0),
                Align2::LEFT_CENTER,
                ellipsize(ui.ctx(), sub_meta, f(T_CAPTION), tmax),
                f(T_CAPTION),
                theme().muted,
            );
        } else {
            let rail_x = rect.min.x + 18.0;
            let cy = rect.center().y;
            if let Some(dcol) = dot_col {
                ui.painter().circle_filled(egui::pos2(rail_x, cy), 3.0, dcol);
            }
            let right_reserve = if show_actions { 56.0 } else { 44.0 };
            let tmax = (row_w - 36.0 - right_reserve).max(40.0);
            let title_font = if is_current { fm(T_SMALL) } else { f(T_SMALL) };
            ui.painter().text(
                egui::pos2(rect.min.x + 36.0, cy),
                Align2::LEFT_CENTER,
                ellipsize(ui.ctx(), label, title_font.clone(), tmax),
                title_font,
                title_color,
            );
            if !show_actions {
                ui.painter().text(
                    egui::pos2(rect.max.x - 10.0, cy),
                    Align2::RIGHT_CENTER,
                    sub_meta,
                    f(T_CAPTION),
                    theme().faint,
                );
            }
        }
        if resp.has_focus() {
            focus_ring(ui, rect, theme().r_ctrl);
        }
        if show_actions {
            let cy = rect.center().y;
            let pen_zone =
                egui::Rect::from_center_size(egui::pos2(rect.max.x - 40.0, cy), Vec2::splat(24.0));
            let del_zone =
                egui::Rect::from_center_size(egui::pos2(rect.max.x - 14.0, cy), Vec2::splat(24.0));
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
                    15.0,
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
                .map(|pt| pt.x > rect.max.x - 54.0)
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
