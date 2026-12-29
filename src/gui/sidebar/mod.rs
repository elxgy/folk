// Resizable left sidebar shell: borderless T3-Code brand header, search + new thread row, conversations, and quiet footer.
mod conversations;
mod rows;

#[cfg(test)]
pub(crate) use conversations::match_excerpt;

use crate::gui::persistence::project_name;
use crate::gui::theme::*;
use crate::gui::ui_kit::{focus_ring, icon_button, search_bar};
use crate::gui::{AddProjectOrigin, FolkApp};
use eframe::egui::{self, Align2, CornerRadius, Frame, Margin, Sense, Stroke, Vec2};

impl FolkApp {
    pub(crate) const FOOTER_H: f32 = 38.0;

    pub(crate) fn sidebar(&mut self, ui: &mut egui::Ui) {
        let viewport = ui.ctx().viewport_rect();
        let resize_id = ui.make_persistent_id("left-sidebar-resize");
        let max_side = (viewport.width() * 0.45).clamp(200.0, 420.0);
        let min_side = 240.0_f32.min(max_side);
        let mut width = self.side.width.clamp(min_side, max_side);
        let mut reset_double_clicked = false;
        if let Some(prev) = ui.read_response(resize_id) {
            if prev.double_clicked() {
                width = 320.0_f32.clamp(min_side, max_side);
                self.side.width = width;
                self.side.dirty = true;
                reset_double_clicked = true;
            } else if prev.dragged() || prev.drag_stopped() {
                // Prefer current-frame pointer_latest_pos for zero-lag resizing.
                if let Some(pos) = ui
                    .ctx()
                    .pointer_latest_pos()
                    .or_else(|| prev.interact_pointer_pos())
                {
                    let next = (pos.x - viewport.min.x).clamp(min_side, max_side);
                    width = next;
                    self.side.width = next;
                    self.side.dirty = true;
                }
            }
        }
        let resp = egui::Panel::left("side")
            .resizable(false)
            .show_separator_line(false)
            .exact_size(width)
            .frame(Frame::new().fill(theme().side).inner_margin(Margin {
                left: 12,
                right: 12,
                top: 0,
                bottom: 10,
            }))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = Vec2::new(0.0, 2.0);
                // 56px borderless top brand header matching T3 Code.
                let t = theme();
                let (bh_rect, _) =
                    ui.allocate_exact_size(Vec2::new(ui.available_width(), 56.0), Sense::hover());
                let mark_rect = egui::Rect::from_center_size(
                    egui::pos2(bh_rect.min.x + 14.0, bh_rect.center().y),
                    Vec2::splat(20.0),
                );
                paint_folk_mark(ui.painter(), mark_rect, t);
                ui.painter().text(
                    egui::pos2(bh_rect.min.x + 32.0, bh_rect.center().y),
                    Align2::LEFT_CENTER,
                    "folk",
                    fb(T_SMALL),
                    t.ink,
                );
                ui.add_space(4.0);
                self.sidebar_search_row(ui);
                ui.add_space(8.0);
                self.sidebar_conversations(ui);
                let avail = ui.available_height();
                let reserve = Self::FOOTER_H + 6.0;
                if avail > reserve {
                    ui.add_space(avail - reserve);
                }
                ui.add_space(6.0);
                self.sidebar_footer(ui);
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
        if hresp.double_clicked() && !reset_double_clicked {
            self.side.width = 320.0;
            self.side.dirty = true;
            ui.ctx().request_discard("sidebar-reset");
        } else if hresp.dragged() || hresp.drag_stopped() {
            if let Some(pos) = ui
                .ctx()
                .pointer_latest_pos()
                .or_else(|| hresp.interact_pointer_pos())
            {
                let next = (pos.x - viewport.min.x).clamp(240.0, 420.0);
                if (next - width).abs() > 0.25 {
                    self.side.width = next;
                    self.side.dirty = true;
                    ui.ctx().request_discard("sidebar-resize");
                }
            }
        }
        let border_x = panel_rect.max.x - 0.5;
        let (stroke_w, stroke_col) = if !self.any_modal_open && hresp.dragged() {
            (2.0, with_alpha(theme().link, 190))
        } else if !self.any_modal_open && hresp.hovered() {
            (2.0, theme().hover_strong)
        } else {
            (1.0, theme().hair)
        };
        // Paint divider on Background layer so it stays strictly behind modal-scrim (Order::Middle).
        ui.ctx()
            .layer_painter(egui::LayerId::new(egui::Order::Background, resize_id))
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
        let search_w = (total_w - btn_w - 6.0).max(100.0);
        let has_projects = !self.projects.is_empty();
        let target_name = project_name(Some(&self.cfg.workdir.display().to_string()));
        let tip = if has_projects {
            format!("New thread in {} (Ctrl+N)", target_name)
        } else {
            "Add a project first".to_string()
        };
        let mut focus_req = false;
        let mut new_thread_clicked = false;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
            let _ = search_bar(
                ui,
                "side-search",
                &mut self.side.find_text,
                "Search",
                search_w,
                row_h,
                &mut focus_req,
                None,
                false,
            );
            if icon_button(
                ui,
                "side-new-thread",
                Ico::SquarePen,
                btn_w,
                18.0,
                false,
                false,
                true,
                &tip,
            ) {
                new_thread_clicked = true;
            }
        });
        if new_thread_clicked {
            if has_projects {
                let p = std::fs::canonicalize(&self.cfg.workdir)
                    .unwrap_or_else(|_| self.cfg.workdir.clone())
                    .display()
                    .to_string();
                let _ = self.open_new_thread(&p);
            } else {
                self.open_add_project(AddProjectOrigin::Sidebar);
            }
        }
    }

    fn sidebar_footer(&mut self, ui: &mut egui::Ui) {
        let foot_w = ui.available_width();
        let (rect, _) = ui.allocate_exact_size(Vec2::new(foot_w, 34.0), Sense::hover());
        let resp = ui
            .interact(
                rect,
                ui.make_persistent_id("settings-footer"),
                Sense::click(),
            )
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let hovered = resp.hovered() || resp.has_focus();
        let active = self.settings.open;
        let fill = if active {
            Some(theme().sel_side)
        } else if hovered {
            Some(theme().hover_side)
        } else {
            None
        };
        if let Some(fill) = fill {
            ui.painter()
                .rect_filled(rect, CornerRadius::same(theme().r_ctrl), fill);
        }
        let cy = rect.center().y;
        let fg = if hovered || active {
            theme().ink
        } else {
            theme().muted
        };
        stroke_icon(
            ui.painter(),
            egui::pos2(rect.min.x + 18.0, cy),
            18.0,
            Ico::Gear,
            fg,
        );
        ui.painter().text(
            egui::pos2(rect.min.x + 36.0, cy),
            Align2::LEFT_CENTER,
            "Settings",
            f(T_SMALL),
            fg,
        );
        if resp.has_focus() {
            focus_ring(ui, rect, theme().r_ctrl);
        }
        if resp.clicked() {
            if self.settings.open {
                self.close_settings();
            } else {
                self.open_settings();
            }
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
