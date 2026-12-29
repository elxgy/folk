// Streamlined Files tab: search_bar filter + refresh, 28px tree rows with subtle git status dots.
use crate::gui::theme::*;
use crate::gui::ui_kit;
use crate::gui::FolkApp;
use eframe::egui::{self, Align, Align2, Color32, CornerRadius, Layout, RichText, Sense, Vec2};
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

impl FolkApp {
    /// Subtle git status dot color for a workspace-relative path (None when clean).
    fn git_status_dot_color(&self, rel: &str) -> Option<(Color32, &'static str)> {
        let g = self.git.status.as_ref().filter(|g| g.workdir == self.cfg.workdir)?;
        let cf = g.changed.iter().find(|c| c.rel == rel)?;
        Some(match cf.status.as_str() {
            "A" => (theme().ok, "Added"),
            "?" => (theme().ok, "Untracked"),
            "D" => (theme().red, "Deleted"),
            "R" => (theme().diff_mod, "Renamed"),
            _ => (theme().diff_mod, "Modified"),
        })
    }

    pub(super) fn rp_files_tab(&mut self, ui: &mut egui::Ui, h: f32) {
        let w = ui.available_width();
        let top_y = ui.cursor().min.y;

        // Filter bar via ui_kit::search_bar + refresh icon button
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
            let mut no_focus = false;
            let _ = ui_kit::search_bar(
                ui,
                "rp-files-filter",
                &mut self.rp.files_filter,
                "Filter files…",
                (w - 36.0).max(100.0),
                30.0,
                &mut no_focus,
                None,
                false,
            );
            let (rrect, _) = ui.allocate_exact_size(Vec2::splat(30.0), Sense::hover());
            if ui_kit::icon_button_at(
                ui, rrect, "rp-files-refresh", Ico::Refresh, 15.0, false, false, true,
                "Refresh files & git status",
            ) {
                self.caches.dir.clear();
                self.caches.io.clear();
                self.rp.file_index_at = None;
                self.git.session_artifacts_cache = None;
                self.request_git_refresh(true);
            }
        });
        ui.add_space(6.0);

        let body_h = (h - (ui.cursor().min.y - top_y)).max(40.0);
        let wd = self.cfg.workdir.clone();
        let open_rel = self.open_file.as_ref().map(|fv| (fv.rel.clone(), fv.is_diff));
        let needle = self.rp.files_filter.trim().to_lowercase();

        if !needle.is_empty() {
            self.files_filtered_list(ui, w, body_h, &wd, &needle, open_rel.as_ref());
            return;
        }

        let empty = self
            .cached(format!("nonempty:{wd:?}"), || {
                if fs::read_dir(&wd).ok().and_then(|mut rd| rd.next()).is_some() {
                    "1".to_string()
                } else {
                    String::new()
                }
            })
            .is_empty();

        ui.allocate_ui_with_layout(Vec2::new(w, body_h), Layout::top_down(Align::Min), |ui| {
            ui.set_width(w);
            if empty {
                ui.add_space((body_h * 0.22).clamp(20.0, 84.0));
                ui.vertical_centered(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(0.0, 6.0);
                    let (ir, _) = ui.allocate_exact_size(Vec2::splat(26.0), Sense::hover());
                    stroke_icon(ui.painter(), ir.center(), 20.0, Ico::Folder, theme().faint);
                    ui.label(RichText::new("No files in this folder").font(fm(T_SMALL)).color(theme().muted));
                });
            } else {
                egui::ScrollArea::vertical()
                    .id_salt("rp-files")
                    .scroll_bar_visibility(
                        egui::containers::scroll_area::ScrollBarVisibility::VisibleWhenNeeded,
                    )
                    .auto_shrink([false, false])
                    .max_height(body_h)
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.spacing_mut().item_spacing = Vec2::ZERO;
                        self.dir_rows_scoped(ui, "main", &wd, 0, 0);
                    });
            }
        });
    }

    fn files_filtered_list(
        &mut self,
        ui: &mut egui::Ui,
        w: f32,
        body_h: f32,
        wd: &Path,
        needle: &str,
        open_rel: Option<&(String, bool)>,
    ) {
        self.ensure_file_index();
        let hits: Vec<String> = self
            .rp.file_index
            .iter()
            .filter(|rel| rel.to_lowercase().contains(needle))
            .take(80)
            .cloned()
            .collect();
        let mut open_hit: Option<String> = None;
        let mut clear_filter = false;

        ui.allocate_ui_with_layout(Vec2::new(w, body_h), Layout::top_down(Align::Min), |ui| {
            ui.set_width(w);
            if hits.is_empty() {
                ui.add_space((body_h * 0.22).clamp(20.0, 84.0));
                ui.vertical_centered(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(0.0, 6.0);
                    let (ir, _) = ui.allocate_exact_size(Vec2::splat(26.0), Sense::hover());
                    stroke_icon(ui.painter(), ir.center(), 20.0, Ico::Search, theme().faint);
                    ui.label(RichText::new("No matching files").font(fm(T_SMALL)).color(theme().muted));
                    ui.label(
                        RichText::new(format!("No match for \"{}\"", truncate(needle, 24)))
                            .font(f(T_CAPTION))
                            .color(theme().faint),
                    );
                    ui.add_space(4.0);
                    if ui_kit::button(ui, "rp-files-clear-filter", "Clear filter", None, false) {
                        clear_filter = true;
                    }
                });
                return;
            }
            egui::ScrollArea::vertical()
                .id_salt("rp-files-filter")
                .scroll_bar_visibility(
                    egui::containers::scroll_area::ScrollBarVisibility::VisibleWhenNeeded,
                )
                .auto_shrink([false, false])
                .max_height(body_h)
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.spacing_mut().item_spacing = Vec2::ZERO;
                    for rel in &hits {
                        let is_open = open_rel.map(|(r, d)| !*d && r == rel).unwrap_or(false);
                        let git_dot = self.git_status_dot_color(rel);
                        let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 28.0), Sense::hover());
                        let tip = match git_dot {
                            Some((_, lbl)) => format!("{rel} ({lbl})"),
                            None => rel.clone(),
                        };
                        let resp = ui
                            .interact(r, ui.make_persistent_id(("rp-flt", rel)), Sense::click())
                            .on_hover_text(tip)
                            .on_hover_cursor(egui::CursorIcon::PointingHand);
                        let active = resp.hovered() || resp.has_focus();
                        if is_open || active {
                            ui.painter().rect_filled(
                                r,
                                CornerRadius::same(theme().r_ctrl),
                                if is_open { theme().sel_side } else { theme().hover_side },
                            );
                        }
                        stroke_icon(
                            ui.painter(),
                            egui::pos2(r.min.x + 12.0, r.center().y),
                            15.0,
                            Ico::FileText,
                            if is_open { theme().ink } else { theme().muted },
                        );
                        let right_pad = if git_dot.is_some() { 18.0 } else { 8.0 };
                        ui.painter().text(
                            egui::pos2(r.min.x + 26.0, r.center().y),
                            Align2::LEFT_CENTER,
                            ellipsize(ui.ctx(), rel, f(T_MICRO), (r.width() - 26.0 - right_pad).max(40.0)),
                            f(T_MICRO),
                            if is_open || active { theme().ink } else { theme().soft },
                        );
                        if let Some((dot_col, _)) = git_dot {
                            ui.painter().circle_filled(egui::pos2(r.max.x - 9.0, r.center().y), 2.5, dot_col);
                        }
                        if resp.has_focus() {
                            ui_kit::focus_ring(ui, r, theme().r_ctrl);
                        }
                        if resp.clicked() {
                            open_hit = Some(rel.clone());
                        }
                    }
                });
        });

        if clear_filter {
            self.rp.files_filter.clear();
            ui.ctx().request_discard("rp-filter-cleared");
        } else if let Some(rel) = open_hit {
            self.open_file_view(&wd.join(&rel), &rel);
        }
    }

    pub(crate) fn dir_rows_scoped(
        &mut self,
        ui: &mut egui::Ui,
        scope: &str,
        root: &Path,
        depth: usize,
        cap_hint: usize,
    ) {
        if depth > 6 || ui.cursor().min.y == f32::INFINITY {
            return;
        }
        let cache_key = root.display().to_string();
        let (dirs, files) = match self.caches.dir.get(&cache_key) {
            Some((t, d, f)) if t.elapsed() < Duration::from_millis(2000) => (d.clone(), f.clone()),
            _ => {
                let (mut d, mut f) = (Vec::new(), Vec::new());
                if let Ok(rd) = fs::read_dir(root) {
                    for e in rd.flatten() {
                        let name = e.file_name().to_string_lossy().to_string();
                        if name.starts_with('.') || name == "target" || name == "node_modules" {
                            continue;
                        }
                        if e.path().is_dir() { d.push(name); } else { f.push(name); }
                    }
                }
                d.sort_by_key(|n| n.to_lowercase());
                f.sort_by_key(|n| n.to_lowercase());
                self.caches.dir.insert(cache_key.clone(), (Instant::now(), d.clone(), f.clone()));
                (d, f)
            }
        };
        let more_dirs_key = format!("more-dirs:{scope}:{cache_key}");
        let more_files_key = format!("more-files:{scope}:{cache_key}");
        let cap = cap_hint.max(10);
        let n_dirs = dirs.len().min(if self.side.show_all.contains(&more_dirs_key) { 200 } else { cap });
        let n_files = files.len().min(if self.side.show_all.contains(&more_files_key) { 200 } else { cap });
        let indent = depth as f32 * 14.0 + 2.0;
        let row_w = ui.available_width();
        let row_font = f(T_MICRO);

        for name in &dirs[..n_dirs] {
            let path = root.join(name);
            let exp_key = if scope == "main" {
                path.to_string_lossy().to_string()
            } else {
                format!("{scope}:{}", path.display())
            };
            let open = self.side.expanded.contains(&exp_key);
            let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 28.0), Sense::hover());
            let resp = ui
                .interact(rect, ui.make_persistent_id(("rp-dir", &exp_key)), Sense::click())
                .on_hover_text(name.as_str())
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            let active = resp.hovered() || resp.has_focus();
            if active {
                ui.painter().rect_filled(rect, CornerRadius::same(theme().r_ctrl), theme().hover_side);
            }
            let ty = rect.center().y;
            stroke_icon(ui.painter(), egui::pos2(rect.min.x + indent + 7.0, ty), 13.0, if open { Ico::ChevDown } else { Ico::ChevRight }, theme().muted);
            stroke_icon(ui.painter(), egui::pos2(rect.min.x + indent + 23.0, ty), 15.0, if open { Ico::FolderOpen } else { Ico::Folder }, theme().muted);
            ui.painter().text(
                egui::pos2(rect.min.x + indent + 37.0, ty),
                Align2::LEFT_CENTER,
                ellipsize(ui.ctx(), name, row_font.clone(), (row_w - indent - 44.0).max(40.0)),
                row_font.clone(),
                if active { theme().ink } else { theme().soft },
            );
            if resp.has_focus() {
                ui_kit::focus_ring(ui, rect, theme().r_ctrl);
            }
            if resp.clicked() {
                if open { self.side.expanded.remove(&exp_key); } else { self.side.expanded.insert(exp_key.clone()); }
            }
            if open {
                self.dir_rows_scoped(ui, scope, &path, depth + 1, 0);
            }
        }

        if dirs.len() > n_dirs && Self::more_entries_row(ui, "rp-more-d", &more_dirs_key, indent, format!("+{} more folders", dirs.len() - n_dirs)) {
            self.side.show_all.insert(more_dirs_key);
        }

        for name in &files[..n_files] {
            let full = root.join(name);
            let rel = full.strip_prefix(&self.cfg.workdir).unwrap_or(&full).display().to_string();
            let is_open = self.open_file.as_ref().map(|f| f.path == full && !f.is_diff).unwrap_or(false);
            let git_dot = self.git_status_dot_color(&rel);
            let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 28.0), Sense::hover());
            let tip = match git_dot {
                Some((_, lbl)) => format!("Open {rel} ({lbl})"),
                None => format!("Open {rel}"),
            };
            let resp = ui
                .interact(rect, ui.make_persistent_id(("rp-file", scope, &rel)), Sense::click())
                .on_hover_text(tip)
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            let active = resp.hovered() || resp.has_focus();
            if is_open || active {
                ui.painter().rect_filled(
                    rect,
                    CornerRadius::same(theme().r_ctrl),
                    if is_open { theme().sel_side } else { theme().hover_side },
                );
            }
            let ty = rect.center().y;
            stroke_icon(ui.painter(), egui::pos2(rect.min.x + indent + 23.0, ty), 15.0, Ico::FileText, if is_open { theme().ink } else { theme().muted });
            let right_pad = if git_dot.is_some() { 18.0 } else { 8.0 };
            ui.painter().text(
                egui::pos2(rect.min.x + indent + 37.0, ty),
                Align2::LEFT_CENTER,
                ellipsize(ui.ctx(), name, row_font.clone(), (row_w - indent - 37.0 - right_pad).max(40.0)),
                row_font.clone(),
                if is_open || active { theme().ink } else { theme().soft },
            );
            if let Some((dot_col, _)) = git_dot {
                ui.painter().circle_filled(egui::pos2(rect.max.x - 9.0, ty), 2.5, dot_col);
            }
            if resp.has_focus() {
                ui_kit::focus_ring(ui, rect, theme().r_ctrl);
            }
            if resp.clicked() {
                self.open_file_view(&full, &rel);
            }
        }

        if files.len() > n_files && Self::more_entries_row(ui, "rp-more-f", &more_files_key, indent, format!("+{} more files", files.len() - n_files)) {
            self.side.show_all.insert(more_files_key);
        }
    }

    fn more_entries_row(ui: &mut egui::Ui, kind: &str, key: &str, indent: f32, label: String) -> bool {
        let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 28.0), Sense::hover());
        let resp = ui
            .interact(r, ui.make_persistent_id((kind, key)), Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let hov = resp.hovered() || resp.has_focus();
        if hov {
            ui.painter().rect_filled(r, CornerRadius::same(theme().r_ctrl), theme().hover_side);
        }
        stroke_icon(ui.painter(), egui::pos2(r.min.x + indent + 7.0, r.center().y), 13.0, Ico::ChevDown, theme().muted);
        ui.painter().text(
            egui::pos2(r.min.x + indent + 37.0, r.center().y),
            Align2::LEFT_CENTER,
            label,
            f(T_CAPTION),
            if hov { theme().soft } else { theme().muted },
        );
        if resp.has_focus() {
            ui_kit::focus_ring(ui, r, theme().r_ctrl);
        }
        resp.clicked()
    }
}
