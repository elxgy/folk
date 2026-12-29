mod changes;
mod context_meter;
mod details;
mod files;
pub(crate) mod git_data;
mod goal;
mod subagents;
mod widget_render;
pub(crate) mod widget_ui;
mod widgets;

#[allow(unused_imports)]
pub(crate) use git_data::{
    fetch_git_status, read_worktree_diff, run_list_command, scan_race_candidates,
    scan_session_worktrees, spawn_terminal_in, ChangedFile, GitStatusSnapshot, RaceCandidateItem,
    WorktreeItem,
};

use crate::gui::theme::*;
use crate::gui::ui_kit;
use crate::gui::{FolkApp, RpTab};
use eframe::egui::{self, Frame, Margin, Sense, Stroke, Vec2};

pub(crate) const RP_DEFAULT_W: f32 = 384.0;
pub(crate) const RP_MIN_W: f32 = 320.0;
pub(crate) const RP_MAX_W: f32 = 600.0;
pub(crate) const RP_FLOOR_W: f32 = 260.0;
pub(crate) const MIN_CHAT_W: f32 = 380.0;

impl FolkApp {
    pub(crate) const RP_DEFAULT_W: f32 = RP_DEFAULT_W;
    pub(crate) const RP_MIN_W: f32 = RP_MIN_W;
    pub(crate) const RP_MAX_W: f32 = RP_MAX_W;
    pub(crate) const RP_FLOOR_W: f32 = RP_FLOOR_W;
    pub(crate) const MIN_CHAT_W: f32 = MIN_CHAT_W;

    pub(crate) fn rp_layout(&self, vw: f32) -> (bool, f32, f32, f32) {
        let side = if self.side.open {
            self.side.width.clamp(240.0, 420.0)
        } else {
            0.0
        };
        let avail = vw - side - Self::MIN_CHAT_W;
        let shown = self.rp.open && avail >= Self::RP_FLOOR_W;
        let hi = Self::RP_MAX_W.min(avail).max(0.0);
        let lo = Self::RP_MIN_W.min(hi);
        let want = self
            .rp.width
            .unwrap_or(Self::RP_DEFAULT_W)
            .clamp(lo, hi.max(lo));
        (shown, lo, hi, want)
    }

    pub(crate) fn toggle_workspace_panel(&mut self, vw: f32) {
        let (shown, _, _, _) = self.rp_layout(vw);
        if shown {
            self.rp.open = false;
            self.rp.dirty = true;
            return;
        }
        let side = if self.side.open {
            self.side.width.clamp(240.0, 420.0)
        } else {
            0.0
        };
        let avail = vw - side - Self::MIN_CHAT_W;
        if avail < Self::RP_FLOOR_W && self.side.open {
            self.side.open = false;
            self.side.dirty = true;
        }
        self.rp.open = true;
        self.rp.dirty = true;
    }

    pub(crate) fn right_panel(&mut self, ui: &mut egui::Ui, lo: f32, hi: f32, want: f32) {
        let viewport = ui.ctx().viewport_rect();
        let resize_id = ui.make_persistent_id("workspace-panel-resize");
        let lo_eff = lo.min(hi);
        let hi_eff = hi.max(lo_eff);
        let can_resize = hi_eff - lo_eff > 1.0;
        let mut width = want.clamp(lo_eff, hi_eff);
        let mut reset_double_clicked = false;
        if let Some(prev) = ui.read_response(resize_id) {
            if prev.double_clicked() {
                width = Self::RP_DEFAULT_W.clamp(lo_eff, hi_eff);
                self.rp.width = Some(Self::RP_DEFAULT_W);
                self.rp.dirty = true;
                reset_double_clicked = true;
            } else if can_resize && (prev.dragged() || prev.drag_stopped()) {
                if let Some(pos) = ui
                    .ctx()
                    .pointer_latest_pos()
                    .or_else(|| prev.interact_pointer_pos())
                {
                    let next = (viewport.max.x - pos.x).clamp(lo_eff, hi_eff);
                    width = next;
                    self.rp.width = Some(next.clamp(Self::RP_FLOOR_W, Self::RP_MAX_W));
                    self.rp.dirty = true;
                }
            }
        }
        let resp = egui::Panel::right("workspace-panel")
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
                ui.set_width(ui.available_width());
                self.rp_body(ui);
            });
        let panel_rect = resp.response.rect;
        self.rp.left = panel_rect.min.x;
        let grab_rect = egui::Rect::from_min_max(
            egui::pos2(panel_rect.min.x - 4.0, panel_rect.min.y),
            egui::pos2(panel_rect.min.x + 4.0, panel_rect.max.y),
        );
        let hresp = ui.interact(grab_rect, resize_id, Sense::click_and_drag());
        if hresp.hovered() || hresp.dragged() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
        }
        if hresp.double_clicked() && !reset_double_clicked {
            self.rp.width = Some(Self::RP_DEFAULT_W);
            self.rp.dirty = true;
            ui.ctx().request_discard("rp-reset");
        } else if can_resize && (hresp.dragged() || hresp.drag_stopped()) {
            if let Some(pos) = ui
                .ctx()
                .pointer_latest_pos()
                .or_else(|| hresp.interact_pointer_pos())
            {
                let next = (viewport.max.x - pos.x).clamp(lo_eff, hi_eff);
                if (next - width).abs() > 0.25 {
                    self.rp.width = Some(next.clamp(Self::RP_FLOOR_W, Self::RP_MAX_W));
                    self.rp.dirty = true;
                    ui.ctx().request_discard("rp-resize");
                }
            }
        }
        let border_x = panel_rect.min.x + 0.5;
        let (stroke_w, stroke_col) = if !self.any_modal_open && hresp.dragged() {
            (2.0, with_alpha(theme().link, 190))
        } else if !self.any_modal_open && hresp.hovered() {
            (2.0, theme().hover_strong)
        } else {
            return;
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

    fn rp_body(&mut self, ui: &mut egui::Ui) {
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        let plan = self.current_session_plan(ui.ctx());

        let changed_count = self
            .git.status
            .as_ref()
            .filter(|g| g.workdir == self.cfg.workdir)
            .map(|g| g.changed.len())
            .unwrap_or(0);
        let (wt_count, race_count) = match self.cfg.session_dir.clone() {
            Some(sd) => {
                self.request_worktrees_refresh(&sd, false);
                self.git.session_artifacts_cache
                    .as_ref()
                    .filter(|(cached_sd, _, _, _)| cached_sd == &sd)
                    .map(|(_, _, wt, rc)| (wt.len(), rc.len()))
                    .unwrap_or((0, 0))
            }
            None => (0, 0),
        };
        let changes_total = changed_count + wt_count + race_count;
        let tabs = [
            (
                "Overview",
                Ico::LayoutGrid,
                None,
                self.rp.widgets_unseen,
                RpTab::Overview,
            ),
            ("Files", Ico::Folder, None, false, RpTab::Files),
            (
                "Changes",
                Ico::FileDiff,
                Some(changes_total),
                false,
                RpTab::Changes,
            ),
        ];
        let (bar, _) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), 56.0), Sense::hover());
        let menu = egui::Rect::from_center_size(
            egui::pos2(bar.right() - 12.0, bar.center().y),
            Vec2::splat(24.0),
        );
        let tab_space = egui::Rect::from_min_max(
            egui::pos2(bar.left(), bar.center().y - 12.0),
            egui::pos2(menu.left() - 5.0, bar.center().y + 12.0),
        );
        if let Some(next_tab) = ui_kit::panel_tabs(ui, &tabs, self.rp.tab, tab_space) {
            self.set_rp_tab(next_tab);
        }
        self.rp_workspace_menu(ui, menu);
        ui.add_space(6.0);

        let body_h = ui.available_height().max(80.0);
        match self.rp.tab {
            RpTab::Overview => self.rp_overview(ui, body_h, &plan),
            RpTab::Files => self.rp_files_tab(ui, body_h),
            RpTab::Changes => self.rp_changes_tab(ui, body_h),
        }
    }

    fn rp_overview(&mut self, ui: &mut egui::Ui, height: f32, plan: &[folk::json::Value]) {
        let project = Self::canonical_project_key(&self.cfg.workdir);
        let goal = self.current_session_goal();
        let subagents = self.collect_overview_subagents();
        let mut scroll = egui::ScrollArea::vertical()
            .id_salt(("rp-overview", self.cfg.session_dir.as_deref(), &project))
            .max_height(height)
            .auto_shrink([false, false]);
        if std::mem::take(&mut self.rp.overview_scroll_to_top) {
            scroll = scroll.vertical_scroll_offset(0.0);
        }
        scroll.show(ui, |ui| {
            ui.set_width(ui.available_width());
            self.rp_context_meter(ui);
            if let Some(ref g) = goal {
                ui.add_space(10.0);
                self.rp_goal(ui, g);
            }
            if !plan.is_empty() {
                ui.add_space(10.0);
                self.rp_tasks(ui, plan);
            }
            if !subagents.is_empty() {
                ui.add_space(10.0);
                self.rp_subagents(ui, &subagents);
            }
            ui.add_space(14.0);
            self.rp_widgets(ui, &project);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::widget_render::strip_html_tags;
    use super::*;
    use folk::agent::Config;
    use folk::json::Value;
    use std::fs;

    #[test]
    fn widget_render_helpers_preserve_generics() {
        assert_eq!(strip_html_tags("<div>Vec<String></div>"), "Vec<String>");
    }

    #[test]
    fn right_panel_groups_context_tasks_and_widgets_in_the_default_view() {
        let dir = std::env::temp_dir().join(format!("folk-rp-tabs-test-{}", std::process::id()));
        let _ = fs::create_dir_all(dir.join("src"));
        let _ = fs::write(dir.join("README.md"), "# Title\n- item 1\n- [x] done\n");
        let _ = fs::write(dir.join("src/lib.rs"), "pub fn hi() {}\n");

        let mut cfg = Config::default();
        cfg.base_url = "http://127.0.0.1:1/v1".to_string();
        cfg.workdir = dir.clone();
        let session = dir.join("session");
        fs::create_dir_all(&session).unwrap();
        fs::write(
            session.join("plan.json"),
            r#"[{"goal":"Review the changes","status":"in_progress"}]"#,
        )
        .unwrap();
        let mut app = FolkApp::new(cfg);
        app.cfg.session_dir = Some(session);
        assert_eq!(app.rp.tab, RpTab::Overview);
        app.rp.open = true;
        app.server.ctx_window = 200_000;
        app.rp.ctx_tokens = 42_000;
        app.git.status = Some(GitStatusSnapshot {
            workdir: dir.clone(),
            branch: "main".to_string(),
            changed: vec![
                ChangedFile {
                    rel: "src/lib.rs".into(),
                    status: "M".into(),
                    added: 12,
                    removed: 3,
                },
                ChangedFile {
                    rel: "README.md".into(),
                    status: "A".into(),
                    added: 4,
                    removed: 0,
                },
            ],
        });
        let canon = FolkApp::canonical_project_key(&dir);
        app.rp.custom = vec![
            Value::obj(vec![
                ("id".into(), Value::str("readme")),
                ("name".into(), Value::str("README")),
                ("kind".into(), Value::str("text")),
                ("file".into(), Value::str("README.md")),
                ("project".into(), Value::str(canon)),
            ]),
            Value::obj(vec![
                ("id".into(), Value::str("src-tree")),
                ("name".into(), Value::str("Source")),
                ("kind".into(), Value::str("filetree")),
                ("root".into(), Value::str("src")),
                ("project".into(), Value::str("")),
            ]),
        ];

        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1440.0, 900.0));
        for tab in [RpTab::Overview, RpTab::Files, RpTab::Changes] {
            app.set_rp_tab(tab);
            let mut raw = egui::RawInput::default();
            raw.screen_rect = Some(screen);
            let mut out = ctx.run_ui(raw, |ui| {
                let (shown, lo, hi, want) = app.rp_layout(1440.0);
                assert!(shown);
                app.right_panel(ui, lo, hi, want);
                egui::CentralPanel::default().show(ui, |_| {});
            });
            out.textures_delta.clear();
            for label in ["Context", "System & prompt", "Tasks", "Widgets"] {
                let visible = out.shapes.iter().any(|shape| {
                    matches!(&shape.shape, egui::Shape::Text(text) if text.galley.text() == label)
                });
                assert_eq!(
                    visible,
                    tab == RpTab::Overview,
                    "{label} in panel tab {tab:?}"
                );
            }
        }

        // The empty tab leaves templates in the widget editor.
        app.rp.custom.clear();
        app.set_rp_tab(RpTab::Overview);
        let mut raw = egui::RawInput::default();
        raw.screen_rect = Some(screen);
        let mut out = ctx.run_ui(raw, |ui| {
            app.right_panel(ui, 320.0, 600.0, 384.0);
            egui::CentralPanel::default().show(ui, |_| {});
        });
        assert!(out.shapes.iter().any(|shape| {
            matches!(&shape.shape, egui::Shape::Text(text) if text.galley.text() == "Ask Folk for a widget or choose a template.")
        }));
        out.textures_delta.clear();

        let _ = fs::remove_dir_all(&dir);
    }
}
