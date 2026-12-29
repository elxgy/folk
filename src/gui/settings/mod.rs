// Settings modal shell: navigation sidebar, searchable settings index, breadcrumb header, and jump-highlight row helper.
mod appearance;
mod info;
mod model_server;
mod oracle_picker;
mod oracle_section;
mod project_detail;
mod projects;

use crate::gui::persistence::project_name;
use crate::gui::theme::*;
use crate::gui::ui_kit;
use crate::gui::FolkApp;
use eframe::egui::{
    self, Align, Align2, CornerRadius, Frame, Layout, Margin, RichText, Sense, Stroke, Vec2,
};

impl FolkApp {
    pub(crate) fn settings_pages() -> [(&'static str, &'static str, Ico); 5] {
        [
            ("Model & server", "Agent", Ico::Server),
            ("Projects", "Code", Ico::Folder),
            ("Appearance", "Interface", Ico::Sliders),
            ("Keyboard", "More", Ico::Keyboard),
            ("About", "More", Ico::Info),
        ]
    }

    pub(crate) fn settings_index() -> Vec<(u8, &'static str, &'static str, &'static str)> {
        vec![
            (0, "Server", "Base URL", "server endpoint url local model http connection"),
            (0, "Server", "Model", "model id loaded detect picker"),
            (0, "Server", "API key", "api key bearer token auth authorization"),
            (0, "Server", "Reasoning effort", "reasoning effort thinking qwen effort"),
            (0, "Server", "Presets", "preset qwen muse local server pi import save remove"),
            (0, "Server", "Connection", "connection status reachable unreachable server detect probe"),
            (0, "Generation", "Max tokens", "max tokens output length generation"),
            (0, "Generation", "Max turns", "max turns loop limit generation"),
            (0, "Generation", "Temperature", "temperature sampling generation"),
            (0, "Context", "Auto-compact", "auto compact compaction summary context"),
            (0, "Context", "Compact threshold", "compact threshold trigger tokens context"),
            (0, "Multi-pass", "Pass mode", "multi pass loop mode single off auto critique deep parallel race background"),
            (0, "Multi-pass", "Max passes", "multi pass loop max passes 2 3 4 background iterations"),
            (0, "Oracle", "Oracle mode", "oracle opencode bigger model advisor confirm auto off"),
            (0, "Oracle", "OpenCode", "oracle opencode cli status version detect refresh probe"),
            (0, "Oracle", "Oracle model", "oracle model opencode provider variant picker"),
            (0, "Oracle", "Oracle reasoning", "oracle reasoning variant effort low medium high max xhigh"),
            (0, "Oracle", "Read-only agent", "oracle opencode agent plan readonly"),
            (0, "Oracle", "Max calls / run", "oracle budget limit max calls"),
            (0, "Web research", "Search provider", "web search fetch research searxng brave tavily exa github stackoverflow wikipedia"),
            (0, "Web research", "SearXNG URL", "web search searxng endpoint url localhost"),
            (0, "Web research", "Search API key", "web search brave tavily exa api key"),
            (1, "Default project", "Project folder", "default project workspace folder path workdir root"),
            (1, "Default project", "Actions", "open folder copy path file manager"),
            (1, "Your projects", "Add project", "add project folder new local path"),
            (1, "Your projects", "Projects", "projects list default new thread remove switch configure"),
            (1, "Defaults", "Static check", "project static check verify command auto custom off clippy typecheck vet"),
            (1, "Defaults", "Pass mode", "project multi pass loop mode override inherit single off auto critique deep parallel race"),
            (1, "Defaults", "Reasoning effort", "project reasoning effort override inherit default low high"),
            (1, "Project files", "AGENTS.md", "agents md project instructions conventions prompt"),
            (1, "Project files", "folk.json", "folk json project config verify_cmd loop_mode reasoning_effort"),
            (2, "Theme", "Appearance", "appearance dark light mode theme"),
            (2, "Theme", "Color theme", "theme storm slate cloudbreak elbe nocturne dresden lantern obsidian paper custom json"),
            (2, "Theme", "Custom themes", "custom theme json folder reload ~/.folk/themes"),
            (2, "Interface", "UI scale", "appearance interface scale zoom font size ui size"),
            (2, "Interface", "Chat width", "chat lane width column 760 880 1000"),
            (2, "Interface", "Density", "density comfortable compact spacing"),
            (3, "Keyboard", "Send message / Steer while running", "keyboard shortcut enter send steer composer"),
            (3, "Keyboard", "Queue follow-up while running", "keyboard shortcut ctrl enter queue follow up"),
            (3, "Keyboard", "New line", "keyboard shortcut shift enter newline"),
            (3, "Keyboard", "Paste image from clipboard", "keyboard shortcut ctrl v paste image screenshot"),
            (3, "Keyboard", "Command palette", "keyboard shortcut ctrl k palette commands"),
            (3, "Keyboard", "Open settings", "keyboard shortcut ctrl comma settings preferences"),
            (3, "Keyboard", "Find in thread / file", "keyboard shortcut ctrl f find search thread file viewer"),
            (3, "Keyboard", "New thread", "keyboard shortcut ctrl n new thread conversation"),
            (3, "Keyboard", "Toggle sidebar", "keyboard shortcut ctrl b sidebar"),
            (3, "Keyboard", "Toggle right panel", "keyboard shortcut ctrl shift b workspace panel files changes widgets"),
            (3, "Keyboard", "Zoom UI (in / out / reset)", "keyboard shortcut ctrl plus minus 0 zoom scale"),
            (3, "Keyboard", "Stop generation / Close", "keyboard shortcut esc escape stop cancel close"),
            (4, "About", "Version", "about version app folk"),
            (4, "About", "Active model", "about model context window server"),
            (4, "Data", "Settings", "data settings file location path"),
            (4, "Data", "Sessions", "data sessions folder transcripts path"),
            (4, "Data", "Widgets", "data widgets file custom path"),
            (4, "Data", "Themes", "data themes folder custom json path"),
        ]
    }

    fn settings_jump_check(ui: &mut egui::Ui, title: &str) -> (f32, bool) {
        let hit = ui.data(|d| {
            d.get_temp::<(String, f64, bool)>(egui::Id::unique("settings-jump"))
                .and_then(|(t, elapsed, need_scroll)| {
                    if t == title {
                        Some((elapsed, need_scroll))
                    } else {
                        None
                    }
                })
        });
        match hit {
            Some((elapsed, need_scroll)) => (
                ((1.0 - elapsed / 1.6).clamp(0.0, 1.0)) as f32,
                need_scroll,
            ),
            None => (0.0, false),
        }
    }

    fn mark_settings_jump_scrolled(ui: &mut egui::Ui, rect: egui::Rect) {
        ui.scroll_to_rect(rect, Some(Align::Center));
        ui.data_mut(|d| {
            d.insert_temp(egui::Id::unique("settings-jump-scrolled"), true);
        });
    }

    fn s_row<R>(
        ui: &mut egui::Ui,
        title: &str,
        desc: &str,
        control_w: f32,
        control: impl FnOnce(&mut egui::Ui) -> R,
    ) -> R {
        let w = ui.available_width();
        let (jump_alpha, need_scroll) = Self::settings_jump_check(ui, title);
        let has_desc = !desc.is_empty();
        let ctrl_w = control_w.min((w - 120.0).max(110.0));
        let label_w = (w - ctrl_w - 16.0).max(80.0);
        // Reserve a paint slot strictly BEHIND the row content so jump highlight never washes over text.
        let bg_slot = ui.painter().add(egui::Shape::Noop);
        let inner = Frame::new()
            .inner_margin(Margin::symmetric(0, 12))
            .show(ui, |ui| {
                ui.set_width(w);
                if w < 380.0 {
                    // Narrow viewport: stack label above control so neither gets crushed.
                    ui.vertical(|ui| {
                        ui.set_width(w);
                        ui.spacing_mut().item_spacing = Vec2::new(0.0, 2.0);
                        ui.add(
                            egui::Label::new(
                                RichText::new(title).font(fm(T_UI)).color(theme().ink),
                            )
                            .wrap(),
                        );
                        if has_desc {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(desc).font(f(T_MICRO)).color(theme().muted),
                                )
                                .wrap(),
                            );
                        }
                        ui.add_space(6.0);
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                            ui.set_min_height(32.0);
                            control(ui)
                        })
                        .inner
                    })
                    .inner
                } else {
                    ui.horizontal(|ui| {
                        ui.set_width(w);
                        if has_desc {
                            ui.allocate_ui_with_layout(
                                Vec2::new(label_w, 0.0),
                                Layout::top_down(Align::LEFT),
                                |ui| {
                                    ui.set_min_height(38.0);
                                    ui.spacing_mut().item_spacing = Vec2::new(0.0, 2.0);
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(title).font(fm(T_UI)).color(theme().ink),
                                        )
                                        .wrap(),
                                    );
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(desc)
                                                .font(f(T_MICRO))
                                                .color(theme().muted),
                                        )
                                        .wrap(),
                                    );
                                },
                            );
                        } else {
                            ui.allocate_ui_with_layout(
                                Vec2::new(label_w, 34.0),
                                Layout::left_to_right(Align::Center),
                                |ui| {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(title).font(fm(T_UI)).color(theme().ink),
                                        )
                                        .wrap(),
                                    );
                                },
                            );
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.set_min_height(if has_desc { 38.0 } else { 34.0 });
                            control(ui)
                        })
                        .inner
                    })
                    .inner
                }
            });
        if jump_alpha > 0.01 {
            let hl_rect = inner.response.rect.expand2(Vec2::new(10.0, -2.0));
            ui.painter().set(
                bg_slot,
                egui::Shape::rect_filled(
                    hl_rect,
                    CornerRadius::same(theme().r_ctrl),
                    with_alpha(theme().link, (jump_alpha * 34.0) as u8),
                ),
            );
            if need_scroll {
                Self::mark_settings_jump_scrolled(ui, inner.response.rect);
            }
        }
        inner.inner
    }

    pub(crate) fn settings_modal(&mut self, ctx: &egui::Context) {
        if !self.settings.open {
            return;
        }
        let screen = ctx.viewport_rect();
        let mw = (screen.width() - 32.0).max(320.0).min(1180.0);
        let mh = (screen.height() - 32.0).max(280.0).min(820.0);
        let inner_w = mw.max(300.0);
        let inner_h = mh.max(260.0);
        let narrow = inner_w < 720.0;
        let nav_w = if narrow { 64.0 } else { 248.0 };
        let nav_r = theme().r_modal;
        let area_id = egui::Id::unique("settings-modal");
        let area = egui::Area::new(area_id)
            .order(egui::Order::Foreground)
            .constrain_to(screen)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .fade_in(false)
            .show(ctx, |ui| {
                let fr = Frame::new()
                    .fill(theme().bg)
                    .corner_radius(CornerRadius::same(theme().r_modal))
                    .inner_margin(Margin::ZERO)
                    .shadow(ui_kit::modal_shadow(theme()))
                    .show(ui, |ui| {
                        ui.set_min_size(Vec2::new(inner_w, inner_h));
                        ui.set_max_size(Vec2::new(inner_w, inner_h));
                        ui.spacing_mut().item_spacing = Vec2::ZERO;
                        ui.horizontal(|ui| {
                            Frame::new()
                                .fill(theme().side)
                                .corner_radius(CornerRadius {
                                    nw: nav_r,
                                    sw: nav_r,
                                    ne: 0,
                                    se: 0,
                                })
                                .inner_margin(Margin::symmetric(if narrow { 8 } else { 14 }, 16))
                                .show(ui, |ui| {
                                    ui.vertical(|ui| {
                                        ui.set_width(nav_w - if narrow { 16.0 } else { 28.0 });
                                        ui.set_height(inner_h - 32.0);
                                        self.settings_nav(ui, narrow);
                                    });
                                });
                            let (div, _) =
                                ui.allocate_exact_size(Vec2::new(1.0, inner_h), Sense::hover());
                            ui.painter().rect_filled(div, CornerRadius::ZERO, theme().hair);
                            ui.vertical(|ui| {
                                ui.set_width((inner_w - nav_w - 1.0).max(200.0));
                                ui.set_height(inner_h);
                                self.settings_content(ui);
                            });
                        });
                    });
                ui_kit::paint_top_sheen(ui.painter(), fr.response.rect, theme().r_modal);
            });
        ui_kit::sync_area_size_discard(ctx, area_id, area.response.rect, "settings-modal");
    }

    fn settings_nav(&mut self, ui: &mut egui::Ui, narrow: bool) {
        let w = ui.available_width();
        if narrow {
            self.settings.focus_search = false;
        } else {
            if !self.add_project.open
                && !self.oracle.picker_open
                && !ui.ctx().text_edit_focused()
                && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Slash))
            {
                self.settings.focus_search = true;
            }
            let _ = ui_kit::search_bar(
                ui,
                "settings-search",
                &mut self.settings.search,
                "Search settings",
                w,
                40.0,
                &mut self.settings.focus_search,
                Some("/"),
                false,
            );
            ui.add_space(10.0);
        }
        let query = self.settings.search.trim().to_lowercase();
        if !query.is_empty() && !narrow {
            let pages = Self::settings_pages();
            let results: Vec<(u8, &'static str, &'static str)> = Self::settings_index()
                .into_iter()
                .filter(|(page, section, title, keys)| {
                    let hay =
                        format!("{} {} {} {}", pages[*page as usize].0, section, title, keys)
                            .to_lowercase();
                    query.split_whitespace().all(|term| hay.contains(term))
                })
                .map(|(page, section, title, _)| (page, section, title))
                .collect();
            if results.is_empty() {
                ui.add_space(24.0);
                ui.vertical_centered(|ui| {
                    ui.label(
                        RichText::new("No settings found")
                            .font(f(T_SMALL))
                            .color(theme().muted),
                    );
                });
                return;
            }
            let max_h = ui.available_height().max(80.0);
            egui::ScrollArea::vertical()
                .id_salt("settings-search-scroll")
                .max_height(max_h)
                .scroll_bar_visibility(
                    egui::containers::scroll_area::ScrollBarVisibility::VisibleWhenNeeded,
                )
                .show(ui, |ui| {
                    for (page, section, title) in results {
                        let (rect, _) =
                            ui.allocate_exact_size(Vec2::new(w, 60.0), Sense::hover());
                        let resp = ui
                            .interact(
                                rect,
                                ui.make_persistent_id(("set-sr", page, title)),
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
                        ui.painter().text(
                            egui::pos2(rect.min.x + 12.0, rect.min.y + 20.0),
                            Align2::LEFT_CENTER,
                            ellipsize(ui.ctx(), title, fm(T_UI), (w - 24.0).max(40.0)),
                            fm(T_UI),
                            if hovered { theme().ink } else { theme().soft },
                        );
                        ui.painter().text(
                            egui::pos2(rect.min.x + 12.0, rect.min.y + 42.0),
                            Align2::LEFT_CENTER,
                            ellipsize(
                                ui.ctx(),
                                &format!("{} / {}", pages[page as usize].0, section),
                                f(T_MICRO),
                                (w - 20.0).max(40.0),
                            ),
                            f(T_MICRO),
                            theme().muted,
                        );
                        if resp.has_focus() {
                            ui_kit::focus_ring(ui, rect, theme().r_ctrl);
                        }
                        if resp.clicked() {
                            self.commit_settings_fields();
                            self.settings.tab = page;
                            self.settings.search.clear();
                            if matches!(
                                title,
                                "API key"
                                    | "Max tokens"
                                    | "Max turns"
                                    | "Temperature"
                                    | "Auto-compact"
                                    | "Compact threshold"
                            ) {
                                self.settings.advanced_open.insert("server-adv".to_string());
                            }
                            if matches!(
                                title,
                                "OpenCode"
                                    | "Oracle model"
                                    | "Oracle reasoning"
                                    | "Read-only agent"
                                    | "Max calls / run"
                            ) {
                                self.settings.oracle_revealed = true;
                            }
                            if page == 1
                                && matches!(
                                    title,
                                    "Static check"
                                        | "Pass mode"
                                        | "Reasoning effort"
                                        | "AGENTS.md"
                                        | "folk.json"
                                )
                                && self.settings.project.is_none()
                            {
                                let active_key = Self::canonical_project_key(&self.cfg.workdir);
                                self.select_settings_project(Some(active_key));
                            } else if page == 1
                                && matches!(
                                    title,
                                    "Projects" | "Add project" | "Project folder" | "Actions"
                                )
                                && self.settings.project.is_some()
                            {
                                self.select_settings_project(None);
                            }
                            self.settings.jump =
                                Some((title.to_string(), std::time::Instant::now()));
                            self.settings.jump_need_scroll = true;
                            self.settings.reset_scroll = true;
                        }
                    }
                });
            return;
        }
        let pages = Self::settings_pages();
        let mut last_group = "";
        for (i, (label, group, icon)) in pages.iter().enumerate() {
            if *group != last_group {
                if !last_group.is_empty() {
                    ui.add_space(16.0);
                }
                last_group = group;
                if !narrow {
                    let (hr, _) = ui.allocate_exact_size(Vec2::new(w, 30.0), Sense::hover());
                    ui.painter().text(
                        egui::pos2(hr.min.x + 10.0, hr.center().y),
                        Align2::LEFT_CENTER,
                        *group,
                        fm(T_MICRO),
                        theme().muted,
                    );
                }
            }
            let active = self.settings.tab == i as u8;
            let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 42.0), Sense::hover());
            let mut resp = ui
                .interact(rect, ui.make_persistent_id(("set-nav", i)), Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            let hovered = resp.hovered() || resp.has_focus();
            if active || hovered {
                ui.painter().rect_filled(
                    rect,
                    CornerRadius::same(theme().r_ctrl),
                    if active {
                        theme().sel_side
                    } else {
                        theme().hover_side
                    },
                );
            }
            let icon_x = if narrow {
                rect.center().x
            } else {
                rect.min.x + 22.0
            };
            stroke_icon(
                ui.painter(),
                egui::pos2(icon_x, rect.center().y),
                20.0,
                *icon,
                if active || hovered {
                    theme().ink
                } else {
                    theme().muted
                },
            );
            if !narrow {
                ui.painter().text(
                    egui::pos2(rect.min.x + 44.0, rect.center().y),
                    Align2::LEFT_CENTER,
                    *label,
                    fm(T_UI),
                    if active { theme().ink } else { theme().soft },
                );
            }
            if narrow {
                resp = resp.on_hover_text(*label);
            }
            if resp.has_focus() {
                ui_kit::focus_ring(ui, rect, theme().r_ctrl);
            }
            if resp.clicked() {
                if self.settings.tab != i as u8 {
                    self.commit_settings_fields();
                    self.oracle.picker_open = false;
                    self.oracle.filter.clear();
                    self.settings.tab = i as u8;
                    self.settings.reset_scroll = true;
                }
                self.settings.jump = None;
                self.settings.jump_need_scroll = false;
                self.settings.search.clear();
            }
        }
    }

    fn settings_content(&mut self, ui: &mut egui::Ui) {
        let w = ui.available_width();
        ui.set_width(w);
        let (hrect, _) = ui.allocate_exact_size(Vec2::new(w, 60.0), Sense::hover());
        let hy = hrect.center().y;
        let pages = Self::settings_pages();
        let page_label = pages[self.settings.tab.min((pages.len() - 1) as u8) as usize].0;
        let crumb_x = hrect.min.x + 24.0;
        let set_w = measure_text_w(ui, "Settings", f(T_UI));
        ui.painter().text(
            egui::pos2(crumb_x, hy),
            Align2::LEFT_CENTER,
            "Settings",
            f(T_UI),
            theme().muted,
        );
        let chev_cx = crumb_x + set_w + 15.0;
        stroke_icon(
            ui.painter(),
            egui::pos2(chev_cx, hy),
            15.0,
            Ico::ChevRight,
            theme().faint,
        );
        let selected_proj = if self.settings.tab == 1 {
            self.settings.project.clone()
        } else {
            None
        };
        if let Some(ref proj_path) = selected_proj {
            let page_w = measure_text_w(ui, page_label, f(T_UI));
            let page_rect = egui::Rect::from_min_max(
                egui::pos2(chev_cx + 11.0, hy - 14.0),
                egui::pos2(chev_cx + 19.0 + page_w, hy + 14.0),
            );
            let presp = ui
                .interact(
                    page_rect,
                    ui.make_persistent_id("settings-crumb-projects"),
                    Sense::click(),
                )
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            ui.painter().text(
                egui::pos2(chev_cx + 15.0, hy),
                Align2::LEFT_CENTER,
                page_label,
                f(T_UI),
                if presp.hovered() || presp.has_focus() {
                    theme().ink
                } else {
                    theme().muted
                },
            );
            if presp.has_focus() {
                ui_kit::focus_ring(ui, page_rect, theme().r_chip);
            }
            if presp.clicked() {
                self.select_settings_project(None);
            }
            let chev2_cx = page_rect.max.x + 11.0;
            stroke_icon(
                ui.painter(),
                egui::pos2(chev2_cx, hy),
                15.0,
                Ico::ChevRight,
                theme().faint,
            );
            let pname = project_name(Some(proj_path));
            let avail_name_w = (hrect.max.x - 56.0 - (chev2_cx + 15.0)).max(60.0);
            ui.painter().text(
                egui::pos2(chev2_cx + 15.0, hy),
                Align2::LEFT_CENTER,
                ellipsize(ui.ctx(), &pname, fm(T_UI), avail_name_w),
                fm(T_UI),
                theme().ink,
            );
        } else {
            ui.painter().text(
                egui::pos2(chev_cx + 15.0, hy),
                Align2::LEFT_CENTER,
                page_label,
                fm(T_UI),
                theme().ink,
            );
        }
        ui.painter().line_segment(
            [
                egui::pos2(hrect.min.x, hrect.max.y - 0.5),
                egui::pos2(hrect.max.x, hrect.max.y - 0.5),
            ],
            Stroke::new(1.0, theme().hair),
        );
        let close_zone =
            egui::Rect::from_center_size(egui::pos2(hrect.max.x - 30.0, hy), Vec2::splat(36.0));
        if ui_kit::icon_button_at(
            ui,
            close_zone,
            "settings-close",
            Ico::X,
            20.0,
            false,
            false,
            true,
            "Close (Esc)",
        ) {
            self.close_settings();
            return;
        }
        let body_h = ui.available_height().max(100.0);
        ui.data_mut(|d| {
            d.remove_temp::<bool>(egui::Id::unique("settings-jump-scrolled"));
        });
        if let Some((title, at)) = self.settings.jump.clone() {
            if at.elapsed() < std::time::Duration::from_millis(1600) {
                ui.data_mut(|d| {
                    d.insert_temp(
                        egui::Id::unique("settings-jump"),
                        (
                            title,
                            at.elapsed().as_secs_f64(),
                            self.settings.jump_need_scroll,
                        ),
                    )
                });
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(32));
            } else {
                self.settings.jump = None;
                self.settings.jump_need_scroll = false;
                ui.data_mut(|d| {
                    d.remove_temp::<(String, f64, bool)>(egui::Id::unique("settings-jump"))
                });
            }
        } else {
            ui.data_mut(|d| {
                d.remove_temp::<(String, f64, bool)>(egui::Id::unique("settings-jump"))
            });
        }
        let mut sa = egui::ScrollArea::vertical()
            .id_salt("settings-scroll")
            .scroll_bar_visibility(
                egui::containers::scroll_area::ScrollBarVisibility::VisibleWhenNeeded,
            )
            .max_height(body_h);
        if self.settings.reset_scroll {
            sa = sa.vertical_scroll_offset(0.0);
            self.settings.reset_scroll = false;
        }
        sa.show(ui, |ui| {
            let avail = ui.available_width();
            let side_m = if avail < 520.0 { 28.0 } else { 64.0 };
            let col = (avail - side_m).clamp(180.0, 960.0).min((avail - 16.0).max(160.0));
            let off = ((avail - col) / 2.0).max(0.0);
            ui.horizontal(|ui| {
                ui.add_space(off);
                ui.vertical(|ui| {
                    ui.set_width(col);
                    ui.add_space(28.0);
                    match self.settings.tab {
                        0 => self.settings_page_model(ui, col),
                        1 => self.settings_page_projects(ui, col),
                        2 => self.settings_page_appearance(ui),
                        3 => self.settings_page_keyboard(ui),
                        _ => self.settings_page_about(ui),
                    }
                    ui.add_space(36.0);
                });
            });
        });
        if ui.data(|d| {
            d.get_temp::<bool>(egui::Id::unique("settings-jump-scrolled"))
                .unwrap_or(false)
        }) {
            self.settings.jump_need_scroll = false;
        }
    }
}
