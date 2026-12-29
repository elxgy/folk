// Sidebar interactive rows: project groups, receding read-thread hierarchy, reveal & add-project rows.
use crate::gui::persistence::{project_name, session_title};
use crate::gui::theme::*;
use crate::gui::ui_kit::{focus_ring, icon_button_at, paint_monogram_tile, paint_spinner};
use crate::gui::FolkApp;
use eframe::egui::{self, Align, Align2, CornerRadius, Sense, Stroke, Vec2};
use std::path::{Path, PathBuf};

impl FolkApp {
    pub(super) fn sidebar_add_project_row(ui: &mut egui::Ui) -> bool {
        let w = ui.available_width();
        let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 34.0), Sense::hover());
        let resp = ui
            .interact(
                rect,
                ui.make_persistent_id("add-project-row"),
                Sense::click(),
            )
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let hovered = resp.hovered() || resp.has_focus();
        if hovered {
            ui.painter().rect_filled(
                rect,
                CornerRadius::same(theme().r_ctrl),
                theme().hover_side,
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
            f(T_SMALL),
            if hovered { theme().ink } else { theme().muted },
        );
        if resp.has_focus() {
            focus_ring(ui, rect, theme().r_ctrl);
        }
        resp.clicked()
    }

    pub(super) fn reveal_row(ui: &mut egui::Ui, key: &str, label: &str, icon: Ico) -> bool {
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
            ui.painter().rect_filled(
                rect,
                CornerRadius::same(theme().r_ctrl),
                theme().hover_side,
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

    pub(super) fn project_group(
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
        let mut expanded = self.side.expanded_projects.contains(&key);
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
        let gear_id = ui.make_persistent_id(("uk-ico", ("proj-cfg", &key)));
        let plus_id = ui.make_persistent_id(("uk-ico", ("proj-new", &key)));
        let gear_zone =
            egui::Rect::from_center_size(egui::pos2(rect.max.x - 62.0, cy), Vec2::splat(24.0));
        let plus_zone =
            egui::Rect::from_center_size(egui::pos2(rect.max.x - 36.0, cy), Vec2::splat(24.0));
        let actions_focused = ui.memory(|m| m.has_focus(gear_id) || m.has_focus(plus_id));
        let ptr_in_row = ui.rect_contains_pointer(rect);
        let hovered = head_resp.hovered() || head_resp.has_focus() || ptr_in_row || actions_focused;
        if hovered {
            ui.painter().rect_filled(
                rect,
                CornerRadius::same(theme().r_ctrl),
                theme().hover_side,
            );
        }
        let tile = egui::Rect::from_center_size(
            egui::pos2(rect.min.x + 18.0, cy),
            Vec2::splat(20.0),
        );
        paint_monogram_tile(ui.painter(), tile, &name, T_CAPTION, theme().r_chip);
        let chev_cx = rect.max.x - 14.0;
        let has_actions = cwd.is_some() && hovered;
        let show_count = !expanded && !members.is_empty() && !has_actions;
        // Show a subtle 5.5px status dot ONLY if any hidden thread is running or unread.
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
            measure_text_w(ui, &count_txt, f(T_CAPTION))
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
            if is_current_project {
                theme().ink
            } else {
                theme().soft
            },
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
                    2.75,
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
        // Register visual L→R (Gear then Plus) ONLY when hovered/focused so clicking the collapsed
        // thread count never accidentally triggers Settings or New Thread.
        let mut gear_clicked = false;
        let mut plus_clicked = false;
        if has_actions {
            if icon_button_at(
                ui,
                gear_zone,
                ("proj-cfg", &key),
                Ico::Gear,
                15.0,
                false,
                false,
                true,
                &format!("Project settings for {}", name),
            ) {
                gear_clicked = true;
            }
            if icon_button_at(
                ui,
                plus_zone,
                ("proj-new", &key),
                Ico::Plus,
                16.0,
                false,
                false,
                true,
                &format!("New thread in {}", name),
            ) {
                plus_clicked = true;
            }
        }
        if head_resp.has_focus() {
            focus_ring(ui, rect, theme().r_ctrl);
        }
        let pointer_over_actions = has_actions
            && head_resp.clicked_by(egui::PointerButton::Primary)
            && ui
                .ctx()
                .pointer_interact_pos()
                .map(|pt| gear_zone.contains(pt) || plus_zone.contains(pt))
                .unwrap_or(false);
        if gear_clicked {
            if let Some(c) = cwd {
                self.open_project_settings(c);
            }
        } else if plus_clicked {
            if let Some(c) = cwd {
                let _ = self.open_new_thread(c);
            }
        } else if head_resp.clicked() && !pointer_over_actions {
            if expanded {
                self.side.expanded_projects.remove(&key);
                expanded = false;
            } else {
                self.side.expanded_projects.insert(key.clone());
                expanded = true;
            }
            ui.ctx().request_discard("proj-toggle");
        }
        if !expanded {
            return;
        }
        let n = members.len();
        let show_all = self.side.show_all_projects.contains(&key);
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
        let vis_len = visible.len();
        for (vi, idx) in visible.iter().enumerate() {
            let (dir, label, meta) = &members[*idx];
            self.session_row(
                ui,
                dir,
                label,
                meta,
                current_session,
                false,
                true,
                vi == 0,
                vi + 1 == vis_len,
            );
        }
        let hidden = n.saturating_sub(visible.len());
        if show_all && n > 6 {
            if Self::reveal_row(ui, &key, "Show less", Ico::ChevUp) {
                self.side.show_all_projects.remove(&key);
            }
        } else if hidden > 0
            && Self::reveal_row(ui, &key, &format!("Show {} more", hidden), Ico::ChevDown)
        {
            self.side.show_all_projects.insert(key.clone());
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn session_row(
        &mut self,
        ui: &mut egui::Ui,
        dir: &Path,
        label: &str,
        sub_meta: &str,
        current: Option<&Path>,
        two_line: bool,
        show_rail: bool,
        is_first_in_group: bool,
        is_last_in_group: bool,
    ) {
        let row_w = ui.available_width();
        let h = if two_line { 52.0 } else { 34.0 };
        let (rect, _) = ui.allocate_exact_size(Vec2::new(row_w, h), Sense::hover());
        let dir_key = dir.display().to_string();
        let pen_id = ui.make_persistent_id(("uk-ico", ("sess-ren", &dir_key)));
        let del_id = ui.make_persistent_id(("uk-ico", ("sess-del", &dir_key)));
        let resp = ui
            .interact(rect, ui.make_persistent_id(("sess", &dir_key)), Sense::click())
            .on_hover_text(label.to_string())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let actions_focused = ui.memory(|m| m.has_focus(pen_id) || m.has_focus(del_id));
        let ptr_in_row = ui.rect_contains_pointer(rect);
        let hovered = resp.hovered() || ptr_in_row || actions_focused;
        let show_actions = !two_line && (hovered || resp.has_focus());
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
        // Draw folder rail behind the row pill seamlessly across item_spacing.y = 2.0.
        if !two_line && show_rail {
            let rail_x = rect.min.x + 18.0;
            let cy = rect.center().y;
            let rail_col = with_alpha(theme().muted, 42);
            let y0 = if is_first_in_group {
                rect.min.y + 2.0
            } else {
                rect.min.y - 1.0
            };
            let y1 = if is_last_in_group {
                rect.max.y - 2.0
            } else {
                rect.max.y + 1.0
            };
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
            ui.painter()
                .rect_filled(rect, CornerRadius::same(theme().r_ctrl), fill);
        }
        // Receding read-thread hierarchy: active, running, or unread threads pop with full ink + medium weight;
        // idle read threads recede subtly so active/waiting work stands out naturally.
        let is_elevated = is_current || is_running || is_unread;
        let title_color = if is_elevated || hovered || resp.has_focus() {
            theme().ink
        } else {
            with_alpha(theme().ink, 195)
        };
        let title_font = if is_elevated {
            fm(T_SMALL)
        } else {
            f(T_SMALL)
        };
        if two_line {
            let tx = rect.min.x + if dot_col.is_some() { 26.0 } else { 12.0 };
            let tmax = (rect.max.x - 12.0 - tx).max(40.0);
            if is_running && !needs_input {
                paint_spinner(
                    ui.painter(),
                    egui::pos2(rect.min.x + 14.0, rect.min.y + 17.0),
                    4.2,
                    1.3,
                    ui.input(|i| i.time),
                    theme().link,
                );
            } else if let Some(dcol) = dot_col {
                ui.painter().circle_filled(
                    egui::pos2(rect.min.x + 14.0, rect.min.y + 17.0),
                    2.75,
                    dcol,
                );
            }
            ui.painter().text(
                egui::pos2(tx, rect.min.y + 17.0),
                Align2::LEFT_CENTER,
                ellipsize(ui.ctx(), label, title_font.clone(), tmax),
                title_font,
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
            if is_running && !needs_input {
                paint_spinner(
                    ui.painter(),
                    egui::pos2(rail_x, cy),
                    4.2,
                    1.3,
                    ui.input(|i| i.time),
                    theme().link,
                );
            } else if let Some(dcol) = dot_col {
                ui.painter().circle_filled(egui::pos2(rail_x, cy), 2.75, dcol);
            }
            let right_reserve = if show_actions { 56.0 } else { 44.0 };
            let tmax = (row_w - 36.0 - right_reserve).max(40.0);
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
        let mut action_clicked = false;
        if show_actions {
            let cy = rect.center().y;
            let pen_zone =
                egui::Rect::from_center_size(egui::pos2(rect.max.x - 40.0, cy), Vec2::splat(24.0));
            let del_zone =
                egui::Rect::from_center_size(egui::pos2(rect.max.x - 14.0, cy), Vec2::splat(24.0));
            if icon_button_at(
                ui,
                pen_zone,
                ("sess-ren", &dir_key),
                Ico::Pencil,
                15.0,
                false,
                false,
                true,
                "Rename thread",
            ) {
                action_clicked = true;
                self.dialogs.rename_target = Some(dir.to_path_buf());
                self.dialogs.rename_text = session_title(dir).unwrap_or_else(|| label.to_string());
                self.dialogs.rename_focus = true;
            }
            if icon_button_at(
                ui,
                del_zone,
                ("sess-del", &dir_key),
                Ico::Trash,
                15.0,
                false,
                true,
                true,
                "Delete thread",
            ) {
                action_clicked = true;
                self.dialogs.confirm_delete = Some(dir.to_path_buf());
            }
        }
        // Only suppress row click on pointer clicks aimed at action buttons, never keyboard Enter/Space!
        let pointer_over_actions = show_actions
            && resp.clicked_by(egui::PointerButton::Primary)
            && ui
                .ctx()
                .pointer_interact_pos()
                .map(|pt| rect.contains(pt) && pt.x > rect.max.x - 54.0)
                .unwrap_or(false);
        if resp.clicked() && !action_clicked && !pointer_over_actions {
            self.open_session(dir);
        }
    }
}
