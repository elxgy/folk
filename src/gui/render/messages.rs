// Transcript stream grouping & rendering: User bubbles with native GPUI image thumbnails,
// Assistant markdown with hover actions, collapsible WorkLog groups, Subagent/Oracle/Error cards,
// and live streaming turn indicator.
use crate::gui::app::{SubagentState, ThoughtKey};
use crate::gui::chat::{latest_thinking_headline, stable_thinking_tail};
use crate::gui::render::markdown::{hash_str, render_markdown};
use crate::gui::render::tool_output::ToolOutput;
use crate::gui::root::FolkRoot;
use crate::gui::theme::{
    collapse_ws, icon, spx as px, truncate, with_alpha, Ico, Theme, MONO_FONT, T_CAPTION, T_MICRO,
    T_PROSE, T_SMALL,
};
use crate::gui::ui_kit::{
    btn_compact, folk_tooltip, shimmer_text, working_indicator, ScrollbarTarget, SelectableText,
    SelectableTextCtx,
};
use gpui::{
    div, img, prelude::*, AnyElement, ClipboardItem, Context, FontWeight, ObjectFit, SharedString,
    StyledText,
};
use std::path::PathBuf;

/// Parse leading `[IMG foo.png] [FILE bar.rs]` attachment tags from a `You: ` line.
pub(crate) fn parse_you_attachments(rest: &str) -> (Vec<(String, String)>, &str) {
    let (first_line, tail) = rest.split_once('\n').unwrap_or((rest, ""));
    if first_line.starts_with('[') && first_line.ends_with(']') {
        let mut parsed = Vec::new();
        let mut scan = first_line;
        let mut ok = true;
        while !scan.is_empty() {
            scan = scan.trim_start();
            if let Some(after) = scan.strip_prefix('[') {
                if let Some(end) = after.find(']') {
                    let inner = &after[..end];
                    if let Some((k, name)) = inner.split_once(' ') {
                        if matches!(k, "IMG" | "PDF" | "DOC" | "FILE") && !name.is_empty() {
                            parsed.push((k.to_string(), name.to_string()));
                            scan = &after[end + 1..];
                            continue;
                        }
                    }
                }
            }
            ok = false;
            break;
        }
        if ok && !parsed.is_empty() {
            return (parsed, if tail.is_empty() { "" } else { tail });
        }
    }
    (Vec::new(), rest)
}

/// Parse multi-subagent sections delimited by `=== [slot] role ===`.
pub(crate) fn parse_subagent_sections(hdr: &str, body: &str) -> Vec<(String, String, bool)> {
    let mut sections: Vec<(String, String, bool)> = Vec::new();
    let mut cur_role: Option<String> = None;
    let mut cur_lines: Vec<&str> = Vec::new();
    for line in body.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("=== [") {
            if let Some(close_br) = rest.find("] ") {
                if let Some(role) = rest[close_br + 2..].strip_suffix(" ===") {
                    if let Some(prev) = cur_role.take() {
                        let txt = cur_lines.join("\n").trim().to_string();
                        let failed = txt.starts_with("subagent failed:")
                            || txt.starts_with("error:")
                            || txt.contains("subagent thread panicked");
                        sections.push((prev, txt, failed));
                        cur_lines.clear();
                    }
                    cur_role = Some(role.trim().to_string());
                    continue;
                }
            }
        }
        if cur_role.is_some() {
            cur_lines.push(line);
        }
    }
    if let Some(prev) = cur_role.take() {
        let txt = cur_lines.join("\n").trim().to_string();
        let failed = txt.starts_with("subagent failed:")
            || txt.starts_with("error:")
            || txt.contains("subagent thread panicked");
        sections.push((prev, txt, failed));
    }
    if sections.is_empty() {
        let role = hdr
            .split_once(':')
            .map(|(r, _)| r.trim())
            .filter(|r| !r.is_empty())
            .unwrap_or("subagent")
            .to_string();
        let txt = body.trim().to_string();
        let failed = txt.starts_with("subagent failed:") || txt.starts_with("error:");
        sections.push((role, txt, failed));
    }
    sections
}

pub(crate) fn strip_final_prefix(line: &str) -> Option<&str> {
    line.strip_prefix("--- final ---\n")
        .or_else(|| line.strip_prefix("Final: "))
}

fn is_work_line(line: &str) -> bool {
    line.starts_with("$ ")
        || line.starts_with("> ")
        || line.starts_with("thinking: ")
        || line.starts_with("Tool: ")
        || line.starts_with("@tool ")
        || line.starts_with("@thought ")
        || line.starts_with("@step ")
        || line.starts_with("@loop ")
        || line.starts_with("@preamble ")
}

impl FolkRoot {
    fn pause_transcript_follow(&mut self) {
        self.app.follow = false;
        self.app.scroll_to_bottom_now = false;
        self.cancel_smooth_scroll(ScrollbarTarget::Transcript);
    }

    fn tool_output(&self, id: u64, text: &str, sel: &SelectableTextCtx, theme: Theme) -> ToolOutput {
        let thread = self
            .app
            .cfg
            .session_dir
            .as_deref()
            .and_then(|path| path.to_str())
            .unwrap_or("");
        ToolOutput {
            id: id.wrapping_add(hash_str("tool-output", thread)),
            text: SharedString::from(truncate(text.trim(), 3000)),
            selection: sel.clone(),
            regions: self.inline_scroll_regions.clone(),
            theme,
        }
    }

    pub(crate) fn render_transcript_items(
        &mut self,
        active_find_line: Option<usize>,
        windowed: bool,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> (Vec<AnyElement>, Vec<(usize, usize)>) {
        let mut items: Vec<AnyElement> = Vec::new();
        let mut line_to_item: Vec<(usize, usize)> = Vec::new();
        let lines = std::mem::take(&mut self.app.lines);
        let sel_ctx = self.text_selection_ctx(t, cx);
        let last_final_idx = lines.iter().rposition(|l| strip_final_prefix(l).is_some());
        let is_running = self.app.active_is_running();

        let visible = self.scroll_transcript.top_item().saturating_sub(12)
            ..=self.scroll_transcript.bottom_item().saturating_add(12);
        #[cfg(test)]
        { self.transcript_spacers = 0; }
        let mut final_ordinal = 0usize;
        let mut i = 0usize;
        let loop_res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            while i < lines.len() {
            let line = &lines[i];
            let is_active_match = active_find_line == Some(i);
            let mut end = i + 1;
            let work = is_work_line(line);
            if work {
                while end < lines.len() && is_work_line(&lines[end]) {
                    end += 1;
                }
            }
            let index = items.len();
            if lines.len() > 64 {
                use std::hash::{DefaultHasher, Hash, Hasher};
                let mut h = DefaultHasher::new();
                lines[i..end].hash(&mut h);
                i.hash(&mut h);
                let key = h.finish();
                let unchanged = self.transcript_row_keys.get(index) == Some(&key);
                if index < self.transcript_row_keys.len() {
                    self.transcript_row_keys[index] = key;
                } else {
                    self.transcript_row_keys.push(key);
                }
                if windowed && unchanged && !visible.contains(&index)
                    && last_final_idx != Some(i) && end + 12 < lines.len()
                {
                    if let Some(bounds) = self.scroll_transcript.bounds_for_item(index) {
                        if bounds.size.height > gpui::px(0.) {
                            line_to_item.push((i, index));
                            items.push(div().w_full().h(bounds.size.height).into_any_element());
                            final_ordinal += usize::from(strip_final_prefix(line).is_some());
                            #[cfg(test)]
                            { self.transcript_spacers += 1; }
                            i = end;
                            continue;
                        }
                    }
                }
            }

            if let Some(rest) = line.strip_prefix("You: ") {
                line_to_item.push((i, items.len()));
                items.push(self.render_you_bubble(i, rest, is_active_match, &sel_ctx, t, cx));
                i += 1;
                continue;
            }
            if let Some(rest) = strip_final_prefix(line) {
                let ord = final_ordinal;
                final_ordinal += 1;
                let is_latest = last_final_idx == Some(i);
                let show_regen = is_latest && !is_running;
                line_to_item.push((i, items.len()));
                items.push(self.render_final_message(
                    i,
                    ord,
                    rest,
                    is_latest,
                    show_regen,
                    is_active_match,
                    &sel_ctx,
                    t,
                    cx,
                ));
                i += 1;
                continue;
            }
            if work {
                let start = i;
                i = end;
                line_to_item.push((start, items.len()));
                let active_detail = active_find_line.filter(|line| (start..i).contains(line));
                items.push(self.render_work_group(
                    start, &lines[start..i], active_detail, &sel_ctx, t, cx,
                ));
                continue;
            }
            line_to_item.push((i, items.len()));
            if let Some(rest) = line.strip_prefix("@partial ") {
                let salt = hash_str("partial", rest).wrapping_add(i as u64);
                items.push(render_markdown(rest, salt, false, t, &sel_ctx).into_any_element());
                i += 1;
                continue;
            }
            if let Some(rest) = line.strip_prefix("@steer ") {
                let continues_steer = i > 0 && lines[i - 1].starts_with("@steer ");
                items.push(self.render_steer_bubble(
                    i,
                    rest.trim(),
                    false,
                    continues_steer,
                    is_active_match,
                    &sel_ctx,
                    t,
                ));
                i += 1;
                continue;
            }
            if let Some(rest) = line.strip_prefix("@subagent ") {
                items.push(self.render_subagent_card(i, rest, &sel_ctx, t, cx));
                i += 1;
                continue;
            }
            if let Some(rest) = line.strip_prefix("@oracle ") {
                items.push(self.render_oracle_card(i, rest, &sel_ctx, t));
                i += 1;
                continue;
            }
            if let Some(rest) = line
                .strip_prefix("@compact ")
                .or_else(|| line.strip_prefix("[compacted: ").and_then(|s| s.strip_suffix(']')))
            {
                items.push(self.render_compact_divider(rest, t));
                i += 1;
                continue;
            }
            if let Some(rest) = line
                .strip_prefix("@summary ")
                .or_else(|| line.strip_prefix("@turn "))
            {
                items.push(
                    div()
                        .pt(px(2.0))
                        .pb(px(6.0))
                        .text_size(px(T_CAPTION))
                        .text_color(t.faint)
                        .child(SharedString::from(rest.to_string()))
                        .into_any_element(),
                );
                i += 1;
                continue;
            }
            if let Some(rest) = line.strip_prefix("@note ") {
                let raw = SharedString::from(rest.to_string());
                items.push(
                    div()
                        .py(px(4.0))
                        .px(px(2.0))
                        .text_size(px(T_CAPTION))
                        .text_color(t.muted)
                        .child(SelectableText::new(
                            hash_str("note", rest).wrapping_add(i as u64),
                            raw.clone(),
                            StyledText::new(raw),
                            sel_ctx.clone(),
                        ))
                        .into_any_element(),
                );
                i += 1;
                continue;
            }
            if let Some(rest) = line
                .strip_prefix("@error ")
                .or_else(|| line.strip_prefix("ERROR: "))
                .or_else(|| line.strip_prefix("Error: "))
            {
                items.push(self.render_error_card(i, rest, &sel_ctx, t, cx));
                i += 1;
                continue;
            }
            // Fallback plain line (assistant note / legacy)
            let raw = SharedString::from(line.clone());
            items.push(
                div()
                    .py(px(4.0))
                    .text_size(px(T_SMALL))
                    .text_color(t.soft)
                    .child(SelectableText::new(
                        hash_str("plain", line).wrapping_add(i as u64),
                        raw.clone(),
                        StyledText::new(raw),
                        sel_ctx.clone(),
                    ))
                    .into_any_element(),
            );
            i += 1;
            }
        }));
        self.transcript_row_keys.truncate(if lines.len() > 64 { items.len() } else { 0 });
        self.app.lines = lines;
        if let Err(payload) = loop_res {
            std::panic::resume_unwind(payload);
        }
        if let Some(live) = self.render_live_run(&sel_ctx, t, cx) {
            items.push(live);
        }

        (items, line_to_item)
    }

    #[allow(clippy::too_many_arguments)]
    fn render_you_bubble(
        &mut self,
        idx: usize,
        rest: &str,
        is_active_match: bool,
        sel_ctx: &SelectableTextCtx,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (badges, body_text) = parse_you_attachments(rest);
        let thumbs: Vec<(String, PathBuf)> = badges
            .iter()
            .filter(|(k, _)| k == "IMG")
            .filter_map(|(_, name)| {
                let p = self.app.cached_attachment_path(name)?;
                Some((name.clone(), p))
            })
            .collect();

        let mut bubble = div()
            .max_w(gpui::relative(0.82))
            .rounded(px(t.r_modal))
            .bg(if is_active_match {
                with_alpha(t.find_active, if t.is_light { 36 } else { 44 })
            } else {
                t.message
            })
            .px(px(14.0))
            .py(px(9.0))
            .flex()
            .flex_col()
            .gap(px(6.0));

        if !badges.is_empty() {
            let mut row = div().flex().flex_wrap().gap(px(6.0));
            for (k, name) in &badges {
                row = row.child(
                    div()
                        .rounded(px(t.r_chip))
                        .bg(t.raised)
                        .px(px(7.0))
                        .py(px(2.0))
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .child(
                            div()
                                .text_size(px(T_CAPTION))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(if k == "IMG" { t.link_prose } else { t.badge_accent })
                                .child(SharedString::from(k.clone())),
                        )
                        .child(
                            div()
                                .text_size(px(T_CAPTION))
                                .text_color(t.soft)
                                .child(SharedString::from(name.clone())),
                        ),
                );
            }
            bubble = bubble.child(row);
        }

        if !thumbs.is_empty() {
            let mut trow = div().flex().flex_wrap().gap(px(8.0));
            for (ti, (name, path)) in thumbs.into_iter().enumerate() {
                let p_open = path.clone();
                let n_open = name.clone();
                trow = trow.child(
                    div()
                        .id(SharedString::from(format!("you-img-{idx}-{ti}")))
                        .cursor_pointer()
                        .rounded(px(t.r_ctrl))
                        .overflow_hidden()
                        .max_w(px(180.0))
                        .max_h(px(120.0))
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                this.app.lightbox_image = Some((p_open.clone(), n_open.clone()));
                                cx.notify();
                            }),
                        )
                        .child(
                            img(path)
                                .max_w(px(180.0))
                                .max_h(px(120.0))
                                .object_fit(ObjectFit::Contain)
                                .rounded(px(t.r_ctrl)),
                        ),
                );
            }
            bubble = bubble.child(trow);
        }

        if !body_text.is_empty() {
            let raw = SharedString::from(body_text.to_string());
            bubble = bubble.child(
                div()
                    .text_size(px(T_PROSE))
                    .line_height(px(22.0))
                    .text_color(t.ink)
                    .child(SelectableText::new(
                        hash_str("you", body_text).wrapping_add(idx as u64),
                        raw.clone(),
                        StyledText::new(raw),
                        sel_ctx.clone(),
                    )),
            );
        }

        let compact = self.app.theme_ui.density_compact;
        div()
            .w_full()
            .pt(px(if idx == 0 {
                4.0
            } else if compact {
                11.0
            } else {
                18.0
            }))
            .pb(px(if compact { 6.0 } else { 10.0 }))
            .flex()
            .justify_end()
            .child(bubble)
            .into_any_element()
    }

    /// T3-style steered user message bubble (`TimelineUserMessageRow` + `UserMessageDeliveryMarker`):
    /// calm `t.message` bubble matching normal user messages, with a quiet right-aligned
    /// `Redo2` + `Steer` (or `Steer · waiting to be read`) marker sitting above the bubble.
    #[allow(clippy::too_many_arguments)]
    fn render_steer_bubble(
        &self,
        idx: usize,
        body: &str,
        unread: bool,
        continues_steer: bool,
        is_active_match: bool,
        sel_ctx: &SelectableTextCtx,
        t: Theme,
    ) -> AnyElement {
        let compact = self.app.theme_ui.density_compact;
        let raw = SharedString::from(body.to_string());
        let tip = if unread {
            "Waiting for the agent to read this. It reads steers between steps, after a running command finishes."
        } else {
            "Steered the active turn"
        };
        let label = if unread {
            "Steer · waiting to be read"
        } else {
            "Steer"
        };
        let bubble = div()
            .max_w(gpui::relative(0.82))
            .min_w_0()
            .rounded(px(t.r_modal))
            .when(continues_steer, |d| d.rounded_tr(px(t.r_ctrl)))
            .bg(if is_active_match {
                with_alpha(t.find_active, if t.is_light { 36 } else { 44 })
            } else {
                t.message
            })
            .px(px(14.0))
            .py(px(9.0))
            .text_size(px(T_PROSE))
            .line_height(px(22.0))
            .text_color(t.ink)
            .child(SelectableText::new(
                hash_str(if unread { "steer-unread" } else { "steer" }, body)
                    .wrapping_add(idx as u64),
                raw.clone(),
                StyledText::new(raw),
                sel_ctx.clone(),
            ));

        let mut col = div()
            .w_full()
            .pt(px(if continues_steer {
                2.0
            } else if compact {
                8.0
            } else {
                12.0
            }))
            .pb(px(if compact { 4.0 } else { 6.0 }))
            .flex()
            .flex_col()
            .items_end()
            .gap(px(4.0));
        if !continues_steer {
            col = col.child(
                div()
                    .id(SharedString::from(format!(
                        "steer-marker-{}-{idx}",
                        if unread { "pending" } else { "sent" }
                    )))
                    .mr(px(4.0))
                    .tooltip(folk_tooltip(tip))
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(px(4.0))
                    .text_size(px(T_CAPTION))
                    .text_color(t.muted)
                    .child(icon(Ico::Redo2, 12.0, t.muted))
                    .child(label),
            );
        }
        col.child(bubble).into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn render_final_message(
        &self,
        idx: usize,
        final_ordinal: usize,
        rest: &str,
        is_latest: bool,
        show_regen: bool,
        is_active_match: bool,
        sel_ctx: &SelectableTextCtx,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let compact = self.app.theme_ui.density_compact;
        let salt = hash_str("final", rest).wrapping_add(idx as u64);
        let text_copy = rest.to_string();
        let text_quote = rest.to_string();

        let action_btn = |id: String, ico: Ico, tip: &'static str| {
            div()
                .id(SharedString::from(id))
                .size(px(26.0))
                .rounded(px(t.r_chip))
                .cursor_pointer()
                .tooltip(folk_tooltip(tip))
                .hover(|s| s.bg(t.hover_side))
                .flex()
                .items_center()
                .justify_center()
                .child(icon(ico, 14.0, t.muted))
        };

        let branch_btn = if self.app.final_reply_ids.is_empty() && self.app.cfg.session_dir.is_none() {
            action_btn(
                format!("msg-branch-{idx}"),
                Ico::GitFork,
                "Branch thread from here",
            )
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    this.app.branch_current_session(Some(final_ordinal));
                    cx.notify();
                }),
            )
        } else {
            let unique_reply_id = self
                .app
                .final_reply_ids
                .get(final_ordinal)
                .filter(|id| {
                    !id.is_empty()
                        && self
                            .app
                            .final_reply_ids
                            .iter()
                            .filter(|other| other.as_str() == id.as_str())
                            .count()
                            == 1
                })
                .cloned();
            if let Some(reply_id) = unique_reply_id {
                action_btn(
                    format!("msg-branch-{idx}"),
                    Ico::GitFork,
                    "Branch thread from here",
                )
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        this.app.branch_current_session_at_reply(&reply_id);
                        cx.notify();
                    }),
                )
            } else {
                div()
                    .id(SharedString::from(format!("msg-branch-{idx}")))
                    .size(px(26.0))
                    .rounded(px(t.r_chip))
                    .opacity(0.35)
                    .tooltip(folk_tooltip("Branch unavailable for this reply"))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon(Ico::GitFork, 14.0, t.muted))
            }
        };

        let msg_grp = SharedString::from(format!("msg-final-grp-{idx}"));
        let mut bar = div()
            .pt(px(6.0))
            .pb(px(2.0))
            .flex()
            .items_center()
            .gap(px(6.0))
            .when(!is_latest, |d| {
                d.opacity(0.0).group_hover(msg_grp.clone(), |s| s.opacity(1.0))
            })
            .child(
                action_btn(format!("msg-copy-{idx}"), Ico::Copy, "Copy message").on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(text_copy.clone()));
                        this.app.toast("Copied to clipboard", false);
                        cx.notify();
                    }),
                ),
            )
            .child(branch_btn)
            .child(
                action_btn(format!("msg-quote-{idx}"), Ico::Reply, "Quote in composer")
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            let quoted: String = text_quote
                                .lines()
                                .take(6)
                                .map(|l| format!("> {l}"))
                                .collect::<Vec<_>>()
                                .join("\n");
                            if !this.app.composer.input.is_empty() {
                                this.app.composer.input.push_str("\n\n");
                            }
                            this.app.composer.input.push_str(&quoted);
                            this.app.composer.input.push_str("\n\n");
                            this.app.composer.want_focus = true;
                            this.app.composer.cursor_end = true;
                            cx.notify();
                        }),
                    ),
            );

        if show_regen {
            bar = bar.child(
                action_btn(format!("msg-regen-{idx}"), Ico::Refresh, "Regenerate reply")
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.app.regenerate_last();
                            cx.notify();
                        }),
                    ),
            );
        }

        div()
            .group(msg_grp)
            .w_full()
            .py(px(if compact { 4.0 } else { 6.0 }))
            .when(is_active_match, |d| d.rounded(px(t.r_ctrl)).bg(t.find_row_bg))
            .flex()
            .flex_col()
            .child(render_markdown(rest, salt, compact, t, sel_ctx))
            .child(bar)
            .into_any_element()
    }

    fn render_work_group(
        &self,
        start_idx: usize,
        slice: &[String],
        active_detail: Option<usize>,
        sel_ctx: &SelectableTextCtx,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_open = active_detail.is_some() || self.app.expanded_tools.contains(&start_idx);
        let mut tool_count = 0usize;
        let mut thought_count = 0usize;
        let mut loop_notes: Vec<&str> = Vec::new();
        for l in slice {
            if l.starts_with("$ ") || l.starts_with("Tool: ") || l.starts_with("@tool ") {
                tool_count += 1;
            } else if l.starts_with("thinking: ") || l.starts_with("@thought ") {
                thought_count += 1;
            } else if let Some(ln) = l.strip_prefix("@loop ") {
                loop_notes.push(ln);
            }
        }
        let mut parts = Vec::new();
        if tool_count > 0 {
            parts.push(if tool_count == 1 {
                "1 tool".to_string()
            } else {
                format!("{tool_count} tools")
            });
        }
        if thought_count > 0 {
            parts.push(if thought_count == 1 {
                "1 thought".to_string()
            } else {
                format!("{thought_count} thoughts")
            });
        }
        if !loop_notes.is_empty() {
            parts.push(truncate(loop_notes.last().unwrap(), 44));
        }
        let summary = if parts.is_empty() {
            format!("{} steps", slice.len())
        } else {
            parts.join(" · ")
        };

        let mut wrap = div()
            .w_full()
            .my(px(4.0))
            .flex()
            .flex_col()
            .gap(px(4.0));

        // Sleek T3-style collapsible WorkLog header
        wrap = wrap.child(
            div()
                .id(SharedString::from(format!("wg-hdr-{start_idx}")))
                .h(px(28.0))
                .px(px(8.0))
                .rounded(px(t.r_ctrl))
                .cursor_pointer()
                .hover(|s| s.bg(t.hover_side))
                .flex()
                .items_center()
                .gap(px(6.0))
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        if this.app.expanded_tools.contains(&start_idx) {
                            this.app.expanded_tools.remove(&start_idx);
                        } else {
                            this.app.expanded_tools.insert(start_idx);
                        }
                        this.pause_transcript_follow();
                        cx.notify();
                    }),
                )
                .child(icon(
                    if is_open { Ico::ChevDown } else { Ico::ChevRight },
                    13.0,
                    t.muted,
                ))
                .child(icon(Ico::Terminal, 13.0, t.muted))
                .child(
                    div()
                        .text_size(px(T_MICRO))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(t.soft)
                        .child("Worked"),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(T_CAPTION))
                        .text_color(t.muted)
                        .child(SharedString::from(summary)),
                ),
        );

        if is_open {
            let mut body = div()
                .ml(px(14.0))
                .pl(px(12.0))
                .border_l_1()
                .border_color(t.hair)
                .flex()
                .flex_col()
                .gap(px(4.0));
            let mut offset = 0usize;
            while offset < slice.len() {
                let entry = &slice[offset];
                if let Some(cmd) = entry.strip_prefix("$ ") {
                    // Pair `$ command` with an immediately following `> output` line
                    let output_tail = slice
                        .get(offset + 1)
                        .and_then(|next| next.strip_prefix("> "))
                        .unwrap_or("");
                    let row_key = ThoughtKey::Work(start_idx, offset);
                    let row_open = self.app.open_thoughts.contains(&row_key)
                        || active_detail == Some(start_idx + offset)
                        || (!output_tail.is_empty() && active_detail == Some(start_idx + offset + 1));
                    let has_tail = !output_tail.trim().is_empty();
                    body = body.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .id(SharedString::from(format!("wg-t-{start_idx}-{offset}")))
                                    .h(px(24.0))
                                    .px(px(6.0))
                                    .rounded(px(t.r_chip))
                                    .when(has_tail, |d| {
                                        d.cursor_pointer().hover(|s| s.bg(t.hover_side))
                                    })
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .on_mouse_down(
                                        gpui::MouseButton::Left,
                                        cx.listener(move |this, _, _, cx| {
                                            if has_tail {
                                                if this.app.open_thoughts.contains(&row_key) {
                                                    this.app.open_thoughts.remove(&row_key);
                                                } else {
                                                    this.app.open_thoughts.insert(row_key);
                                                }
                                                this.pause_transcript_follow();
                                                cx.notify();
                                            }
                                        }),
                                    )
                                    .child(icon(Ico::Terminal, 12.0, t.faint))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .font_family(MONO_FONT)
                                            .text_size(px(T_CAPTION))
                                            .text_color(t.soft)
                                            .child(SharedString::from(collapse_ws(cmd))),
                                    )
                                    .when(has_tail, |d| {
                                        d.child(icon(
                                            if row_open { Ico::ChevDown } else { Ico::ChevRight },
                                            12.0,
                                            t.muted,
                                        ))
                                    }),
                            )
                            .when(row_open && has_tail, |d| {
                                let id = hash_str("wg-cmd", cmd)
                                    .wrapping_add((start_idx * 97 + offset) as u64);
                                d.child(self.tool_output(id, output_tail, sel_ctx, t))
                            }),
                    );
                    offset += if has_tail || slice.get(offset + 1).is_some_and(|n| n.starts_with("> ")) {
                        2
                    } else {
                        1
                    };
                    continue;
                }
                if let Some(rest) = entry
                    .strip_prefix("@tool ")
                    .or_else(|| entry.strip_prefix("Tool: "))
                {
                    let (first, tail) = rest.split_once('\n').unwrap_or((rest, ""));
                    let row_key = ThoughtKey::Work(start_idx, offset);
                    let row_open = self.app.open_thoughts.contains(&row_key)
                        || active_detail == Some(start_idx + offset);
                    body = body.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .id(SharedString::from(format!("wg-t-{start_idx}-{offset}")))
                                    .h(px(24.0))
                                    .px(px(6.0))
                                    .rounded(px(t.r_chip))
                                    .when(!tail.trim().is_empty(), |d| {
                                        d.cursor_pointer().hover(|s| s.bg(t.hover_side))
                                    })
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .on_mouse_down(
                                        gpui::MouseButton::Left,
                                        cx.listener(move |this, _, _, cx| {
                                            if this.app.open_thoughts.contains(&row_key) {
                                                this.app.open_thoughts.remove(&row_key);
                                            } else {
                                                this.app.open_thoughts.insert(row_key);
                                            }
                                                this.pause_transcript_follow();
                                            cx.notify();
                                        }),
                                    )
                                    .child(icon(Ico::Terminal, 12.0, t.faint))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .font_family(MONO_FONT)
                                            .text_size(px(T_CAPTION))
                                            .text_color(t.soft)
                                            .child(SharedString::from(collapse_ws(first))),
                                    )
                                    .when(!tail.trim().is_empty(), |d| {
                                        d.child(icon(
                                            if row_open { Ico::ChevDown } else { Ico::ChevRight },
                                            12.0,
                                            t.muted,
                                        ))
                                    }),
                            )
                            .when(row_open && !tail.trim().is_empty(), |d| {
                                let id = hash_str("wg-tool", first)
                                    .wrapping_add((start_idx * 97 + offset) as u64);
                                d.child(self.tool_output(id, tail, sel_ctx, t))
                            }),
                    );
                } else if let Some(rest) = entry
                    .strip_prefix("thinking: ")
                    .or_else(|| entry.strip_prefix("@thought "))
                {
                    let row_key = ThoughtKey::Work(start_idx, offset);
                    let row_open = self.app.open_thoughts.contains(&row_key)
                        || active_detail == Some(start_idx + offset);
                    let headline = latest_thinking_headline(rest);
                    body = body.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .id(SharedString::from(format!("wg-th-{start_idx}-{offset}")))
                                    .h(px(24.0))
                                    .px(px(6.0))
                                    .rounded(px(t.r_chip))
                                    .cursor_pointer()
                                    .hover(|s| s.bg(t.hover_side))
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .on_mouse_down(
                                        gpui::MouseButton::Left,
                                        cx.listener(move |this, _, _, cx| {
                                            if this.app.open_thoughts.contains(&row_key) {
                                                this.app.open_thoughts.remove(&row_key);
                                            } else {
                                                this.app.open_thoughts.insert(row_key);
                                            }
                                            this.pause_transcript_follow();
                                            cx.notify();
                                        }),
                                    )
                                    .child(icon(
                                        if row_open { Ico::ChevDown } else { Ico::ChevRight },
                                        11.0,
                                        t.faint,
                                    ))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .text_size(px(T_CAPTION))
                                            .text_color(t.muted)
                                            .child(SharedString::from(if headline.is_empty() {
                                                "Thought".to_string()
                                            } else {
                                                format!("Thought · {}", truncate(&headline, 84))
                                            })),
                                    ),
                            )
                            .when(row_open, |d| {
                                let txt = SharedString::from(truncate(rest.trim(), 1800));
                                d.child(
                                    div()
                                        .ml(px(18.0))
                                        .px(px(10.0))
                                        .py(px(6.0))
                                        .rounded(px(t.r_chip))
                                        .bg(t.raised)
                                        .text_size(px(T_MICRO))
                                        .text_color(t.muted)
                                        .child(SelectableText::new(
                                            hash_str("wg-th", &txt)
                                                .wrapping_add((start_idx * 97 + offset) as u64),
                                            txt.clone(),
                                            StyledText::new(txt),
                                            sel_ctx.clone(),
                                        )),
                                )
                            }),
                    );
                } else if let Some(rest) = entry.strip_prefix("> ") {
                    if !rest.trim().is_empty() {
                        body = body.child(
                            div()
                                .ml(px(18.0))
                                .px(px(10.0))
                                .py(px(5.0))
                                .rounded(px(t.r_chip))
                                .bg(t.code_bg)
                                .font_family(MONO_FONT)
                                .text_size(px(T_CAPTION))
                                .text_color(t.muted)
                                .child(SharedString::from(truncate(rest.trim(), 800))),
                        );
                    }
                } else if let Some(rest) = entry
                    .strip_prefix("@loop ")
                    .or_else(|| entry.strip_prefix("@step "))
                    .or_else(|| entry.strip_prefix("@preamble "))
                {
                    body = body.child(
                        div()
                            .px(px(6.0))
                            .py(px(2.0))
                            .text_size(px(T_CAPTION))
                            .text_color(t.muted)
                            .child(SharedString::from(rest.trim().to_string())),
                    );
                }
                offset += 1;
            }
            wrap = wrap.child(body);
        }
        wrap.into_any_element()
    }

    fn render_subagent_card(
        &self,
        idx: usize,
        rest: &str,
        sel_ctx: &SelectableTextCtx,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (hdr, body) = match rest.split_once('\n') {
            Some((h, b)) => (h.trim(), b),
            None => (rest.trim(), ""),
        };
        let sections = parse_subagent_sections(hdr, body);
        let title = if sections.len() == 1 {
            "Subagent".to_string()
        } else {
            format!("Subagents · {}", sections.len())
        };
        let mut card = div()
            .w_full()
            .my(px(4.0))
            .flex()
            .flex_col()
            .gap(px(2.0))
            .when(sections.len() > 1, |d| {
                d.child(
                    div()
                        .px(px(6.0))
                        .py(px(2.0))
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(icon(Ico::Bot, 13.5, t.muted))
                        .child(
                            div()
                                .text_size(px(T_MICRO))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(t.muted)
                                .child(SharedString::from(title)),
                        ),
                )
            });

        for (si, (role, reply, failed)) in sections.iter().enumerate() {
            let key = ThoughtKey::Subagent(idx, si);
            let is_open = self.app.open_thoughts.contains(&key);
            let preview = collapse_ws(reply);
            card = card.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        div()
                            .id(SharedString::from(format!("sub-row-{idx}-{si}")))
                            .h(px(28.0))
                            .px(px(6.0))
                            .rounded(px(t.r_ctrl))
                            .cursor_pointer()
                            .hover(|s| s.bg(t.hover_side))
                            .flex()
                            .items_center()
                            .gap(px(7.0))
                            .on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    if this.app.open_thoughts.contains(&key) {
                                        this.app.open_thoughts.remove(&key);
                                    } else {
                                        this.app.open_thoughts.insert(key);
                                    }
                                    cx.notify();
                                }),
                            )
                            .child(icon(
                                if is_open { Ico::ChevDown } else { Ico::ChevRight },
                                12.0,
                                t.faint,
                            ))
                            .child(icon(
                                if *failed { Ico::X } else { Ico::Bot },
                                13.5,
                                if *failed { t.red } else { t.muted },
                            ))
                            .child(
                                div()
                                    .max_w(gpui::relative(0.42))
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(T_SMALL))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(if *failed { t.red } else { t.soft })
                                    .child(SharedString::from(role.clone())),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(T_MICRO))
                                    .text_color(if *failed { t.red } else { t.muted })
                                    .child(SharedString::from(if is_open {
                                        String::new()
                                    } else {
                                        preview
                                    })),
                            ),
                    )
                    .when(is_open && !reply.is_empty(), |d| {
                        let salt = hash_str("sub", reply).wrapping_add((idx * 17 + si) as u64);
                        d.child(
                            div()
                                .ml(px(14.0))
                                .pl(px(12.0))
                                .pb(px(4.0))
                                .border_l_1()
                                .border_color(t.hair)
                                .child(render_markdown(reply, salt, true, t, sel_ctx)),
                        )
                    }),
            );
        }
        card.into_any_element()
    }

    fn render_oracle_card(
        &self,
        idx: usize,
        rest: &str,
        sel_ctx: &SelectableTextCtx,
        t: Theme,
    ) -> AnyElement {
        let (hdr, body) = match rest.split_once('\n') {
            Some((h, b)) => (h, b),
            None => (rest, ""),
        };
        let salt = hash_str("oracle", rest).wrapping_add(idx as u64);
        div()
            .w_full()
            .my(px(4.0))
            .rounded(px(t.r_card))
            .bg(t.raised)
            .px(px(12.0))
            .py(px(9.0))
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(icon(Ico::ArrowUpRight, 14.0, t.muted))
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_size(px(T_MICRO))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.soft)
                            .child("Oracle"),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(T_CAPTION))
                            .text_color(t.faint)
                            .child(SharedString::from(hdr.trim().to_string())),
                    ),
            )
            .when(!body.trim().is_empty(), |d| {
                d.child(render_markdown(body.trim(), salt, true, t, sel_ctx))
            })
            .into_any_element()
    }

    fn render_compact_divider(&self, rest: &str, t: Theme) -> AnyElement {
        div()
            .w_full()
            .min_w_0()
            .my(px(10.0))
            .flex()
            .items_center()
            .gap(px(10.0))
            .child(div().flex_1().h(gpui::px(1.0)).bg(t.hair))
            .child(
                div()
                    .min_w_0()
                    .max_w(gpui::relative(0.8))
                    .truncate()
                    .text_size(px(T_CAPTION))
                    .text_color(t.faint)
                    .child(SharedString::from(match rest.trim() {
                        "prior context summarized" | "" => "Context compacted".to_string(),
                        detail => format!("Compacted · {detail}"),
                    })),
            )
            .child(div().flex_1().h(gpui::px(1.0)).bg(t.hair))
            .into_any_element()
    }

    fn render_error_card(
        &self,
        idx: usize,
        rest: &str,
        sel_ctx: &SelectableTextCtx,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let trimmed = rest.trim().to_string();
        let copy_val = trimmed.clone();
        let raw = SharedString::from(trimmed);
        div()
            .w_full()
            .min_w_0()
            .overflow_hidden()
            .my(px(6.0))
            .rounded(px(t.r_card))
            .bg(t.err_bg)
            .border_1()
            .border_color(with_alpha(t.red, if t.is_light { 75 } else { 65 }))
            .px(px(12.0))
            .py(px(9.0))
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
                    .overflow_hidden()
                    .whitespace_normal()
                    .text_size(px(T_SMALL))
                    .text_color(t.ink)
                    .child(SelectableText::new(
                        hash_str("err", &raw).wrapping_add(idx as u64),
                        raw.clone(),
                        StyledText::new(raw),
                        sel_ctx.clone(),
                    )),
            )
            .child(
                btn_compact(
                    SharedString::from(format!("err-copy-{idx}")),
                    "Copy details",
                    Some(Ico::Copy),
                    false,
                    t,
                )
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        cx.write_to_clipboard(ClipboardItem::new_string(copy_val.clone()));
                        this.app.toast("Error details copied", false);
                        cx.notify();
                    }),
                ),
            )
            .into_any_element()
    }

    fn render_live_run(
        &self,
        sel_ctx: &SelectableTextCtx,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let sd = self.app.cfg.session_dir.as_ref()?;
        let run = self.app.runs.get(sd)?;

        let elapsed_secs = run.started.elapsed().as_secs();
        let elapsed_txt = if elapsed_secs < 60 {
            format!("{elapsed_secs}s")
        } else if elapsed_secs < 3600 {
            format!("{}m {:02}s", elapsed_secs / 60, elapsed_secs % 60)
        } else {
            format!("{}h {:02}m", elapsed_secs / 3600, (elapsed_secs % 3600) / 60)
        };

        let is_context_op = run
            .live_status
            .as_deref()
            .is_some_and(|s| s.starts_with("Compacting") || s.starts_with("Pruning"));
        let working_label = if is_context_op {
            let verb = if run
                .live_status
                .as_deref()
                .is_some_and(|s| s.starts_with("Pruning"))
            {
                "Pruning"
            } else {
                "Compacting"
            };
            format!("{verb} for {elapsed_txt}")
        } else {
            format!("Working for {elapsed_txt}")
        };

        let has_reasoning = !run.reasoning.trim().is_empty();
        let has_partial = !run.partial.trim().is_empty();
        let running_subs = run
            .live_subagents
            .iter()
            .filter(|s| s.status == SubagentState::Running)
            .count();

        let activity_row: Option<(Ico, String, bool)> = if is_context_op {
            None
        } else if let Some(ref st) = run.live_status {
            Some((Ico::Brain, st.clone(), has_reasoning))
        } else if let Some(ref cmd) = run.live_tool_cmd {
            Some((Ico::Terminal, format!("Running {}", truncate(cmd, 64)), false))
        } else if has_partial {
            None
        } else if running_subs > 0 && !has_reasoning {
            Some((
                Ico::Bot,
                format!(
                    "Waiting on {running_subs} subagent{}",
                    if running_subs == 1 { "" } else { "s" }
                ),
                false,
            ))
        } else if has_reasoning {
            let head = latest_thinking_headline(&run.reasoning);
            let lbl = if head.is_empty() {
                "Thinking".to_string()
            } else {
                format!("Thinking · {}", truncate(&head, 72))
            };
            Some((Ico::Brain, lbl, true))
        } else {
            Some((Ico::Brain, "Thinking".to_string(), false))
        };

        let mut block = div()
            .w_full()
            .pt(px(6.0))
            .pb(px(14.0))
            .flex()
            .flex_col()
            .gap(px(8.0));

        // 1. T3 WorkingTimelineRow: calm hairline divider + muted "Working for Ns" (no spinner)
        let working_row = div()
            .w_full()
            .pt(px(2.0))
            .pb(px(8.0))
            .border_b_1()
            .border_color(with_alpha(t.hair, if t.is_light { 165 } else { 150 }))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .child(
                div()
                    .px(px(2.0))
                    .text_size(px(T_SMALL))
                    .text_color(t.muted)
                    .child(if is_context_op {
                        shimmer_text("live-working-shimmer", working_label, t.ink, t.is_light)
                            .into_any_element()
                    } else {
                        SharedString::from(working_label).into_any_element()
                    }),
            );
        block = block.child(working_row);

        // 2. T3 LiveActivityRow (ThinkingTimelineRow / LiveWorkEntryTimelineRow):
        // muted leading Brain/Terminal/Bot icon + sweeping shimmer label.
        if let Some((ico, label, toggles_reasoning)) = activity_row {
            let open = self.app.live_thinking_open;
            let row = div()
                .id("live-activity-row")
                .w_full()
                .min_h(px(24.0))
                .px(px(2.0))
                .rounded(px(t.r_ctrl))
                .flex()
                .items_center()
                .gap(px(8.0))
                .when(toggles_reasoning, |d| {
                    d.cursor_pointer().on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.app.live_thinking_open = !this.app.live_thinking_open;
                            this.pause_transcript_follow();
                            cx.notify();
                        }),
                    )
                })
                .child(icon(ico, 15.0, t.muted))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(T_SMALL))
                        .text_color(t.muted)
                        .child(shimmer_text("live-activity-shimmer", label, t.ink, t.is_light)),
                )
                .when(toggles_reasoning, |d| {
                    d.child(icon(
                        if open { Ico::ChevDown } else { Ico::ChevRight },
                        12.0,
                        t.faint,
                    ))
                });
            block = block.child(row);
        }

        // Collapsible live reasoning stream (T3 WorkLogDetails left-hairline prose style)
        if has_reasoning {
            let open = self.app.live_thinking_open;
            let tail = stable_thinking_tail(&run.reasoning, 900);
            if open {
                block = block.child(
                    div()
                        .ml(px(9.0))
                        .pl(px(14.0))
                        .py(px(2.0))
                        .border_l_1()
                        .border_color(with_alpha(t.hair, if t.is_light { 185 } else { 150 }))
                        .text_size(px(T_MICRO))
                        .line_height(px(18.0))
                        .text_color(t.muted)
                        .child(SharedString::from(tail.to_string())),
                );
            } else if run.live_tool_cmd.is_some() || has_partial {
                block = block.child(
                    div()
                        .id("live-think-toggle")
                        .px(px(2.0))
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.app.live_thinking_open = !this.app.live_thinking_open;
                                this.pause_transcript_follow();
                                cx.notify();
                            }),
                        )
                        .child(icon(Ico::ChevRight, 12.0, t.faint))
                        .child(
                            div()
                                .text_size(px(T_CAPTION))
                                .text_color(t.muted)
                                .child("Reasoning"),
                        ),
                );
            }
        }

        // Live bash/tool output card
        if let Some(ref cmd) = run.live_tool_cmd {
            let out_tail = run.live_tool_out.trim();
            block = block.child(
                div()
                    .w_full()
                    .min_w_0()
                    .overflow_hidden()
                    .rounded(px(t.r_card))
                    .bg(t.code_bg)
                    .px(px(12.0))
                    .py(px(8.0))
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        div()
                            .w_full()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(icon(Ico::Terminal, 12.0, t.muted))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .font_family(MONO_FONT)
                                    .text_size(px(T_CAPTION))
                                    .text_color(t.soft)
                                    .child(SharedString::from(cmd.clone())),
                            ),
                    )
                    .when(!out_tail.is_empty(), |d| {
                        d.child(
                            div()
                                .w_full()
                                .min_w_0()
                                .max_h(px(160.0))
                                .overflow_hidden()
                                .whitespace_normal()
                                .font_family(MONO_FONT)
                                .text_size(px(T_CAPTION))
                                .text_color(t.muted)
                                .child(SharedString::from(truncate(out_tail, 600))),
                        )
                    }),
            );
        }

        // Compact live subagents strip (matching right-panel Subagents & T3 status icons)
        if !run.live_subagents.is_empty() {
            let mut srow = div().flex().flex_wrap().gap(px(6.0));
            for (si, s) in run.live_subagents.iter().enumerate() {
                let marker: AnyElement = match s.status {
                    SubagentState::Running => working_indicator(
                        SharedString::from(format!("live-sub-work-{si}")),
                        11.5,
                        t.link_prose,
                    )
                    .into_any_element(),
                    SubagentState::Queued => icon(Ico::Circle, 11.0, t.faint).into_any_element(),
                    SubagentState::Done => icon(Ico::Check, 11.5, t.ok).into_any_element(),
                    SubagentState::Error => icon(Ico::X, 11.5, t.red).into_any_element(),
                };
                srow = srow.child(
                    div()
                        .rounded(px(t.r_chip))
                        .bg(t.raised)
                        .px(px(8.0))
                        .py(px(4.0))
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(marker)
                        .child(
                            div()
                                .text_size(px(T_CAPTION))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(t.soft)
                                .child(SharedString::from(s.role.clone())),
                        )
                        .when_some(s.slot_id, |d, slot| {
                            d.child(
                                div()
                                    .font_family(MONO_FONT)
                                    .text_size(px(10.0))
                                    .text_color(t.faint)
                                    .child(SharedString::from(format!("s{slot}"))),
                            )
                        }),
                );
            }
            block = block.child(srow);
        }

        // Live streamed Markdown partial answer (stable salt keeps drag-selection intact while streaming)
        if has_partial {
            let salt = hash_str("live-partial", "active");
            block = block.child(render_markdown(&run.partial, salt, false, t, sel_ctx));
        }

        // Pending (unread) model steers rendered in-timeline like T3 (`Steer · waiting to be read`)
        for (si, text) in run.pending_steers.iter().enumerate() {
            block = block.child(self.render_steer_bubble(
                100_000 + si,
                text.trim(),
                true,
                si > 0,
                false,
                sel_ctx,
                t,
            ));
        }

        Some(block.into_any_element())
    }
}
