// Centered empty state, bottom composer dock, interactive AskUser/Oracle/Bash banners,
// stash tray, queued follow-ups, `/` slash & `@` file mention trays, and slim git footer.
use crate::gui::app::{AddProjectOrigin, FolkApp, RpTab};
use crate::gui::chat::{active_mention_prefix, replace_mention_token, SLASH_COMMANDS};
use crate::gui::persistence::{project_name, save_settings};
use crate::gui::render::markdown::{hash_str, render_markdown};
use crate::gui::root::FolkRoot;
use crate::gui::theme::{
    collapse_ws, icon, spx as px, with_alpha, Ico, Theme, MONO_FONT, T_CAPTION, T_MICRO, T_SMALL,
    UI_FONT,
};
use crate::gui::ui_kit::{
    bounds_probe, btn_compact, btn_destructive, checkbox_box, folk_tooltip, icon_btn, kbd_chip,
    popup_shadows, radio_dot,
};
use folk::agent::{self, UserQuestionRequest};
use gpui::{
    div, img, point, prelude::*, AnyElement, BoxShadow, Context, Focusable, FontWeight, ObjectFit,
    SharedString,
};
use std::time::Duration;

impl FolkApp {
    /// True when the active session (or demo hook) has an unanswered `ask_user` question.
    pub(crate) fn has_pending_question(&self) -> bool {
        self.cfg
            .session_dir
            .as_ref()
            .and_then(|d| self.runs.get(d))
            .and_then(|r| r.pending_question.as_ref())
            .is_some()
            || self.demo.question.is_some()
    }

    /// Snapshot of the active pending question: `(request, selected_flags, custom_answer, is_live)`.
    pub(crate) fn pending_question_snapshot(
        &self,
    ) -> Option<(UserQuestionRequest, Vec<bool>, String, bool)> {
        if let Some(pq) = self
            .cfg
            .session_dir
            .as_ref()
            .and_then(|d| self.runs.get(d))
            .and_then(|r| r.pending_question.as_ref())
        {
            return Some((pq.0.clone(), pq.2.clone(), pq.3.clone(), true));
        }
        self.demo
            .question
            .as_ref()
            .map(|dq| (dq.0.clone(), dq.1.clone(), dq.2.clone(), false))
    }

    pub(crate) fn set_pending_question_custom_answer(&mut self, text: String) {
        let mut updated = false;
        let mut handled_live = false;
        if let Some(d) = self.cfg.session_dir.clone() {
            if let Some(r) = self.runs.get_mut(&d) {
                if let Some(pq) = r.pending_question.as_mut() {
                    handled_live = true;
                    if pq.3 != text {
                        pq.3 = text.clone();
                        updated = true;
                    }
                }
            }
        }
        if !handled_live {
            if let Some(dq) = self.demo.question.as_mut() {
                if dq.2 != text {
                    dq.2 = text;
                    updated = true;
                }
            }
        }
        if updated {
            self.composer.ask_auto_submit_seq = self.composer.ask_auto_submit_seq.wrapping_add(1);
        }
    }

    /// Select or toggle option `oi`. Returns `Some(seq)` when single-select should auto-submit.
    pub(crate) fn select_pending_question_option(&mut self, oi: usize) -> Option<u64> {
        let mut multi_opt: Option<bool> = None;
        if let Some(d) = self.cfg.session_dir.clone() {
            if let Some(r) = self.runs.get_mut(&d) {
                if let Some(pq) = r.pending_question.as_mut() {
                    if oi < pq.0.options.len() {
                        let multi = pq.0.multi_select;
                        if pq.2.len() < pq.0.options.len() {
                            pq.2.resize(pq.0.options.len(), false);
                        }
                        if !multi {
                            for s in pq.2.iter_mut() {
                                *s = false;
                            }
                            pq.2[oi] = true;
                            pq.3.clear();
                        } else {
                            pq.2[oi] = !pq.2[oi];
                        }
                        multi_opt = Some(multi);
                    }
                }
            }
        }
        if multi_opt.is_none() {
            if let Some(dq) = self.demo.question.as_mut() {
                if oi < dq.0.options.len() {
                    let multi = dq.0.multi_select;
                    if dq.1.len() < dq.0.options.len() {
                        dq.1.resize(dq.0.options.len(), false);
                    }
                    if !multi {
                        for s in dq.1.iter_mut() {
                            *s = false;
                        }
                        dq.1[oi] = true;
                        dq.2.clear();
                    } else {
                        dq.1[oi] = !dq.1[oi];
                    }
                    multi_opt = Some(multi);
                }
            }
        }
        let multi = multi_opt?;
        self.composer.ask_auto_submit_seq = self.composer.ask_auto_submit_seq.wrapping_add(1);
        (!multi).then_some(self.composer.ask_auto_submit_seq)
    }

    /// Resolve and send the pending question answer if at least one option or custom text is present.
    pub(crate) fn submit_pending_question(&mut self) -> bool {
        let resolve = |q: &UserQuestionRequest, sel: &[bool], custom: &str| -> Option<String> {
            let custom_trim = custom.trim();
            if !q.multi_select {
                if !custom_trim.is_empty() {
                    return Some(custom_trim.to_string());
                }
                q.options
                    .iter()
                    .enumerate()
                    .find_map(|(i, o)| sel.get(i).copied().unwrap_or(false).then(|| o.label.clone()))
            } else {
                let mut picks: Vec<String> = q
                    .options
                    .iter()
                    .enumerate()
                    .filter_map(|(i, o)| {
                        sel.get(i)
                            .copied()
                            .unwrap_or(false)
                            .then(|| o.label.clone())
                    })
                    .collect();
                if !custom_trim.is_empty() {
                    picks.push(custom_trim.to_string());
                }
                (!picks.is_empty()).then(|| picks.join(", "))
            }
        };

        if let Some(d) = self.cfg.session_dir.clone() {
            if let Some(r) = self.runs.get_mut(&d) {
                if let Some((ref q, _, ref sel, ref custom)) = r.pending_question {
                    let Some(ans) = resolve(q, sel, custom) else {
                        return false;
                    };
                    if let Some((_, tx, _, _)) = r.pending_question.take() {
                        let _ = tx.send(Ok(ans));
                    }
                    self.composer.ask_collapsed = false;
                    self.composer.ask_auto_submit_seq =
                        self.composer.ask_auto_submit_seq.wrapping_add(1);
                    return true;
                }
            }
        }
        if let Some((ref q, ref sel, ref custom)) = self.demo.question {
            if resolve(q, sel, custom).is_none() {
                return false;
            }
            self.demo.question = None;
            self.composer.ask_collapsed = false;
            self.composer.ask_auto_submit_seq = self.composer.ask_auto_submit_seq.wrapping_add(1);
            return true;
        }
        false
    }

    /// Dismiss the active question without answering (T3 `Dismiss question without answering`).
    pub(crate) fn dismiss_pending_question(&mut self) -> bool {
        if let Some(d) = self.cfg.session_dir.clone() {
            if let Some(r) = self.runs.get_mut(&d) {
                if let Some((_, tx, _, _)) = r.pending_question.take() {
                    let _ = tx.send(Err(
                        "User dismissed the question without answering.".to_string()
                    ));
                    self.composer.ask_collapsed = false;
                    self.composer.ask_auto_submit_seq =
                        self.composer.ask_auto_submit_seq.wrapping_add(1);
                    return true;
                }
            }
        }
        if self.demo.question.take().is_some() {
            self.composer.ask_collapsed = false;
            self.composer.ask_auto_submit_seq = self.composer.ask_auto_submit_seq.wrapping_add(1);
            return true;
        }
        false
    }
}

/// Shared T3-style attached top drawer sitting flush on top of the composer card.
fn attached_banner_shell(
    t: Theme,
    outline_col: gpui::Hsla,
    tint_bg: Option<gpui::Hsla>,
    body: AnyElement,
) -> AnyElement {
    let mut inner = div()
        .w_full()
        .min_w_0()
        .overflow_hidden()
        .rounded_tl(px(t.r_card))
        .rounded_tr(px(t.r_card))
        .bg(t.raised)
        .border_t_1()
        .border_l_1()
        .border_r_1()
        .border_color(outline_col)
        .flex()
        .flex_col();
    if let Some(tint) = tint_bg {
        inner = inner.child(div().w_full().min_w_0().bg(tint).child(body));
    } else {
        inner = inner.child(body);
    }
    div().w_full().min_w_0().px(px(10.0)).child(inner).into_any_element()
}

impl FolkRoot {
    /// Select a question option via click or keyboard shortcut (`1`-`4` / `Alt+1`-`Alt+4`).
    pub(crate) fn trigger_ask_option(&mut self, oi: usize, cx: &mut Context<Self>) {
        if let Some(auto_submit_seq) = self.app.select_pending_question_option(oi) {
            cx.notify();
            cx.spawn(async move |weak, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(160))
                    .await;
                let _ = weak.update(cx, |this, cx| {
                    if this.app.composer.ask_auto_submit_seq == auto_submit_seq
                        && this.app.submit_pending_question()
                    {
                        cx.notify();
                    }
                });
            })
            .detach();
        } else {
            cx.notify();
        }
    }

    /// Compute matching slash commands for the current composer input (if popup active).
    pub(crate) fn active_slash_matches(&mut self) -> Vec<(String, String)> {
        if self.app.has_pending_question() {
            return Vec::new();
        }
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
        if self.app.has_pending_question() {
            return Vec::new();
        }
        let dismissed = self.app.composer.popup_dismissed_for.as_deref()
            == Some(self.app.composer.input.as_str());
        if dismissed || self.app.no_project_active {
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
            if !self.app.composer.pending_attachments.is_empty()
                || !self.app.steer_active_run(text.clone())
            {
                self.app.queue_followup(text);
            }
            self.app.composer.input.clear();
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
        let no_proj = self.app.no_project_active;
        let has_projects = !self.app.projects.is_empty();
        let lane_w = self.app.theme_ui.chat_max_w;
        let side_w = self.app.sidebar_width(vw);
        let (rp_shown, _, _, rp_w) = self.app.rp_layout(vw);
        let center_w = (vw - side_w - if rp_shown { rp_w } else { 0.0 }).max(240.0);
        let pad_x = if center_w < 540.0 { 16.0 } else { 32.0 };
        let picker_open = self.app.picker.open;
        let fits_inline = center_w >= 540.0 && pname.chars().count() <= 24;

        let underline_idle = with_alpha(t.muted, 95);
        let underline_col = if picker_open { t.ink } else { underline_idle };

        let start_without_link = div()
            .id("empty-no-project")
            .cursor_pointer()
            .px(px(6.0))
            .py(px(2.0))
            .rounded(px(t.r_chip))
            .text_size(px(T_CAPTION))
            .text_color(t.faint)
            .hover(|s| s.text_color(t.soft).bg(t.hover_side))
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    let _ = this.app.open_new_no_project_thread();
                    cx.notify();
                }),
            )
            .child("or start without a project");

        let hero = if no_proj {
            div()
                .w_full()
                .max_w(px(lane_w))
                .flex()
                .flex_col()
                .items_center()
                .gap(px(6.0))
                .child(
                    div()
                        .text_size(px(26.0))
                        .line_height(px(34.0))
                        .font_weight(FontWeight::NORMAL)
                        .text_color(t.ink)
                        .child("What should we work on?"),
                )
                .child(
                    div()
                        .id("empty-proj-picker")
                        .relative()
                        .h(px(26.0))
                        .px(px(8.0))
                        .rounded(px(t.r_ctrl))
                        .cursor_pointer()
                        .bg(if picker_open {
                            t.hover_side
                        } else {
                            gpui::transparent_black()
                        })
                        .hover(|s| s.bg(t.hover_side))
                        .flex()
                        .items_center()
                        .gap(px(5.0))
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(|this, _, window, cx| {
                                cx.stop_propagation();
                                let next = !this.app.picker.open;
                                this.app.close_all_popups();
                                this.app.picker.open = next;
                                this.app.picker.query.clear();
                                this.app.picker.sel = None;
                                if next {
                                    let fh = this.picker_input.read(cx).focus_handle(cx);
                                    window.focus(&fh, cx);
                                }
                                cx.notify();
                            }),
                        )
                        .child(icon(Ico::CircleDot, 12.5, t.muted))
                        .child(
                            div()
                                .text_size(px(T_SMALL))
                                .text_color(t.muted)
                                .child("No project"),
                        )
                        .child(icon(Ico::ChevDown, 12.0, t.faint))
                        .child(bounds_probe(self.picker_btn_bounds.clone())),
                )
        } else if !has_projects {
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(6.0))
                .child(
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
                        ),
                )
                .child(start_without_link)
        } else if fits_inline {
            div()
                .w_full()
                .max_w(px(lane_w))
                .flex()
                .flex_col()
                .items_center()
                .gap(px(6.0))
                .child(
                    div()
                        .w_full()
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
                                            cx.listener(|this, _, window, cx| {
                                                cx.stop_propagation();
                                                let next = !this.app.picker.open;
                                                this.app.close_all_popups();
                                                this.app.picker.open = next;
                                                this.app.picker.query.clear();
                                                this.app.picker.sel = None;
                                                if next {
                                                    let fh = this.picker_input.read(cx).focus_handle(cx);
                                                    window.focus(&fh, cx);
                                                }
                                                cx.notify();
                                            }),
                                        )
                                        .child(SharedString::from(pname))
                                        .child(bounds_probe(self.picker_btn_bounds.clone()))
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
                        ),
                )
                .child(start_without_link)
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
                            cx.listener(|this, _, window, cx| {
                                cx.stop_propagation();
                                let next = !this.app.picker.open;
                                this.app.close_all_popups();
                                this.app.picker.open = next;
                                this.app.picker.query.clear();
                                this.app.picker.sel = None;
                                if next {
                                    let fh = this.picker_input.read(cx).focus_handle(cx);
                                    window.focus(&fh, cx);
                                }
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
                        .child(bounds_probe(self.picker_btn_bounds.clone()))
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
                .child(start_without_link)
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
        center_w: f32,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let lane_w = self.app.theme_ui.chat_max_w;
        let pad_x = if center_w < 640.0 { 16.0 } else { 38.0 };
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
        let mut stack = div().w_full().min_w_0().flex().flex_col().gap(px(6.0));

        // 1. Stash strip & expandable tray
        if let Some(stash) = self.render_stash_strip(t, cx) {
            stack = stack.child(stash);
        }
        // 2. Queued follow-ups
        if let Some(queued) = self.render_queued_chips(t, cx) {
            stack = stack.child(queued);
        }
        // 3. `/` slash or `@` mention completion popup
        if let Some(comp_pop) = self.render_composer_completions(t, cx) {
            stack = stack.child(comp_pop);
        }
        // 4. Attached interactive top drawer (AskUser / Oracle / Bash) seamlessly joined
        //    onto the top of the raised composer card (matching T3 ComposerBanner.Attachment).
        let mut composer_unit = div().w_full().min_w_0().flex().flex_col();
        if let Some(banner) = self.render_interactive_banners(t, cx) {
            composer_unit = composer_unit.child(banner);
        }
        composer_unit = composer_unit.child(self.render_composer_card(t, cx));
        stack = stack.child(composer_unit);
        // 5. Slim 24px git context strip beneath composer
        stack = stack.child(self.render_composer_footer(vw, t, cx));

        stack.into_any_element()
    }

    fn render_interactive_banners(
        &mut self,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let sd = self.app.cfg.session_dir.clone();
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
        let neutral_outline = with_alpha(t.input_border, if t.is_light { 145 } else { 95 });

        // Bash destructive command confirmation (T3 error/warning attached banner — no left accent bar)
        if active_has_bash || self.app.demo.bash_confirm.is_some() {
            let (cmd_str, reason, is_live) = if active_has_bash {
                let r = self.app.runs.get(sd.as_ref().unwrap()).unwrap();
                let req = &r.pending_bash.as_ref().unwrap().0;
                (req.command.clone(), req.reason.clone(), true)
            } else {
                let req = self.app.demo.bash_confirm.as_ref().unwrap();
                (req.command.clone(), req.reason.clone(), false)
            };
            let warn_outline = with_alpha(t.red, if t.is_light { 92 } else { 82 });
            let warn_tint = with_alpha(t.red, if t.is_light { 12 } else { 18 });
            let body = div()
                .w_full()
                .min_w_0()
                .px(px(14.0))
                .py(px(11.0))
                .flex()
                .flex_col()
                .gap(px(9.0))
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .flex()
                        .items_start()
                        .gap(px(8.0))
                        .child(
                            div()
                                .mt(px(2.0))
                                .flex_shrink_0()
                                .child(icon(Ico::Shield, 14.0, t.red)),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .w_full()
                                        .min_w_0()
                                        .whitespace_normal()
                                        .text_size(px(T_SMALL))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(t.ink)
                                        .child("Command approval"),
                                )
                                .when(!reason.trim().is_empty(), |d| {
                                    d.child(
                                        div()
                                            .w_full()
                                            .min_w_0()
                                            .whitespace_normal()
                                            .text_size(px(T_CAPTION))
                                            .line_height(px(16.0))
                                            .text_color(t.muted)
                                            .child(SharedString::from(reason)),
                                    )
                                }),
                        ),
                )
                .child(
                    div()
                        .id("bash-confirm-cmd")
                        .w_full()
                        .min_w_0()
                        .max_h(px(140.0))
                        .overflow_y_scroll()
                        .rounded(px(t.r_ctrl))
                        .bg(t.code_bg)
                        .border_1()
                        .border_color(with_alpha(t.hair, 180))
                        .px(px(10.0))
                        .py(px(7.0))
                        .child(
                            div()
                                .w_full()
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_normal()
                                .font_family(MONO_FONT)
                                .text_size(px(T_CAPTION))
                                .line_height(px(17.0))
                                .text_color(t.ink)
                                .child(SharedString::from(cmd_str)),
                        ),
                )
                .child(
                    div()
                        .w_full()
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
                            btn_destructive("bash-allow", "Allow once", t).on_mouse_down(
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
                .into_any_element();
            return Some(attached_banner_shell(t, warn_outline, Some(warn_tint), body));
        }

        // Oracle consultation confirmation (T3 neutral attached banner — no left accent bar)
        if active_has_oracle || self.app.demo.oracle_confirm.is_some() {
            let (req, is_live) = if active_has_oracle {
                let r = self.app.runs.get(sd.as_ref().unwrap()).unwrap();
                (r.pending_oracle.as_ref().unwrap().0.clone(), true)
            } else {
                (self.app.demo.oracle_confirm.clone().unwrap(), false)
            };
            let body = div()
                .w_full()
                .min_w_0()
                .px(px(14.0))
                .py(px(11.0))
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap(px(7.0))
                        .child(icon(Ico::ArrowUpRight, 14.0, t.muted))
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_size(px(T_SMALL))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(t.ink)
                                .child(SharedString::from(format!("Consult Oracle · {}", req.kind))),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(T_CAPTION))
                                .text_color(t.muted)
                                .child(SharedString::from(req.model_label)),
                        ),
                )
                .child(
                    div()
                        .id("oracle-confirm-body")
                        .w_full()
                        .min_w_0()
                        .max_h(px(160.0))
                        .overflow_y_scroll()
                        .flex()
                        .flex_col()
                        .gap(px(5.0))
                        .child(
                            div()
                                .w_full()
                                .min_w_0()
                                .whitespace_normal()
                                .text_size(px(T_SMALL))
                                .line_height(px(19.0))
                                .text_color(t.soft)
                                .child(SharedString::from(req.question)),
                        )
                        .when(!req.files.is_empty(), |d| {
                            d.child(
                                div()
                                    .w_full()
                                    .min_w_0()
                                    .whitespace_normal()
                                    .text_size(px(T_CAPTION))
                                    .line_height(px(16.0))
                                    .text_color(t.faint)
                                    .child(SharedString::from(format!(
                                        "Files: {}",
                                        req.files.join(", ")
                                    ))),
                            )
                        }),
                )
                .child(
                    div()
                        .w_full()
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
                .into_any_element();
            return Some(attached_banner_shell(t, neutral_outline, None, body));
        }

        // AskUser interactive question panel (matching T3 ComposerPendingUserInputPanel):
        // collapsible header row, full-width wrapped markdown question, transparent borderless
        // radio/checkbox option rows with right-aligned shortcut chips, custom answer in main composer.
        if let Some((req, selected, custom_answer, _is_live)) = self.app.pending_question_snapshot()
        {
            let multi = req.multi_select;
            let collapsed = self.app.composer.ask_collapsed;
            let custom_active = !custom_answer.trim().is_empty();
            let shortcut_prefix = if self.app.composer.focused { "Alt+" } else { "" };
            let header_label = if req.header.trim().is_empty() {
                "Question".to_string()
            } else {
                req.header.trim().to_string()
            };

            let header_row = div()
                .id("ask-banner-toggle")
                .w_full()
                .min_w_0()
                .pl(px(20.0))
                .pr(px(14.0))
                .py(px(6.0))
                .cursor_pointer()
                .hover(|s| s.bg(t.hover_side))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.app.composer.ask_collapsed = !this.app.composer.ask_collapsed;
                        cx.notify();
                    }),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            div()
                                .min_w_0()
                                .when(collapsed, |d| d.max_w(gpui::relative(0.45)).truncate())
                                .when(!collapsed, |d| d.whitespace_normal())
                                .text_size(px(T_CAPTION))
                                .text_color(t.muted)
                                .child(SharedString::from(header_label)),
                        )
                        .when(collapsed, |d| {
                            d.child(
                                div()
                                    .flex_shrink_0()
                                    .text_size(px(T_CAPTION))
                                    .text_color(t.faint)
                                    .child("·"),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(T_CAPTION))
                                    .text_color(t.soft)
                                    .child(SharedString::from(collapse_ws(&req.question))),
                            )
                        }),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .gap(px(2.0))
                        .child(
                            div()
                                .size(px(22.0))
                                .rounded(px(t.r_chip))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(icon(
                                    if collapsed {
                                        Ico::ChevUp
                                    } else {
                                        Ico::ChevDown
                                    },
                                    13.0,
                                    t.muted,
                                )),
                        )
                        .child(
                            icon_btn("ask-dismiss", Ico::X, 22.0, 12.5, false, false, t)
                                .tooltip(folk_tooltip("Dismiss question without answering"))
                                .on_mouse_down(
                                    gpui::MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.app.dismiss_pending_question();
                                        cx.notify();
                                    }),
                                ),
                        ),
                );

            let mut panel = div()
                .w_full()
                .min_w_0()
                .flex()
                .flex_col()
                .child(header_row);

            if !collapsed {
                let sel_ctx = self.text_selection_ctx(t, cx);
                let q_salt = hash_str("ask-q", &req.question);
                let mut options_col = div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(1.0));

                for (oi, opt) in req.options.iter().enumerate() {
                    let is_selected =
                        (!custom_active || multi) && selected.get(oi).copied().unwrap_or(false);
                    let show_desc = !opt.description.is_empty() && opt.description != opt.label;
                    options_col = options_col.child(
                        div()
                            .id(SharedString::from(format!("ask-opt-{oi}")))
                            .w_full()
                            .min_w_0()
                            .px(px(6.0))
                            .py(px(6.0))
                            .rounded(px(6.0))
                            .bg(gpui::transparent_black())
                            .cursor_pointer()
                            .hover(|s| s.bg(t.hover_side))
                            .flex()
                            .items_start()
                            .gap(px(10.0))
                            .on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    this.trigger_ask_option(oi, cx);
                                }),
                            )
                            .child(
                                div()
                                    .h(px(20.0))
                                    .flex_shrink_0()
                                    .flex()
                                    .items_center()
                                    .child(if multi {
                                        checkbox_box(is_selected, t)
                                    } else {
                                        radio_dot(is_selected, t)
                                    }),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(px(1.5))
                                    .child(
                                        div()
                                            .w_full()
                                            .min_w_0()
                                            .whitespace_normal()
                                            .text_size(px(T_SMALL))
                                            .line_height(px(20.0))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(if is_selected {
                                                t.ink
                                            } else {
                                                with_alpha(t.ink, 212)
                                            })
                                            .child(SharedString::from(opt.label.clone())),
                                    )
                                    .when(show_desc, |d| {
                                        d.child(
                                            div()
                                                .w_full()
                                                .min_w_0()
                                                .whitespace_normal()
                                                .text_size(px(T_CAPTION))
                                                .line_height(px(16.0))
                                                .text_color(t.muted)
                                                .child(SharedString::from(opt.description.clone())),
                                        )
                                    }),
                            )
                            .when(oi < 9, |d| {
                                d.child(
                                    div()
                                        .h(px(20.0))
                                        .flex_shrink_0()
                                        .flex()
                                        .items_center()
                                        .child(kbd_chip(format!("{shortcut_prefix}{}", oi + 1), t)),
                                )
                            }),
                    );
                }

                let scroll_body = div()
                    .id("ask-banner-scroll")
                    .w_full()
                    .min_w_0()
                    .max_h(px(300.0))
                    .overflow_y_scroll()
                    .child(
                        div()
                            .w_full()
                            .min_w_0()
                            .pl(px(14.0))
                            .pr(px(14.0))
                            .pt(px(2.0))
                            .pb(px(10.0))
                            .flex()
                            .flex_col()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .w_full()
                                    .min_w_0()
                                    .px(px(6.0))
                                    .child(render_markdown(
                                        &req.question,
                                        q_salt,
                                        true,
                                        t,
                                        &sel_ctx,
                                    )),
                            )
                            .when(!req.options.is_empty(), |d| d.child(options_col)),
                    );

                panel = panel.child(scroll_body);
            }

            return Some(attached_banner_shell(
                t,
                neutral_outline,
                None,
                panel.into_any_element(),
            ));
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
                            cx.stop_propagation();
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
                .border_1()
                .border_color(with_alpha(
                    t.input_border,
                    if t.is_light { 155 } else { 120 },
                ))
                .shadow(popup_shadows(t))
                .p(px(6.0))
                .flex()
                .flex_col()
                .gap(px(2.0))
                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation());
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
                                            if this.app.composer.stashed_prompts.is_empty() {
                                                this.app.composer.stash_popup_open = false;
                                            }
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

    /// T3-style queued follow-up bubbles (`QueuedRunsControl.tsx`):
    /// right-aligned unfilled outlined bubbles with quiet `Queued · Send now · ×` controls below.
    fn render_queued_chips(&self, t: Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let sd = self.app.cfg.session_dir.as_ref()?;
        let run = self.app.runs.get(sd)?;
        if run.queued.is_empty() {
            return None;
        }
        let mut list = div()
            .w_full()
            .flex()
            .flex_col()
            .items_end()
            .gap(px(6.0));
        for (qi, (txt, attachments)) in run.queued.iter().enumerate() {
            let trimmed = txt.trim();
            let can_steer_now = attachments.is_empty() && !trimmed.is_empty();
            let mut bubble = div()
                .max_w(gpui::relative(0.82))
                .min_w_0()
                .rounded(px(t.r_modal))
                .border_1()
                .border_color(with_alpha(t.muted, if t.is_light { 115 } else { 95 }))
                .px(px(12.0))
                .py(px(7.0))
                .flex()
                .flex_col()
                .gap(px(4.0));
            if !attachments.is_empty() {
                let mut arow = div().flex().flex_wrap().gap(px(4.0));
                for att in attachments {
                    arow = arow.child(
                        div()
                            .px(px(6.0))
                            .py(px(1.5))
                            .rounded(px(t.r_chip))
                            .bg(t.raised)
                            .text_size(px(T_CAPTION))
                            .text_color(t.muted)
                            .child(SharedString::from(att.name.clone())),
                    );
                }
                bubble = bubble.child(arow);
            }
            if !trimmed.is_empty() {
                bubble = bubble.child(
                    div()
                        .min_w_0()
                        .whitespace_normal()
                        .text_size(px(T_SMALL))
                        .line_height(px(19.0))
                        .text_color(t.muted)
                        .child(SharedString::from(trimmed.to_string())),
                );
            }

            let mut actions = div()
                .mr(px(4.0))
                .flex()
                .items_center()
                .justify_end()
                .gap(px(6.0))
                .text_size(px(T_CAPTION))
                .text_color(t.muted)
                .child(div().text_color(t.faint).child("Queued"));
            if can_steer_now {
                actions = actions.child(
                    div()
                        .id(SharedString::from(format!("q-send-{qi}")))
                        .h(px(20.0))
                        .px(px(6.0))
                        .rounded(px(t.r_chip))
                        .cursor_pointer()
                        .tooltip(folk_tooltip("Send into the current turn"))
                        .hover(|s| s.bg(t.hover_side).text_color(t.ink))
                        .flex()
                        .items_center()
                        .gap(px(3.0))
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                if let Some(d) = this.app.cfg.session_dir.clone() {
                                    let promoted = this
                                        .app
                                        .runs
                                        .get_mut(&d)
                                        .filter(|r| qi < r.queued.len())
                                        .map(|r| r.queued.remove(qi));
                                    if let Some((text, atts)) = promoted {
                                        if !atts.is_empty() || !this.app.steer_active_run(text.clone())
                                        {
                                            if let Some(r) = this.app.runs.get_mut(&d) {
                                                r.queued.insert(qi.min(r.queued.len()), (text, atts));
                                            }
                                        }
                                    }
                                }
                                cx.notify();
                            }),
                        )
                        .child(icon(Ico::ArrowUp, 11.0, t.muted))
                        .child("Send now"),
                );
            }
            actions = actions.child(
                div()
                    .id(SharedString::from(format!("q-del-{qi}")))
                    .size(px(20.0))
                    .rounded(px(t.r_chip))
                    .cursor_pointer()
                    .tooltip(folk_tooltip("Remove from queue"))
                    .hover(|s| s.bg(t.hover_side))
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
                    .child(icon(Ico::X, 11.0, t.muted)),
            );

            list = list.child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .items_end()
                    .gap(px(3.0))
                    .child(bubble)
                    .child(actions),
            );
        }
        Some(list.into_any_element())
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
                .track_scroll(&self.scroll_slashes)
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
                        .flex_shrink_0()
                        .tooltip(folk_tooltip(desc.clone()))
                        .px(px(9.0))
                        .rounded(px(t.r_ctrl))
                        .cursor_pointer()
                        .bg(if active { t.sel_side } else { gpui::transparent_black() })
                        .hover(|s| s.bg(if active { t.sel_side } else { t.hover_side }))
                        .flex()
                        .items_center()
                        .gap(px(12.0))
                        .on_mouse_move(cx.listener(move |this, _, _, cx| {
                            if this.app.composer.slash_sel != i {
                                this.app.composer.slash_sel = i;
                                cx.notify();
                            }
                        }))
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                this.apply_picked_slash(&cmd_pick, false);
                                cx.notify();
                            }),
                        )
                        .child(
                            div()
                                .w(px(108.0))
                                .overflow_hidden()
                                .text_ellipsis()
                                .flex_shrink_0()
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
                .border_1()
                .border_color(with_alpha(
                    t.input_border,
                    if t.is_light { 155 } else { 120 },
                ))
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
                        .on_mouse_move(cx.listener(move |this, _, _, cx| {
                            if this.app.composer.mention_sel != i {
                                this.app.composer.mention_sel = i;
                                cx.notify();
                            }
                        }))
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
        let pending_q = self.app.pending_question_snapshot();
        let answering_question = pending_q.is_some();
        let can_submit_question = pending_q
            .as_ref()
            .is_some_and(|(_, sel, custom, _)| !custom.trim().is_empty() || sel.iter().any(|&b| b));
        let has_text = !self.app.composer.input.trim().is_empty();
        let has_payload = has_text || !self.app.composer.pending_attachments.is_empty();
        let wd = self.app.cfg.workdir.clone();
        let (loop_mode, _) = self.app.effective_loop_mode_for(&wd);
        let loop_open = self.app.composer.loop_menu_open;

        let mut card = div()
            .w_full()
            .rounded(px(t.r_modal))
            .bg(t.raised)
            .border_1()
            .border_color(with_alpha(
                t.input_border,
                if t.is_light { 145 } else { 95 },
            ))
            .pl(px(16.0))
            .pr(px(12.0))
            .pt(px(13.0))
            .pb(px(10.0))
            .flex()
            .flex_col()
            .gap(px(10.0));

        // Pending attachment chips (hidden while answering a structured question)
        if !answering_question && !self.app.composer.pending_attachments.is_empty() {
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
                                            let removed =
                                                this.app.composer.pending_attachments.remove(ai);
                                            this.app
                                                .composer
                                                .pending_attachment_sources
                                                .remove(&removed.saved_path);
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

        // Zero-flicker multiline GPUI TextInput (generous 34px min-height matching T3 & pre-GPUI)
        card = card.child(
            div()
                .w_full()
                .min_h(px(34.0))
                .px(px(2.0))
                .pt(px(2.0))
                .child(self.composer_input.clone()),
        );

        // Clean T3 utility footer bar (32px controls: + attach, Single ⌄ loop, 32px circular Send/Stop)
        let stop_shadow = vec![BoxShadow {
            color: with_alpha(t.destructive, if t.is_light { 58 } else { 72 }),
            offset: point(px(0.0), px(1.0)),
            blur_radius: px(4.0),
            spread_radius: px(0.0),
            inset: false,
        }];
        let send_shadow = vec![BoxShadow {
            color: with_alpha(t.link, if t.is_light { 58 } else { 64 }),
            offset: point(px(0.0), px(1.0)),
            blur_radius: px(4.0),
            spread_radius: px(0.0),
            inset: false,
        }];
        let stop_btn = |id: &'static str, cx: &mut Context<Self>| {
            div()
                .id(id)
                .size(px(32.0))
                .rounded_full()
                .bg(with_alpha(t.destructive, 232))
                .border_1()
                .border_color(with_alpha(t.destructive_fg, if t.is_light { 36 } else { 26 }))
                .shadow(stop_shadow.clone())
                .cursor_pointer()
                .tooltip(folk_tooltip("Interrupt (Esc)"))
                .hover(move |s| s.bg(t.destructive))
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
                .child(icon(Ico::StopT3, 12.0, t.destructive_fg))
        };
        let bottom = if answering_question {
            // T3 ComposerPrimaryActions footer for pending user input: clean right-aligned
            // "Submit answer" pill button (+ Stop button when a run is active).
            div()
                .w_full()
                .h(px(32.0))
                .flex()
                .items_center()
                .justify_end()
                .gap(px(8.0))
                .child(
                    div()
                        .id("ask-submit")
                        .h(px(28.0))
                        .px(px(14.0))
                        .rounded_full()
                        .bg(if can_submit_question { t.link } else { t.track })
                        .text_size(px(T_SMALL))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(if can_submit_question {
                            t.primary_fg
                        } else {
                            t.faint
                        })
                        .when(can_submit_question, |s| {
                            s.border_1()
                                .border_color(with_alpha(
                                    t.primary_fg,
                                    if t.is_light { 24 } else { 20 },
                                ))
                                .shadow(send_shadow)
                                .cursor_pointer()
                                .hover(|h| h.bg(t.send_hover))
                        })
                        .flex()
                        .items_center()
                        .justify_center()
                        .flex_shrink_0()
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                if this.app.submit_pending_question() {
                                    cx.notify();
                                }
                            }),
                        )
                        .child("Submit answer"),
                )
                .when(is_running, |d| d.child(stop_btn("comp-stop-ask", cx)))
        } else {
            div()
                .w_full()
                .h(px(32.0))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            div()
                                .id("comp-attach")
                                .size(px(32.0))
                                .rounded(px(t.r_ctrl))
                                .cursor_pointer()
                                .tooltip(folk_tooltip("Attach file (or drop files / Ctrl+V image)"))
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
                                .child(icon(Ico::Plus, 17.5, t.muted)),
                        )
                        .child(
                            div()
                                .id("comp-loop-pill")
                                .relative()
                                .h(px(32.0))
                                .px(px(10.0))
                                .rounded(px(t.r_ctrl))
                                .cursor_pointer()
                                .tooltip(folk_tooltip("Multi-pass mode"))
                                .bg(if loop_open {
                                    t.sel_side
                                } else {
                                    gpui::transparent_black()
                                })
                                .hover(|s| s.bg(if loop_open { t.sel_side } else { t.hover_side }))
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .on_mouse_down(
                                    gpui::MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        cx.stop_propagation();
                                        let next = !this.app.composer.loop_menu_open;
                                        this.app.close_all_popups();
                                        this.app.composer.loop_menu_open = next;
                                        cx.notify();
                                    }),
                                )
                                .child(bounds_probe(self.loop_btn_bounds.clone()))
                                .child(icon(
                                    Ico::Refresh,
                                    14.5,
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
                                .child(icon(Ico::ChevDown, 12.0, t.muted)),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .when(has_text, |d| {
                            d.child(
                                div()
                                    .id("comp-stash-btn")
                                    .size(px(32.0))
                                    .rounded(px(t.r_ctrl))
                                    .cursor_pointer()
                                    .tooltip(folk_tooltip("Stash draft (/stash)"))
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
                                    .child(icon(Ico::Bookmark, 15.0, t.muted)),
                            )
                        })
                        .when(is_running && has_payload, |d| {
                            d.child(stop_btn("comp-stop-inline", cx))
                        })
                        .when(is_running && !has_payload, |d| {
                            d.child(stop_btn("comp-stop", cx))
                        })
                        .when(!is_running || has_payload, |d| {
                            d.child(
                                div()
                                    .id("comp-send")
                                    .size(px(32.0))
                                    .rounded_full()
                                    .bg(if has_payload { t.link } else { t.track })
                                    .when(has_payload, |s| {
                                        s.border_1()
                                            .border_color(with_alpha(
                                                t.primary_fg,
                                                if t.is_light { 24 } else { 20 },
                                            ))
                                            .shadow(send_shadow)
                                            .cursor_pointer()
                                            .hover(|h| h.bg(t.send_hover))
                                    })
                                    .tooltip(folk_tooltip(if is_running {
                                        "Steer run (Enter) · Queue follow-up (Ctrl+Enter)"
                                    } else {
                                        "Send message (Enter)"
                                    }))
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
                                    .child(if is_running {
                                        icon(Ico::CornerUpRight, 15.0, t.primary_fg)
                                    } else {
                                        icon(
                                            Ico::SendArrowT3,
                                            14.0,
                                            if has_payload { t.primary_fg } else { t.muted },
                                        )
                                    }),
                            )
                        }),
                )
        };

        card.child(bottom).into_any_element()
    }

    fn render_composer_footer(
        &self,
        vw: f32,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.app.no_project_active {
            return div()
                .w_full()
                .h(px(24.0))
                .pt(px(2.0))
                .px(px(6.0))
                .flex()
                .items_center()
                .gap(px(6.0))
                .child(icon(Ico::CircleDot, 11.5, t.faint))
                .child(
                    div()
                        .text_size(px(T_CAPTION))
                        .text_color(t.muted)
                        .child("No project"),
                )
                .into_any_element();
        }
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
            .h(px(24.0))
            .pt(px(2.0))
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
