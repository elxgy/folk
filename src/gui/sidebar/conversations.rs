// Sidebar conversation list: transcript search excerpts, pending draft cards, and project grouping.
use crate::gui::persistence::{load_session_search_text, project_name};
use crate::gui::theme::*;
use crate::gui::ui_kit::{
    focus_ring, icon_button_at, outline_button, paint_monogram_tile, text_w,
};
use crate::gui::{mtime_of, AddProjectOrigin, FolkApp, ProjectDraft};
use eframe::egui::{self, Align2, CornerRadius, RichText, Sense, Vec2};
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// Extract a compact excerpt around the first case-insensitive match of `needle`
/// using pre-lowercased haystack `low` to avoid per-frame allocations.
pub(super) fn match_excerpt_prelow(hay: &str, low: &str, needle: &str) -> Option<String> {
    let idx = low.find(needle)?;
    let prefix_chars = low[..idx].chars().count();
    let total_chars = hay.chars().count();
    let start_char = prefix_chars.saturating_sub(24);
    let end_char = (prefix_chars + needle.chars().count() + 44).min(total_chars);
    let mut s: String = hay
        .chars()
        .skip(start_char)
        .take(end_char.saturating_sub(start_char))
        .collect();
    if start_char > 0 {
        s.insert(0, '…');
    }
    if end_char < total_chars {
        s.push('…');
    }
    Some(s)
}

#[cfg(test)]
pub(crate) fn match_excerpt(hay: &str, needle: &str) -> Option<String> {
    let low = hay.to_lowercase();
    match_excerpt_prelow(hay, &low, needle)
}

impl FolkApp {
    pub(super) fn draft_card(&mut self, ui: &mut egui::Ui, d: &ProjectDraft) {
        let w = ui.available_width();
        let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 54.0), Sense::hover());
        let is_active = self.side.active_draft == Some(d.id);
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
        let x_id = ui.make_persistent_id(("uk-ico", ("draft-discard", d.id)));
        let x_focused = ui.memory(|m| m.has_focus(x_id));
        let ptr_in_row = ui.rect_contains_pointer(rect);
        let hovered = row_resp.hovered() || row_resp.has_focus() || ptr_in_row || x_focused;
        let fill = if is_active {
            theme().sel_side
        } else if hovered {
            theme().hover_side
        } else {
            theme().draft_tint
        };
        ui.painter()
            .rect_filled(rect, CornerRadius::same(theme().r_ctrl), fill);
        stroke_icon(
            ui.painter(),
            egui::pos2(rect.min.x + 15.0, cy1),
            15.0,
            Ico::SquarePen,
            if is_active { theme().soft } else { theme().muted },
        );
        let tile = egui::Rect::from_min_size(
            egui::pos2(rect.min.x + 28.0, cy1 - 9.0),
            Vec2::splat(18.0),
        );
        paint_monogram_tile(ui.painter(), tile, &name, 11.5, theme().r_chip);
        let label_max = (rect.width() - 52.0 - 30.0).max(40.0);
        ui.painter().text(
            egui::pos2(rect.min.x + 52.0, cy1),
            Align2::LEFT_CENTER,
            ellipsize(ui.ctx(), &name, fm(T_CAPTION), label_max),
            fm(T_CAPTION),
            theme().muted,
        );
        ui.painter().text(
            egui::pos2(rect.min.x + 12.0, rect.min.y + 38.0),
            Align2::LEFT_CENTER,
            ellipsize(
                ui.ctx(),
                &preview,
                f(T_SMALL),
                (rect.width() - 24.0).max(40.0),
            ),
            f(T_SMALL),
            if is_active { theme().ink } else { theme().soft },
        );
        if row_resp.has_focus() {
            focus_ring(ui, rect, theme().r_ctrl);
        }
        let mut x_clicked = false;
        if hovered || is_active {
            if icon_button_at(
                ui,
                xzone,
                ("draft-discard", d.id),
                Ico::X,
                13.0,
                false,
                true,
                true,
                "Discard draft",
            ) {
                x_clicked = true;
            }
        }
        let pointer_over_x = (hovered || is_active)
            && row_resp.clicked_by(egui::PointerButton::Primary)
            && ui
                .ctx()
                .pointer_interact_pos()
                .map(|pt| xzone.contains(pt))
                .unwrap_or(false);
        if x_clicked {
            self.discard_draft(d.id);
        } else if row_resp.clicked() && !pointer_over_x {
            self.activate_draft(d.id);
        }
    }

    pub(super) fn sidebar_conversations(&mut self, ui: &mut egui::Ui) {
        let list_h = (ui.available_height() - Self::FOOTER_H - 8.0).max(0.0);
        self.sync_active_draft_text();
        let sessions = self.sessions.clone();
        let current_session = self.cfg.session_dir.clone();
        let projects = self.projects.clone();
        let current_draft_project = self
            .side.active_draft
            .and_then(|id| self.side.pending_drafts.iter().find(|d| d.id == id))
            .map(|d| d.project.clone());
        let current_project = self.cfg.workdir.display().to_string();
        let mut entries: Vec<(PathBuf, String, String, Option<String>)> =
            Vec::with_capacity(sessions.len());
        for (d, label, meta) in sessions {
            let cwd_opt = self.cached_session_cwd(&d);
            if let Some(c) = &cwd_opt {
                if !projects.iter().any(|p| p == c) {
                    continue;
                }
            }
            entries.push((d, label, meta, cwd_opt));
        }
        let needle = self.side.find_text.trim().to_lowercase();
        if !needle.is_empty() {
            let mut rows: Vec<(PathBuf, String, String, Option<String>)> = Vec::new();
            for (d, label, meta, cwd) in entries {
                let title_hit = label.to_lowercase().contains(&needle);
                let proj_hit = project_name(cwd.as_deref()).to_lowercase().contains(&needle);
                let excerpt = if !title_hit && !proj_hit {
                    let need_refresh = match self.caches.search.get(&d) {
                        Some((checked_at, mt, _, _)) => {
                            if checked_at.elapsed() < Duration::from_millis(1500) {
                                false
                            } else {
                                mtime_of(&d.join("transcript.json")) != *mt
                            }
                        }
                        None => true,
                    };
                    if need_refresh {
                        let tx_mt = mtime_of(&d.join("transcript.json"));
                        let loaded = load_session_search_text(&d);
                        let low = loaded.to_lowercase();
                        self.caches.search
                            .insert(d.clone(), (Instant::now(), tx_mt, loaded, low));
                    } else if let Some((checked_at, _, _, _)) = self.caches.search.get_mut(&d) {
                        if checked_at.elapsed() >= Duration::from_millis(1500) {
                            *checked_at = Instant::now();
                        }
                    }
                    self.caches.search
                        .get(&d)
                        .and_then(|(_, _, raw, low)| match_excerpt_prelow(raw, low, &needle))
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
                .auto_shrink([false, false])
                .scroll_bar_visibility(
                    egui::containers::scroll_area::ScrollBarVisibility::VisibleWhenNeeded,
                )
                .max_height(list_h)
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(0.0, 2.0);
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
                            false,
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
            .side.pending_drafts
            .iter()
            .filter(|d| !d.text.trim().is_empty())
            .cloned()
            .collect();
        drafts.sort_by_key(|a| std::cmp::Reverse(a.created_seq));
        let scroll_to = self.side.scroll_to_project.clone();
        if scroll_to.is_some() {
            self.side.scroll_to_project = None;
        }
        egui::ScrollArea::vertical()
            .id_salt("conv-scroll")
            .auto_shrink([false, false])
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
                        let bw = text_w(ui, "Add project", fm(T_SMALL)) + 48.0;
                        if outline_button(
                            ui,
                            "side-empty-add-project",
                            "Add project",
                            Some(Ico::Plus),
                            bw,
                            34.0,
                        ) {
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
                    self.project_group(
                        ui,
                        None,
                        &no_project,
                        current_session.as_deref(),
                        false,
                        false,
                    );
                }
                if !projects.is_empty() {
                    ui.add_space(8.0);
                    if Self::sidebar_add_project_row(ui) {
                        self.open_add_project(AddProjectOrigin::Sidebar);
                    }
                }
            });
    }
}
