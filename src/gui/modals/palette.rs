// Command palette (Ctrl+K) modal.
use crate::gui::persistence::project_name;
use crate::gui::theme::*;
use crate::gui::ui_kit::{
    focus_ring, icon_button_at, modal_shadow, paint_top_sheen, sync_area_size_discard,
};
use crate::gui::{AddProjectOrigin, FolkApp, PaletteAction, RpTab};
use eframe::egui::{
    self, Align, Align2, CornerRadius, Frame, Layout, Margin, RichText, Sense, Vec2,
};
use std::fs;
use std::path::PathBuf;

impl FolkApp {
    fn build_palette_items(&mut self) -> Vec<(String, String, Ico, PaletteAction)> {
        let wd_pal = self.cfg.workdir.clone();
        let (lm, _) = self.effective_loop_mode_for(&wd_pal);
        let wd_key = Self::canonical_project_key(&self.cfg.workdir);
        let find_lbl = if self.open_file.is_some() {
            "Find in file"
        } else {
            "Find in thread"
        };
        let app_lbl = match self.theme_ui.appearance {
            Appearance::Dark => "Switch to Light mode",
            Appearance::Light => "Switch to Dark mode",
        };
        let mut items: Vec<(String, String, Ico, PaletteAction)> = vec![
            ("New thread".into(), "Ctrl+N".into(), Ico::SquarePen, PaletteAction::NewThread),
            ("Toggle sidebar".into(), "Ctrl+B".into(), Ico::Sidebar, PaletteAction::ToggleSidebar),
            ("Toggle right panel".into(), "Ctrl+Shift+B".into(), Ico::Panel, PaletteAction::ToggleRightPanel),
            ("Toggle Changes view".into(), "Git diff".into(), Ico::GitBranch, PaletteAction::ToggleChangesView),
            (find_lbl.into(), "Ctrl+F".into(), Ico::Search, PaletteAction::FindInThread),
            ("Branch thread".into(), "/branch".into(), Ico::GitFork, PaletteAction::BranchThread),
            ("Stash / view stashed drafts".into(), "/stash".into(), Ico::Bookmark, PaletteAction::ToggleStash),
            ("Compact context".into(), "/compact".into(), Ico::Refresh, PaletteAction::CompactContext),
            ("Start autonomous goal…".into(), "/goal".into(), Ico::CircleDot, PaletteAction::OpenGoal),
            ("Plan with Oracle…".into(), "/oracle-plan".into(), Ico::ArrowUpRight, PaletteAction::PlanWithOracle),
            ("Save checkpoint".into(), "/checkpoint".into(), Ico::Check, PaletteAction::Checkpoint),
            ("Attach file or image…".into(), "PDF / PNG / text".into(), Ico::Plus, PaletteAction::AttachFile),
            (
                format!("Cycle multi-pass mode (now: {})", lm.label()),
                "/passes".into(),
                Ico::Refresh,
                PaletteAction::CycleLoopMode,
            ),
            (
                format!("Project settings ({})", project_name(Some(&wd_key))),
                "folk.json".into(),
                Ico::Folder,
                PaletteAction::OpenProjectSettings(wd_key),
            ),
            ("Add project…".into(), "".into(), Ico::FolderPlus, PaletteAction::AddProject),
            (
                "Build or edit widget with agent…".into(),
                "/widget".into(),
                Ico::Plus,
                PaletteAction::WidgetWithAgent,
            ),
            (
                "New widget manually…".into(),
                "".into(),
                Ico::Plus,
                PaletteAction::NewWidget,
            ),
            ("Settings: Model & server".into(), "".into(), Ico::Server, PaletteAction::OpenSettings(0)),
            ("Settings: Projects".into(), "".into(), Ico::Folder, PaletteAction::OpenSettings(1)),
            ("Settings: Appearance".into(), "".into(), Ico::Sliders, PaletteAction::OpenSettings(2)),
            ("Settings: Keyboard".into(), "".into(), Ico::Keyboard, PaletteAction::OpenSettings(3)),
            ("Settings: About".into(), "".into(), Ico::Info, PaletteAction::OpenSettings(4)),
            (app_lbl.into(), "Appearance".into(), Ico::Sliders, PaletteAction::ToggleAppearance),
        ];
        for ti in &self.theme_ui.themes {
            let label = format!("Theme: {}", ti.display_name(self.theme_ui.appearance));
            let sub = if ti.id == self.theme_ui.theme_id {
                "Active".to_string()
            } else if ti.is_custom {
                "Custom".to_string()
            } else {
                ti.subtitle.clone()
            };
            items.push((
                label,
                sub,
                Ico::Sliders,
                PaletteAction::SelectTheme(ti.id.clone()),
            ));
        }
        for p in &self.projects {
            items.push((
                format!("Switch project: {}", project_name(Some(p))),
                p.clone(),
                Ico::Folder,
                PaletteAction::SwitchProject(p.clone()),
            ));
        }
        let recent_sessions: Vec<(PathBuf, String, String)> =
            self.sessions.iter().take(30).cloned().collect();
        for (dir, label, meta) in recent_sessions {
            let cwd = self.cached_session_cwd(&dir);
            items.push((
                label,
                format!("{} · {}", project_name(cwd.as_deref()), meta),
                Ico::FileText,
                PaletteAction::OpenSession(dir),
            ));
        }
        items
    }

    pub(crate) fn palette_window(&mut self, ctx: &egui::Context) {
        if !self.palette.open {
            return;
        }
        let q = self.palette.query.trim().to_lowercase();
        let items = self.build_palette_items();
        let filtered: Vec<_> = if q.is_empty() {
            items.into_iter().take(18).collect()
        } else {
            items
                .into_iter()
                .filter(|(label, sub, _, _)| {
                    let hay = format!("{} {}", label, sub).to_lowercase();
                    q.split_whitespace().all(|t| hay.contains(t))
                })
                .take(18)
                .collect()
        };
        let sel = if filtered.is_empty() {
            0
        } else {
            self.palette.sel.min(filtered.len() - 1)
        };
        let mut chosen: Option<PaletteAction> = None;
        let screen = ctx.viewport_rect();
        let w = 560.0f32.min((screen.width() - 24.0).max(260.0));
        let top_y = (screen.height() * 0.10).clamp(20.0, 96.0);
        let max_list_h = (screen.height() - top_y - 106.0).clamp(110.0, 336.0);
        let area_id = egui::Id::unique("command-palette");
        let area = egui::Area::new(area_id)
            .order(egui::Order::Foreground)
            .constrain_to(screen)
            .anchor(Align2::CENTER_TOP, Vec2::new(0.0, top_y))
            .fade_in(false)
            .show(ctx, |ui| {
                let fr = Frame::new()
                    .fill(theme().raised)
                    .corner_radius(CornerRadius::same(theme().r_modal))
                    .inner_margin(Margin::same(10))
                    .shadow(modal_shadow(theme()))
                    .show(ui, |ui| {
                        let inner_w = (w - 20.0).max(200.0);
                        ui.set_width(inner_w);
                        let pid = ui.make_persistent_id("palette-input");
                        let focused = ui.memory(|m| m.has_focus(pid));

                        // Consume Up/Down/Enter BEFORE TextEdit so Enter never flickers input focus.
                        let (up, down, enter) = ui.input_mut(|i| {
                            if !filtered.is_empty() {
                                (
                                    i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp),
                                    i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown),
                                    i.consume_key(egui::Modifiers::NONE, egui::Key::Enter),
                                )
                            } else {
                                (false, false, false)
                            }
                        });
                        let mut moved = false;
                        if !filtered.is_empty() {
                            if up {
                                self.palette.sel = if sel == 0 {
                                    filtered.len() - 1
                                } else {
                                    sel - 1
                                };
                                moved = true;
                            }
                            if down {
                                self.palette.sel = (sel + 1) % filtered.len();
                                moved = true;
                            }
                            if enter {
                                chosen = Some(filtered[sel].3.clone());
                            }
                        }

                        let (srect, _) =
                            ui.allocate_exact_size(Vec2::new(inner_w, 44.0), Sense::hover());
                        ui.painter().rect_filled(
                            egui::Rect::from_min_max(
                                egui::pos2(srect.min.x + 4.0, srect.max.y - 1.0),
                                egui::pos2(srect.max.x - 4.0, srect.max.y),
                            ),
                            CornerRadius::ZERO,
                            theme().hair,
                        );
                        let icon_rect = egui::Rect::from_min_size(
                            srect.min,
                            Vec2::new(36.0, srect.height()),
                        );
                        let icon_resp = ui.interact(
                            icon_rect,
                            ui.make_persistent_id("palette-search-icon"),
                            Sense::click(),
                        );
                        stroke_icon(
                            ui.painter(),
                            egui::pos2(srect.min.x + 18.0, srect.center().y),
                            18.0,
                            Ico::Search,
                            if focused || self.palette.focus {
                                theme().soft
                            } else {
                                theme().muted
                            },
                        );
                        if icon_resp.clicked() {
                            ui.memory_mut(|m| m.request_focus(pid));
                        }
                        let right_pad = if self.palette.query.is_empty() {
                            8.0
                        } else {
                            36.0
                        };
                        let te_rect = egui::Rect::from_min_max(
                            egui::pos2(srect.min.x + 38.0, srect.min.y),
                            egui::pos2(srect.max.x - right_pad, srect.max.y),
                        );
                        let mut te_ui = ui.new_child(
                            egui::UiBuilder::new()
                                .max_rect(te_rect)
                                .layout(Layout::left_to_right(Align::Center)),
                        );
                        let resp = te_ui.add(
                            egui::TextEdit::singleline(&mut self.palette.query)
                                .id(pid)
                                .hint_text(
                                    RichText::new("Type a command, project, or thread…")
                                        .font(f(T_UI))
                                        .color(theme().muted),
                                )
                                .font(f(T_UI))
                                .text_color(theme().ink)
                                .align(Align2::LEFT_CENTER)
                                .min_size(Vec2::new(te_rect.width(), srect.height()))
                                .desired_width(te_rect.width())
                                .frame(Frame::NONE),
                        );
                        if self.palette.focus {
                            resp.request_focus();
                            self.palette.focus = false;
                        }
                        if resp.changed() {
                            self.palette.sel = 0;
                        }
                        if !self.palette.query.is_empty() {
                            let cr = egui::Rect::from_center_size(
                                egui::pos2(srect.max.x - 18.0, srect.center().y),
                                Vec2::splat(26.0),
                            );
                            if icon_button_at(
                                ui,
                                cr,
                                "palette-clear",
                                Ico::X,
                                15.0,
                                false,
                                false,
                                true,
                                "Clear",
                            ) {
                                self.palette.query.clear();
                                self.palette.sel = 0;
                                resp.request_focus();
                            }
                        }
                        ui.add_space(6.0);
                        let next_sel = if filtered.is_empty() {
                            0
                        } else {
                            self.palette.sel.min(filtered.len() - 1)
                        };
                        if filtered.is_empty() {
                            ui.add_space(12.0);
                            ui.vertical_centered(|ui| {
                                ui.label(
                                    RichText::new("No matching commands")
                                        .font(f(T_SMALL))
                                        .color(theme().muted),
                                );
                            });
                            ui.add_space(12.0);
                        } else {
                            let pointer_moved =
                                ui.input(|i| i.pointer.delta().length_sq() > 0.25);
                            let rows_h = filtered.len() as f32 * 40.0
                                + filtered.len().saturating_sub(1) as f32 * 2.0;
                            let need_scroll = rows_h > max_list_h;
                            let mut draw_rows = |ui: &mut egui::Ui, rw: f32| {
                                ui.spacing_mut().item_spacing = Vec2::new(0.0, 2.0);
                                for (i, (label, sub, icon, action)) in filtered.iter().enumerate() {
                                    let (r, _) =
                                        ui.allocate_exact_size(Vec2::new(rw, 40.0), Sense::hover());
                                    let iresp = ui
                                        .interact(
                                            r,
                                            ui.make_persistent_id(("pal-row", i)),
                                            Sense::click(),
                                        )
                                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                                    if iresp.hovered() && pointer_moved {
                                        self.palette.sel = i;
                                    }
                                    if need_scroll && moved && i == next_sel {
                                        ui.scroll_to_rect(r, None);
                                    }
                                    let cur_sel = i == self.palette.sel.min(filtered.len() - 1);
                                    let hov = iresp.hovered() || iresp.has_focus();
                                    let active = cur_sel || hov;
                                    if active {
                                        ui.painter().rect_filled(
                                            r,
                                            CornerRadius::same(theme().r_ctrl),
                                            if cur_sel {
                                                theme().sel_side
                                            } else {
                                                theme().hover_side
                                            },
                                        );
                                    }
                                    stroke_icon(
                                        ui.painter(),
                                        egui::pos2(r.min.x + 18.0, r.center().y),
                                        18.0,
                                        *icon,
                                        if active { theme().ink } else { theme().muted },
                                    );
                                    let sub_w = if sub.is_empty() {
                                        0.0
                                    } else {
                                        measure_text_w(ui, sub, f(T_CAPTION)).min(180.0)
                                            + 16.0
                                    };
                                    ui.painter().text(
                                        egui::pos2(r.min.x + 38.0, r.center().y),
                                        Align2::LEFT_CENTER,
                                        ellipsize(
                                            ui.ctx(),
                                            label,
                                            f(T_SMALL),
                                            (r.width() - 50.0 - sub_w).max(60.0),
                                        ),
                                        f(T_SMALL),
                                        if active { theme().ink } else { theme().soft },
                                    );
                                    if !sub.is_empty() {
                                        ui.painter().text(
                                            egui::pos2(r.max.x - 10.0, r.center().y),
                                            Align2::RIGHT_CENTER,
                                            ellipsize(ui.ctx(), sub, f(T_CAPTION), 180.0),
                                            f(T_CAPTION),
                                            theme().muted,
                                        );
                                    }
                                    if iresp.has_focus() {
                                        focus_ring(ui, r, theme().r_ctrl);
                                    }
                                    if iresp.clicked() {
                                        chosen = Some(action.clone());
                                    }
                                }
                            };
                            if need_scroll {
                                egui::ScrollArea::vertical()
                                    .id_salt("palette-scroll")
                                    .auto_shrink([false, false])
                                    .min_scrolled_height(max_list_h)
                                    .max_height(max_list_h)
                                    .scroll_bar_visibility(
                                        egui::containers::scroll_area::ScrollBarVisibility::VisibleWhenNeeded,
                                    )
                                    .show(ui, |ui| draw_rows(ui, (inner_w - 10.0).max(160.0)));
                            } else {
                                draw_rows(ui, inner_w);
                            }
                        }
                    });
                paint_top_sheen(ui.painter(), fr.response.rect, theme().r_modal);
            });
        sync_area_size_discard(ctx, area_id, area.response.rect, "command-palette");
        if let Some(action) = chosen {
            self.palette.open = false;
            self.execute_palette_action(ctx, action);
        }
    }

    fn execute_palette_action(&mut self, ctx: &egui::Context, action: PaletteAction) {
        match action {
            PaletteAction::NewThread => {
                let p = fs::canonicalize(&self.cfg.workdir)
                    .unwrap_or_else(|_| self.cfg.workdir.clone())
                    .display()
                    .to_string();
                let _ = self.open_new_thread(&p);
            }
            PaletteAction::ToggleSidebar => {
                self.side.open = !self.side.open;
                self.side.dirty = true;
            }
            PaletteAction::ToggleRightPanel => {
                let vw = ctx.viewport_rect().width();
                self.toggle_workspace_panel(vw);
            }
            PaletteAction::ToggleChangesView => {
                let vw = ctx.viewport_rect().width();
                let next = if self.rp.tab == RpTab::Changes && self.rp_layout(vw).0 {
                    RpTab::Overview
                } else {
                    RpTab::Changes
                };
                self.set_rp_tab(next);
                self.show_workspace_panel(vw);
            }
            PaletteAction::FindInThread => {
                if self.open_file.is_some() {
                    if let Some(fv) = self.open_file.as_mut() {
                        fv.search_open = true;
                        fv.search_focus = true;
                    }
                } else {
                    self.thread_find.open = true;
                    self.thread_find.focus = true;
                }
            }
            PaletteAction::BranchThread => {
                self.run_slash_command("/branch");
            }
            PaletteAction::ToggleStash => {
                self.run_slash_command("/stash");
            }
            PaletteAction::CompactContext => {
                self.run_slash_command("/compact");
            }
            PaletteAction::OpenGoal => {
                self.open_goal_modal(None);
            }
            PaletteAction::PlanWithOracle => {
                self.composer.input = "/oracle-plan ".to_string();
                self.composer.cursor_end = true;
                self.sync_active_draft_text();
                self.composer.want_focus = true;
            }
            PaletteAction::Checkpoint => {
                self.run_slash_command("/checkpoint");
            }
            PaletteAction::OpenSettings(tab) => {
                self.open_settings();
                self.settings.tab = tab;
            }
            PaletteAction::OpenProjectSettings(proj) => {
                self.open_project_settings(&proj);
            }
            PaletteAction::ToggleAppearance => {
                let id = self.theme_ui.theme_id.clone();
                let next = self.theme_ui.appearance.toggle();
                self.apply_theme(ctx, &id, next, true);
            }
            PaletteAction::SelectTheme(id) => {
                let app = self.theme_ui.appearance;
                self.apply_theme(ctx, &id, app, true);
            }
            PaletteAction::AttachFile => self.open_attach_picker(),
            PaletteAction::CycleLoopMode => {
                let wd_pal = self.cfg.workdir.clone();
                let (cur, _) = self.effective_loop_mode_for(&wd_pal);
                let next = cur.next();
                self.set_active_loop_mode(next);
                self.toast(&format!("Multi-pass: {}", next.label()), false);
            }
            PaletteAction::AddProject => self.open_add_project(AddProjectOrigin::Sidebar),
            PaletteAction::WidgetWithAgent => self.open_widget_agent_request(None),
            PaletteAction::NewWidget => self.open_new_widget_modal(),
            PaletteAction::OpenSession(dir) => self.open_session(&dir),
            PaletteAction::SwitchProject(p) => {
                let _ = self.open_new_thread(&p);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use folk::agent::Config;

    #[test]
    fn palette_toggle_changes_returns_to_overview() {
        let mut cfg = Config::default();
        cfg.base_url = "http://127.0.0.1:1/v1".to_string();
        cfg.workdir = std::env::temp_dir().join("folk-pal-toggle-test");
        let mut app = FolkApp::new(cfg);
        let ctx = egui::Context::default();
        let mut output = ctx.run_ui(egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1440.0, 900.0))),
            ..Default::default()
        }, |ui| {
            assert_eq!(app.rp.tab, RpTab::Overview);
            app.execute_palette_action(ui.ctx(), PaletteAction::ToggleChangesView);
            assert_eq!(app.rp.tab, RpTab::Changes);
            app.execute_palette_action(ui.ctx(), PaletteAction::ToggleChangesView);
            assert_eq!(app.rp.tab, RpTab::Overview);
        });
        output.textures_delta.clear();
    }
}
