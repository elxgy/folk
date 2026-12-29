// Centered empty state, bottom composer dock, interactive AskUser/Oracle/Bash banners,
// stash tray, queued follow-ups, `/` slash & `@` file mention trays, and slim git footer.
use crate::gui::app::{AddProjectOrigin, RpTab};
use crate::gui::chat::{active_mention_prefix, replace_mention_token, SLASH_COMMANDS};
use crate::gui::persistence::{project_name, save_settings};
use crate::gui::root::FolkRoot;
use crate::gui::theme::{
    collapse_ws, icon, with_alpha, Ico, Theme, MONO_FONT, T_CAPTION, T_MICRO, T_SMALL, UI_FONT,
};
use crate::gui::ui_kit::{btn_compact, btn_destructive, checkbox_box, popup_shadows};
use folk::agent;
use gpui::{div, img, prelude::*, px, AnyElement, Context, FontWeight, ObjectFit, SharedString};

impl FolkRoot {
    /// Compute matching slash commands for the current composer input (if popup active).
    pub(crate) fn active_slash_matches(&mut self) -> Vec<(String, String)> {
        let dismissed = self.app.composer.popup_dismissed_for.as_deref()
            == Some(self.app.composer.input.as_str());
        if dismissed
            || !self.app.composer.input.starts_with('/')
            || self.app.composer.input.contains('\n')
            || self.app.composer.input.contains(' ')
        {
            return Vec::new();
        }
        let q = self.app.composer.input.to_lowercase();
        let mut list: Vec<(String, String)> = SLASH_COMMANDS
            .iter()
            .filter(|(cmd, _)| cmd.starts_with(&q))
            .map(|(cmd, desc)| (cmd.to_string(), desc.to_string()))
            .collect();
        for cc in self.app.cached_custom_commands() {
            if cc.name.starts_with(&q) && !list.iter().any(|(c, _)| c == &cc.name) {
                let desc = if cc.scope == "project" {
                    format!("[project] {}", cc.description)
                } else {
                    cc.description
                };
                list.push((cc.name, desc));
            }
        }
        list
    }

    /// Compute matching `@` file paths for the current composer input (if popup active).
    pub(crate) fn active_mention_matches(&mut self) -> Vec<String> {
        let dismissed = self.app.composer.popup_dismissed_for.as_deref()
            == Some(self.app.composer.input.as_str());
        if dismissed {
            return Vec::new();
        }
        let Some(prefix) = active_mention_prefix(&self.app.composer.input).map(str::to_lowercase)
        else {
            return Vec::new();
        };
        self.app.ensure_file_index();
        self.app
            .rp
            .file_index
            .iter()
            .filter(|rel| prefix.is_empty() || rel.to_lowercase().contains(&prefix))
            .take(8)
            .cloned()
            .collect()
    }

    pub(crate) fn apply_picked_slash(&mut self, cmd: &str, via_enter: bool) {
        if via_enter && self.app.composer.input.trim() == cmd {
            self.app.composer.input.clear();
            self.app.run_slash_command(cmd);
        } else if matches!(
            cmd,
            "/compact"
                | "/effort"
                | "/checkpoint"
                | "/oracle"
                | "/oracle-plan"
                | "/plan-oracle"
                | "/passes"
                | "/loop"
                | "/verify"
        ) || !SLASH_COMMANDS.iter().any(|(name, _)| *name == cmd)
        {
            self.app.composer.input = format!("{cmd} ");
            self.app.composer.cursor_end = true;
        } else {
            self.app.composer.input.clear();
            self.app.run_slash_command(cmd);
        }
        self.app.composer.slash_sel = 0;
        self.app.composer.want_focus = true;
    }

    pub(crate) fn apply_picked_mention(&mut self, rel: &str) {
        self.app.composer.input = replace_mention_token(&self.app.composer.input, rel);
        self.app.composer.cursor_end = true;
        self.app.composer.mention_sel = 0;
        self.app.composer.want_focus = true;
    }

    pub(crate) fn handle_composer_submit(&mut self, shift_queue: bool) {
        // If a slash or mention popup is open, Enter picks the highlighted item.
        let slashes = self.active_slash_matches();
        if !slashes.is_empty() {
            let sel = self.app.composer.slash_sel.min(slashes.len() - 1);
            let cmd = slashes[sel].0.clone();
            self.apply_picked_slash(&cmd, true);
            return;
        }
        let mentions = self.active_mention_matches();
        if !mentions.is_empty() {
            let sel = self.app.composer.mention_sel.min(mentions.len() - 1);
            let rel = mentions[sel].clone();
            self.apply_picked_mention(&rel);
            return;
        }

        let is_running = self.app.active_is_running();
        let has_text = !self.app.composer.input.trim().is_empty();
        let has_payload = has_text || !self.app.composer.pending_attachments.is_empty();
        if !has_payload {
            return;
        }
        if shift_queue && is_running {
            if self.app.composer.input.split_whitespace().next() == Some("/widget") {
                self.app.submit();
            } else {
                let task = self.app.composer.input.trim_end().to_string();
                self.app.composer.input.clear();
                self.app.queue_followup(task);
                self.app.composer.want_focus = true;
            }
        } else if is_running && !self.app.composer.input.trim_start().starts_with('/') {
            let text = self.app.composer.input.trim_end().to_string();
            self.app.composer.input.clear();
            self.app.steer_active_run(text);
            self.app.composer.want_focus = true;
        } else {
            self.app.submit();
        }
    }

    /// Empty-thread landing canvas: calm T3-style typographic hero with inline project picker.
    pub(crate) fn render_empty_state(
        &mut self,
        vw: f32,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let wd = self.app.cfg.workdir.display().to_string();
        let pname = project_name(Some(&wd));
        let has_projects = !self.app.projects.is_empty();
        let lane_w = self.app.theme_ui.chat_max_w;
        let side_w = if self.app.side.open {
            self.app.side.width
        } else {
            0.0
        };
        let (rp_shown, _, _, rp_w) = self.app.rp_layout(vw);
        let center_w = (vw - side_w - if rp_shown { rp_w } else { 0.0 }).max(240.0);
        let pad_x = if center_w < 540.0 { 16.0 } else { 32.0 };
        let picker_open = self.app.picker.open;
        let fits_inline = center_w >= 540.0 && pname.chars().count() <= 24;

        let underline_idle = with_alpha(t.muted, 95);
        let underline_col = if picker_open { t.ink } else { underline_idle };

        let hero = if !has_projects {
            div()
                .flex()
                .items_center()
                .justify_center()
                .gap(px(7.0))
                .text_size(px(26.0))
                .line_height(px(34.0))
                .child(
                    div()
                        .id("empty-add-project")
                        .relative()
                        .cursor_pointer()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(t.ink)
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.app.open_add_project(AddProjectOrigin::ProjectPicker);
                                cx.notify();
                            }),
                        )
                        .child("Add a project")
                        .child(
                            div()
                                .absolute()
                                .left_0()
                                .right_0()
                                .bottom(px(1.0))
                                .h(px(1.0))
                                .bg(underline_idle),
                        ),
                )
                .child(
                    div()
                        .font_weight(FontWeight::NORMAL)
                        .text_color(t.ink)
                        .child("to start"),
                )
        } else if fits_inline {
            div()
                .w_full()
                .max_w(px(lane_w))
                .flex()
                .items_center()
                .justify_center()
                .gap(px(7.0))
                .text_size(px(26.0))
                .line_height(px(34.0))
                .child(
                    div()
                        .font_weight(FontWeight::NORMAL)
                        .text_color(t.ink)
                        .child("What should we build in"),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .min_w_0()
                        .child(
                            div()
                                .id("empty-proj-picker")
                                .group("hero-proj")
                                .relative()
                                .min_w_0()
                                .truncate()
                                .cursor_pointer()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(t.ink)
                                .on_mouse_down(
                                    gpui::MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        let next = !this.app.picker.open;
                                        this.app.close_all_popups();
                                        this.app.picker.open = next;
                                        this.app.picker.query.clear();
                                        this.app.picker.sel = 0;
                                        cx.notify();
                                    }),
                                )
                                .child(SharedString::from(pname))
                                .child(
                                    div()
                                        .absolute()
                                        .left_0()
                                        .right_0()
                                        .bottom(px(1.0))
                                        .h(px(1.0))
                                        .bg(underline_col)
                                        .group_hover("hero-proj", move |s| s.bg(t.ink)),
                                ),
                        )
                        .child(
                            div()
                                .font_weight(FontWeight::NORMAL)
                                .text_color(t.ink)
                                .child("?"),
                        ),
                )
        } else {
            div()
                .w_full()
                .max_w(px(lane_w))
                .flex()
                .flex_col()
                .items_center()
                .gap(px(6.0))
                .child(
                    div()
                        .text_size(px(23.0))
                        .font_weight(FontWeight::NORMAL)
                        .text_color(t.ink)
                        .child("What should we build?"),
                )
                .child(
                    div()
                        .id("empty-proj-picker")
                        .group("hero-proj-s")
                        .relative()
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .pb(px(2.0))
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                let next = !this.app.picker.open;
                                this.app.close_all_popups();
                                this.app.picker.open = next;
                                this.app.picker.query.clear();
                                this.app.picker.sel = 0;
                                cx.notify();
                            }),
                        )
                        .child(
                            div()
                                .text_size(px(15.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(t.soft)
                                .child(SharedString::from(pname)),
                        )
                        .child(icon(Ico::ChevDown, 12.0, t.muted))
                        .child(
                            div()
                                .absolute()
                                .left_0()
                                .right_0()
                                .bottom(px(0.0))
                                .h(px(1.0))
                                .bg(underline_col)
                                .group_hover("hero-proj-s", move |s| s.bg(t.ink)),
                        ),
                )
        };

        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .bg(t.bg)
            .px(px(pad_x))
            .pb(px(44.0))
            .font_family(UI_FONT)
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(18.0))
            .child(hero)
            .child(
                div()
                    .w_full()
                    .max_w(px(lane_w))
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(self.render_composer_stack(vw, t, cx)),
            )
            .into_any_element()
    }

    /// Bottom composer dock shown whenever a thread has lines or is running.
    pub(crate) fn render_dock(
        &mut self,
        vw: f32,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let lane_w = self.app.theme_ui.chat_max_w;
        let pad_x = if vw < 640.0 { 14.0 } else { 28.0 };
        let pb = if self.app.theme_ui.density_compact { 8.0 } else { 10.0 };

        div()
            .w_full()
            .flex_shrink_0()
            .bg(t.bg)
            .px(px(pad_x))
            .pb(px(pb))
            .pt(px(2.0))
            .font_family(UI_FONT)
            .flex()
            .justify_center()
            .child(
                div()
                    .w_full()
                    .max_w(px(lane_w))
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(self.render_composer_stack(vw, t, cx)),
            )
            .into_any_element()
    }

    fn render_composer_stack(
        &mut self,
        vw: f32,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut stack = div().w_full().flex().flex_col().gap(px(6.0));

        // 1. Interactive approval / question banners (live or demo)
        if let Some(banner) = self.render_interactive_banners(t, cx) {
            stack = stack.child(banner);
        }
        // 2. Stash strip & expandable tray
        if let Some(stash) = self.render_stash_strip(t, cx) {
            stack = stack.child(stash);
        }
        // 3. Queued follow-ups
        if let Some(queued) = self.render_queued_chips(t, cx) {
            stack = stack.child(queued);
        }
        // 4. `/` slash or `@` mention completion popup
        if let Some(comp_pop) = self.render_composer_completions(t, cx) {
            stack = stack.child(comp_pop);
        }
        // 5. Raised composer card
        stack = stack.child(self.render_composer_card(t, cx));
        // 6. Slim 22px git context strip beneath composer
        stack = stack.child(self.render_composer_footer(vw, t, cx));

        stack.into_any_element()
    }

    fn render_interactive_banners(
        &mut self,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        // Check active run first, then demo hooks.
        let sd = self.app.cfg.session_dir.clone();
        let active_has_q = sd
            .as_ref()
            .and_then(|d| self.app.runs.get(d))
            .and_then(|r| r.pending_question.as_ref())
            .is_some();
        let active_has_oracle = sd
            .as_ref()
            .and_then(|d| self.app.runs.get(d))
            .and_then(|r| r.pending_oracle.as_ref())
            .is_some();
        let active_has_bash = sd
            .as_ref()
            .and_then(|d| self.app.runs.get(d))
            .and_then(|r| r.pending_bash.as_ref())
            .is_some();

        // Bash destructive command confirmation
        if active_has_bash || self.app.demo.bash_confirm.is_some() {
            let (cmd_str, reason, is_live) = if active_has_bash {
                let r = self.app.runs.get(sd.as_ref().unwrap()).unwrap();
                let req = &r.pending_bash.as_ref().unwrap().0;
                (req.command.clone(), req.reason.clone(), true)
            } else {
                let req = self.app.demo.bash_confirm.as_ref().unwrap();
                (req.command.clone(), req.reason.clone(), false)
            };
            return Some(
                div()
                    .w_full()
                    .rounded(px(t.r_card))
                    .bg(t.raised)
                    .border_l_2()
                    .border_color(t.red)
                    .p(px(12.0))
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(icon(Ico::Shield, 14.0, t.red))
                            .child(
                                div()
                                    .text_size(px(T_SMALL))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(t.ink)
                                    .child("Confirm destructive command"),
                            )
                            .child(
                                div()
                                    .text_size(px(T_CAPTION))
                                    .text_color(t.muted)
                                    .child(SharedString::from(reason)),
                            ),
                    )
                    .child(
                        div()
                            .rounded(px(t.r_ctrl))
                            .bg(t.code_bg)
                            .px(px(10.0))
                            .py(px(6.0))
                            .font_family(MONO_FONT)
                            .text_size(px(T_CAPTION))
                            .text_color(t.ink)
                            .child(SharedString::from(cmd_str)),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_end()
                            .gap(px(8.0))
                            .child(
                                btn_compact("bash-deny", "Deny", None, false, t).on_mouse_down(
                                    gpui::MouseButton::Left,
                                    cx.listener(move |this, _, _, cx| {
                                        if is_live {
                                            if let Some(d) = this.app.cfg.session_dir.clone() {
                                                if let Some(r) = this.app.runs.get_mut(&d) {
                                                    if let Some((_, tx)) = r.pending_bash.take() {
                                                        let _ = tx.send(false);
                                                    }
                                                }
                                            }
                                        } else {
                                            this.app.demo.bash_confirm = None;
                                        }
                                        cx.notify();
                                    }),
                                ),
                            )
                            .child(
                                btn_destructive("bash-allow", "Allow once", t)
                                    .on_mouse_down(
                                        gpui::MouseButton::Left,
                                        cx.listener(move |this, _, _, cx| {
                                            if is_live {
                                                if let Some(d) = this.app.cfg.session_dir.clone() {
                                                    if let Some(r) = this.app.runs.get_mut(&d) {
                                                        if let Some((_, tx)) = r.pending_bash.take() {
                                                            let _ = tx.send(true);
                                                        }
                                                    }
                                                }
                                            } else {
                                                this.app.demo.bash_confirm = None;
                                            }
                                            cx.notify();
                                        }),
                                    ),
                            ),
                    )
                    .into_any_element(),
            );
        }

        // Oracle consultation confirmation
        if active_has_oracle || self.app.demo.oracle_confirm.is_some() {
            let (req, is_live) = if active_has_oracle {
                let r = self.app.runs.get(sd.as_ref().unwrap()).unwrap();
                (r.pending_oracle.as_ref().unwrap().0.clone(), true)
            } else {
                (self.app.demo.oracle_confirm.clone().unwrap(), false)
            };
            return Some(
                div()
                    .w_full()
                    .rounded(px(t.r_card))
                    .bg(t.raised)
                    .border_l_2()
                    .border_color(t.link)
                    .p(px(12.0))
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(icon(Ico::ArrowUpRight, 14.0, t.link))
                            .child(
                                div()
                                    .text_size(px(T_SMALL))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(t.ink)
                                    .child(SharedString::from(format!(
                                        "Consult Oracle · {}",
                                        req.kind
                                    ))),
                            )
                            .child(
                                div()
                                    .text_size(px(T_CAPTION))
                                    .text_color(t.muted)
                                    .child(SharedString::from(req.model_label)),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(T_SMALL))
                            .text_color(t.soft)
                            .child(SharedString::from(req.question)),
                    )
                    .when(!req.files.is_empty(), |d| {
                        d.child(
                            div()
                                .text_size(px(T_CAPTION))
                                .text_color(t.faint)
                                .child(SharedString::from(format!(
                                    "Files: {}",
                                    req.files.join(", ")
                                ))),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_end()
                            .gap(px(8.0))
                            .child(
                                btn_compact("oracle-deny", "Skip", None, false, t).on_mouse_down(
                                    gpui::MouseButton::Left,
                                    cx.listener(move |this, _, _, cx| {
                                        if is_live {
                                            if let Some(d) = this.app.cfg.session_dir.clone() {
                                                if let Some(r) = this.app.runs.get_mut(&d) {
                                                    if let Some((_, tx)) = r.pending_oracle.take() {
                                                        let _ = tx.send(false);
                                                    }
                                                }
                                            }
                                        } else {
                                            this.app.demo.oracle_confirm = None;
                                        }
                                        cx.notify();
                                    }),
                                ),
                            )
                            .child(
                                btn_compact("oracle-allow", "Approve", Some(Ico::Check), true, t)
                                    .on_mouse_down(
                                        gpui::MouseButton::Left,
                                        cx.listener(move |this, _, _, cx| {
                                            if is_live {
                                                if let Some(d) = this.app.cfg.session_dir.clone() {
                                                    if let Some(r) = this.app.runs.get_mut(&d) {
                                                        if let Some((_, tx)) = r.pending_oracle.take() {
                                                            let _ = tx.send(true);
                                                        }
                                                    }
                                                }
                                            } else {
                                                this.app.demo.oracle_confirm = None;
                                            }
                                            cx.notify();
                                        }),
                                    ),
                            ),
                    )
                    .into_any_element(),
            );
        }

        // AskUser interactive question card
        if active_has_q || self.app.demo.question.is_some() {
            let (req, selected, is_live) = if active_has_q {
                let r = self.app.runs.get(sd.as_ref().unwrap()).unwrap();
                let pq = r.pending_question.as_ref().unwrap();
                (pq.0.clone(), pq.2.clone(), true)
            } else {
                let dq = self.app.demo.question.as_ref().unwrap();
                (dq.0.clone(), dq.1.clone(), false)
            };
            let multi = req.multi_select;
            let mut card = div()
                .w_full()
                .rounded(px(t.r_card))
                .bg(t.raised)
                .border_l_2()
                .border_color(t.link)
                .p(px(12.0))
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            div()
                                .rounded(px(t.r_chip))
                                .bg(t.chip_subtle)
                                .px(px(6.0))
                                .py(px(2.0))
                                .text_size(px(T_CAPTION))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(t.link_prose)
                                .child(SharedString::from(req.header.clone())),
                        )
                        .child(
                            div()
                                .flex_1()
                                .text_size(px(T_SMALL))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(t.ink)
                                .child(SharedString::from(req.question.clone())),
                        ),
                );

            for (oi, opt) in req.options.iter().enumerate() {
                let checked = selected.get(oi).copied().unwrap_or(false);
                card = card.child(
                    div()
                        .id(SharedString::from(format!("ask-opt-{oi}")))
                        .px(px(9.0))
                        .py(px(7.0))
                        .rounded(px(t.r_ctrl))
                        .bg(if checked { t.sel_side } else { t.bg })
                        .cursor_pointer()
                        .hover(|s| s.bg(if checked { t.sel_side } else { t.hover_side }))
                        .flex()
                        .items_start()
                        .gap(px(8.0))
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                let update_sel = |sel: &mut Vec<bool>| {
                                    if !multi {
                                        for s in sel.iter_mut() {
                                            *s = false;
                                        }
                                        if let Some(slot) = sel.get_mut(oi) {
                                            *slot = true;
                                        }
                                    } else if let Some(slot) = sel.get_mut(oi) {
                                        *slot = !*slot;
                                    }
                                };
                                if is_live {
                                    if let Some(d) = this.app.cfg.session_dir.clone() {
                                        if let Some(r) = this.app.runs.get_mut(&d) {
                                            if let Some(pq) = r.pending_question.as_mut() {
                                                update_sel(&mut pq.2);
                                            }
                                        }
                                    }
                                } else if let Some(dq) = this.app.demo.question.as_mut() {
                                    update_sel(&mut dq.1);
                                }
                                cx.notify();
                            }),
                        )
                        .child(div().mt(px(2.0)).child(checkbox_box(checked, t)))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(1.0))
                                .child(
                                    div()
                                        .text_size(px(T_SMALL))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(t.ink)
                                        .child(SharedString::from(opt.label.clone())),
                                )
                                .when(!opt.description.is_empty(), |d| {
                                    d.child(
                                        div()
                                            .text_size(px(T_CAPTION))
                                            .text_color(t.muted)
                                            .child(SharedString::from(opt.description.clone())),
                                    )
                                }),
                        ),
                );
            }

            card = card.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h(px(30.0))
                            .px(px(9.0))
                            .rounded(px(t.r_ctrl))
                            .bg(t.bg)
                            .flex()
                            .items_center()
                            .child(self.ask_other_input.clone()),
                    )
                    .child(
                        btn_compact("ask-submit", "Send answer", Some(Ico::Check), true, t)
                            .on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    let other = this.ask_other_input.read(cx).text().trim().to_string();
                                    this.ask_other_input.update(cx, |i, cx| i.clear(cx));
                                    if is_live {
                                        if let Some(d) = this.app.cfg.session_dir.clone() {
                                            if let Some(r) = this.app.runs.get_mut(&d) {
                                                if let Some((q, tx, sel, _)) = r.pending_question.take() {
                                                    let mut picks: Vec<String> = q
                                                        .options
                                                        .iter()
                                                        .enumerate()
                                                        .filter_map(|(i, o)| {
                                                            sel.get(i).copied().unwrap_or(false).then(|| o.label.clone())
                                                        })
                                                        .collect();
                                                    if !other.is_empty() {
                                                        picks.push(other);
                                                    }
                                                    let ans = if picks.is_empty() {
                                                        "No selection".to_string()
                                                    } else {
                                                        picks.join(", ")
                                                    };
                                                    let _ = tx.send(Ok(ans));
                                                }
                                            }
                                        }
                                    } else {
                                        this.app.demo.question = None;
                                    }
                                    cx.notify();
                                }),
                            ),
                    ),
            );
            return Some(card.into_any_element());
        }

        None
    }

    fn render_stash_strip(&self, t: Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let n = self.app.composer.stashed_prompts.len();
        if n == 0 && !self.app.composer.stash_popup_open {
            return None;
        }
        let open = self.app.composer.stash_popup_open;
        let label = if n == 1 {
            "1 stashed".to_string()
        } else {
            format!("{n} stashed")
        };

        let mut wrap = div().flex().flex_col().gap(px(5.0)).child(
            div().flex().items_center().child(
                div()
                    .id("stash-toggle")
                    .h(px(26.0))
                    .px(px(8.0))
                    .rounded(px(t.r_ctrl))
                    .bg(if open { t.sel_side } else { gpui::transparent_black() })
                    .cursor_pointer()
                    .hover(|s| s.bg(if open { t.sel_side } else { t.hover_side }))
                    .flex()
                    .items_center()
                    .gap(px(5.0))
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            let next = !this.app.composer.stash_popup_open;
                            this.app.close_all_popups();
                            this.app.composer.stash_popup_open = next;
                            cx.notify();
                        }),
                    )
                    .child(icon(Ico::Bookmark, 13.0, if open { t.ink } else { t.muted }))
                    .child(
                        div()
                            .text_size(px(T_MICRO))
                            .text_color(if open { t.ink } else { t.muted })
                            .child(SharedString::from(label)),
                    ),
            ),
        );

        if open {
            let mut tray = div()
                .w_full()
                .max_h(px(190.0))
                .id("stash-tray-scroll")
                .overflow_y_scroll()
                .rounded(px(t.r_card))
                .bg(t.raised)
                .shadow(popup_shadows(t))
                .p(px(6.0))
                .flex()
                .flex_col()
                .gap(px(2.0));
            for (idx, txt) in self.app.composer.stashed_prompts.iter().enumerate() {
                tray = tray.child(
                    div()
                        .id(SharedString::from(format!("stash-row-{idx}")))
                        .h(px(30.0))
                        .px(px(8.0))
                        .rounded(px(t.r_ctrl))
                        .cursor_pointer()
                        .hover(|s| s.bg(t.hover_side))
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                if idx < this.app.composer.stashed_prompts.len() {
                                    let restored = this.app.composer.stashed_prompts.remove(idx);
                                    this.app.composer.input = restored;
                                    this.app.composer.cursor_end = true;
                                    this.app.composer.want_focus = true;
                                    this.app.composer.stash_popup_open = false;
                                    let _ = save_settings(&this.app.settings_snapshot());
                                    cx.notify();
                                }
                            }),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(T_SMALL))
                                .text_color(t.soft)
                                .child(SharedString::from(collapse_ws(txt))),
                        )
                        .child(
                            div()
                                .id(SharedString::from(format!("stash-del-{idx}")))
                                .size(px(22.0))
                                .rounded(px(t.r_chip))
                                .hover(|s| s.bg(t.err_bg))
                                .flex()
                                .items_center()
                                .justify_center()
                                .on_mouse_down(
                                    gpui::MouseButton::Left,
                                    cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        if idx < this.app.composer.stashed_prompts.len() {
                                            this.app.composer.stashed_prompts.remove(idx);
                                            let _ = save_settings(&this.app.settings_snapshot());
                                            cx.notify();
                                        }
                                    }),
                                )
                                .child(icon(Ico::X, 12.0, t.muted)),
                        ),
                );
            }
            wrap = wrap.child(tray);
        }

        Some(wrap.into_any_element())
    }

    fn render_queued_chips(&self, t: Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let sd = self.app.cfg.session_dir.as_ref()?;
        let run = self.app.runs.get(sd)?;
        if run.queued.is_empty() {
            return None;
        }
        let mut row = div().flex().flex_wrap().gap(px(6.0));
        for (qi, (txt, _)) in run.queued.iter().enumerate() {
            row = row.child(
                div()
                    .h(px(24.0))
                    .max_w(px(280.0))
                    .px(px(8.0))
                    .rounded(px(t.r_chip))
                    .bg(t.raised)
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        div()
                            .text_size(px(T_CAPTION))
                            .text_color(t.link_prose)
                            .child("Queued"),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(T_CAPTION))
                            .text_color(t.soft)
                            .child(SharedString::from(collapse_ws(txt))),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("q-del-{qi}")))
                            .size(px(16.0))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .justify_center()
                            .on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    if let Some(d) = this.app.cfg.session_dir.clone() {
                                        if let Some(r) = this.app.runs.get_mut(&d) {
                                            if qi < r.queued.len() {
                                                r.queued.remove(qi);
                                            }
                                        }
                                    }
                                    cx.notify();
                                }),
                            )
                            .child(icon(Ico::X, 10.5, t.muted)),
                    ),
            );
        }
        Some(row.into_any_element())
    }

    fn render_composer_completions(
        &mut self,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let slashes = self.active_slash_matches();
        if !slashes.is_empty() {
            let sel = self.app.composer.slash_sel.min(slashes.len() - 1);
            let mut tray = div()
                .w_full()
                .max_h(px(220.0))
                .id("slash-popup-scroll")
                .overflow_y_scroll()
                .rounded(px(t.r_card))
                .bg(t.raised)
                .shadow(popup_shadows(t))
                .p(px(5.0))
                .flex()
                .flex_col()
                .gap(px(1.0));
            for (i, (cmd, desc)) in slashes.into_iter().enumerate() {
                let active = i == sel;
                let cmd_pick = cmd.clone();
                tray = tray.child(
                    div()
                        .id(SharedString::from(format!("slash-item-{i}")))
                        .h(px(30.0))
                        .px(px(9.0))
                        .rounded(px(t.r_ctrl))
                        .cursor_pointer()
                        .bg(if active { t.sel_side } else { gpui::transparent_black() })
                        .hover(|s| s.bg(if active { t.sel_side } else { t.hover_side }))
                        .flex()
                        .items_center()
                        .gap(px(10.0))
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                this.apply_picked_slash(&cmd_pick, false);
                                cx.notify();
                            }),
                        )
                        .child(
                            div()
                                .font_family(MONO_FONT)
                                .text_size(px(T_MICRO))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(if active { t.ink } else { t.link_prose })
                                .child(SharedString::from(cmd)),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .text_ellipsis()
                                .text_size(px(T_CAPTION))
                                .text_color(t.muted)
                                .child(SharedString::from(desc)),
                        ),
                );
            }
            return Some(tray.into_any_element());
        }

        let mentions = self.active_mention_matches();
        if !mentions.is_empty() {
            let sel = self.app.composer.mention_sel.min(mentions.len() - 1);
            let mut tray = div()
                .w_full()
                .max_h(px(210.0))
                .id("mention-popup-scroll")
                .overflow_y_scroll()
                .rounded(px(t.r_card))
                .bg(t.raised)
                .shadow(popup_shadows(t))
                .p(px(5.0))
                .flex()
                .flex_col()
                .gap(px(1.0));
            for (i, rel) in mentions.into_iter().enumerate() {
                let active = i == sel;
                let rel_pick = rel.clone();
                tray = tray.child(
                    div()
                        .id(SharedString::from(format!("mention-item-{i}")))
                        .h(px(28.0))
                        .px(px(9.0))
                        .rounded(px(t.r_ctrl))
                        .cursor_pointer()
                        .bg(if active { t.sel_side } else { gpui::transparent_black() })
                        .hover(|s| s.bg(if active { t.sel_side } else { t.hover_side }))
                        .flex()
                        .items_center()
                        .gap(px(7.0))
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                this.apply_picked_mention(&rel_pick);
                                cx.notify();
                            }),
                        )
                        .child(icon(Ico::FileText, 13.0, t.muted))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .font_family(MONO_FONT)
                                .text_size(px(T_MICRO))
                                .text_color(if active { t.ink } else { t.soft })
                                .child(SharedString::from(rel)),
                        ),
                );
            }
            return Some(tray.into_any_element());
        }

        None
    }

    fn render_composer_card(&mut self, t: Theme, cx: &mut Context<Self>) -> AnyElement {
        let is_running = self.app.active_is_running();
        let has_text = !self.app.composer.input.trim().is_empty();
        let has_payload = has_text || !self.app.composer.pending_attachments.is_empty();
        let wd = self.app.cfg.workdir.clone();
        let (loop_mode, _) = self.app.effective_loop_mode_for(&wd);
        let loop_open = self.app.composer.loop_menu_open;

        let mut card = div()
            .w_full()
            .rounded(px(t.r_modal))
            .bg(t.raised)
            .px(px(12.0))
            .pt(px(10.0))
            .pb(px(8.0))
            .flex()
            .flex_col()
            .gap(px(8.0));

        // Pending attachment chips
        if !self.app.composer.pending_attachments.is_empty() {
            let mut arow = div().flex().flex_wrap().gap(px(6.0));
            for (ai, att) in self.app.composer.pending_attachments.iter().enumerate() {
                let is_img = matches!(att.kind, agent::AttachmentKind::Image { .. });
                let p_open = att.saved_path.clone();
                let n_open = att.name.clone();
                arow = arow.child(
                    div()
                        .h(px(28.0))
                        .px(px(7.0))
                        .rounded(px(t.r_ctrl))
                        .bg(t.bg)
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .when(is_img && att.saved_path.is_file(), |d| {
                            d.child(
                                div()
                                    .id(SharedString::from(format!("att-prev-{ai}")))
                                    .size(px(20.0))
                                    .rounded(px(3.0))
                                    .overflow_hidden()
                                    .cursor_pointer()
                                    .on_mouse_down(
                                        gpui::MouseButton::Left,
                                        cx.listener(move |this, _, _, cx| {
                                            this.app.lightbox_image =
                                                Some((p_open.clone(), n_open.clone()));
                                            cx.notify();
                                        }),
                                    )
                                    .child(
                                        img(att.saved_path.clone())
                                            .size(px(20.0))
                                            .object_fit(ObjectFit::Cover),
                                    ),
                            )
                        })
                        .when(!is_img, |d| d.child(icon(Ico::FileText, 13.0, t.link_prose)))
                        .child(
                            div()
                                .max_w(px(150.0))
                                .truncate()
                                .text_size(px(T_CAPTION))
                                .text_color(t.soft)
                                .child(SharedString::from(att.name.clone())),
                        )
                        .child(
                            div()
                                .text_size(px(10.5))
                                .text_color(t.faint)
                                .child(SharedString::from(att.meta_label())),
                        )
                        .child(
                            div()
                                .id(SharedString::from(format!("att-rm-{ai}")))
                                .size(px(16.0))
                                .rounded(px(3.0))
                                .cursor_pointer()
                                .hover(|s| s.bg(t.hover_side))
                                .flex()
                                .items_center()
                                .justify_center()
                                .on_mouse_down(
                                    gpui::MouseButton::Left,
                                    cx.listener(move |this, _, _, cx| {
                                        if ai < this.app.composer.pending_attachments.len() {
                                            this.app.composer.pending_attachments.remove(ai);
                                            cx.notify();
                                        }
                                    }),
                                )
                                .child(icon(Ico::X, 10.5, t.muted)),
                        ),
                );
            }
            card = card.child(arow);
        }

        // Zero-flicker multiline GPUI TextInput
        card = card.child(div().w_full().px(px(2.0)).child(self.composer_input.clone()));

        // Bottom control bar inside the composer card
        let bottom = div()
            .w_full()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .child(
                        div()
                            .id("comp-attach")
                            .size(px(28.0))
                            .rounded(px(t.r_ctrl))
                            .cursor_pointer()
                            .hover(|s| s.bg(t.hover_side))
                            .flex()
                            .items_center()
                            .justify_center()
                            .on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.app.open_attach_picker();
                                    cx.notify();
                                }),
                            )
                            .child(icon(Ico::Plus, 15.0, t.muted)),
                    )
                    .child(
                        div()
                            .id("comp-loop-pill")
                            .h(px(28.0))
                            .px(px(8.0))
                            .rounded(px(t.r_ctrl))
                            .cursor_pointer()
                            .bg(if loop_open {
                                t.sel_side
                            } else {
                                gpui::transparent_black()
                            })
                            .hover(|s| s.bg(if loop_open { t.sel_side } else { t.hover_side }))
                            .flex()
                            .items_center()
                            .gap(px(5.0))
                            .on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    let next = !this.app.composer.loop_menu_open;
                                    this.app.close_all_popups();
                                    this.app.composer.loop_menu_open = next;
                                    cx.notify();
                                }),
                            )
                            .child(icon(
                                Ico::Refresh,
                                13.0,
                                if loop_mode == agent::LoopMode::Off {
                                    t.muted
                                } else {
                                    t.link_prose
                                },
                            ))
                            .child(
                                div()
                                    .text_size(px(T_MICRO))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(if loop_mode == agent::LoopMode::Off {
                                        t.muted
                                    } else {
                                        t.soft
                                    })
                                    .child(SharedString::from(loop_mode.label().to_string())),
                            )
                            .child(icon(Ico::ChevDown, 11.0, t.faint)),
                    )
                    .child(
                        div()
                            .id("comp-goal-btn")
                            .h(px(28.0))
                            .px(px(8.0))
                            .rounded(px(t.r_ctrl))
                            .cursor_pointer()
                            .hover(|s| s.bg(t.hover_side))
                            .flex()
                            .items_center()
                            .gap(px(5.0))
                            .on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.app.open_goal_modal(None);
                                    cx.notify();
                                }),
                            )
                            .child(icon(Ico::CircleDot, 13.0, t.muted))
                            .child(
                                div()
                                    .text_size(px(T_MICRO))
                                    .text_color(t.muted)
                                    .child("Goal"),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(5.0))
                    .when(has_text, |d| {
                        d.child(
                            div()
                                .id("comp-stash-btn")
                                .size(px(28.0))
                                .rounded(px(t.r_ctrl))
                                .cursor_pointer()
                                .hover(|s| s.bg(t.hover_side))
                                .flex()
                                .items_center()
                                .justify_center()
                                .on_mouse_down(
                                    gpui::MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        let txt = this.app.composer.input.trim().to_string();
                                        if !txt.is_empty() {
                                            this.app.composer.stashed_prompts.insert(0, txt);
                                            this.app.composer.stashed_prompts.truncate(10);
                                            this.app.composer.input.clear();
                                            this.app.sync_active_draft_text();
                                            let _ = save_settings(&this.app.settings_snapshot());
                                            this.app.toast("Draft stashed", false);
                                            cx.notify();
                                        }
                                    }),
                                )
                                .child(icon(Ico::Bookmark, 14.0, t.muted)),
                        )
                    })
                    .when(is_running && !has_payload, |d| {
                        d.child(
                            div()
                                .id("comp-stop")
                                .size(px(28.0))
                                .rounded(px(99.0))
                                .bg(t.red)
                                .cursor_pointer()
                                .hover(|s| s.bg(with_alpha(t.red, 220)))
                                .flex()
                                .items_center()
                                .justify_center()
                                .on_mouse_down(
                                    gpui::MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.app.stop_active_run();
                                        cx.notify();
                                    }),
                                )
                                .child(icon(Ico::Square, 11.5, t.primary_fg)),
                        )
                    })
                    .when(!is_running || has_payload, |d| {
                        d.child(
                            div()
                                .id("comp-send")
                                .size(px(28.0))
                                .rounded(px(99.0))
                                .bg(if has_payload { t.link } else { t.chip_subtle })
                                .when(has_payload, |s| {
                                    s.cursor_pointer().hover(|h| h.bg(t.send_hover))
                                })
                                .flex()
                                .items_center()
                                .justify_center()
                                .on_mouse_down(
                                    gpui::MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.handle_composer_submit(false);
                                        cx.notify();
                                    }),
                                )
                                .child(icon(
                                    Ico::ArrowUp,
                                    14.5,
                                    if has_payload { t.primary_fg } else { t.faint },
                                )),
                        )
                    }),
            );

        card.child(bottom).into_any_element()
    }

    fn render_composer_footer(
        &self,
        vw: f32,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let wd_str = self.app.cfg.workdir.display().to_string();
        let proj_raw = project_name(Some(&wd_str));
        let git_info = self
            .app
            .git
            .status
            .as_ref()
            .filter(|gs| gs.workdir == self.app.cfg.workdir)
            .map(|gs| {
                let added: usize = gs.changed.iter().map(|c| c.added).sum();
                let removed: usize = gs.changed.iter().map(|c| c.removed).sum();
                (gs.branch.clone(), gs.changed.len(), added, removed)
            });

        let branch = git_info
            .as_ref()
            .map(|(b, _, _, _)| b.clone())
            .filter(|b| !b.is_empty());

        let diff_chip = git_info.and_then(|(_, file_cnt, added, removed)| {
            (file_cnt > 0).then_some((file_cnt, added, removed))
        });

        div()
            .w_full()
            .h(px(22.0))
            .px(px(6.0))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(10.0))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(icon(Ico::Folder, 12.0, t.faint))
                    .child(
                        div()
                            .max_w(px(160.0))
                            .truncate()
                            .text_size(px(T_CAPTION))
                            .text_color(t.muted)
                            .child(SharedString::from(proj_raw)),
                    )
                    .when_some(branch, |d, br| {
                        d.child(div().text_size(px(T_CAPTION)).text_color(t.faint).child("·"))
                            .child(icon(Ico::GitBranch, 12.0, t.faint))
                            .child(
                                div()
                                    .max_w(px(160.0))
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .text_size(px(T_CAPTION))
                                    .text_color(t.muted)
                                    .child(SharedString::from(br)),
                            )
                    }),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .when_some(diff_chip, |d, (file_cnt, added, removed)| {
                        let has_lines = added > 0 || removed > 0;
                        d.child(
                            div()
                                .id("comp-diffstat")
                                .h(px(20.0))
                                .px(px(6.0))
                                .rounded(px(t.r_chip))
                                .cursor_pointer()
                                .hover(|s| s.bg(t.hover_side))
                                .flex()
                                .items_center()
                                .gap(px(5.0))
                                .on_mouse_down(
                                    gpui::MouseButton::Left,
                                    cx.listener(move |this, _, _, cx| {
                                        this.app.show_workspace_panel(vw);
                                        this.app.set_rp_tab(RpTab::Changes);
                                        cx.notify();
                                    }),
                                )
                                .when(has_lines, |c| {
                                    c.child(
                                        div()
                                            .font_family(MONO_FONT)
                                            .text_size(px(T_CAPTION))
                                            .text_color(t.ok)
                                            .child(SharedString::from(format!("+{added}"))),
                                    )
                                    .child(
                                        div()
                                            .font_family(MONO_FONT)
                                            .text_size(px(T_CAPTION))
                                            .text_color(t.red)
                                            .child(SharedString::from(format!("-{removed}"))),
                                    )
                                })
                                .when(!has_lines, |c| {
                                    c.child(
                                        div()
                                            .text_size(px(T_CAPTION))
                                            .text_color(t.muted)
                                            .child(SharedString::from(format!(
                                                "{file_cnt} file{}",
                                                if file_cnt == 1 { "" } else { "s" }
                                            ))),
                                    )
                                }),
                        )
                    }),
            )
            .into_any_element()
    }
}
