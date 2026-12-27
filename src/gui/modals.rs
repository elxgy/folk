// Modals & overlays: command palette (Ctrl+K), Add Project, New/Edit Widget, thread/undo dialogs, toast.
use super::persistence::{project_name, session_cwd};
use super::theme::*;
use super::{AddProjectOrigin, FolkApp, PaletteAction, ProjectPathState};
use eframe::egui::{
    self, Align, Align2, CornerRadius, Frame, Layout, Margin, RichText, Sense, Stroke,
    Vec2,
};
use folk::agent;
use folk::json::Value;
use folk::snapshots;
use std::fs;
use std::path::PathBuf;
use std::thread;

impl FolkApp {
    fn modal_header(ui: &mut egui::Ui, title: &str, close_salt: &str) -> bool {
        let mut close = false;
        ui.horizontal(|ui| {
            ui.label(RichText::new(title).font(fb(T_TITLE)).color(theme().ink));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let (cr, cresp) = ui.allocate_exact_size(Vec2::splat(32.0), Sense::click());
                let active = cresp.hovered() || cresp.has_focus();
                if active {
                    ui.painter().rect_filled(
                        cr,
                        CornerRadius::same(theme().r_ctrl),
                        theme().hover_side,
                    );
                }
                stroke_icon(
                    ui.painter(),
                    cr.center(),
                    17.0,
                    Ico::X,
                    if active { theme().ink } else { theme().muted },
                );
                if cresp.has_focus() {
                    focus_ring(ui, cr, theme().r_ctrl);
                }
                if cresp
                    .on_hover_text("Close (Esc)")
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                {
                    close = true;
                }
            });
        });
        let _ = close_salt;
        close
    }

    pub(crate) fn toast_overlay(&mut self, ctx: &egui::Context) {
        let fade = std::time::Duration::from_millis(320);
        let mut keep = Vec::with_capacity(self.toasts.len());
        let mut soonest: Option<std::time::Duration> = None;
        let now = std::time::Instant::now();
        for entry in self.toasts.drain(..) {
            let hold = std::time::Duration::from_millis(if entry.is_error { 4500 } else { 2400 });
            let elapsed = now.saturating_duration_since(entry.at);
            if elapsed < hold + fade {
                keep.push((entry, elapsed, hold));
            }
        }
        if keep.is_empty() {
            return;
        }
        let screen = ctx.viewport_rect();
        let modal_open = self.show_settings
            || self.add_project_open
            || self.palette_open
            || self.new_widget
            || self.rename_target.is_some()
            || self.confirm_delete.is_some()
            || self.confirm_undo.is_some();
        let (pivot, pos) = if modal_open {
            (Align2::CENTER_BOTTOM, egui::pos2(screen.center().x, screen.max.y - 28.0))
        } else {
            let right_edge = if self.right_panel_left.is_finite()
                && self.right_panel_left > screen.min.x + 240.0
                && self.right_panel_left < screen.max.x
            {
                self.right_panel_left - 18.0
            } else {
                screen.max.x - 18.0
            };
            (Align2::RIGHT_BOTTOM, egui::pos2(right_edge, screen.max.y - 24.0))
        };
        let mut dismiss_idx: Option<usize> = None;
        let mut hovered_idx: Option<usize> = None;
        let mut copy_msg: Option<String> = None;
        let t = theme();
        egui::Area::new(egui::Id::unique("folk-toast"))
            .order(egui::Order::Tooltip)
            .pivot(pivot)
            .fixed_pos(pos)
            .show(ctx, |ui| {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(0.0, 8.0);
                    for (idx, (entry, elapsed, hold)) in keep.iter().enumerate() {
                        let alpha = if *elapsed < *hold {
                            1.0
                        } else {
                            1.0 - (*elapsed - *hold).as_secs_f32() / fade.as_secs_f32()
                        };
                        let wait = if *elapsed < *hold {
                            hold.saturating_sub(*elapsed).min(std::time::Duration::from_millis(250))
                        } else {
                            std::time::Duration::from_millis(32)
                        };
                        soonest = Some(soonest.map_or(wait, |w| w.min(wait)));
                        let a = (alpha * 255.0).round() as u8;
                        let bg = with_alpha(if entry.is_error { t.err_bg } else { t.raised }, a);
                        let border = with_alpha(
                            if entry.is_error { t.err_border } else { t.hair },
                            a,
                        );
                        let fg = with_alpha(t.ink, a);
                        let muted = with_alpha(t.muted, a);
                        let fr = Frame::new()
                            .fill(bg)
                            .stroke(Stroke::new(1.0, border))
                            .corner_radius(CornerRadius::same(t.r_card))
                            .inner_margin(Margin::symmetric(12, 9))
                            .shadow(egui::epaint::Shadow {
                                offset: [0, 10],
                                blur: 26,
                                spread: 0,
                                color: with_alpha(t.shadow, (alpha * (t.shadow.a() as f32)).round() as u8),
                            })
                            .show(ui, |ui| {
                                ui.set_max_width(360.0);
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
                                    let (ir, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
                                    let (ico, icol) = if entry.is_error {
                                        (Ico::X, with_alpha(t.red, a))
                                    } else {
                                        (Ico::Info, with_alpha(t.link, a))
                                    };
                                    stroke_icon(ui.painter(), ir.center(), 16.0, ico, icol);
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&entry.msg).font(f(T_SMALL)).color(fg),
                                        )
                                        .wrap(),
                                    );
                                    if entry.is_error {
                                        let (cp_r, cp_resp) =
                                            ui.allocate_exact_size(Vec2::splat(24.0), Sense::click());
                                        if cp_resp.hovered() {
                                            ui.painter().rect_filled(
                                                cp_r,
                                                CornerRadius::same(t.r_chip),
                                                with_alpha(t.hover_side, a),
                                            );
                                        }
                                        stroke_icon(
                                            ui.painter(),
                                            cp_r.center(),
                                            14.0,
                                            Ico::Copy,
                                            if cp_resp.hovered() { fg } else { muted },
                                        );
                                        if cp_resp
                                            .on_hover_text("Copy error")
                                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                                            .clicked()
                                        {
                                            copy_msg = Some(entry.msg.clone());
                                        }
                                    }
                                    let (xr, xresp) =
                                        ui.allocate_exact_size(Vec2::splat(24.0), Sense::click());
                                    if xresp.hovered() {
                                        ui.painter().rect_filled(
                                            xr,
                                            CornerRadius::same(t.r_chip),
                                            with_alpha(t.hover_side, a),
                                        );
                                    }
                                    stroke_icon(
                                        ui.painter(),
                                        xr.center(),
                                        14.0,
                                        Ico::X,
                                        if xresp.hovered() { fg } else { muted },
                                    );
                                    if xresp
                                        .on_hover_text("Dismiss")
                                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                                        .clicked()
                                    {
                                        dismiss_idx = Some(idx);
                                    }
                                });
                            });
                        if ui.rect_contains_pointer(fr.response.rect) {
                            hovered_idx = Some(idx);
                        }
                    }
                });
            });
        if let Some(m) = copy_msg {
            ctx.copy_text(m);
        }
        for (idx, (mut entry, _, _)) in keep.into_iter().enumerate() {
            if dismiss_idx == Some(idx) {
                continue;
            }
            if hovered_idx == Some(idx) {
                entry.at = now;
            }
            self.toasts.push_back(entry);
        }
        if let Some(wait) = soonest {
            ctx.request_repaint_after(wait);
        }
    }

    pub(crate) fn add_project_modal(&mut self, ctx: &egui::Context) {
        if !self.add_project_open {
            return;
        }
        self.refresh_add_project_suggestions();
        let screen = ctx.viewport_rect();
        let mut close = false;
        let mut submit = false;
        let mut complete: Option<String> = None;
        let order = if self.show_settings {
            egui::Order::Tooltip
        } else {
            egui::Order::Foreground
        };
        let w = 520.0f32.min(screen.width() - 48.0);
        let state = Self::check_project_path(
            &self.add_project_field,
            &self.projects,
            &self.default_project,
        );
        let (cta_label, can_submit) = match &state {
            ProjectPathState::Existing { .. } => ("Open", true),
            ProjectPathState::New { .. } => ("Add project", true),
            _ => ("Add project", false),
        };
        let win = egui::Window::new("add-project-modal")
            .title_bar(false)
            .resizable(false)
            .collapsible(false)
            .order(order)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .fixed_size(Vec2::new(w, 0.0))
            .frame(
                Frame::new()
                    .fill(theme().raised)
                    .stroke(Stroke::new(1.0, theme().hair))
                    .corner_radius(CornerRadius::same(theme().r_modal))
                    .inner_margin(Margin::same(22))
                    .shadow(egui::epaint::Shadow {
                        offset: [0, 18],
                        blur: 42,
                        spread: 0,
                        color: theme().shadow,
                    }),
            )
            .show(ctx, |ui| {
                ui.set_width(w - 44.0);
                if Self::modal_header(ui, "Add project", "ap-close") {
                    close = true;
                }
                ui.add_space(4.0);
                ui.label(
                    RichText::new("Enter an absolute path or relative path from your default project.")
                        .font(f(T_SMALL))
                        .color(theme().muted),
                );
                ui.add_space(12.0);
                let tid = ui.make_persistent_id("add-project-input");
                let focused = ui.memory(|m| m.has_focus(tid));
                let resp = ui.add(
                    egui::TextEdit::singleline(&mut self.add_project_field)
                        .id(tid)
                        .hint_text(
                            RichText::new("/path/to/repo or ~/code/app")
                                .font(f(T_UI))
                                .color(theme().muted),
                        )
                        .desired_width(ui.available_width().max(120.0))
                        .font(f(T_UI))
                        .text_color(theme().ink)
                        .align(Align2::LEFT_CENTER)
                        .frame(
                            Frame::new()
                                .fill(theme().bg)
                                .stroke(Stroke::new(
                                    1.0,
                                    if !self.add_project_error.is_empty() {
                                        theme().red
                                    } else if focused {
                                        theme().link
                                    } else {
                                        theme().input_border
                                    },
                                ))
                                .corner_radius(CornerRadius::same(theme().r_ctrl))
                                .inner_margin(Margin::symmetric(12, 10)),
                        ),
                );
                if self.add_project_focus {
                    resp.request_focus();
                    self.add_project_focus = false;
                }
                if resp.changed() {
                    self.add_project_error.clear();
                    self.add_project_tried_submit = false;
                }
                let (status_txt, status_col) = if !self.add_project_error.is_empty() {
                    (self.add_project_error.clone(), theme().red)
                } else {
                    match &state {
                        ProjectPathState::Empty => (String::new(), theme().faint),
                        ProjectPathState::Existing { path } => {
                            (format!("Already in library: {path}"), theme().warn)
                        }
                        ProjectPathState::New { path } => (format!("Ready: {path}"), theme().ok),
                        ProjectPathState::NotFound { raw } => {
                            if self.add_project_tried_submit {
                                (format!("Folder not found: {raw}"), theme().red)
                            } else {
                                (format!("Folder not found: {raw}"), theme().muted)
                            }
                        }
                        ProjectPathState::File { raw } => {
                            (format!("That's a file, not a folder: {raw}"), theme().red)
                        }
                        ProjectPathState::Error { msg } => (msg.clone(), theme().red),
                    }
                };
                ui.add_space(6.0);
                if !status_txt.is_empty() {
                    ui.label(RichText::new(status_txt).font(f(T_MICRO)).color(status_col));
                } else {
                    ui.add_space(18.0);
                }

                // Suggestions list
                let sugs = self.add_project_suggestions.clone();
                if !sugs.is_empty() {
                    ui.add_space(6.0);
                    Frame::new()
                        .fill(theme().bg)
                        .corner_radius(CornerRadius::same(theme().r_ctrl))
                        .inner_margin(Margin::same(5))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            for (idx, s) in sugs.iter().enumerate() {
                                let selected = self.add_project_sel == Some(idx);
                                let (r, sresp) = ui.allocate_exact_size(
                                    Vec2::new(ui.available_width(), 34.0),
                                    Sense::click(),
                                );
                                if selected || sresp.hovered() {
                                    ui.painter().rect(
                                        r,
                                        CornerRadius::same(theme().r_ctrl),
                                        if selected { theme().sel_side } else { theme().hover_side },
                                        Stroke::NONE,
                                        egui::StrokeKind::Inside,
                                    );
                                }
                                stroke_icon(
                                    ui.painter(),
                                    egui::pos2(r.min.x + 15.0, r.center().y),
                                    17.0,
                                    if s.is_parent { Ico::ChevUp } else { Ico::Folder },
                                    if selected { theme().ink } else { theme().muted },
                                );
                                ui.painter().text(
                                    egui::pos2(r.min.x + 32.0, r.center().y),
                                    Align2::LEFT_CENTER,
                                    ellipsize(ui.ctx(), &s.label, f(T_SMALL), r.width() - 104.0),
                                    f(T_SMALL),
                                    if selected || sresp.hovered() { theme().ink } else { theme().soft },
                                );
                                if s.existing {
                                    ui.painter().text(
                                        egui::pos2(r.max.x - 10.0, r.center().y),
                                        Align2::RIGHT_CENTER,
                                        "added",
                                        f(T_MICRO),
                                        theme().muted,
                                    );
                                }
                                if sresp.has_focus() {
                                    focus_ring(ui, r, theme().r_ctrl);
                                }
                                if sresp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                    complete = Some(s.complete.clone());
                                }
                            }
                        });
                }

                // Keyboard nav
                let (up, down, tab, enter) = ui.input_mut(|i| {
                    if !sugs.is_empty() {
                        (
                            i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp),
                            i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown),
                            i.consume_key(egui::Modifiers::NONE, egui::Key::Tab),
                            i.key_pressed(egui::Key::Enter),
                        )
                    } else {
                        (false, false, false, i.key_pressed(egui::Key::Enter))
                    }
                });
                if !sugs.is_empty() {
                    if down {
                        self.add_project_sel = Some(match self.add_project_sel {
                            None => 0,
                            Some(i) => (i + 1) % sugs.len(),
                        });
                    } else if up {
                        self.add_project_sel = Some(match self.add_project_sel {
                            None | Some(0) => sugs.len() - 1,
                            Some(i) => i - 1,
                        });
                    } else if tab {
                        let i = self.add_project_sel.unwrap_or(0).min(sugs.len() - 1);
                        complete = Some(sugs[i].complete.clone());
                    }
                }
                if enter {
                    if let Some(i) = self.add_project_sel {
                        if let Some(s) = sugs.get(i) {
                            complete = Some(s.complete.clone());
                        }
                    } else if can_submit && (resp.lost_focus() || resp.has_focus()) {
                        submit = true;
                    }
                }

                ui.add_space(16.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
                    ui.add_enabled_ui(can_submit, |ui| {
                        if Self::s_button(ui, "ap-add", cta_label, None, true) && can_submit {
                            submit = true;
                        }
                    });
                    if Self::s_button(ui, "ap-cancel", "Cancel", None, false) {
                        close = true;
                    }
                });
            });
        let _ = win;
        if let Some(c) = complete {
            self.complete_add_project_path(&c);
        } else if submit {
            self.submit_add_project();
        } else if close {
            self.add_project_open = false;
        }
    }

    pub(crate) fn palette_window(&mut self, ctx: &egui::Context) {
        if !self.palette_open {
            return;
        }
        let q = self.palette_query.trim().to_lowercase();
        let mut items: Vec<(String, String, Ico, PaletteAction)> = vec![
            (
                "New thread".into(),
                "Ctrl+N".into(),
                Ico::SquarePen,
                PaletteAction::NewThread,
            ),
            (
                "Toggle sidebar".into(),
                "Ctrl+B".into(),
                Ico::Sidebar,
                PaletteAction::ToggleSidebar,
            ),
            (
                "Toggle right panel".into(),
                "Ctrl+Shift+B".into(),
                Ico::Panel,
                PaletteAction::ToggleRightPanel,
            ),
            (
                "Toggle Changes view".into(),
                "Git diff".into(),
                Ico::GitBranch,
                PaletteAction::ToggleChangesView,
            ),
            (
                if self.open_file.is_some() {
                    "Find in file".into()
                } else {
                    "Find in thread".into()
                },
                "Ctrl+F".into(),
                Ico::Search,
                PaletteAction::FindInThread,
            ),
            (
                "Branch thread".into(),
                "/branch".into(),
                Ico::GitFork,
                PaletteAction::BranchThread,
            ),
            (
                "Stash / view stashed drafts".into(),
                "/stash".into(),
                Ico::Bookmark,
                PaletteAction::ToggleStash,
            ),
            (
                "Compact context".into(),
                "/compact".into(),
                Ico::Refresh,
                PaletteAction::CompactContext,
            ),
            (
                "Plan with Oracle…".into(),
                "/oracle-plan".into(),
                Ico::ArrowUpRight,
                PaletteAction::PlanWithOracle,
            ),
            (
                "Save checkpoint".into(),
                "/checkpoint".into(),
                Ico::Check,
                PaletteAction::Checkpoint,
            ),
            (
                "Attach file or image…".into(),
                "PDF / PNG / text".into(),
                Ico::Plus,
                PaletteAction::AttachFile,
            ),
            (
                {
                    let wd_pal = self.cfg.workdir.clone();
                    let (lm, _) = self.effective_loop_mode_for(&wd_pal);
                    format!("Cycle multi-pass mode (now: {})", lm.label())
                },
                "/passes".into(),
                Ico::Refresh,
                PaletteAction::CycleLoopMode,
            ),
            (
                {
                    let wd_key = Self::canonical_project_key(&self.cfg.workdir);
                    format!("Project settings ({})", project_name(Some(&wd_key)))
                },
                "folk.json".into(),
                Ico::Folder,
                PaletteAction::OpenProjectSettings(Self::canonical_project_key(&self.cfg.workdir)),
            ),
            (
                "Add project…".into(),
                "".into(),
                Ico::FolderPlus,
                PaletteAction::AddProject,
            ),
            (
                "New widget…".into(),
                "".into(),
                Ico::Plus,
                PaletteAction::NewWidget,
            ),
            (
                "Settings: Model & server".into(),
                "".into(),
                Ico::Server,
                PaletteAction::OpenSettings(0),
            ),
            (
                "Settings: Projects".into(),
                "".into(),
                Ico::Folder,
                PaletteAction::OpenSettings(1),
            ),
            (
                "Settings: Appearance".into(),
                "".into(),
                Ico::Sliders,
                PaletteAction::OpenSettings(2),
            ),
            (
                "Settings: Keyboard".into(),
                "".into(),
                Ico::Keyboard,
                PaletteAction::OpenSettings(3),
            ),
            (
                "Settings: About".into(),
                "".into(),
                Ico::Info,
                PaletteAction::OpenSettings(4),
            ),
            (
                match self.appearance {
                    Appearance::Dark => "Switch to Light mode".into(),
                    Appearance::Light => "Switch to Dark mode".into(),
                },
                "Appearance".into(),
                Ico::Sliders,
                PaletteAction::ToggleAppearance,
            ),
        ];
        for ti in &self.themes {
            let label = format!("Theme: {}", ti.display_name(self.appearance));
            let sub = if ti.id == self.theme_id {
                "Active".to_string()
            } else if ti.is_custom {
                "Custom".to_string()
            } else {
                ti.subtitle.clone()
            };
            items.push((label, sub, Ico::Sliders, PaletteAction::SelectTheme(ti.id.clone())));
        }
        for p in &self.projects {
            items.push((
                format!("Switch project: {}", project_name(Some(p))),
                p.clone(),
                Ico::Folder,
                PaletteAction::SwitchProject(p.clone()),
            ));
        }
        for (dir, label, meta) in self.sessions.iter().take(30) {
            let cwd = session_cwd(dir);
            items.push((
                label.clone(),
                format!("{} · {}", project_name(cwd.as_deref()), meta),
                Ico::FileText,
                PaletteAction::OpenSession(dir.clone()),
            ));
        }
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
            self.palette_sel.min(filtered.len() - 1)
        };
        let mut chosen: Option<PaletteAction> = None;
        let w = 560.0f32.min(ctx.viewport_rect().width() - 48.0);
        let win = egui::Window::new("command-palette")
            .title_bar(false)
            .resizable(false)
            .collapsible(false)
            .order(egui::Order::Foreground)
            .anchor(Align2::CENTER_TOP, Vec2::new(0.0, 96.0))
            .min_width(w)
            .max_width(w)
            .frame(
                Frame::new()
                    .fill(theme().raised)
                    .stroke(Stroke::new(1.0, theme().hair))
                    .corner_radius(CornerRadius::same(theme().r_modal))
                    .inner_margin(Margin::same(10))
                    .shadow(egui::epaint::Shadow {
                        offset: [0, 18],
                        blur: 42,
                        spread: 0,
                        color: theme().shadow,
                    }),
            )
            .show(ctx, |ui| {
                ui.set_width(w - 20.0);
                let pid = ui.make_persistent_id("palette-input");
                let focused = ui.memory(|m| m.has_focus(pid));
                let (srect, _) =
                    ui.allocate_exact_size(Vec2::new(ui.available_width(), 44.0), Sense::hover());
                ui.painter().line_segment(
                    [
                        egui::pos2(srect.min.x + 4.0, srect.max.y - 1.0),
                        egui::pos2(srect.max.x - 4.0, srect.max.y - 1.0),
                    ],
                    Stroke::new(1.0, if focused { theme().link } else { theme().hair }),
                );
                stroke_icon(
                    ui.painter(),
                    egui::pos2(srect.min.x + 18.0, srect.center().y),
                    18.0,
                    Ico::Search,
                    if focused { theme().soft } else { theme().muted },
                );
                let te_rect = egui::Rect::from_min_max(
                    egui::pos2(srect.min.x + 38.0, srect.min.y),
                    egui::pos2(srect.max.x - 36.0, srect.max.y),
                );
                let resp = ui
                    .scope_builder(
                        egui::UiBuilder::new()
                            .max_rect(te_rect)
                            .layout(Layout::left_to_right(Align::Center)),
                        |ui| {
                            ui.add(
                                egui::TextEdit::singleline(&mut self.palette_query)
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
                            )
                        },
                    )
                    .inner;
                if self.palette_focus {
                    resp.request_focus();
                    self.palette_focus = false;
                }
                if resp.changed() {
                    self.palette_sel = 0;
                }
                if !self.palette_query.is_empty() {
                    let cr = egui::Rect::from_center_size(
                        egui::pos2(srect.max.x - 18.0, srect.center().y),
                        Vec2::splat(26.0),
                    );
                    let cresp = ui
                        .interact(cr, ui.make_persistent_id("palette-clear"), Sense::click())
                        .on_hover_text("Clear")
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    if cresp.hovered() {
                        ui.painter().rect_filled(
                            cr,
                            CornerRadius::same(theme().r_chip),
                            theme().press_side,
                        );
                    }
                    stroke_icon(
                        ui.painter(),
                        cr.center(),
                        15.0,
                        Ico::X,
                        if cresp.hovered() { theme().ink } else { theme().muted },
                    );
                    if cresp.clicked() {
                        self.palette_query.clear();
                        self.palette_sel = 0;
                        resp.request_focus();
                    }
                }
                ui.add_space(6.0);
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
                        self.palette_sel = if sel == 0 {
                            filtered.len() - 1
                        } else {
                            sel - 1
                        };
                        moved = true;
                    }
                    if down {
                        self.palette_sel = (sel + 1) % filtered.len();
                        moved = true;
                    }
                    if enter {
                        chosen = Some(filtered[sel].3.clone());
                    }
                }
                let next_sel = if filtered.is_empty() {
                    0
                } else {
                    self.palette_sel.min(filtered.len() - 1)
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
                    let pointer_moved = ui.input(|i| i.pointer.delta().length_sq() > 0.25);
                    egui::ScrollArea::vertical()
                        .id_salt("palette-scroll")
                        .max_height(336.0)
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing = Vec2::new(0.0, 2.0);
                            for (i, (label, sub, icon, action)) in filtered.iter().enumerate() {
                                let (r, iresp) = ui.allocate_exact_size(
                                    Vec2::new(ui.available_width(), 40.0),
                                    Sense::click(),
                                );
                                if iresp.hovered() && pointer_moved {
                                    self.palette_sel = i;
                                }
                                if moved && i == next_sel {
                                    ui.scroll_to_rect(r, None);
                                }
                                let cur_sel = i == self.palette_sel.min(filtered.len() - 1);
                                let active = cur_sel || iresp.hovered();
                                if active {
                                    ui.painter().rect(
                                        r,
                                        CornerRadius::same(theme().r_ctrl),
                                        if iresp.hovered() || cur_sel { theme().sel_side } else { theme().hover_side },
                                        Stroke::NONE,
                                        egui::StrokeKind::Inside,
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
                                    measure_text_w(ui, sub, mono(T_MONO_CAPTION)).min(180.0) + 16.0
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
                                        egui::pos2(r.max.x - 12.0, r.center().y),
                                        Align2::RIGHT_CENTER,
                                        ellipsize(ui.ctx(), sub, mono(T_MONO_CAPTION), 180.0),
                                        mono(T_MONO_CAPTION),
                                        theme().muted,
                                    );
                                }
                                if iresp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                    chosen = Some(action.clone());
                                }
                            }
                        });
                }
            });
        let _ = win;
        if let Some(action) = chosen {
            self.palette_open = false;
            match action {
                PaletteAction::NewThread => {
                    let p = fs::canonicalize(&self.cfg.workdir)
                        .unwrap_or_else(|_| self.cfg.workdir.clone())
                        .display()
                        .to_string();
                    let _ = self.open_new_thread(&p);
                }
                PaletteAction::ToggleSidebar => {
                    self.sidebar_open = !self.sidebar_open;
                    self.side_dirty = true;
                }
                PaletteAction::ToggleRightPanel => {
                    let vw = ctx.viewport_rect().width();
                    self.toggle_workspace_panel(vw);
                }
                PaletteAction::ToggleChangesView => {
                    self.rp_show_changes = !self.rp_show_changes;
                    if !self.right_panel_open {
                        let vw = ctx.viewport_rect().width();
                        self.toggle_workspace_panel(vw);
                    }
                    if self.rp_show_changes {
                        self.request_git_refresh(true);
                    }
                }
                PaletteAction::FindInThread => {
                    if self.open_file.is_some() {
                        if let Some(fv) = self.open_file.as_mut() {
                            fv.search_open = true;
                            fv.search_focus = true;
                        }
                    } else {
                        self.thread_find_open = true;
                        self.thread_find_focus = true;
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
                PaletteAction::PlanWithOracle => {
                    self.input = "/oracle-plan ".to_string();
                    self.sync_active_draft_text();
                    self.want_focus = true;
                }
                PaletteAction::Checkpoint => {
                    self.run_slash_command("/checkpoint");
                }
                PaletteAction::OpenSettings(tab) => {
                    self.open_settings();
                    self.settings_tab = tab;
                }
                PaletteAction::OpenProjectSettings(proj) => {
                    self.open_project_settings(&proj);
                }
                PaletteAction::ToggleAppearance => {
                    let id = self.theme_id.clone();
                    let next = self.appearance.toggle();
                    self.apply_theme(ctx, &id, next, true);
                }
                PaletteAction::SelectTheme(id) => {
                    let app = self.appearance;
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
                PaletteAction::NewWidget => self.open_new_widget_modal(),
                PaletteAction::OpenSession(dir) => self.open_session(&dir),
                PaletteAction::SwitchProject(p) => {
                    let _ = self.open_new_thread(&p);
                }
            }
        }
    }

    pub(crate) fn thread_dialogs(&mut self, ctx: &egui::Context) {
        // Rename thread
        if let Some(target) = self.rename_target.clone() {
            let mut save = false;
            let mut cancel = false;
            let can_save = !self.rename_text.trim().is_empty();
            let w = 440.0f32.min(ctx.viewport_rect().width() - 48.0);
            let win = egui::Window::new("rename-thread")
                .title_bar(false)
                .resizable(false)
                .collapsible(false)
                .order(egui::Order::Foreground)
                .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
                .fixed_size(Vec2::new(w, 0.0))
                .frame(
                    Frame::new()
                        .fill(theme().raised)
                        .stroke(Stroke::new(1.0, theme().hair))
                        .corner_radius(CornerRadius::same(theme().r_modal))
                        .inner_margin(Margin::same(22))
                        .shadow(egui::epaint::Shadow {
                            offset: [0, 18],
                            blur: 42,
                            spread: 0,
                            color: theme().shadow,
                        }),
                )
                .show(ctx, |ui| {
                    ui.set_width(w - 44.0);
                    if Self::modal_header(ui, "Rename thread", "ren-close") {
                        cancel = true;
                    }
                    ui.add_space(12.0);
                    let rid = ui.make_persistent_id("rename-thread-input");
                    let focused = ui.memory(|m| m.has_focus(rid));
                    let resp = ui.add(
                        egui::TextEdit::singleline(&mut self.rename_text)
                            .id(rid)
                            .desired_width(ui.available_width().max(120.0))
                            .font(f(T_UI))
                            .text_color(theme().ink)
                            .align(Align2::LEFT_CENTER)
                            .frame(
                                Frame::new()
                                    .fill(theme().bg)
                                    .stroke(Stroke::new(
                                        1.0,
                                        if focused { theme().link } else { theme().input_border },
                                    ))
                                    .corner_radius(CornerRadius::same(theme().r_ctrl))
                                    .inner_margin(Margin::symmetric(12, 9)),
                            ),
                    );
                    if self.rename_focus {
                        resp.request_focus();
                        self.rename_focus = false;
                    }
                    if can_save
                        && ui.input(|i| i.key_pressed(egui::Key::Enter))
                        && (resp.lost_focus() || resp.has_focus())
                    {
                        save = true;
                    }
                    ui.add_space(14.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
                        ui.add_enabled_ui(can_save, |ui| {
                            if Self::s_button(ui, "ren-save", "Save", None, true) && can_save {
                                save = true;
                            }
                        });
                        if Self::s_button(ui, "ren-cancel", "Cancel", None, false) {
                            cancel = true;
                        }
                    });
                });
            let _ = win;
            if save {
                let title = self.rename_text.trim().to_string();
                if !title.is_empty() {
                    let cwd = session_cwd(&target)
                        .map(PathBuf::from)
                        .unwrap_or_else(|| self.cfg.workdir.clone());
                    super::persistence::write_session_meta_title(&target, &cwd, &title);
                    self.io_cache.remove(&format!("title:{target:?}"));
                    self.sessions =
                        super::persistence::load_sessions(self.cfg.session_dir.as_deref());
                    self.toast("Renamed", false);
                }
                self.rename_target = None;
            } else if cancel {
                self.rename_target = None;
            }
        }

        // Delete thread confirmation
        if let Some(target) = self.confirm_delete.clone() {
            let mut del = false;
            let mut cancel = false;
            let is_running = self.runs.contains_key(&target);
            let w = 440.0f32.min(ctx.viewport_rect().width() - 48.0);
            let win = egui::Window::new("delete-thread")
                .title_bar(false)
                .resizable(false)
                .collapsible(false)
                .order(egui::Order::Foreground)
                .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
                .fixed_size(Vec2::new(w, 0.0))
                .frame(
                    Frame::new()
                        .fill(theme().raised)
                        .stroke(Stroke::new(1.0, theme().hair))
                        .corner_radius(CornerRadius::same(theme().r_modal))
                        .inner_margin(Margin::same(22))
                        .shadow(egui::epaint::Shadow {
                            offset: [0, 18],
                            blur: 42,
                            spread: 0,
                            color: theme().shadow,
                        }),
                )
                .show(ctx, |ui| {
                    ui.set_width(w - 44.0);
                    if Self::modal_header(ui, "Delete thread?", "del-close") {
                        cancel = true;
                    }
                    ui.add_space(6.0);
                    let msg = if is_running {
                        "This thread is still running. Stop it before deleting."
                    } else {
                        "This removes the thread transcript from ~/.folk/sessions/."
                    };
                    ui.add(
                        egui::Label::new(
                            RichText::new(msg)
                                .font(f(T_SMALL))
                                .color(if is_running { theme().red } else { theme().muted }),
                        )
                        .wrap(),
                    );
                    if !is_running && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter)) {
                        del = true;
                    }
                    ui.add_space(16.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
                        if !is_running && Self::s_button_destructive(ui, "del-ok", "Delete") {
                            del = true;
                        }
                        if Self::s_button(ui, "del-cancel", "Cancel", None, false) {
                            cancel = true;
                        }
                    });
                });
            let _ = win;
            if del {
                if self.runs.contains_key(&target) {
                    self.toast("Stop this thread before deleting it.", true);
                } else {
                    let was_active = self.cfg.session_dir.as_deref() == Some(target.as_path());
                    let snap_cwd = super::persistence::session_cwd(&target)
                        .map(std::path::PathBuf::from)
                        .unwrap_or_else(|| self.cfg.workdir.clone());
                    folk::snapshots::delete_session_refs(&snap_cwd, &target);
                    let _ = fs::remove_dir_all(&target);
                    self.search_cache.remove(&target);
                    self.sessions = super::persistence::load_sessions(None);
                    if was_active {
                        self.cfg.session_dir = None;
                        self.lines.clear();
                        let p = fs::canonicalize(&self.cfg.workdir)
                            .unwrap_or_else(|_| self.cfg.workdir.clone())
                            .display()
                            .to_string();
                        let _ = self.open_new_thread(&p);
                    }
                    self.toast("Thread deleted", false);
                }
                self.confirm_delete = None;
            } else if cancel {
                self.confirm_delete = None;
            }
        }

        // Undo snapshot confirmation
        if let Some((sd, snap)) = self.confirm_undo.clone() {
            let mut restore = false;
            let mut cancel = false;
            let w = 440.0f32.min(ctx.viewport_rect().width() - 48.0);
            let win = egui::Window::new("undo-snapshot")
                .title_bar(false)
                .resizable(false)
                .collapsible(false)
                .order(egui::Order::Foreground)
                .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
                .fixed_size(Vec2::new(w, 0.0))
                .frame(
                    Frame::new()
                        .fill(theme().raised)
                        .stroke(Stroke::new(1.0, theme().hair))
                        .corner_radius(CornerRadius::same(theme().r_modal))
                        .inner_margin(Margin::same(22))
                        .shadow(egui::epaint::Shadow {
                            offset: [0, 18],
                            blur: 42,
                            spread: 0,
                            color: theme().shadow,
                        }),
                )
                .show(ctx, |ui| {
                    ui.set_width(w - 44.0);
                    if Self::modal_header(ui, "Restore checkpoint?", "undo-close") {
                        cancel = true;
                    }
                    ui.add_space(6.0);
                    ui.add(
                        egui::Label::new(
                            RichText::new(format!(
                                "This runs git checkout -f {} ({}) in {}. Uncommitted changes will be lost.",
                                &snap.commit[..snap.commit.len().min(8)],
                                snap.label,
                                self.cfg.workdir.display()
                            ))
                            .font(f(T_SMALL))
                            .color(theme().muted),
                        )
                        .wrap(),
                    );
                    if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter)) {
                        restore = true;
                    }
                    ui.add_space(16.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
                        if Self::s_button_destructive(ui, "undo-ok", "Restore") {
                            restore = true;
                        }
                        if Self::s_button(ui, "undo-cancel", "Cancel", None, false) {
                            cancel = true;
                        }
                    });
                });
            let _ = win;
            if restore {
                match snapshots::restore(&self.cfg.workdir, &sd, &snap.id) {
                    Ok(msg) => {
                        self.dir_cache.clear();
                        self.io_cache.clear();
                        self.lines.push(format!("@note {msg}"));
                        self.toast("Checkpoint restored", false);
                    }
                    Err(e) => self.toast(&e, true),
                }
                self.confirm_undo = None;
            } else if cancel {
                self.confirm_undo = None;
            }
        }

        // Per-file revert confirmation (saves a safety checkpoint first)
        if let Some((rel, status)) = self.confirm_revert.clone() {
            let mut revert = false;
            let mut cancel = false;
            let w = 440.0f32.min(ctx.viewport_rect().width() - 48.0);
            let win = egui::Window::new("revert-file")
                .title_bar(false)
                .resizable(false)
                .collapsible(false)
                .order(egui::Order::Foreground)
                .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
                .fixed_size(Vec2::new(w, 0.0))
                .frame(
                    Frame::new()
                        .fill(theme().raised)
                        .stroke(Stroke::new(1.0, theme().hair))
                        .corner_radius(CornerRadius::same(theme().r_modal))
                        .inner_margin(Margin::same(22))
                        .shadow(egui::epaint::Shadow {
                            offset: [0, 18],
                            blur: 42,
                            spread: 0,
                            color: theme().shadow,
                        }),
                )
                .show(ctx, |ui| {
                    ui.set_width(w - 44.0);
                    if Self::modal_header(ui, "Revert file changes?", "rev-close") {
                        cancel = true;
                    }
                    ui.add_space(6.0);
                    ui.add(
                        egui::Label::new(
                            RichText::new(format!(
                                "Discard changes in {rel}? A safety snapshot will be saved first when in a git session."
                            ))
                            .font(f(T_SMALL))
                            .color(theme().muted),
                        )
                        .wrap(),
                    );
                    if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter)) {
                        revert = true;
                    }
                    ui.add_space(16.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
                        if Self::s_button_destructive(ui, "rev-ok", "Revert") {
                            revert = true;
                        }
                        if Self::s_button(ui, "rev-cancel", "Cancel", None, false) {
                            cancel = true;
                        }
                    });
                });
            let _ = win;
            if revert {
                self.revert_changed_file(&rel, &status);
                self.confirm_revert = None;
            } else if cancel {
                self.confirm_revert = None;
            }
        }
    }

    pub(crate) fn image_lightbox_modal(&mut self, ctx: &egui::Context) {
        let Some((path, title)) = self.lightbox_image.clone() else {
            return;
        };
        let tex_info = super::load_png_texture(ctx, &mut self.lightbox_cache, &path, 1600);
        let screen = ctx.viewport_rect();
        let max_w = (screen.width() * 0.85 - 44.0).max(200.0);
        let max_h = (screen.height() * 0.82 - 72.0).max(160.0);
        let mut close = false;
        let win = egui::Window::new("image-lightbox")
            .title_bar(false)
            .resizable(false)
            .collapsible(false)
            .order(egui::Order::Foreground)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .frame(
                Frame::new()
                    .fill(theme().raised)
                    .stroke(Stroke::new(1.0, theme().hair))
                    .corner_radius(CornerRadius::same(theme().r_modal))
                    .inner_margin(Margin::same(16))
                    .shadow(egui::epaint::Shadow {
                        offset: [0, 18],
                        blur: 42,
                        spread: 0,
                        color: theme().shadow,
                    }),
            )
            .show(ctx, |ui| {
                let hdr = if let Some((_, [w, h])) = tex_info {
                    format!("{title}  ({w}×{h})")
                } else {
                    title.clone()
                };
                if Self::modal_header(ui, &hdr, "lightbox-close") {
                    close = true;
                }
                ui.add_space(10.0);
                if let Some((tid, [iw, ih])) = tex_info {
                    let aspect = if ih > 0 { iw as f32 / ih as f32 } else { 1.0 };
                    let (dw, dh) = if aspect >= max_w / max_h {
                        (max_w.min(iw as f32), (max_w.min(iw as f32) / aspect).max(40.0))
                    } else {
                        ((max_h.min(ih as f32) * aspect).max(40.0), max_h.min(ih as f32))
                    };
                    let (ir, _) = ui.allocate_exact_size(Vec2::new(dw, dh), Sense::hover());
                    egui::Image::from_texture((tid, Vec2::new(dw, dh)))
                        .corner_radius(CornerRadius::same(theme().r_ctrl))
                        .paint_at(ui, ir);
                } else {
                    ui.label(
                        RichText::new("Preview unavailable for this image format.")
                            .font(f(T_SMALL))
                            .color(theme().muted),
                    );
                }
            });
        let _ = win;
        if close {
            self.lightbox_image = None;
        }
    }

    pub(crate) fn commit_modal(&mut self, ctx: &egui::Context) {
        if !self.commit_modal_open {
            return;
        }
        let branch = self
            .git_status
            .as_ref()
            .filter(|g| g.workdir == self.cfg.workdir)
            .map(|g| g.branch.clone())
            .filter(|b| !b.is_empty())
            .unwrap_or_else(|| "HEAD".to_string());
        let files: Vec<(String, String)> = self
            .git_status
            .as_ref()
            .filter(|g| g.workdir == self.cfg.workdir)
            .map(|g| {
                g.changed
                    .iter()
                    .map(|cf| (cf.rel.clone(), cf.status.clone()))
                    .collect()
            })
            .unwrap_or_default();
        let mut close = false;
        let mut do_commit = false;
        let mut do_draft = false;
        let w = 500.0f32.min(ctx.viewport_rect().width() - 48.0);
        let win = egui::Window::new("commit-modal")
            .title_bar(false)
            .resizable(false)
            .collapsible(false)
            .order(egui::Order::Foreground)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .fixed_size(Vec2::new(w, 0.0))
            .frame(
                Frame::new()
                    .fill(theme().raised)
                    .stroke(Stroke::new(1.0, theme().hair))
                    .corner_radius(CornerRadius::same(theme().r_modal))
                    .inner_margin(Margin::same(22))
                    .shadow(egui::epaint::Shadow {
                        offset: [0, 18],
                        blur: 42,
                        spread: 0,
                        color: theme().shadow,
                    }),
            )
            .show(ctx, |ui| {
                let inner_w = w - 44.0;
                ui.set_width(inner_w);
                // Clean T3 modal header: title + quiet branch badge + close X
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(10.0, 0.0);
                    ui.label(RichText::new("Commit").font(fb(T_TITLE)).color(theme().ink));
                    let bw = (Self::text_w(ui, &branch, mono(T_MONO_CAPTION)) + 28.0).min(180.0);
                    let (br, _) = ui.allocate_exact_size(Vec2::new(bw, 24.0), Sense::hover());
                    ui.painter().rect_filled(
                        br,
                        CornerRadius::same(theme().r_chip),
                        theme().chip_subtle,
                    );
                    stroke_icon(
                        ui.painter(),
                        egui::pos2(br.min.x + 11.0, br.center().y),
                        14.0,
                        Ico::GitBranch,
                        theme().muted,
                    );
                    ui.painter().text(
                        egui::pos2(br.min.x + 22.0, br.center().y),
                        Align2::LEFT_CENTER,
                        ellipsize(ctx, &branch, mono(T_MONO_CAPTION), (bw - 28.0).max(24.0)),
                        mono(T_MONO_CAPTION),
                        theme().soft,
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let (cr, cresp) = ui.allocate_exact_size(Vec2::splat(32.0), Sense::click());
                        let active = cresp.hovered() || cresp.has_focus();
                        if active {
                            ui.painter().rect_filled(
                                cr,
                                CornerRadius::same(theme().r_ctrl),
                                theme().hover_side,
                            );
                        }
                        stroke_icon(
                            ui.painter(),
                            cr.center(),
                            17.0,
                            Ico::X,
                            if active { theme().ink } else { theme().muted },
                        );
                        if cresp.has_focus() {
                            focus_ring(ui, cr, theme().r_ctrl);
                        }
                        if cresp
                            .on_hover_text("Close (Esc)")
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            close = true;
                        }
                    });
                });
                ui.add_space(14.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!(
                            "Files ({}/{})",
                            self.commit_selected.len(),
                            files.len()
                        ))
                        .font(fm(T_SMALL))
                        .color(theme().soft),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(10.0, 0.0);
                        if ui
                            .add(
                                egui::Label::new(
                                    RichText::new("None")
                                        .font(f(T_MICRO))
                                        .color(theme().muted),
                                )
                                .sense(Sense::click()),
                            )
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            self.commit_selected.clear();
                        }
                        if ui
                            .add(
                                egui::Label::new(
                                    RichText::new("All")
                                        .font(fm(T_MICRO))
                                        .color(theme().link_prose),
                                )
                                .sense(Sense::click()),
                            )
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            self.commit_selected = files.iter().map(|(p, _)| p.clone()).collect();
                        }
                    });
                });
                ui.add_space(6.0);
                Frame::new()
                    .fill(theme().bg)
                    .corner_radius(CornerRadius::same(theme().r_ctrl))
                    .inner_margin(Margin::same(5))
                    .show(ui, |ui| {
                        let list_w = (inner_w - 10.0).max(160.0);
                        ui.set_width(list_w);
                        let list_h = if files.is_empty() {
                            36.0
                        } else {
                            (files.len() as f32 * 32.0).clamp(36.0, 160.0)
                        };
                        egui::ScrollArea::vertical()
                            .id_salt("commit-files-scroll")
                            .min_scrolled_height(list_h)
                            .max_height(160.0)
                            .show(ui, |ui| {
                                ui.spacing_mut().item_spacing = Vec2::new(0.0, 2.0);
                                if files.is_empty() {
                                    ui.add_space(8.0);
                                    ui.label(
                                        RichText::new("No changed files.")
                                            .font(f(T_MICRO))
                                            .color(theme().faint),
                                    );
                                    ui.add_space(8.0);
                                }
                                for (idx, (path, status)) in files.iter().enumerate() {
                                    let checked = self.commit_selected.contains(path);
                                    let (r, resp) = ui.allocate_exact_size(
                                        Vec2::new(ui.available_width(), 30.0),
                                        Sense::click(),
                                    );
                                    let hovered = resp.hovered() || resp.has_focus();
                                    if hovered {
                                        ui.painter().rect_filled(
                                            r,
                                            CornerRadius::same(theme().r_chip),
                                            theme().hover_side,
                                        );
                                    }
                                    paint_checkbox(
                                        ui.painter(),
                                        egui::pos2(r.min.x + 15.0, r.center().y),
                                        checked,
                                        hovered,
                                    );
                                    let st_col = match status.as_str() {
                                        "A" | "?" | "??" => theme().ok,
                                        "D" => theme().red,
                                        _ => theme().diff_mod,
                                    };
                                    ui.painter().text(
                                        egui::pos2(r.min.x + 36.0, r.center().y),
                                        Align2::CENTER_CENTER,
                                        status,
                                        mono(T_MONO_CAPTION),
                                        st_col,
                                    );
                                    ui.painter().text(
                                        egui::pos2(r.min.x + 50.0, r.center().y),
                                        Align2::LEFT_CENTER,
                                        ellipsize(
                                            ctx,
                                            path,
                                            mono(T_MONO_CAPTION),
                                            (r.width() - 58.0).max(40.0),
                                        ),
                                        mono(T_MONO_CAPTION),
                                        if checked || hovered {
                                            theme().ink
                                        } else {
                                            theme().muted
                                        },
                                    );
                                    if resp.has_focus() {
                                        focus_ring(ui, r, theme().r_chip);
                                    }
                                    let _ = idx;
                                    if resp
                                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                                        .clicked()
                                    {
                                        if checked {
                                            self.commit_selected.remove(path);
                                        } else {
                                            self.commit_selected.insert(path.clone());
                                        }
                                    }
                                }
                            });
                    });
                ui.add_space(12.0);
                ui.label(
                    RichText::new("Message")
                        .font(fm(T_SMALL))
                        .color(theme().soft),
                );
                ui.add_space(6.0);
                let msg_id = ui.make_persistent_id("commit-msg-input");
                let focused = ui.memory(|m| m.has_focus(msg_id));
                let mresp = Frame::new()
                    .fill(theme().bg)
                    .stroke(Stroke::new(
                        if focused { 1.5 } else { 1.0 },
                        if focused {
                            theme().link
                        } else {
                            theme().input_border
                        },
                    ))
                    .corner_radius(CornerRadius::same(theme().r_ctrl))
                    .inner_margin(Margin::symmetric(12, 10))
                    .show(ui, |ui| {
                        ui.add(
                            egui::TextEdit::multiline(&mut self.commit_message)
                                .id(msg_id)
                                .desired_rows(3)
                                .desired_width((inner_w - 26.0).max(160.0))
                                .font(f(T_SMALL))
                                .text_color(theme().ink)
                                .hint_text(
                                    RichText::new("Describe your changes…")
                                        .font(f(T_SMALL))
                                        .color(theme().faint),
                                )
                                .frame(Frame::NONE),
                        )
                    })
                    .inner;
                if self.commit_focus {
                    mresp.request_focus();
                    self.commit_focus = false;
                }
                ui.add_space(16.0);
                let sel_n = self.commit_selected.len();
                let can_commit = sel_n > 0 && !self.commit_message.trim().is_empty();
                let draft_busy = self.commit_draft_pending;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
                    // Custom vertically-centered T3 checkbox for "No GPG sign"
                    let gpg_lbl = "No GPG sign";
                    let gpg_w = 24.0 + Self::text_w(ui, gpg_lbl, f(T_MICRO)) + 6.0;
                    let (gr, gresp) = ui.allocate_exact_size(Vec2::new(gpg_w, 34.0), Sense::click());
                    let ghov = gresp.hovered() || gresp.has_focus();
                    paint_checkbox(
                        ui.painter(),
                        egui::pos2(gr.min.x + 8.0, gr.center().y),
                        self.commit_unsigned,
                        ghov,
                    );
                    ui.painter().text(
                        egui::pos2(gr.min.x + 24.0, gr.center().y),
                        Align2::LEFT_CENTER,
                        gpg_lbl,
                        f(T_MICRO),
                        if ghov { theme().ink } else { theme().soft },
                    );
                    if gresp.has_focus() {
                        focus_ring(ui, gr, theme().r_ctrl);
                    }
                    if gresp
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        self.commit_unsigned = !self.commit_unsigned;
                    }
                    ui.add_enabled_ui(!draft_busy && sel_n > 0, |ui| {
                        let d_lbl = if draft_busy { "Drafting…" } else { "Draft" };
                        if Self::s_button(ui, "commit-draft", d_lbl, None, false) {
                            do_draft = true;
                        }
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
                        ui.add_enabled_ui(can_commit, |ui| {
                            if Self::s_button(
                                ui,
                                "commit-submit",
                                &format!("Commit ({sel_n})"),
                                None,
                                true,
                            ) {
                                do_commit = true;
                            }
                        });
                        if Self::s_button(ui, "commit-cancel", "Cancel", None, false) {
                            close = true;
                        }
                    });
                });
            });
        let _ = win;
        if close {
            self.commit_modal_open = false;
        } else if do_draft {
            self.draft_commit_message();
        } else if do_commit {
            self.execute_git_commit();
        }
    }

    pub(crate) fn open_new_widget_modal(&mut self) {
        self.new_widget = true;
        self.nw_edit_id = None;
        self.nw_name.clear();
        self.nw_kind = "text".to_string();
        self.nw_scope = "project".to_string();
        self.nw_spec.clear();
        self.nw_error.clear();
        self.nw_test_output = None;
        self.nw_test_pending = false;
        self.nw_focus = true;
    }

    pub(crate) fn new_widget_window(&mut self, ctx: &egui::Context) {
        if !self.new_widget {
            return;
        }
        let editing = self.nw_edit_id.is_some();
        let mut add = false;
        let mut close = false;
        let mut run_test = false;
        let can_submit = !self.nw_name.trim().is_empty() && !self.nw_spec.trim().is_empty();
        let w = 480.0f32.min(ctx.viewport_rect().width() - 48.0);
        let win = egui::Window::new("new-widget")
            .title_bar(false)
            .resizable(false)
            .collapsible(false)
            .order(egui::Order::Foreground)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .fixed_size(Vec2::new(w, 0.0))
            .frame(
                Frame::new()
                    .fill(theme().raised)
                    .stroke(Stroke::new(1.0, theme().hair))
                    .corner_radius(CornerRadius::same(theme().r_modal))
                    .inner_margin(Margin::same(22))
                    .shadow(egui::epaint::Shadow {
                        offset: [0, 18],
                        blur: 42,
                        spread: 0,
                        color: theme().shadow,
                    }),
            )
            .show(ctx, |ui| {
                ui.set_width(w - 44.0);
                let field_w = (w - 44.0 - 76.0).max(160.0);
                if Self::modal_header(
                    ui,
                    if editing { "Edit widget" } else { "New widget" },
                    "nw-close",
                ) {
                    close = true;
                }
                ui.add_space(14.0);
                let mut name_resp = None;
                let mut spec_resp = None;
                let row_label = |ui: &mut egui::Ui, label: &str, row_h: f32| {
                    let (lr, _) = ui.allocate_exact_size(Vec2::new(76.0, row_h), Sense::hover());
                    ui.painter().text(
                        egui::pos2(lr.min.x, lr.center().y),
                        Align2::LEFT_CENTER,
                        label,
                        f(T_SMALL),
                        theme().soft,
                    );
                };
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(0.0, 10.0);
                    // Name row
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::ZERO;
                        row_label(ui, "Name", 38.0);
                        let nid = ui.make_persistent_id("nw-name-input");
                        let focused = ui.memory(|m| m.has_focus(nid));
                        let r = ui.add(
                            egui::TextEdit::singleline(&mut self.nw_name)
                                .id(nid)
                                .hint_text(RichText::new("Git log").font(f(T_UI)).color(theme().muted))
                                .desired_width(field_w.max(120.0))
                                .font(f(T_UI))
                                .text_color(theme().ink)
                                .align(Align2::LEFT_CENTER)
                                .frame(
                                    Frame::new()
                                        .fill(theme().bg)
                                        .stroke(Stroke::new(
                                            1.0,
                                            if focused { theme().link } else { theme().input_border },
                                        ))
                                        .corner_radius(CornerRadius::same(theme().r_ctrl))
                                        .inner_margin(Margin::symmetric(10, 8)),
                                ),
                        );
                        if self.nw_focus {
                            r.request_focus();
                            self.nw_focus = false;
                        }
                        name_resp = Some(r);
                    });
                    // Kind row
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::ZERO;
                        row_label(ui, "Kind", 30.0);
                        let kinds = [("Text", "text"), ("List", "list"), ("File tree", "filetree")];
                        if let Some(k) =
                            Self::s_chip_flow(ui, "nw-kind", &kinds, Some(self.nw_kind.as_str()), field_w)
                        {
                            self.nw_kind = k.to_string();
                            self.nw_test_output = None;
                        }
                    });
                    // Helper description under Kind
                    let helper = match self.nw_kind.as_str() {
                        "filetree" => "Lists files under a folder relative to the project.",
                        "text" => "Shows a file (Markdown or plain text) from the project.",
                        _ => "Runs a quick shell command (2s timeout) and shows stdout/stderr.",
                    };
                    ui.horizontal(|ui| {
                        ui.add_space(76.0);
                        ui.add(
                            egui::Label::new(RichText::new(helper).font(f(T_MICRO)).color(theme().muted))
                                .wrap(),
                        );
                    });
                    // Scope row
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::ZERO;
                        row_label(ui, "Scope", 30.0);
                        let scopes = [("Project", "project"), ("Global", "global")];
                        if let Some(sc) = Self::s_chip_flow(
                            ui,
                            "nw-scope",
                            &scopes,
                            Some(self.nw_scope.as_str()),
                            field_w,
                        ) {
                            self.nw_scope = sc.to_string();
                        }
                    });
                    // Spec row
                    let (label, hint) = match self.nw_kind.as_str() {
                        "filetree" => ("Folder", "src"),
                        "text" => ("File", "README.md"),
                        _ => ("Command", "git log --oneline -5"),
                    };
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::ZERO;
                        row_label(ui, label, 38.0);
                        let sid = ui.make_persistent_id("nw-spec-input");
                        let focused = ui.memory(|m| m.has_focus(sid));
                        spec_resp = Some(
                            ui.add(
                                egui::TextEdit::singleline(&mut self.nw_spec)
                                    .id(sid)
                                    .hint_text(RichText::new(hint).font(f(T_UI)).color(theme().muted))
                                    .desired_width(field_w.max(120.0))
                                    .font(f(T_UI))
                                    .text_color(theme().ink)
                                    .align(Align2::LEFT_CENTER)
                                    .frame(
                                        Frame::new()
                                            .fill(theme().bg)
                                            .stroke(Stroke::new(
                                                1.0,
                                                if focused { theme().link } else { theme().input_border },
                                            ))
                                            .corner_radius(CornerRadius::same(theme().r_ctrl))
                                            .inner_margin(Margin::symmetric(10, 8)),
                                    ),
                            ),
                        );
                    });
                    // Live test preview for list widgets
                    if self.nw_kind == "list" {
                        ui.horizontal(|ui| {
                            ui.add_space(76.0);
                            if self.nw_test_pending {
                                ui.label(
                                    RichText::new("Running preview…")
                                        .font(f(T_MICRO))
                                        .color(theme().muted),
                                );
                            } else if !self.nw_spec.trim().is_empty()
                                && Self::s_button(ui, "nw-test", "Test", None, false)
                            {
                                run_test = true;
                            }
                        });
                        if let Some((ok, ref preview)) = self.nw_test_output {
                            ui.horizontal(|ui| {
                                ui.add_space(76.0);
                                Frame::new()
                                    .fill(theme().bg)
                                    .stroke(Stroke::new(1.0, if ok { theme().hair } else { theme().red }))
                                    .corner_radius(CornerRadius::same(theme().r_ctrl))
                                    .inner_margin(Margin::same(8))
                                    .show(ui, |ui| {
                                        ui.set_width((field_w - 16.0).max(120.0));
                                        let shown = truncate(
                                            if preview.trim().is_empty() {
                                                "(no output)"
                                            } else {
                                                preview
                                            },
                                            400,
                                        );
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(shown)
                                                    .font(mono(T_MONO_MICRO))
                                                    .color(if ok { theme().muted } else { theme().red }),
                                            )
                                            .wrap(),
                                        );
                                    });
                            });
                        }
                    }
                    // Reserved error slot
                    let (er, _) = ui.allocate_exact_size(
                        Vec2::new(ui.available_width(), 22.0),
                        Sense::hover(),
                    );
                    if !self.nw_error.is_empty() {
                        ui.painter().text(
                            egui::pos2(er.min.x + 76.0, er.center().y),
                            Align2::LEFT_CENTER,
                            ellipsize(ctx, &self.nw_error, f(T_SMALL), field_w),
                            f(T_SMALL),
                            theme().red,
                        );
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
                        ui.add_enabled_ui(can_submit, |ui| {
                            if Self::s_button(
                                ui,
                                "nw-add",
                                if editing { "Save" } else { "Add" },
                                None,
                                true,
                            ) && can_submit
                            {
                                add = true;
                            }
                        });
                        if Self::s_button(ui, "nw-cancel", "Cancel", None, false) {
                            close = true;
                        }
                    });
                    let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
                    let submitted = name_resp.as_ref().map(|r| r.lost_focus()).unwrap_or(false)
                        || spec_resp.as_ref().map(|r| r.lost_focus()).unwrap_or(false);
                    if enter && submitted && can_submit {
                        add = true;
                    }
                    let edited = name_resp.as_ref().map(|r| r.changed()).unwrap_or(false)
                        || spec_resp.as_ref().map(|r| r.changed()).unwrap_or(false);
                    if edited {
                        self.nw_error.clear();
                    }
                });
            });
        let _ = win;
        if run_test {
            self.nw_test_pending = true;
            self.nw_test_output = None;
            let tx = self.nw_test_tx.clone();
            let workdir = self.cfg.workdir.clone();
            let spec = self.nw_spec.trim().to_string();
            thread::spawn(move || {
                let res = super::right_panel::run_list_command(&workdir, &spec);
                let _ = tx.send(res);
            });
        }
        if add {
            let old_id = self.nw_edit_id.clone();
            let name = self.nw_name.trim().to_string();
            let id = agent::widget_slug(&name);
            let clash = self.custom.iter().any(|w| {
                let wid = w.get_str("id").unwrap_or("");
                wid == id && old_id.as_deref() != Some(wid)
            });
            if id.is_empty() {
                self.nw_error = "Name needs at least one letter or digit".to_string();
            } else if clash {
                self.nw_error =
                    "A widget with this name already exists — pick another name".to_string();
            } else {
                let mut args = vec![(
                    "action".into(),
                    Value::str(if old_id.is_some() { "update" } else { "create" }),
                )];
                if let Some(old) = &old_id {
                    args.push(("name".into(), Value::str(old.clone())));
                    args.push(("new_name".into(), Value::str(name.clone())));
                } else {
                    args.push(("name".into(), Value::str(name.clone())));
                }
                args.push(("kind".into(), Value::str(self.nw_kind.clone())));
                args.push(("scope".into(), Value::str(self.nw_scope.clone())));
                let spec = self.nw_spec.trim().to_string();
                match self.nw_kind.as_str() {
                    "filetree" => args.push(("root".into(), Value::str(spec))),
                    "text" => args.push(("file".into(), Value::str(spec))),
                    _ => args.push(("cmd".into(), Value::str(spec))),
                }
                let active_project = fs::canonicalize(&self.cfg.workdir)
                    .unwrap_or_else(|_| self.cfg.workdir.clone())
                    .display()
                    .to_string();
                let out = agent::handle_widget_tool_for_project(
                    &Value::obj(args),
                    Some(&active_project),
                );
                if out.starts_with("error:") {
                    self.nw_error = out.trim_start_matches("error: ").to_string();
                } else {
                    self.nw_error.clear();
                    self.custom = agent::load_custom_widgets();
                    self.widgets_mtime = super::mtime_of(&agent::widgets_path());
                    self.list_cache.clear();
                    self.io_cache.clear();
                    self.dir_cache.clear();
                    self.nw_name.clear();
                    self.nw_spec.clear();
                    self.nw_edit_id = None;
                    self.nw_test_output = None;
                    close = true;
                }
            }
        }
        if close {
            self.new_widget = false;
            self.nw_edit_id = None;
            self.nw_test_output = None;
            self.nw_test_pending = false;
        }
    }
}
