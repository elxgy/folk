// Centralized GPUI modal overlays (Command Palette, Goal, Widget Agent, Widget Editor,
// Commit, Add Project, Thread Dialogs, Image Lightbox) and aligned top-right Toast stack.
use crate::gui::app::{AddProjectOrigin, FolkApp, PaletteAction, ProjectPathState, RpTab};
use crate::gui::modals::new_widget::{
    GPU_VRAM_COMMAND, GPU_VRAM_LAYOUT, START_LAYOUT, SYSTEM_COMMAND, SYSTEM_LAYOUT,
};
use crate::gui::persistence::{
    load_sessions, project_name, session_cwd, session_is_no_project, session_title,
    write_session_meta_no_project, write_session_meta_title,
};
use crate::gui::right_panel::widget_ui::render_native_view;
use crate::gui::root::FolkRoot;
use crate::gui::theme::{
    icon, spx as px, with_alpha, Ico, Theme, MONO_FONT, T_CAPTION, T_MICRO, T_SMALL, T_UI, UI_FONT,
};
use crate::gui::ui_kit::{
    arc_spinner, btn, btn_compact, btn_destructive, checkbox_box, hairline_h, icon_btn, modal_card,
    popup_shadows, ScrollbarTarget,
};
use folk::agent::{self, GoalRunMode, GoalStatus};
use folk::json::{self, Value};
use gpui::{
    div, img, prelude::*, AnyElement, Context, FontWeight, ObjectFit, SharedString,
};
use std::path::Path;

impl FolkRoot {
    /// Clean, unobstructed top-right toast stack anchored inside the main workspace lane
    /// (clear of the header, right panel Context card, and bottom composer Send button).
    pub(crate) fn render_toasts(
        &self,
        rp_shown: bool,
        rp_w: f32,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if self.app.toasts.is_empty() {
            return None;
        }
        let right_inset = if rp_shown { rp_w + 16.0 } else { 16.0 };
        let mut stack = div()
            .absolute()
            .top(px(56.0))
            .right(px(right_inset))
            .flex()
            .flex_col()
            .items_end()
            .gap(px(8.0));
        for (i, toast) in self.app.toasts.iter().enumerate() {
            let dot_col = if toast.is_error { t.red } else { t.ok };
            stack = stack.child(
                div()
                    .id(SharedString::from(format!("toast-{i}")))
                    .max_w(px(360.0))
                    .overflow_hidden()
                    .px(px(12.0))
                    .py(px(8.0))
                    .rounded(px(t.r_card))
                    .bg(t.raised)
                    .border_1()
                    .border_color(with_alpha(
                        t.input_border,
                        if t.is_light { 155 } else { 120 },
                    ))
                    .shadow(popup_shadows(t))
                    .cursor_pointer()
                    .occlude()
                    .flex()
                    .items_start()
                    .gap(px(8.0))
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            if i < this.app.toasts.len() {
                                this.app.toasts.remove(i);
                                cx.notify();
                            }
                        }),
                    )
                    .child(
                        div()
                            .mt(px(5.5))
                            .size(px(7.0))
                            .rounded(px(99.0))
                            .flex_shrink_0()
                            .bg(dot_col),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .whitespace_normal()
                            .text_size(px(T_SMALL))
                            .line_height(px(18.0))
                            .text_color(t.ink)
                            .child(SharedString::from(toast.msg.clone())),
                    ),
            );
        }
        Some(stack.into_any_element())
    }

    /// Centralized modal scrim + active modal stack (topmost dismissed on outside click).
    pub(crate) fn render_modals(
        &mut self,
        vw: f32,
        vh: f32,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.app.has_any_modal() {
            return None;
        }
        let mut scrim = div()
            .id("modal-scrim")
            .absolute()
            .inset_0()
            .occlude()
            .bg(t.scrim)
            .flex()
            .items_center()
            .justify_center()
            .p(px(20.0))
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.dismiss_top_modal();
                    cx.notify();
                }),
            );

        // Render highest-priority active modal cleanly centered
        if self.app.add_project.open {
            scrim = scrim.child(self.render_add_project_modal(t, cx));
        } else if self.app.attach_picker.open {
            scrim = scrim.child(self.render_attach_picker_modal(t, cx));
        } else if self.app.dialogs.confirm_delete.is_some()
            || self.app.dialogs.confirm_undo.is_some()
            || self.app.dialogs.confirm_revert.is_some()
            || self.app.dialogs.rename_target.is_some()
        {
            scrim = scrim.child(self.render_thread_dialog_modal(t, cx));
        } else if self.app.commit.open {
            scrim = scrim.child(self.render_commit_modal(t, cx));
        } else if self.app.lightbox_image.is_some() {
            scrim = scrim.child(self.render_lightbox_modal(vw, vh, t, cx));
        } else if self.app.dialogs.goal_modal.is_some() {
            scrim = scrim.child(self.render_goal_modal(t, cx));
        } else if self.app.dialogs.widget_agent_request.is_some() {
            scrim = scrim.child(self.render_widget_agent_modal(t, cx));
        } else if self.app.widget_editor.open {
            scrim = scrim.child(self.render_widget_editor_modal(vh, t, cx));
        } else if self.app.palette.open {
            scrim = scrim.child(self.render_palette_modal(vw, t, cx));
        } else if self.app.settings.open {
            scrim = scrim.child(self.render_settings_modal(vw, vh, t, cx));
            if let Some(op) = self.render_oracle_picker_overlay(t, cx) {
                scrim = scrim.child(op);
            }
        }

        Some(scrim.into_any_element())
    }

    fn dismiss_top_modal(&mut self) {
        if self.app.add_project.open {
            self.app.add_project.open = false;
        } else if self.app.attach_picker.open {
            self.app.close_attach_picker();
        } else if self.app.dialogs.confirm_delete.is_some() {
            self.app.dialogs.confirm_delete = None;
        } else if self.app.dialogs.confirm_undo.is_some() {
            self.app.dialogs.confirm_undo = None;
        } else if self.app.dialogs.confirm_revert.is_some() {
            self.app.dialogs.confirm_revert = None;
        } else if self.app.dialogs.rename_target.is_some() {
            self.app.dialogs.rename_target = None;
        } else if self.app.commit.open {
            self.app.commit.open = false;
        } else if self.app.lightbox_image.is_some() {
            self.app.lightbox_image = None;
        } else if self.app.dialogs.goal_modal.is_some() {
            self.app.close_goal_modal();
        } else if self.app.dialogs.widget_agent_request.is_some() {
            self.app.close_widget_agent_request();
        } else if self.app.widget_editor.open {
            self.app.close_widget_modal();
        } else if self.app.palette.open {
            self.app.palette.open = false;
            self.app.composer.want_focus = true;
        } else if self.app.settings.open {
            self.app.close_settings();
        }
    }

    fn modal_hdr(
        &self,
        title: &'static str,
        close_id: &'static str,
        t: Theme,
        on_close: impl Fn(&gpui::MouseDownEvent, &mut gpui::Window, &mut gpui::App) + 'static,
    ) -> AnyElement {
        div()
            .w_full()
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .text_size(px(T_UI))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.ink)
                    .child(title),
            )
            .child(
                icon_btn(close_id, Ico::X, 26.0, 14.0, false, false, t)
                    .on_mouse_down(gpui::MouseButton::Left, on_close),
            )
            .into_any_element()
    }

    // 1. Command Palette (Ctrl+K)
    pub(crate) fn filtered_palette_entries(&self) -> Vec<(Ico, String, String, PaletteAction)> {
        let q = self.app.palette.query.trim().to_lowercase();
        let mut entries: Vec<(Ico, String, String, PaletteAction)> = vec![
            (Ico::Plus, "New thread".into(), "Ctrl+N".into(), PaletteAction::NewThread),
            (Ico::CircleDot, "New thread without project".into(), "No project".into(), PaletteAction::NewThreadNoProject),
            (Ico::CircleDot, "Start autonomous goal".into(), "/goal".into(), PaletteAction::OpenGoal),
            (Ico::SquarePen, "Build or edit widget with agent".into(), "/widget".into(), PaletteAction::WidgetWithAgent),
            (Ico::LayoutGrid, "Open widget editor".into(), "Widgets".into(), PaletteAction::NewWidget),
            (Ico::FileDiff, "Toggle Changes tab".into(), "Workspace".into(), PaletteAction::ToggleChangesView),
            (Ico::Terminal, "Toggle integrated terminal".into(), "Ctrl+J".into(), PaletteAction::ToggleTerminal),
            (Ico::ArrowUpRight, "Open external terminal".into(), "Workspace".into(), PaletteAction::OpenTerminal),
            (Ico::Sidebar, "Toggle sidebar".into(), "Ctrl+B".into(), PaletteAction::ToggleSidebar),
            (Ico::Panel, "Toggle workspace panel".into(), "Ctrl+Shift+B".into(), PaletteAction::ToggleRightPanel),
            (Ico::Search, "Find in thread".into(), "Ctrl+F".into(), PaletteAction::FindInThread),
            (Ico::GitBranch, "Branch current thread".into(), "/branch".into(), PaletteAction::BranchThread),
            (Ico::Bookmark, "Toggle stashed drafts".into(), "/stash".into(), PaletteAction::ToggleStash),
            (Ico::Refresh, "Compact conversation context".into(), "/compact".into(), PaletteAction::CompactContext),
            (Ico::ArrowUpRight, "Plan with Oracle".into(), "/oracle-plan".into(), PaletteAction::PlanWithOracle),
            (Ico::Shield, "Save git checkpoint".into(), "/checkpoint".into(), PaletteAction::Checkpoint),
            (Ico::Plus, "Attach file…".into(), "Composer".into(), PaletteAction::AttachFile),
            (Ico::Refresh, "Cycle multi-pass mode".into(), "/passes".into(), PaletteAction::CycleLoopMode),
            (Ico::FolderPlus, "Add project…".into(), "Projects".into(), PaletteAction::AddProject),
            (Ico::Sliders, "Toggle dark / light mode".into(), "Appearance".into(), PaletteAction::ToggleAppearance),
        ];
        if !self.app.no_project_active {
            entries.push((
                Ico::Gear,
                "Project settings".into(),
                "Current project".into(),
                PaletteAction::OpenProjectSettings(self.app.cfg.workdir.display().to_string()),
            ));
        }
        entries.push((
            Ico::Gear,
            "Settings".into(),
            "Ctrl+,".into(),
            PaletteAction::OpenSettings(0),
        ));
        for th in &self.app.theme_ui.themes {
            entries.push((
                Ico::Sliders,
                format!("Theme: {}", th.display_name(self.app.theme_ui.appearance)),
                th.subtitle.clone(),
                PaletteAction::SelectTheme(th.id.clone()),
            ));
        }
        for p in &self.app.projects {
            entries.push((
                Ico::Folder,
                format!("Switch project: {}", project_name(Some(p))),
                p.clone(),
                PaletteAction::SwitchProject(p.clone()),
            ));
        }
        for (sd, title, _) in self.app.sessions.iter().take(12) {
            let lbl = if title.trim().is_empty() {
                session_title(sd).unwrap_or_else(|| "Untitled".into())
            } else {
                title.clone()
            };
            entries.push((
                Ico::FileText,
                lbl,
                "Thread".into(),
                PaletteAction::OpenSession(sd.clone()),
            ));
        }

        entries
            .into_iter()
            .filter(|(_, title, sub, _)| {
                q.is_empty()
                    || title.to_lowercase().contains(&q)
                    || sub.to_lowercase().contains(&q)
            })
            .take(14)
            .collect()
    }

    fn render_palette_modal(&self, vw: f32, t: Theme, cx: &mut Context<Self>) -> AnyElement {
        let filtered = self.filtered_palette_entries();

        let sel = self.app.palette.sel.min(filtered.len().saturating_sub(1));
        let mut list = div().flex().flex_col().gap(px(2.0));
        for (i, (ico, title, sub, act)) in filtered.into_iter().enumerate() {
            let active = i == sel;
            list = list.child(
                div()
                    .id(SharedString::from(format!("pal-item-{i}")))
                    .h(px(34.0))
                    .px(px(10.0))
                    .rounded(px(t.r_ctrl))
                    .cursor_pointer()
                    .bg(if active { t.sel_side } else { gpui::transparent_black() })
                    .hover(|s| s.bg(if active { t.sel_side } else { t.hover_side }))
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.run_palette_action(act.clone(), vw);
                            cx.notify();
                        }),
                    )
                    .child(icon(ico, 14.0, if active { t.ink } else { t.muted }))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(T_SMALL))
                            .text_color(if active { t.ink } else { t.soft })
                            .child(SharedString::from(title)),
                    )
                    .child(
                        div()
                            .font_family(MONO_FONT)
                            .text_size(px(T_CAPTION))
                            .text_color(t.faint)
                            .child(SharedString::from(sub)),
                    ),
            );
        }

        modal_card(540.0, t)
            .id("palette-modal")
            .p(px(12.0))
            .gap(px(8.0))
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .h(px(36.0))
                    .px(px(10.0))
                    .rounded(px(t.r_ctrl))
                    .bg(t.bg)
                    .border_1()
                    .border_color(with_alpha(
                        t.input_border,
                        if t.is_light { 135 } else { 90 },
                    ))
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(icon(Ico::Search, 15.0, t.muted))
                    .child(div().flex_1().min_w_0().child(self.palette_input.clone())),
            )
            .child(
                div()
                    .relative()
                    .w_full()
                    .child(
                        div()
                            .id("pal-scroll")
                            .max_h(px(360.0))
                            .overflow_y_scroll()
                            .track_scroll(&self.scroll_palette)
                            .child(list),
                    )
                    .when_some(
                        self.render_vscrollbar(ScrollbarTarget::Palette, t, cx),
                        |d, sb| d.child(sb),
                    ),
            )
            .into_any_element()
    }

    pub(crate) fn run_palette_action(&mut self, act: PaletteAction, vw: f32) {
        self.app.palette.open = false;
        match act {
            PaletteAction::NewThread => {
                if self.app.no_project_active || self.app.projects.is_empty() {
                    let _ = self.app.open_new_no_project_thread();
                } else {
                    let p = FolkApp::canonical_project_key(&self.app.cfg.workdir);
                    let _ = self.app.open_new_thread(&p);
                }
            }
            PaletteAction::NewThreadNoProject => {
                let _ = self.app.open_new_no_project_thread();
            }
            PaletteAction::ToggleSidebar => {
                self.app.toggle_project_sidebar(vw);
            }
            PaletteAction::ToggleRightPanel => self.app.toggle_workspace_panel(vw),
            PaletteAction::ToggleChangesView => {
                self.app.show_workspace_panel(vw);
                self.app.set_rp_tab(RpTab::Changes);
            }
            PaletteAction::ToggleTerminal => {
                self.app.toggle_terminal();
            }
            PaletteAction::OpenTerminal => {
                if let Err(e) = crate::gui::right_panel::spawn_terminal_in(&self.app.cfg.workdir) {
                    self.app.toast(&e, true);
                }
            }
            PaletteAction::FindInThread => self.app.thread_find.open = true,
            PaletteAction::BranchThread => self.app.branch_current_session(None),
            PaletteAction::ToggleStash => {
                self.app.composer.stash_popup_open = !self.app.composer.stash_popup_open;
            }
            PaletteAction::CompactContext => {
                self.app.run_slash_command("/compact");
            }
            PaletteAction::OpenGoal => self.app.open_goal_modal(None),
            PaletteAction::PlanWithOracle => {
                self.app.composer.input = "/oracle-plan ".to_string();
                self.app.composer.cursor_end = true;
                self.app.composer.want_focus = true;
            }
            PaletteAction::Checkpoint => {
                self.app.run_slash_command("/checkpoint");
            }
            PaletteAction::OpenSettings(tab) => {
                self.app.open_settings();
                self.app.settings.tab = tab;
            }
            PaletteAction::OpenProjectSettings(p) => self.app.open_project_settings(&p),
            PaletteAction::ToggleAppearance => {
                let next = self.app.theme_ui.appearance.toggle();
                let tid = self.app.theme_ui.theme_id.clone();
                self.app.apply_theme(&tid, next, true);
            }
            PaletteAction::SelectTheme(id) => {
                let app_mode = self.app.theme_ui.appearance;
                self.app.apply_theme(&id, app_mode, true);
            }
            PaletteAction::AttachFile => self.app.open_attach_picker(),
            PaletteAction::CycleLoopMode => {
                let wd = self.app.cfg.workdir.clone();
                let (cur, _) = self.app.effective_loop_mode_for(&wd);
                self.app.set_active_loop_mode(cur.next());
            }
            PaletteAction::AddProject => self.app.open_add_project(AddProjectOrigin::Sidebar),
            PaletteAction::WidgetWithAgent => self.app.open_widget_agent_request(None),
            PaletteAction::NewWidget => self.app.open_new_widget_modal(),
            PaletteAction::OpenSession(sd) => self.app.open_session(&sd),
            PaletteAction::SwitchProject(p) => {
                let _ = self.app.open_new_thread(&p);
            }
        }
    }

    // 2. Autonomous Goal modal (/goal)
    fn render_goal_modal(&self, t: Theme, cx: &mut Context<Self>) -> AnyElement {
        let Some(req) = self.app.dialogs.goal_modal.as_ref() else {
            return div().into_any_element();
        };
        let oracle_enabled = self.app.cfg.oracle.is_enabled();
        let oracle_label = self.app.cfg.oracle.model_display();
        let checked = oracle_enabled && req.use_oracle;
        let resumable = self
            .app
            .cfg
            .session_dir
            .as_deref()
            .and_then(agent::load_goal_state)
            .filter(|g| matches!(g.status, GoalStatus::Paused | GoalStatus::Blocked))
            .is_some();
        let valid = !req.objective.trim().is_empty();
        let err = req.error.clone();

        modal_card(500.0, t)
            .id("goal-modal")
            .gap(px(10.0))
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(self.modal_hdr(
                "Autonomous goal",
                "goal-x",
                t,
                cx.listener(|this, _, _, cx| {
                    this.app.close_goal_modal();
                    cx.notify();
                }),
            ))
            .child(
                div()
                    .text_size(px(T_CAPTION))
                    .text_color(t.muted)
                    .child("Runs in an isolated git worktree (wt-goal) across fresh-context passes until real implementation analysis verifies every acceptance criterion."),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(div().text_size(px(T_CAPTION)).text_color(t.muted).child("Goal objective"))
                    .child(
                        div()
                            .rounded(px(t.r_ctrl))
                            .bg(t.bg)
                            .border_1()
                            .border_color(with_alpha(
                                t.input_border,
                                if t.is_light { 135 } else { 90 },
                            ))
                            .p(px(9.0))
                            .child(self.goal_obj_input.clone()),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        div()
                            .text_size(px(T_CAPTION))
                            .text_color(t.muted)
                            .child("Verification command (optional)"),
                    )
                    .child(
                        div()
                            .h(px(32.0))
                            .px(px(9.0))
                            .rounded(px(t.r_ctrl))
                            .bg(t.bg)
                            .border_1()
                            .border_color(with_alpha(
                                t.input_border,
                                if t.is_light { 135 } else { 90 },
                            ))
                            .flex()
                            .items_center()
                            .child(self.goal_check_input.clone()),
                    ),
            )
            .child(
                div()
                    .id("goal-oracle-toggle")
                    .when(oracle_enabled, |d| d.cursor_pointer())
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            if oracle_enabled {
                                if let Some(g) = this.app.dialogs.goal_modal.as_mut() {
                                    g.use_oracle = !g.use_oracle;
                                }
                                cx.notify();
                            }
                        }),
                    )
                    .child(checkbox_box(checked, t))
                    .child(
                        div()
                            .text_size(px(T_CAPTION))
                            .text_color(if oracle_enabled { t.soft } else { t.faint })
                            .child(SharedString::from(if oracle_enabled {
                                format!("Use Oracle ({oracle_label}) for plan, unblock & audit")
                            } else {
                                "Oracle disabled (enable in Settings › Model & server)".to_string()
                            })),
                    ),
            )
            .when_some(err, |d, e| {
                d.child(div().text_size(px(T_CAPTION)).text_color(t.red).child(SharedString::from(e)))
            })
            .child(
                div()
                    .pt(px(4.0))
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(px(8.0))
                    .child(btn("goal-cancel", "Cancel", None, false, true, t).on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.app.close_goal_modal();
                            cx.notify();
                        }),
                    ))
                    .when(resumable, |d| {
                        d.child(
                            btn("goal-resume", "Resume saved", Some(Ico::Refresh), false, true, t)
                                .on_mouse_down(
                                    gpui::MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.app.close_goal_modal();
                                        this.app.start_goal_run(GoalRunMode::Resume);
                                        cx.notify();
                                    }),
                                ),
                        )
                    })
                    .child(btn("goal-start", "Start goal", Some(Ico::ArrowUp), true, valid, t).on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.app.submit_goal_modal();
                            cx.notify();
                        }),
                    )),
            )
            .into_any_element()
    }

    // 3. Widget Agent modal (/widget)
    fn render_widget_agent_modal(&self, t: Theme, cx: &mut Context<Self>) -> AnyElement {
        let Some(req) = self.app.dialogs.widget_agent_request.as_ref() else {
            return div().into_any_element();
        };
        let widgets = self.app.widget_agent_choices();
        let target = req.target.clone();
        let valid = !req.instructions.trim().is_empty();
        let err = req.error.clone();

        let mut chips = div().flex().flex_wrap().gap(px(5.0)).child(
            div()
                .id("wa-tgt-new")
                .h(px(24.0))
                .px(px(8.0))
                .rounded(px(t.r_chip))
                .cursor_pointer()
                .bg(if target.is_none() { t.sel_side } else { t.bg })
                .flex()
                .items_center()
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        if let Some(w) = this.app.dialogs.widget_agent_request.as_mut() {
                            w.target = None;
                        }
                        cx.notify();
                    }),
                )
                .child(
                    div()
                        .text_size(px(T_CAPTION))
                        .text_color(if target.is_none() { t.ink } else { t.muted })
                        .child("New widget"),
                ),
        );
        for (i, w) in widgets.iter().enumerate() {
            if let Some(id) = w.get_str("id") {
                let name = w.get_str("name").unwrap_or(id).to_string();
                let active = target.as_deref() == Some(id);
                let id_pick = id.to_string();
                chips = chips.child(
                    div()
                        .id(SharedString::from(format!("wa-tgt-{i}")))
                        .h(px(24.0))
                        .px(px(8.0))
                        .rounded(px(t.r_chip))
                        .cursor_pointer()
                        .bg(if active { t.sel_side } else { t.bg })
                        .flex()
                        .items_center()
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                if let Some(wr) = this.app.dialogs.widget_agent_request.as_mut() {
                                    wr.target = Some(id_pick.clone());
                                }
                                cx.notify();
                            }),
                        )
                        .child(
                            div()
                                .text_size(px(T_CAPTION))
                                .text_color(if active { t.ink } else { t.muted })
                                .child(SharedString::from(name)),
                        ),
                );
            }
        }

        modal_card(480.0, t)
            .id("widget-agent-modal")
            .gap(px(10.0))
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(self.modal_hdr(
                "Ask agent to build or edit widget",
                "wa-x",
                t,
                cx.listener(|this, _, _, cx| {
                    this.app.close_widget_agent_request();
                    cx.notify();
                }),
            ))
            .child(chips)
            .child(
                div()
                    .rounded(px(t.r_ctrl))
                    .bg(t.bg)
                    .border_1()
                    .border_color(with_alpha(
                        t.input_border,
                        if t.is_light { 135 } else { 90 },
                    ))
                    .p(px(9.0))
                    .child(self.widget_agent_input.clone()),
            )
            .when_some(err, |d, e| {
                d.child(div().text_size(px(T_CAPTION)).text_color(t.red).child(SharedString::from(e)))
            })
            .child(
                div()
                    .pt(px(4.0))
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(px(8.0))
                    .child(btn("wa-cancel", "Cancel", None, false, true, t).on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.app.close_widget_agent_request();
                            cx.notify();
                        }),
                    ))
                    .child(btn("wa-send", "Ask agent", Some(Ico::ArrowUp), true, valid, t).on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.app.submit_widget_agent_request();
                            cx.notify();
                        }),
                    )),
            )
            .into_any_element()
    }

    // 4. Widget Editor modal (with live GPU preview)
    fn render_widget_editor_modal(&mut self, vh: f32, t: Theme, cx: &mut Context<Self>) -> AnyElement {
        let editing = self.app.widget_editor.edit_id.is_some();
        let kind = self.app.widget_editor.kind.clone();
        let scope = self.app.widget_editor.scope.clone();
        let file_mode = self.app.widget_editor.file_mode;
        let refresh_secs = self.app.widget_editor.refresh_secs;
        let err = self.app.widget_editor.error.clone();
        let test_pending = self.app.widget_editor.test_pending;
        let test_output = self.app.widget_editor.test_output.clone();
        let phase = self.spinner_phase();

        // Live GPU preview (or inline validation error) when kind == "ui"
        let preview_el: Option<AnyElement> = if kind == "ui" {
            let parsed_res: Result<Value, String> = if self.app.widget_editor.file_mode {
                let wd = self.app.cfg.workdir.clone();
                let is_g = scope == "global";
                let spec = self.app.widget_editor.spec.clone();
                self.app
                    .rp
                    .native_widgets
                    .file_preview(&wd, is_g, &spec)
                    .cloned()
                    .ok_or_else(|| "Layout file could not be loaded or is invalid JSON".to_string())
            } else {
                json::parse(&self.app.widget_editor.spec)
                    .map_err(|e| format!("Layout JSON error: {e}"))
                    .and_then(|v| {
                        agent::validate_widget_view(&v)?;
                        Ok(v)
                    })
            };
            let sample_data = test_output
                .as_ref()
                .filter(|(ok, _)| *ok)
                .and_then(|(_, out)| json::parse(out).ok())
                .unwrap_or(Value::Null);
            Some(match parsed_res {
                Ok(view) => {
                    let mut no_svg = |_: &str| None;
                    div()
                        .w_full()
                        .rounded(px(t.r_card))
                        .bg(t.bg)
                        .p(px(10.0))
                        .child(render_native_view(
                            "editor-preview",
                            &view,
                            &sample_data,
                            false,
                            t,
                            &mut no_svg,
                            cx,
                            &|_, _, _| {},
                        ))
                        .into_any_element()
                }
                Err(val_err) => div()
                    .w_full()
                    .rounded(px(t.r_card))
                    .bg(with_alpha(t.red, 18))
                    .border_1()
                    .border_color(with_alpha(t.red, 90))
                    .px(px(10.0))
                    .py(px(8.0))
                    .text_size(px(T_CAPTION))
                    .text_color(t.red)
                    .whitespace_normal()
                    .child(SharedString::from(val_err))
                    .into_any_element(),
            })
        } else {
            None
        };

        let kind_tab = |id: &'static str, lbl: &'static str, k: &'static str, cx: &mut Context<Self>| {
            let active = kind == k;
            div()
                .id(id)
                .flex_1()
                .h_full()
                .rounded(px(t.r_chip))
                .cursor_pointer()
                .bg(if active { t.sel_side } else { gpui::transparent_black() })
                .hover(move |s| s.bg(if active { t.sel_side } else { t.hover_side }))
                .flex()
                .items_center()
                .justify_center()
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        this.app.widget_editor.kind = k.to_string();
                        if k == "ui" && this.app.widget_editor.spec.trim().is_empty() {
                            this.app.widget_editor.spec = START_LAYOUT.to_string();
                        }
                        cx.notify();
                    }),
                )
                .child(
                    div()
                        .text_size(px(T_MICRO))
                        .font_weight(if active {
                            FontWeight::MEDIUM
                        } else {
                            FontWeight::NORMAL
                        })
                        .text_color(if active { t.ink } else { t.muted })
                        .child(lbl),
                )
        };

        let body = div()
            .id("we-body-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex_1()
                            .h(px(32.0))
                            .p(px(3.0))
                            .rounded(px(t.r_ctrl))
                            .bg(t.bg)
                            .flex()
                            .items_center()
                            .gap(px(2.0))
                            .child(kind_tab("we-k-ui", "Custom UI", "ui", cx))
                            .child(kind_tab("we-k-list", "Live command", "list", cx))
                            .child(kind_tab("we-k-text", "Pinned note", "text", cx)),
                    )
                    .child(
                        div()
                            .h(px(32.0))
                            .p(px(3.0))
                            .rounded(px(t.r_ctrl))
                            .bg(t.bg)
                            .flex()
                            .items_center()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .id("we-sc-proj")
                                    .h_full()
                                    .px(px(10.0))
                                    .rounded(px(t.r_chip))
                                    .cursor_pointer()
                                    .bg(if scope == "project" {
                                        t.sel_side
                                    } else {
                                        gpui::transparent_black()
                                    })
                                    .hover(|s| {
                                        s.bg(if scope == "project" {
                                            t.sel_side
                                        } else {
                                            t.hover_side
                                        })
                                    })
                                    .flex()
                                    .items_center()
                                    .on_mouse_down(
                                        gpui::MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            this.app.widget_editor.scope = "project".into();
                                            cx.notify();
                                        }),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(T_MICRO))
                                            .font_weight(if scope == "project" {
                                                FontWeight::MEDIUM
                                            } else {
                                                FontWeight::NORMAL
                                            })
                                            .text_color(if scope == "project" {
                                                t.ink
                                            } else {
                                                t.muted
                                            })
                                            .child("Project"),
                                    ),
                            )
                            .child(
                                div()
                                    .id("we-sc-glob")
                                    .h_full()
                                    .px(px(10.0))
                                    .rounded(px(t.r_chip))
                                    .cursor_pointer()
                                    .bg(if scope == "global" {
                                        t.sel_side
                                    } else {
                                        gpui::transparent_black()
                                    })
                                    .hover(|s| {
                                        s.bg(if scope == "global" {
                                            t.sel_side
                                        } else {
                                            t.hover_side
                                        })
                                    })
                                    .flex()
                                    .items_center()
                                    .on_mouse_down(
                                        gpui::MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            this.app.widget_editor.scope = "global".into();
                                            cx.notify();
                                        }),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(T_MICRO))
                                            .font_weight(if scope == "global" {
                                                FontWeight::MEDIUM
                                            } else {
                                                FontWeight::NORMAL
                                            })
                                            .text_color(if scope == "global" {
                                                t.ink
                                            } else {
                                                t.muted
                                            })
                                            .child("Global"),
                                    ),
                            ),
                    ),
            )
            // Quick templates
            .when(!editing, |d| {
                d.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(8.0))
                        .child(
                            btn_compact("we-tpl-gpu", "GPU & VRAM", None, false, t).on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.app.widget_editor.name = "GPU & VRAM".into();
                                    this.app.widget_editor.kind = "ui".into();
                                    this.app.widget_editor.scope = "global".into();
                                    this.app.widget_editor.spec = GPU_VRAM_LAYOUT.into();
                                    this.app.widget_editor.command = GPU_VRAM_COMMAND.into();
                                    this.app.widget_editor.refresh_secs = 5;
                                    this.app.widget_editor.file_mode = false;
                                    cx.notify();
                                }),
                            ),
                        )
                        .child(
                            btn_compact("we-tpl-sys", "System monitor", None, false, t)
                                .on_mouse_down(
                                    gpui::MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.app.widget_editor.name = "System monitor".into();
                                        this.app.widget_editor.kind = "ui".into();
                                        this.app.widget_editor.scope = "global".into();
                                        this.app.widget_editor.spec = SYSTEM_LAYOUT.into();
                                        this.app.widget_editor.command = SYSTEM_COMMAND.into();
                                        this.app.widget_editor.refresh_secs = 5;
                                        this.app.widget_editor.file_mode = false;
                                        cx.notify();
                                    }),
                                ),
                        ),
                )
            })
            .when_some(preview_el, |d, pv| d.child(pv))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(div().text_size(px(T_CAPTION)).text_color(t.muted).child("Name"))
                    .child(
                        div()
                            .h(px(32.0))
                            .px(px(9.0))
                            .rounded(px(t.r_ctrl))
                            .bg(t.bg)
                            .border_1()
                            .border_color(with_alpha(
                                t.input_border,
                                if t.is_light { 135 } else { 90 },
                            ))
                            .flex()
                            .items_center()
                            .child(self.we_name_input.clone()),
                    ),
            )
            .when(kind == "ui" || kind == "text", |d| {
                let inline_lbl = if kind == "ui" { "Inline JSON" } else { "Inline note" };
                let file_lbl = if kind == "ui" { "Layout file" } else { "File path" };
                let is_ui_kind = kind == "ui";
                d.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(
                            div()
                                .text_size(px(T_CAPTION))
                                .text_color(t.muted)
                                .child("Source"),
                        )
                        .child(
                            div()
                                .h(px(28.0))
                                .p(px(3.0))
                                .rounded(px(t.r_ctrl))
                                .bg(t.bg)
                                .flex()
                                .items_center()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .id("we-src-inline")
                                        .h_full()
                                        .px(px(9.0))
                                        .rounded(px(t.r_chip))
                                        .cursor_pointer()
                                        .bg(if !file_mode {
                                            t.sel_side
                                        } else {
                                            gpui::transparent_black()
                                        })
                                        .hover(move |s| {
                                            s.bg(if !file_mode {
                                                t.sel_side
                                            } else {
                                                t.hover_side
                                            })
                                        })
                                        .flex()
                                        .items_center()
                                        .on_mouse_down(
                                            gpui::MouseButton::Left,
                                            cx.listener(move |this, _, _, cx| {
                                                if this.app.widget_editor.file_mode {
                                                    this.app.widget_editor.file_mode = false;
                                                    if is_ui_kind
                                                        && !this
                                                            .app
                                                            .widget_editor
                                                            .spec
                                                            .trim_start()
                                                            .starts_with('{')
                                                    {
                                                        this.app.widget_editor.spec =
                                                            START_LAYOUT.to_string();
                                                    }
                                                }
                                                cx.notify();
                                            }),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(T_CAPTION))
                                                .font_weight(if !file_mode {
                                                    FontWeight::MEDIUM
                                                } else {
                                                    FontWeight::NORMAL
                                                })
                                                .text_color(if !file_mode { t.ink } else { t.muted })
                                                .child(inline_lbl),
                                        ),
                                )
                                .child(
                                    div()
                                        .id("we-src-file")
                                        .h_full()
                                        .px(px(9.0))
                                        .rounded(px(t.r_chip))
                                        .cursor_pointer()
                                        .bg(if file_mode {
                                            t.sel_side
                                        } else {
                                            gpui::transparent_black()
                                        })
                                        .hover(move |s| {
                                            s.bg(if file_mode {
                                                t.sel_side
                                            } else {
                                                t.hover_side
                                            })
                                        })
                                        .flex()
                                        .items_center()
                                        .on_mouse_down(
                                            gpui::MouseButton::Left,
                                            cx.listener(|this, _, _, cx| {
                                                this.app.widget_editor.file_mode = true;
                                                cx.notify();
                                            }),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(T_CAPTION))
                                                .font_weight(if file_mode {
                                                    FontWeight::MEDIUM
                                                } else {
                                                    FontWeight::NORMAL
                                                })
                                                .text_color(if file_mode { t.ink } else { t.muted })
                                                .child(file_lbl),
                                        ),
                                ),
                        ),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .when(kind == "list", |d| {
                        d.child(
                            div()
                                .text_size(px(T_CAPTION))
                                .text_color(t.muted)
                                .child("Shell command"),
                        )
                    })
                    .child(
                        div()
                            .rounded(px(t.r_ctrl))
                            .bg(t.bg)
                            .border_1()
                            .border_color(with_alpha(
                                t.input_border,
                                if t.is_light { 135 } else { 90 },
                            ))
                            .p(px(8.0))
                            .child(self.we_spec_input.clone()),
                    ),
            )
            .when(kind == "ui", |d| {
                let mut ref_seg = div()
                    .h(px(28.0))
                    .p(px(3.0))
                    .rounded(px(t.r_ctrl))
                    .bg(t.bg)
                    .flex()
                    .items_center()
                    .gap(px(2.0));
                for (lbl, secs) in [("Off", 0u32), ("2s", 2), ("5s", 5), ("15s", 15), ("60s", 60)] {
                    let active = refresh_secs == secs;
                    ref_seg = ref_seg.child(
                        div()
                            .id(SharedString::from(format!("we-ref-{secs}")))
                            .h_full()
                            .px(px(8.0))
                            .rounded(px(t.r_chip))
                            .cursor_pointer()
                            .bg(if active {
                                t.sel_side
                            } else {
                                gpui::transparent_black()
                            })
                            .hover(move |s| {
                                s.bg(if active { t.sel_side } else { t.hover_side })
                            })
                            .flex()
                            .items_center()
                            .on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    this.app.widget_editor.refresh_secs = secs;
                                    cx.notify();
                                }),
                            )
                            .child(
                                div()
                                    .text_size(px(T_CAPTION))
                                    .font_weight(if active {
                                        FontWeight::MEDIUM
                                    } else {
                                        FontWeight::NORMAL
                                    })
                                    .text_color(if active { t.ink } else { t.muted })
                                    .child(lbl),
                            ),
                    );
                }
                d.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .child(
                            div()
                                .text_size(px(T_CAPTION))
                                .text_color(t.muted)
                                .child("Live data command"),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .flex_1()
                                        .h(px(32.0))
                                        .px(px(9.0))
                                        .rounded(px(t.r_ctrl))
                                        .bg(t.bg)
                                        .border_1()
                                        .border_color(with_alpha(
                                            t.input_border,
                                            if t.is_light { 135 } else { 90 },
                                        ))
                                        .flex()
                                        .items_center()
                                        .child(self.we_cmd_input.clone()),
                                )
                                .child(
                                    btn(
                                        "we-test",
                                        if test_pending { "Testing…" } else { "Test" },
                                        None,
                                        false,
                                        !test_pending,
                                        t,
                                    )
                                    .on_mouse_down(
                                        gpui::MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            this.app.test_widget_data();
                                            cx.notify();
                                        }),
                                    ),
                                )
                                .when(test_pending, |r| {
                                    r.child(arc_spinner(14.0, 1.6, phase, t.muted))
                                }),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(
                            div()
                                .text_size(px(T_CAPTION))
                                .text_color(t.muted)
                                .child("Refresh interval"),
                        )
                        .child(ref_seg),
                )
            })
            .when_some(test_output, |d, (ok, out)| {
                d.child(
                    div()
                        .px(px(8.0))
                        .py(px(5.0))
                        .rounded(px(t.r_chip))
                        .bg(if ok { t.bg } else { t.err_bg })
                        .font_family(MONO_FONT)
                        .text_size(px(11.0))
                        .text_color(if ok { t.ok } else { t.red })
                        .truncate()
                        .child(SharedString::from(out)),
                )
            })
            .when(!err.is_empty(), |d| {
                d.child(div().text_size(px(T_CAPTION)).text_color(t.red).child(SharedString::from(err)))
            });

        modal_card(580.0, t)
            .id("widget-editor-modal")
            .max_h(px((vh - 48.0).clamp(440.0, 800.0)))
            .overflow_hidden()
            .gap(px(10.0))
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(self.modal_hdr(
                if editing { "Edit widget" } else { "New widget" },
                "we-x",
                t,
                cx.listener(|this, _, _, cx| {
                    this.app.close_widget_modal();
                    cx.notify();
                }),
            ))
            .child(body)
            .child(
                div()
                    .pt(px(2.0))
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(px(8.0))
                    .child(btn("we-cancel", "Cancel", None, false, true, t).on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.app.close_widget_modal();
                            cx.notify();
                        }),
                    ))
                    .child(btn("we-save", "Save widget", Some(Ico::Check), true, true, t).on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            match this.app.save_widget_definition() {
                                Ok(()) => {
                                    this.app.close_widget_modal();
                                    this.app.toast("Widget saved", false);
                                }
                                Err(e) => this.app.widget_editor.error = e,
                            }
                            cx.notify();
                        }),
                    )),
            )
            .into_any_element()
    }

    // 5. Commit modal
    fn render_commit_modal(&self, t: Theme, cx: &mut Context<Self>) -> AnyElement {
        let changed = self
            .app
            .git
            .status
            .as_ref()
            .filter(|g| g.workdir == self.app.cfg.workdir)
            .map(|g| g.changed.clone())
            .unwrap_or_default();
        let selected_n = self.app.commit.selected.len();
        let draft_pending = self.app.commit.draft_pending;
        let can_commit = selected_n > 0 && !self.app.commit.message.trim().is_empty();
        let phase = self.spinner_phase();

        let mut flist = div().flex().flex_col().gap(px(2.0));
        for (i, cf) in changed.iter().enumerate() {
            let checked = self.app.commit.selected.contains(&cf.rel);
            let rel_t = cf.rel.clone();
            flist = flist.child(
                div()
                    .id(SharedString::from(format!("cm-f-{i}")))
                    .h(px(26.0))
                    .px(px(6.0))
                    .rounded(px(t.r_chip))
                    .cursor_pointer()
                    .hover(|s| s.bg(t.hover_side))
                    .flex()
                    .items_center()
                    .gap(px(7.0))
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            if this.app.commit.selected.contains(&rel_t) {
                                this.app.commit.selected.remove(&rel_t);
                            } else {
                                this.app.commit.selected.insert(rel_t.clone());
                            }
                            cx.notify();
                        }),
                    )
                    .child(checkbox_box(checked, t))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_family(MONO_FONT)
                            .text_size(px(T_CAPTION))
                            .text_color(t.soft)
                            .child(SharedString::from(cf.rel.clone())),
                    ),
            );
        }

        modal_card(500.0, t)
            .id("commit-modal")
            .gap(px(10.0))
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(self.modal_hdr(
                "Commit changes",
                "cm-x",
                t,
                cx.listener(|this, _, _, cx| {
                    this.app.commit.open = false;
                    cx.notify();
                }),
            ))
            .child(
                div()
                    .id("cm-files-scroll")
                    .max_h(px(160.0))
                    .overflow_y_scroll()
                    .rounded(px(t.r_ctrl))
                    .bg(t.bg)
                    .p(px(6.0))
                    .child(flist),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(div().text_size(px(T_CAPTION)).text_color(t.muted).child("Commit message"))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .when(draft_pending, |d| d.child(arc_spinner(12.0, 1.5, phase, t.muted)))
                            .child(
                                btn_compact("cm-draft", "Draft with model", None, false, t)
                                    .on_mouse_down(
                                        gpui::MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            this.app.draft_commit_message();
                                            cx.notify();
                                        }),
                                    ),
                            ),
                    ),
            )
            .child(
                div()
                    .rounded(px(t.r_ctrl))
                    .bg(t.bg)
                    .border_1()
                    .border_color(with_alpha(
                        t.input_border,
                        if t.is_light { 135 } else { 90 },
                    ))
                    .p(px(9.0))
                    .child(self.commit_msg_input.clone()),
            )
            .child(
                div()
                    .id("cm-unsigned")
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.app.commit.unsigned = !this.app.commit.unsigned;
                            cx.notify();
                        }),
                    )
                    .child(checkbox_box(self.app.commit.unsigned, t))
                    .child(
                        div()
                            .text_size(px(T_CAPTION))
                            .text_color(t.muted)
                            .child("Skip GPG signing (--no-gpg-sign)"),
                    ),
            )
            .child(
                div()
                    .pt(px(2.0))
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(px(8.0))
                    .child(btn("cm-cancel", "Cancel", None, false, true, t).on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.app.commit.open = false;
                            cx.notify();
                        }),
                    ))
                    .child(
                        btn(
                            "cm-go",
                            format!("Commit ({selected_n})"),
                            Some(Ico::Check),
                            true,
                            can_commit,
                            t,
                        )
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.app.execute_git_commit();
                                cx.notify();
                            }),
                        ),
                    ),
            )
            .into_any_element()
    }

    // 6. Add Project modal
    fn render_add_project_modal(&mut self, t: Theme, cx: &mut Context<Self>) -> AnyElement {
        self.app.refresh_add_project_suggestions();
        let state = FolkApp::check_project_path(
            &self.app.add_project.field,
            &self.app.projects,
            &self.app.default_project,
        );
        let hint_msg = if !self.app.add_project.error.is_empty() {
            Some((self.app.add_project.error.clone(), t.red))
        } else {
            match &state {
                ProjectPathState::New { path } => Some((format!("Ready to add {path}"), t.ok)),
                ProjectPathState::Existing { .. } => {
                    Some(("Already in projects — opens project".into(), t.muted))
                }
                ProjectPathState::NotFound { raw } if self.app.add_project.tried_submit => {
                    Some((format!("Folder not found: {raw}"), t.red))
                }
                ProjectPathState::File { raw } => {
                    Some((format!("File, not a folder: {raw}"), t.red))
                }
                ProjectPathState::Error { msg } => Some((msg.clone(), t.red)),
                _ => None,
            }
        };
        let suggestions = self.app.add_project.suggestions.clone();
        let ap_sel = self.app.add_project.sel;

        let mut slist = div().flex().flex_col().gap(px(1.0));
        for (i, s) in suggestions.iter().take(8).enumerate() {
            let comp = s.complete.clone();
            let highlighted = ap_sel == Some(i);
            let existing = s.existing;
            slist = slist.child(
                div()
                    .id(SharedString::from(format!("ap-sug-{i}")))
                    .h(px(28.0))
                    .px(px(8.0))
                    .rounded(px(t.r_chip))
                    .cursor_pointer()
                    .bg(if highlighted {
                        t.sel_side
                    } else {
                        gpui::transparent_black()
                    })
                    .hover(|st| st.bg(if highlighted { t.sel_side } else { t.hover_side }))
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            this.app.complete_add_project_path(&comp);
                            cx.notify();
                        }),
                    )
                    .child(icon(Ico::Folder, 13.0, t.muted))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_family(MONO_FONT)
                            .text_size(px(T_MICRO))
                            .text_color(if highlighted { t.ink } else { t.soft })
                            .child(SharedString::from(s.label.clone())),
                    )
                    .when(existing, |d| {
                        d.child(
                            div()
                                .text_size(px(10.5))
                                .text_color(t.faint)
                                .child("Added"),
                        )
                    }),
            );
        }

        modal_card(480.0, t)
            .id("add-project-modal")
            .gap(px(10.0))
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(self.modal_hdr(
                "Add project",
                "ap-x",
                t,
                cx.listener(|this, _, _, cx| {
                    this.app.add_project.open = false;
                    cx.notify();
                }),
            ))
            .child(
                div()
                    .h(px(34.0))
                    .px(px(10.0))
                    .rounded(px(t.r_ctrl))
                    .bg(t.bg)
                    .border_1()
                    .border_color(with_alpha(
                        t.input_border,
                        if t.is_light { 135 } else { 90 },
                    ))
                    .flex()
                    .items_center()
                    .child(self.add_project_input.clone()),
            )
            .when_some(hint_msg, |d, (msg, col)| {
                d.child(div().text_size(px(T_CAPTION)).text_color(col).child(SharedString::from(msg)))
            })
            .when(!suggestions.is_empty(), |d| {
                d.child(
                    div()
                        .rounded(px(t.r_ctrl))
                        .bg(t.bg)
                        .p(px(5.0))
                        .child(slist),
                )
            })
            .child(
                div()
                    .pt(px(2.0))
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(px(8.0))
                    .child(btn("ap-cancel", "Cancel", None, false, true, t).on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.app.add_project.open = false;
                            cx.notify();
                        }),
                    ))
                    .child(btn("ap-submit", "Add project", Some(Ico::FolderPlus), true, true, t).on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.app.submit_add_project();
                            cx.notify();
                        }),
                    )),
            )
            .into_any_element()
    }

    pub(crate) fn submit_rename_modal(&mut self) {
        let Some(target) = self.app.dialogs.rename_target.take() else {
            return;
        };
        let title = self.app.dialogs.rename_text.trim().to_string();
        if !title.is_empty() {
            if session_is_no_project(&target) {
                write_session_meta_no_project(&target, &title);
            } else {
                let cwd = session_cwd(&target)
                    .map(std::path::PathBuf::from)
                    .unwrap_or_else(|| self.app.cfg.workdir.clone());
                write_session_meta_title(&target, &cwd, &title);
            }
            self.app.caches.io.clear();
            self.app.sessions = load_sessions(self.app.cfg.session_dir.as_deref());
            self.app.toast("Thread renamed", false);
        }
    }

    // 7. Thread & destructive confirmation dialogs
    fn render_thread_dialog_modal(&self, t: Theme, cx: &mut Context<Self>) -> AnyElement {
        if self.app.dialogs.rename_target.is_some() {
            return modal_card(420.0, t)
                .id("rename-modal")
                .gap(px(10.0))
                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(self.modal_hdr(
                    "Rename thread",
                    "ren-x",
                    t,
                    cx.listener(|this, _, _, cx| {
                        this.app.dialogs.rename_target = None;
                        cx.notify();
                    }),
                ))
                .child(
                    div()
                        .h(px(34.0))
                        .px(px(10.0))
                        .rounded(px(t.r_ctrl))
                        .bg(t.bg)
                        .border_1()
                        .border_color(with_alpha(
                            t.input_border,
                            if t.is_light { 135 } else { 90 },
                        ))
                        .flex()
                        .items_center()
                        .child(self.rename_input.clone()),
                )
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .gap(px(8.0))
                        .child(btn("ren-cancel", "Cancel", None, false, true, t).on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.app.dialogs.rename_target = None;
                                cx.notify();
                            }),
                        ))
                        .child(btn("ren-save", "Save", None, true, true, t).on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.submit_rename_modal();
                                cx.notify();
                            }),
                        )),
                )
                .into_any_element();
        }
        if let Some(target) = self.app.dialogs.confirm_delete.clone() {
            let name = session_title(&target).unwrap_or_else(|| "this thread".into());
            return modal_card(400.0, t)
                .id("del-modal")
                .gap(px(10.0))
                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(self.modal_hdr(
                    "Delete thread?",
                    "del-x",
                    t,
                    cx.listener(|this, _, _, cx| {
                        this.app.dialogs.confirm_delete = None;
                        cx.notify();
                    }),
                ))
                .child(
                    div()
                        .text_size(px(T_SMALL))
                        .text_color(t.soft)
                        .child(SharedString::from(format!(
                            "Permanently delete \"{name}\" and its transcript?"
                        ))),
                )
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .gap(px(8.0))
                        .child(btn("del-cancel", "Cancel", None, false, true, t).on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.app.dialogs.confirm_delete = None;
                                cx.notify();
                            }),
                        ))
                        .child(btn_destructive("del-go", "Delete", t).on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                folk::snapshots::delete_session_refs(
                                    &this.app.cfg.workdir,
                                    &target,
                                );
                                let _ = std::fs::remove_dir_all(&target);
                                this.app.runs.remove(&target);
                                this.app.unread_sessions.remove(&target);
                                this.app
                                    .terminal
                                    .close_and_kill(&format!("session:{}", target.display()));
                                if this.app.cfg.session_dir.as_ref() == Some(&target) {
                                    if this.app.no_project_active || this.app.projects.is_empty() {
                                        let _ = this.app.open_new_no_project_thread();
                                    } else {
                                        let p = FolkApp::canonical_project_key(&this.app.cfg.workdir);
                                        let _ = this.app.open_new_thread(&p);
                                    }
                                }
                                this.app.sessions =
                                    load_sessions(this.app.cfg.session_dir.as_deref());
                                this.app.dialogs.confirm_delete = None;
                                this.app.toast("Thread deleted", false);
                                cx.notify();
                            }),
                        )),
                )
                .into_any_element();
        }
        if let Some((rel, status)) = self.app.dialogs.confirm_revert.clone() {
            let fname = Path::new(&rel)
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| rel.clone());
            return modal_card(400.0, t)
                .id("rev-modal")
                .gap(px(10.0))
                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(self.modal_hdr(
                    "Revert changes?",
                    "rev-x",
                    t,
                    cx.listener(|this, _, _, cx| {
                        this.app.dialogs.confirm_revert = None;
                        cx.notify();
                    }),
                ))
                .child(
                    div()
                        .text_size(px(T_SMALL))
                        .text_color(t.soft)
                        .child(SharedString::from(format!("Discard uncommitted changes in {fname}?"))),
                )
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .gap(px(8.0))
                        .child(btn("rev-cancel", "Cancel", None, false, true, t).on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.app.dialogs.confirm_revert = None;
                                cx.notify();
                            }),
                        ))
                        .child(btn_destructive("rev-go", "Revert", t).on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                this.app.revert_changed_file(&rel, &status);
                                this.app.dialogs.confirm_revert = None;
                                cx.notify();
                            }),
                        )),
                )
                .into_any_element();
        }
        if let Some((sd, snap)) = self.app.dialogs.confirm_undo.clone() {
            return modal_card(420.0, t)
                .id("undo-modal")
                .gap(px(10.0))
                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(self.modal_hdr(
                    "Restore checkpoint?",
                    "undo-x",
                    t,
                    cx.listener(|this, _, _, cx| {
                        this.app.dialogs.confirm_undo = None;
                        cx.notify();
                    }),
                ))
                .child(
                    div()
                        .text_size(px(T_SMALL))
                        .text_color(t.soft)
                        .child(SharedString::from(format!("Restore snapshot \"{}\"?", snap.label))),
                )
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .gap(px(8.0))
                        .child(btn("undo-cancel", "Cancel", None, false, true, t).on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.app.dialogs.confirm_undo = None;
                                cx.notify();
                            }),
                        ))
                        .child(btn_destructive("undo-go", "Restore", t).on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                let _ = folk::snapshots::restore(
                                    &this.app.cfg.workdir,
                                    &sd,
                                    &snap.id,
                                );
                                this.app.request_git_refresh(true);
                                this.app.toast("Checkpoint restored", false);
                                this.app.dialogs.confirm_undo = None;
                                cx.notify();
                            }),
                        )),
                )
                .into_any_element();
        }
        let _ = (hairline_h, with_alpha, AddProjectOrigin::Sidebar, UI_FONT);
        div().into_any_element()
    }

    // 8. Full-size GPU Image Lightbox
    fn render_lightbox_modal(&self, vw: f32, vh: f32, t: Theme, cx: &mut Context<Self>) -> AnyElement {
        let Some((path, name)) = self.app.lightbox_image.clone() else {
            return div().into_any_element();
        };
        let lb_w = (vw - 80.0).clamp(480.0, 960.0);
        let img_h = (vh - 150.0).clamp(320.0, 680.0);
        modal_card(lb_w, t)
            .id("lightbox-modal")
            .p(px(14.0))
            .gap(px(10.0))
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(T_SMALL))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.ink)
                            .child(SharedString::from(name)),
                    )
                    .child(
                        icon_btn("lb-x", Ico::X, 26.0, 14.0, false, false, t).on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.app.lightbox_image = None;
                                cx.notify();
                            }),
                        ),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .max_h(px(img_h + 16.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        img(path)
                            .max_w_full()
                            .max_h(px(img_h))
                            .object_fit(ObjectFit::Contain)
                            .rounded(px(t.r_ctrl)),
                    ),
            )
            .into_any_element()
    }
}
