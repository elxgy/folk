// Central chat transcript: in-thread Ctrl+F find bar, message/work-group loop,
// live streaming/thinking/subagents, soft top scroll fade, timeline minimap hook, and jump-to-bottom pill.
use super::composer::composer_text_height;
use super::minimap::derive_minimap_turns;
use super::{centered_lane, latest_thinking_headline, lines_fingerprint, stable_thinking_tail};
use crate::gui::render::{
    render_error, render_live_markdown, render_message, render_work_group, MessageActions,
};
use crate::gui::theme::*;
use crate::gui::ui_kit;
use crate::gui::{FolkApp, LiveSubagent, SubagentState};
use eframe::egui::{self, Align, Align2, CornerRadius, Frame, Margin, RichText, Sense, Vec2};

fn render_live_subagents(ui: &mut egui::Ui, subagents: &[LiveSubagent], col_w: f32) {
    if subagents.is_empty() {
        return;
    }
    ui.add_space(6.0);
    let card_w = col_w.max(160.0);
    Frame::new()
        .fill(theme().raised)
        .corner_radius(CornerRadius::same(theme().r_card))
        .inner_margin(Margin::symmetric(12, 9))
        .show(ui, |ui| {
            let inner_w = (card_w - 24.0).max(120.0);
            ui.set_width(inner_w);
            ui.set_max_width(inner_w);
            let done_cnt = subagents
                .iter()
                .filter(|s| matches!(s.status, SubagentState::Done | SubagentState::Error))
                .count();
            let running_cnt = subagents
                .iter()
                .filter(|s| s.status == SubagentState::Running)
                .count();
            let queued_cnt = subagents
                .iter()
                .filter(|s| s.status == SubagentState::Queued)
                .count();
            let title = if subagents.len() == 1 {
                "Subagent"
            } else {
                "Subagents"
            };
            let summary = if subagents.len() == 1 {
                match subagents[0].status {
                    SubagentState::Queued => "queued".to_string(),
                    SubagentState::Running => "running".to_string(),
                    SubagentState::Done => "done".to_string(),
                    SubagentState::Error => "error".to_string(),
                }
            } else if running_cnt == 0 && queued_cnt == 0 {
                format!("{done_cnt}/{} done", subagents.len())
            } else if queued_cnt > 0 {
                format!("{done_cnt}/{} done · {running_cnt} running · {queued_cnt} queued", subagents.len())
            } else {
                format!("{done_cnt}/{} done · {running_cnt} running", subagents.len())
            };
            let (hrect, _) = ui.allocate_exact_size(Vec2::new(inner_w, 22.0), Sense::hover());
            stroke_icon(
                ui.painter(),
                egui::pos2(hrect.min.x + 9.0, hrect.center().y),
                15.0,
                Ico::GitBranch,
                theme().muted,
            );
            ui.painter().text(
                egui::pos2(hrect.min.x + 24.0, hrect.center().y),
                Align2::LEFT_CENTER,
                title,
                fm(T_MICRO),
                theme().ink,
            );
            ui.painter().text(
                egui::pos2(hrect.max.x, hrect.center().y),
                Align2::RIGHT_CENTER,
                summary,
                f(T_CAPTION),
                theme().faint,
            );
            ui.add_space(4.0);
            for (idx, sub) in subagents.iter().enumerate() {
                if idx > 0 {
                    let (sep, _) = ui.allocate_exact_size(Vec2::new(inner_w, 1.0), Sense::hover());
                    ui.painter()
                        .rect_filled(sep, CornerRadius::ZERO, with_alpha(theme().hair, 180));
                }
                let subtitle = if !sub.detail.trim().is_empty() {
                    sub.detail.as_str()
                } else {
                    sub.task.as_str()
                };
                let has_detail = !subtitle.trim().is_empty();
                let row_h = if has_detail { 46.0 } else { 30.0 };
                let (r, _) = ui.allocate_exact_size(Vec2::new(inner_w, row_h), Sense::hover());
                let top_cy = r.min.y + 15.0;
                match sub.status {
                    SubagentState::Queued => {
                        stroke_icon(
                            ui.painter(),
                            egui::pos2(r.min.x + 9.0, top_cy),
                            13.0,
                            Ico::Circle,
                            theme().faint,
                        );
                    }
                    SubagentState::Running => {
                        ui_kit::paint_spinner(
                            ui.painter(),
                            egui::pos2(r.min.x + 9.0, top_cy),
                            5.0,
                            1.35,
                            ui.input(|i| i.time),
                            theme().link,
                        );
                    }
                    SubagentState::Done => {
                        ui.painter()
                            .circle_filled(egui::pos2(r.min.x + 9.0, top_cy), 3.5, theme().ok);
                    }
                    SubagentState::Error => {
                        ui.painter()
                            .circle_filled(egui::pos2(r.min.x + 9.0, top_cy), 3.5, theme().red);
                    }
                }
                let elapsed = sub
                    .finished_secs
                    .unwrap_or_else(|| sub.started.elapsed().as_secs());
                let meta = if sub.status == SubagentState::Queued {
                    "Queued".to_string()
                } else if sub.steps > 0 {
                    format!(
                        "{} step{} · {elapsed}s",
                        sub.steps,
                        if sub.steps == 1 { "" } else { "s" }
                    )
                } else {
                    format!("{elapsed}s")
                };
                let meta_w = measure_text_w(ui, &meta, f(T_CAPTION));
                ui.painter().text(
                    egui::pos2(r.max.x, top_cy),
                    Align2::RIGHT_CENTER,
                    &meta,
                    f(T_CAPTION),
                    theme().faint,
                );
                let wt_pill_w = if sub.worktree {
                    measure_text_w(ui, "worktree", f(T_CAPTION)) + 14.0
                } else {
                    0.0
                };
                let wt_w = if sub.worktree { wt_pill_w + 8.0 } else { 0.0 };
                let role_max = (r.width() - 24.0 - meta_w - 12.0 - wt_w).max(40.0);
                let role_shown = ellipsize(ui.ctx(), &sub.role, fm(T_SMALL), role_max);
                let role_w = measure_text_w(ui, &role_shown, fm(T_SMALL));
                ui.painter().text(
                    egui::pos2(r.min.x + 22.0, top_cy),
                    Align2::LEFT_CENTER,
                    &role_shown,
                    fm(T_SMALL),
                    theme().ink,
                );
                let mut header_end = r.min.x + 22.0 + role_w;
                if sub.worktree {
                    let pill = egui::Rect::from_min_size(
                        egui::pos2(header_end + 8.0, top_cy - 10.0),
                        Vec2::new(wt_pill_w, 20.0),
                    );
                    ui.painter().rect_filled(
                        pill,
                        CornerRadius::same(theme().r_chip),
                        theme().chip_subtle,
                    );
                    ui.painter().text(
                        pill.center(),
                        Align2::CENTER_CENTER,
                        "worktree",
                        f(T_CAPTION),
                        theme().muted,
                    );
                    header_end = pill.max.x;
                }
                if !sub.task.trim().is_empty() && sub.task.trim() != subtitle.trim() {
                    let tx = header_end + 8.0;
                    let tw = (r.max.x - meta_w - 12.0 - tx).max(0.0);
                    if tw >= 48.0 {
                        ui.painter().text(
                            egui::pos2(tx, top_cy),
                            Align2::LEFT_CENTER,
                            ellipsize(ui.ctx(), &collapse_ws(&sub.task), f(T_CAPTION), tw),
                            f(T_CAPTION),
                            theme().faint,
                        );
                    }
                }
                if has_detail {
                    let detail_max = (r.width() - 24.0).max(40.0);
                    let shown_detail = ellipsize(
                        ui.ctx(),
                        &collapse_ws(subtitle),
                        f(T_CAPTION),
                        detail_max,
                    );
                    ui.painter().text(
                        egui::pos2(r.min.x + 22.0, r.min.y + 35.0),
                        Align2::LEFT_CENTER,
                        shown_detail,
                        f(T_CAPTION),
                        if sub.status == SubagentState::Error {
                            theme().red
                        } else {
                            theme().muted
                        },
                    );
                }
            }
        });
    ui.add_space(4.0);
}

struct LiveRunSnapshot {
    started: std::time::Instant,
    partial: String,
    reasoning: String,
    tool_cmd: Option<String>,
    tool_out: String,
    live_status: Option<String>,
    live_subagents: Vec<LiveSubagent>,
    tok_s: Option<f32>,
    waiting_approval: bool,
}

impl FolkApp {
    pub(crate) fn transcript(&mut self, ui: &mut egui::Ui) {
        let lane_w = self.theme_ui.chat_max_w;
        let compact = self.theme_ui.density_compact;
        let side_pad = if ui.ctx().viewport_rect().width() < 640.0 {
            16
        } else {
            32
        };
        egui::CentralPanel::default()
            .frame(Frame::new().fill(theme().bg).inner_margin(Margin {
                left: side_pad,
                right: side_pad,
                top: if compact { 10 } else { 16 },
                bottom: if compact { 14 } else { 24 },
            }))
            .show(ui, |ui| {
                let t_rect = ui.max_rect();
                let pointer_pos = ui.ctx().pointer_hover_pos();
                let pointer_in = pointer_pos.map(|p| t_rect.contains(p)).unwrap_or(false);
                // Ignore wheel events when a modal or floating popup owns the pointer above the transcript.
                let overlay_above_transcript = self.any_modal_open
                    || self.composer.model_menu_open
                    || self.composer.loop_menu_open
                    || self.picker.open
                    || self.composer.stash_popup_open;
                let wheel_up = ui.input(|i| i.smooth_scroll_delta.y) > 0.0;
                let mut follow = self.follow;
                let mut user_scrolled_up = false;
                if wheel_up && pointer_in && !overlay_above_transcript {
                    follow = false;
                    user_scrolled_up = true;
                }
                let is_running = self.active_is_running() || self.demo.live_preview;
                let active_live = self.snapshot_active_live();
                let mut actions = MessageActions::default();

                // Optional in-thread Ctrl+F find bar (via ui_kit::find_bar)
                let (tf_active_idx, tf_scroll_now) =
                    self.render_thread_find_bar(ui, lane_w, &mut follow);

                let (scroll_target_idx, scroll_target_top) = if tf_scroll_now {
                    (tf_active_idx, false)
                } else {
                    (self.thread_find.scroll_to_line_idx.take(), true)
                };
                let scroll_bottom_now = self.scroll_to_bottom_now;
                self.scroll_to_bottom_now = false;
                if scroll_target_idx.is_some() {
                    follow = false;
                }
                let fp = lines_fingerprint(&self.lines);
                if self.caches.minimap.0 != self.lines.len() || self.caches.minimap.1 != fp {
                    self.caches.minimap = (self.lines.len(), fp, derive_minimap_turns(&self.lines));
                }
                let minimap_turns = self.caches.minimap.2.clone();
                let mut toggled_inline = false;
                let follow_before_scroll = follow;

                let mut sa = egui::ScrollArea::vertical()
                    .id_salt("chat-transcript-scroll")
                    .auto_shrink([false, false])
                    .scroll_bar_visibility(
                        egui::containers::scroll_area::ScrollBarVisibility::VisibleWhenNeeded,
                    )
                    .stick_to_bottom(follow);
                if scroll_bottom_now {
                    sa = sa.animated(false);
                }
                let out = sa.show(ui, |ui| {
                    let vh = ui.max_rect().height();
                    let mut turn_ranges: Vec<Option<(f32, f32)>> = vec![None; minimap_turns.len()];
                    let mut cur_turn_slot: Option<usize> = None;
                    let mut next_turn_slot = 0usize;
                    let mut extend_turn = |slot: Option<usize>, r: egui::Rect| {
                        if let Some(ti) = slot {
                            if let Some(entry) = turn_ranges.get_mut(ti) {
                                *entry = Some(match *entry {
                                    Some((y0, y1)) => (y0.min(r.min.y), y1.max(r.max.y)),
                                    None => (r.min.y, r.max.y),
                                });
                            }
                        }
                    };
                    let lane_resp = centered_lane(ui, lane_w, |ui, col_w, off| {
                        ui.spacing_mut().item_spacing.y = if compact { 2.0 } else { 6.0 };
                        let lines_empty = self.lines.is_empty();
                        if lines_empty && !is_running {
                            let comp_h =
                                composer_text_height(ui, &self.composer.input, (col_w - 28.0).max(80.0))
                                    + 94.0;
                            let est_content_h = 154.0 + comp_h;
                            ui.add_space(((vh - est_content_h) / 2.0).max(20.0));
                            ui.vertical_centered(|ui| {
                                let (mrect, _) =
                                    ui.allocate_exact_size(Vec2::splat(44.0), Sense::hover());
                                paint_folk_mark(ui.painter(), mrect, theme());
                                ui.add_space(8.0);
                                ui.label(RichText::new("folk").font(fb(26.0)).color(theme().ink));
                            });
                            ui.add_space(10.0);
                            let hero_w = col_w;
                            ui.set_width(hero_w);
                            self.draft_project_heading(ui);
                            ui.add_space(12.0);
                            self.interactive_banners(ui, hero_w);
                            self.stash_strip(ui);
                            self.composer_card(ui);
                        }
                        let last_final_idx = self
                            .lines
                            .iter()
                            .rposition(|l| l.starts_with("--- final ---\n"));
                        let can_regen = !is_running && self.cfg.session_dir.is_some();
                        let mut first_you = true;
                        let mut final_ord = 0usize;
                        let mut i = 0;
                        while i < self.lines.len() {
                            let is_work = |s: &str| {
                                s.starts_with("$ ")
                                    || s.starts_with("> ")
                                    || s.starts_with("thinking: ")
                                    || s.starts_with("@oracle ")
                                    || s.starts_with("@subagent ")
                                    || s.starts_with("@loop ")
                            };
                            if is_work(&self.lines[i]) {
                                let start = i;
                                while i < self.lines.len() && is_work(&self.lines[i]) {
                                    i += 1;
                                }
                                let end = i;
                                let block_match = tf_active_idx
                                    .map(|t| t >= start && t < end)
                                    .unwrap_or(false);
                                let block_resp = ui.push_id(("work-grp", start), |ui| {
                                    render_work_group(
                                        ui,
                                        &self.lines[start..end],
                                        start,
                                        &mut self.expanded_tools,
                                        &mut self.auto_expanded_tools,
                                        &mut self.open_thoughts,
                                    )
                                });
                                extend_turn(cur_turn_slot, block_resp.response.rect);
                                if block_resp.inner {
                                    follow = false;
                                    toggled_inline = true;
                                }
                                if block_match {
                                    let bar = egui::Rect::from_min_size(
                                        egui::pos2(
                                            block_resp.response.rect.min.x - 8.0,
                                            block_resp.response.rect.min.y,
                                        ),
                                        Vec2::new(
                                            2.5,
                                            block_resp.response.rect.height().max(18.0),
                                        ),
                                    );
                                    ui.painter().rect_filled(
                                        bar,
                                        CornerRadius::same(2),
                                        theme().find_active,
                                    );
                                }
                                if scroll_target_idx
                                    .map(|t| t >= start && t < end)
                                    .unwrap_or(false)
                                {
                                    ui.scroll_to_rect(block_resp.response.rect, Some(Align::Center));
                                }
                            } else if let Some(rest) = self.lines[i].strip_prefix("ERROR: ") {
                                let can_retry = self.composer.last_prompt.is_some() && !is_running;
                                let err_resp = ui.push_id(("err-row", i), |ui| {
                                    render_error(ui, rest, col_w, can_retry)
                                });
                                let (retry, open_settings) = err_resp.inner;
                                extend_turn(cur_turn_slot, err_resp.response.rect);
                                actions.retry |= retry;
                                actions.open_settings |= open_settings;
                                i += 1;
                            } else {
                                let cur_final_ord =
                                    if self.lines[i].starts_with("--- final ---\n") {
                                        let o = final_ord;
                                        final_ord += 1;
                                        Some(o)
                                    } else {
                                        None
                                    };
                                let is_you = self.lines[i].starts_with("You: ");
                                if is_you {
                                    while next_turn_slot < minimap_turns.len()
                                        && minimap_turns[next_turn_slot].line_idx < i
                                    {
                                        next_turn_slot += 1;
                                    }
                                    if minimap_turns
                                        .get(next_turn_slot)
                                        .map(|t| t.line_idx == i)
                                        .unwrap_or(false)
                                    {
                                        cur_turn_slot = Some(next_turn_slot);
                                        next_turn_slot += 1;
                                    }
                                }
                                let is_find_active = tf_active_idx == Some(i);
                                let row_resp = ui.push_id(("msg-row", i), |ui| {
                                    let ctx = ui.ctx().clone();
                                    let sd_ref = self.cfg.session_dir.as_deref();
                                    let wd_ref = &self.cfg.workdir;
                                    let cache_ref = &mut self.caches.thumb;
                                    let mut lookup = |name: &str| {
                                        let path = crate::gui::resolve_attachment_path(
                                            sd_ref, wd_ref, name,
                                        )?;
                                        let (tid, sz) = crate::gui::load_png_texture(
                                            &ctx, cache_ref, &path, 360,
                                        )?;
                                        Some((path, tid, sz))
                                    };
                                    render_message(
                                        ui,
                                        &self.lines[i],
                                        col_w,
                                        i,
                                        cur_final_ord,
                                        last_final_idx == Some(i),
                                        can_regen,
                                        is_find_active,
                                        &mut self.open_thoughts,
                                        &mut first_you,
                                        &mut actions,
                                        &mut lookup,
                                    )
                                });
                                if row_resp.inner {
                                    follow = false;
                                    toggled_inline = true;
                                }
                                extend_turn(cur_turn_slot, row_resp.response.rect);
                                if is_find_active && !is_you {
                                    let bar = egui::Rect::from_min_size(
                                        egui::pos2(
                                            row_resp.response.rect.min.x - 8.0,
                                            row_resp.response.rect.min.y + 4.0,
                                        ),
                                        Vec2::new(
                                            2.5,
                                            (row_resp.response.rect.height() - 8.0).max(16.0),
                                        ),
                                    );
                                    ui.painter().rect_filled(
                                        bar,
                                        CornerRadius::same(2),
                                        theme().find_active,
                                    );
                                }
                                if scroll_target_idx == Some(i) {
                                    if scroll_target_top && is_you {
                                        let target = egui::Rect::from_min_max(
                                            egui::pos2(
                                                row_resp.response.rect.min.x,
                                                row_resp.response.rect.min.y - 16.0,
                                            ),
                                            row_resp.response.rect.max,
                                        );
                                        ui.scroll_to_rect(target, Some(Align::TOP));
                                    } else {
                                        ui.scroll_to_rect(
                                            row_resp.response.rect,
                                            Some(Align::Center),
                                        );
                                    }
                                }
                                i += 1;
                            }
                        }
                        if let Some(live) = active_live {
                            if self.render_live_run(ui, &live, col_w) {
                                follow = false;
                                toggled_inline = true;
                            }
                        }
                        ui.add_space(8.0);
                        let (end_anchor, _) =
                            ui.allocate_exact_size(Vec2::new(col_w, 1.0), Sense::hover());
                        if scroll_bottom_now {
                            ui.scroll_to_rect(end_anchor, Some(Align::BOTTOM));
                        }
                        32.0 + off
                    });
                    let left_gutter_px = lane_resp.inner;
                    (turn_ranges, left_gutter_px)
                });

                // Softly dissolve scrolled prose beneath the borderless top header.
                let fade_h = out.state.unclamped_offset().y.clamp(0.0, 20.0);
                if fade_h > 1.0 {
                    ui_kit::top_scroll_fade(ui.painter(), out.inner_rect, fade_h);
                }

                let (turn_ranges, left_gutter_px) = out.inner;
                self.apply_message_actions(actions, is_running);

                let at_bottom = out.state.unclamped_offset().y + out.inner_rect.height()
                    >= out.content_size.y - 4.0;
                let overflow = out.content_size.y > out.inner_rect.height() + 4.0;
                if toggled_inline && follow_before_scroll {
                    // Prevent ScrollArea's stick_to_bottom from yanking down on the expand frame.
                    self.follow = false;
                    ui.ctx().request_discard("toggle-unfollow");
                } else if follow && overflow && !at_bottom && !scroll_bottom_now {
                    // User dragged the scrollbar handle or used PageUp away from bottom.
                    follow = false;
                } else if !follow
                    && !user_scrolled_up
                    && !toggled_inline
                    && scroll_target_idx.is_none()
                    && overflow
                    && at_bottom
                {
                    // User scrolled manually back to the bottom -> seamlessly resume auto-follow.
                    follow = true;
                }

                if let Some(line_idx) = self.render_timeline_minimap(
                    ui,
                    t_rect,
                    out.inner_rect,
                    &minimap_turns,
                    &turn_ranges,
                    left_gutter_px,
                    at_bottom,
                ) {
                    self.thread_find.scroll_to_line_idx = Some(line_idx);
                    follow = false;
                }

                self.follow = follow;
                if !self.any_modal_open && !follow && overflow && !at_bottom {
                    self.render_jump_to_bottom(ui, out.inner_rect);
                }
            });
    }

    fn snapshot_active_live(&self) -> Option<LiveRunSnapshot> {
        self.cfg
            .session_dir
            .as_ref()
            .and_then(|sd| {
                self.runs.get(sd).map(|r| {
                    let live_tok_s = r.last_tok_s.or_else(|| {
                        let elapsed = r.first_tok_at?.elapsed().as_secs_f32();
                        (elapsed >= 0.35 && r.tok_chars >= 20)
                            .then(|| (r.tok_chars as f32 / 4.0) / elapsed)
                    });
                    LiveRunSnapshot {
                        started: r.started,
                        partial: r.partial.clone(),
                        reasoning: r.reasoning.clone(),
                        tool_cmd: r.live_tool_cmd.clone(),
                        tool_out: r.live_tool_out.clone(),
                        live_status: r.live_status.clone(),
                        live_subagents: r.live_subagents.clone(),
                        tok_s: live_tok_s,
                        waiting_approval: r.pending_question.is_some()
                            || r.pending_oracle.is_some()
                            || r.pending_bash.is_some(),
                    }
                })
            })
            .or_else(|| {
                self.demo.live_preview.then(|| LiveRunSnapshot {
                    started: std::time::Instant::now() - std::time::Duration::from_secs(7),
                    partial: String::new(),
                    reasoning: "Inspecting composer slash popup bounds and checking how egui ScrollArea clamps selected rows when navigating with arrow keys.\nComparing live thinking tail slicing against T3 Code's single-line collapsible disclosure pattern to avoid token-by-token reflow flicker.".to_string(),
                    tool_cmd: None,
                    tool_out: String::new(),
                    live_status: None,
                    live_subagents: vec![
                        LiveSubagent {
                            role: "scout".to_string(),
                            task: "Audit chat.rs slash popup and ScrollArea bounds".to_string(),
                            worktree: false,
                            slot_id: Some(1),
                            status: SubagentState::Done,
                            detail: "bash: rg -n slash-popup-scroll src/gui/chat/".to_string(),
                            steps: 4,
                            started: std::time::Instant::now(),
                            finished_secs: Some(3),
                        },
                        LiveSubagent {
                            role: "reviewer".to_string(),
                            task: "Verify subagent card layout in dark and light themes".to_string(),
                            worktree: true,
                            slot_id: Some(2),
                            status: SubagentState::Running,
                            detail: "edit_file: src/gui/render/work_group.rs".to_string(),
                            steps: 2,
                            started: std::time::Instant::now() - std::time::Duration::from_secs(5),
                            finished_secs: None,
                        },
                    ],
                    tok_s: None,
                    waiting_approval: false,
                })
            })
    }

    fn render_thread_find_bar(
        &mut self,
        ui: &mut egui::Ui,
        lane_w: f32,
        follow: &mut bool,
    ) -> (Option<usize>, bool) {
        if !self.thread_find.open {
            return (None, false);
        }
        let mut tf_matches: Vec<usize> = Vec::new();
        let q_low = self.thread_find.query.trim().to_lowercase();
        if !q_low.is_empty() {
            for (idx, line) in self.lines.iter().enumerate() {
                let searchable = line
                    .strip_prefix("You: ")
                    .or_else(|| line.strip_prefix("--- final ---\n"))
                    .or_else(|| line.strip_prefix("thinking: "))
                    .or_else(|| line.strip_prefix("@turn "))
                    .or_else(|| line.strip_prefix("@note "))
                    .or_else(|| line.strip_prefix("@loop "))
                    .or_else(|| line.strip_prefix("@steer "))
                    .unwrap_or(line);
                if searchable.to_lowercase().contains(&q_low) {
                    tf_matches.push(idx);
                }
            }
        }
        let mut action = ui_kit::FindBarAction {
            changed: false,
            step: 0,
            close: false,
        };
        centered_lane(ui, lane_w, |ui, tf_bar_w, _| {
            Frame::new()
                .fill(theme().raised)
                .corner_radius(CornerRadius::same(theme().r_card))
                .inner_margin(Margin::symmetric(10, 6))
                .show(ui, |ui| {
                    ui.set_width((tf_bar_w - 20.0).max(160.0));
                    action = ui_kit::find_bar(
                        ui,
                        "thread-find",
                        &mut self.thread_find.query,
                        &mut self.thread_find.focus,
                        tf_matches.len(),
                        self.thread_find.idx,
                        "Find in thread…",
                    );
                });
        });
        ui.add_space(6.0);
        if action.close {
            self.thread_find.open = false;
            self.thread_find.query.clear();
            return (None, false);
        }
        if action.changed {
            self.thread_find.idx = 0;
            self.thread_find.scroll_to = true;
        }
        if !tf_matches.is_empty() && action.step != 0 {
            let len = tf_matches.len() as isize;
            let cur = self.thread_find.idx.min(tf_matches.len() - 1) as isize;
            self.thread_find.idx = (cur + action.step).rem_euclid(len) as usize;
            self.thread_find.scroll_to = true;
        }
        let tf_active_idx = tf_matches
            .get(self.thread_find.idx.min(tf_matches.len().saturating_sub(1)))
            .copied();
        let mut tf_scroll_now = false;
        if self.thread_find.scroll_to && tf_active_idx.is_some() {
            tf_scroll_now = true;
            self.thread_find.scroll_to = false;
            *follow = false;
        }
        (tf_active_idx, tf_scroll_now)
    }

    fn render_live_run(&mut self, ui: &mut egui::Ui, live: &LiveRunSnapshot, col_w: f32) -> bool {
        let mut toggled = false;
        let secs = live.started.elapsed().as_secs();
        let elapsed = ui_kit::format_elapsed(secs);
        let time = ui.input(|i| i.time);
        let active = !live.waiting_approval;
        if live.partial.is_empty()
            && live.reasoning.is_empty()
            && live.tool_cmd.is_none()
            && live.live_status.is_none()
            && live.live_subagents.is_empty()
            && active
        {
            ui.add_space(10.0);
            let (rrect, _) =
                ui.allocate_exact_size(Vec2::new(col_w, 26.0), Sense::hover());
            let cy = rrect.center().y;
            ui_kit::paint_spinner(
                ui.painter(),
                egui::pos2(rrect.min.x + 7.5, cy),
                5.5,
                1.4,
                time,
                theme().muted,
            );
            let label = if secs > 0 {
                format!("Working for {elapsed}")
            } else {
                "Working".to_string()
            };
            ui_kit::paint_shimmer_text(
                ui,
                egui::pos2(rrect.min.x + 20.0, cy),
                &label,
                f(T_SMALL),
                theme().muted,
                theme().ink,
                time,
            );
        }
        if !live.reasoning.is_empty() {
            ui.add_space(6.0);
            let open = self.live_thinking_open;
            let (rrect, rresp) = ui.allocate_exact_size(Vec2::new(col_w, 28.0), Sense::click());
            let rresp = rresp
                .on_hover_text(if open {
                    "Hide thinking"
                } else {
                    "Show thinking"
                })
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            if rresp.hovered() || rresp.has_focus() {
                ui.painter().rect_filled(
                    rrect,
                    CornerRadius::same(theme().r_ctrl),
                    theme().hover_side,
                );
            }
            if rresp.has_focus() {
                focus_ring(ui, rrect, theme().r_ctrl);
            }
            stroke_icon(
                ui.painter(),
                egui::pos2(rrect.min.x + 8.0, rrect.center().y),
                15.0,
                if open { Ico::ChevDown } else { Ico::ChevRight },
                if rresp.hovered() || rresp.has_focus() {
                    theme().soft
                } else {
                    theme().faint
                },
            );
            let thinking_live = active && live.partial.is_empty() && live.tool_cmd.is_none();
            if thinking_live {
                ui_kit::paint_spinner(
                    ui.painter(),
                    egui::pos2(rrect.min.x + 23.0, rrect.center().y),
                    5.0,
                    1.35,
                    time,
                    theme().muted,
                );
            } else {
                ui.painter().circle_filled(
                    egui::pos2(rrect.min.x + 23.0, rrect.center().y),
                    2.5,
                    theme().faint,
                );
            }
            let lbl = if secs > 0 {
                format!("Thinking · {elapsed}")
            } else {
                "Thinking".to_string()
            };
            let lbl_w = if thinking_live {
                ui_kit::paint_shimmer_text(
                    ui,
                    egui::pos2(rrect.min.x + 35.0, rrect.center().y),
                    &lbl,
                    f(T_SMALL),
                    if rresp.hovered() || rresp.has_focus() {
                        theme().soft
                    } else {
                        theme().muted
                    },
                    theme().ink,
                    time,
                )
            } else {
                ui.painter().text(
                    egui::pos2(rrect.min.x + 35.0, rrect.center().y),
                    Align2::LEFT_CENTER,
                    &lbl,
                    f(T_SMALL),
                    if rresp.hovered() || rresp.has_focus() {
                        theme().ink
                    } else {
                        theme().muted
                    },
                );
                measure_text_w(ui, &lbl, f(T_SMALL))
            };
            if !open {
                let headline = latest_thinking_headline(&live.reasoning);
                if !headline.is_empty() {
                    let px = rrect.min.x + 35.0 + lbl_w + 10.0;
                    let pw = (rrect.max.x - px - 10.0).max(20.0);
                    ui.painter().text(
                        egui::pos2(px, rrect.center().y),
                        Align2::LEFT_CENTER,
                        ellipsize(ui.ctx(), &headline, f(T_SMALL), pw),
                        f(T_SMALL),
                        theme().faint,
                    );
                }
            }
            if rresp.clicked() {
                self.live_thinking_open = !open;
                toggled = true;
            }
            if self.live_thinking_open {
                let shown = stable_thinking_tail(&live.reasoning, 4000);
                let inner_w = (col_w - 22.0).max(120.0);
                let hr = Frame::new()
                    .inner_margin(Margin {
                        left: 22,
                        right: 0,
                        top: 2,
                        bottom: 4,
                    })
                    .show(ui, |ui| {
                        ui.set_width(inner_w);
                        ui.set_max_width(inner_w);
                        let draw_think = |ui: &mut egui::Ui, w: f32| {
                            ui.set_width(w);
                            ui.set_max_width(w);
                            ui.add(
                                egui::Label::new(
                                    RichText::new(shown)
                                        .font(f(T_SMALL))
                                        .color(theme().muted),
                                )
                                .selectable(true)
                                .wrap(),
                            );
                        };
                        let need_scroll = shown.lines().count() > 10 || shown.len() > 650;
                        if need_scroll {
                            egui::ScrollArea::vertical()
                                .id_salt("live-thinking-scroll")
                                .max_height(200.0)
                                .auto_shrink([false, true])
                                .stick_to_bottom(true)
                                .scroll_bar_visibility(
                                    egui::containers::scroll_area::ScrollBarVisibility::VisibleWhenNeeded,
                                )
                                .show(ui, |ui| draw_think(ui, (inner_w - 8.0).max(100.0)));
                        } else {
                            draw_think(ui, inner_w);
                        }
                    });
                let y0 = hr.response.rect.min.y;
                let y1 = hr.response.rect.max.y;
                ui.painter().rect_filled(
                    egui::Rect::from_min_size(
                        egui::pos2(rrect.min.x + 8.0, y0),
                        Vec2::new(2.0, (y1 - y0).max(12.0)),
                    ),
                    CornerRadius::same(1),
                    theme().guide_line,
                );
            }
            ui.add_space(4.0);
        }
        if !live.live_subagents.is_empty() {
            render_live_subagents(ui, &live.live_subagents, col_w);
        }
        if let Some(ref cmd) = live.tool_cmd {
            ui.add_space(6.0);
            let has_out = !live.tool_out.is_empty();
            let cw = (col_w - 2.0).max(160.0);
            let text_w = (cw - 20.0).max(80.0);
            Frame::new()
                .fill(theme().code_bg)
                .corner_radius(CornerRadius::same(theme().r_ctrl))
                .inner_margin(Margin::symmetric(10, 7))
                .show(ui, |ui| {
                    ui.set_width(text_w);
                    ui.set_max_width(text_w);
                    let (hdr, _) =
                        ui.allocate_exact_size(Vec2::new(text_w, 20.0), Sense::hover());
                    let cy = hdr.center().y;
                    if active {
                        ui_kit::paint_spinner(
                            ui.painter(),
                            egui::pos2(hdr.min.x + 6.5, cy),
                            4.8,
                            1.35,
                            time,
                            theme().link,
                        );
                    } else {
                        ui.painter()
                            .circle_filled(egui::pos2(hdr.min.x + 6.5, cy), 2.8, theme().warn);
                    }
                    let shown_cmd = ellipsize(
                        ui.ctx(),
                        &format!("$ {}", collapse_ws(cmd)),
                        mono(T_MONO_MICRO),
                        (text_w - 22.0).max(40.0),
                    );
                    if active {
                        ui_kit::paint_shimmer_text(
                            ui,
                            egui::pos2(hdr.min.x + 19.0, cy),
                            &shown_cmd,
                            mono(T_MONO_MICRO),
                            theme().soft,
                            theme().ink,
                            time,
                        );
                    } else {
                        ui.painter().text(
                            egui::pos2(hdr.min.x + 19.0, cy),
                            Align2::LEFT_CENTER,
                            &shown_cmd,
                            mono(T_MONO_MICRO),
                            theme().soft,
                        );
                    }
                    if has_out {
                        ui.add_space(6.0);
                        let (sep, _) =
                            ui.allocate_exact_size(Vec2::new(text_w, 1.0), Sense::hover());
                        ui.painter().rect_filled(
                            sep,
                            CornerRadius::ZERO,
                            with_alpha(theme().code_border, 190),
                        );
                        ui.add_space(6.0);
                        let tail: Vec<&str> = live
                            .tool_out
                            .lines()
                            .rev()
                            .take(12)
                            .collect::<Vec<_>>()
                            .into_iter()
                            .rev()
                            .collect();
                        ui.add(
                            egui::Label::new(
                                RichText::new(tail.join("\n"))
                                    .font(mono(T_MONO_MICRO))
                                    .color(theme().muted),
                            )
                            .selectable(true)
                            .wrap(),
                        );
                    }
                });
            ui.add_space(4.0);
        }
        if let Some(ref status) = live.live_status {
            ui.add_space(4.0);
            let (srect, _) = ui.allocate_exact_size(Vec2::new(col_w, 22.0), Sense::hover());
            let cy = srect.center().y;
            if active {
                ui_kit::paint_spinner(
                    ui.painter(),
                    egui::pos2(srect.min.x + 7.0, cy),
                    4.8,
                    1.35,
                    time,
                    theme().warn,
                );
                let shown = ellipsize(
                    ui.ctx(),
                    status,
                    f(T_MICRO),
                    (col_w - 22.0).max(40.0),
                );
                ui_kit::paint_shimmer_text(
                    ui,
                    egui::pos2(srect.min.x + 19.0, cy),
                    &shown,
                    f(T_MICRO),
                    theme().muted,
                    theme().ink,
                    time,
                );
            } else {
                ui.painter()
                    .circle_filled(egui::pos2(srect.min.x + 7.0, cy), 3.0, theme().warn);
                ui.painter().text(
                    egui::pos2(srect.min.x + 19.0, cy),
                    Align2::LEFT_CENTER,
                    ellipsize(ui.ctx(), status, f(T_MICRO), (col_w - 22.0).max(40.0)),
                    f(T_MICRO),
                    theme().muted,
                );
            }
        }
        if !live.partial.is_empty() {
            render_live_markdown(ui, &live.partial, col_w);
            if active {
                let (srect, _) =
                    ui.allocate_exact_size(Vec2::new(col_w, 24.0), Sense::hover());
                let cy = srect.center().y;
                ui_kit::paint_spinner(
                    ui.painter(),
                    egui::pos2(srect.min.x + 7.0, cy),
                    5.0,
                    1.35,
                    time,
                    theme().muted,
                );
                let label = if secs > 0 {
                    format!("Writing · {elapsed}")
                } else {
                    "Writing".to_string()
                };
                let lw = ui_kit::paint_shimmer_text(
                    ui,
                    egui::pos2(srect.min.x + 19.0, cy),
                    &label,
                    f(T_MICRO),
                    theme().muted,
                    theme().ink,
                    time,
                );
                if let Some(tps) = live.tok_s.filter(|v| v.is_finite() && *v > 0.5) {
                    ui.painter().text(
                        egui::pos2(srect.min.x + 19.0 + lw + 5.0, cy),
                        Align2::LEFT_CENTER,
                        format!("· {tps:.0} tok/s"),
                        f(T_CAPTION),
                        theme().faint,
                    );
                }
            }
        }
        toggled
    }

    fn apply_message_actions(&mut self, actions: MessageActions, is_running: bool) {
        if actions.retry && !is_running {
            self.retry_last_prompt();
        }
        if actions.regenerate && !is_running {
            self.regenerate_last();
        }
        if let Some(quoted) = actions.quote {
            let snippet: String = quoted
                .lines()
                .take(4)
                .map(|l| format!("> {l}"))
                .collect::<Vec<_>>()
                .join("\n");
            if !self.composer.input.is_empty() && !self.composer.input.ends_with('\n') {
                self.composer.input.push('\n');
            }
            self.composer.input.push_str(&snippet);
            self.composer.input.push('\n');
            self.sync_active_draft_text();
            self.composer.want_focus = true;
            self.composer.cursor_end = true;
        }
        if let Some(ord) = actions.branch_at_final {
            self.branch_current_session(Some(ord));
        }
        if let Some(img) = actions.open_image {
            self.lightbox_image = Some(img);
        }
        if actions.open_settings {
            self.open_settings();
            self.settings.tab = 0;
        }
    }

    fn render_jump_to_bottom(&mut self, ui: &mut egui::Ui, rect: egui::Rect) {
        let text = "Scroll to end";
        let tw = measure_text_w(ui, text, f(T_SMALL));
        let pw = tw + 46.0;
        let pos = egui::pos2(rect.center().x - pw / 2.0, rect.max.y - 42.0);
        let mut want = false;
        let cr = theme().r_card;
        egui::Area::new(egui::Id::unique("jump-bottom"))
            .order(egui::Order::Foreground)
            .constrain(false)
            .fade_in(false)
            .fixed_pos(pos)
            .show(ui.ctx(), |ui| {
                let (r, resp) = ui.allocate_exact_size(Vec2::new(pw, 32.0), Sense::click());
                let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                let hovered = resp.hovered() || resp.has_focus();
                ui.painter()
                    .add(popup_shadow(theme()).as_shape(r, CornerRadius::same(cr)));
                ui.painter().rect_filled(
                    r,
                    CornerRadius::same(cr),
                    if hovered {
                        theme().hover_side
                    } else {
                        theme().raised
                    },
                );
                ui_kit::paint_top_sheen(ui.painter(), r, cr);
                stroke_icon(
                    ui.painter(),
                    egui::pos2(r.min.x + 18.0, r.center().y),
                    15.0,
                    Ico::ChevDown,
                    if hovered { theme().ink } else { theme().soft },
                );
                ui.painter().text(
                    egui::pos2(r.min.x + 30.0, r.center().y),
                    Align2::LEFT_CENTER,
                    text,
                    f(T_SMALL),
                    if hovered { theme().ink } else { theme().soft },
                );
                if resp.has_focus() {
                    focus_ring(ui, r, cr);
                }
                if resp.clicked() {
                    want = true;
                }
            });
        if want {
            self.follow = true;
            self.scroll_to_bottom_now = true;
            ui.ctx().request_repaint();
        }
    }
}
