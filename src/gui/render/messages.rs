// Transcript stream grouping & rendering: User bubbles with native GPUI image thumbnails,
// Assistant markdown with hover actions, collapsible WorkLog groups, Subagent/Oracle/Error cards,
// and live streaming turn indicator.
use crate::gui::app::{resolve_attachment_path, SubagentState, ThoughtKey};
use crate::gui::chat::{latest_thinking_headline, stable_thinking_tail};
use crate::gui::render::markdown::{hash_str, render_markdown};
use crate::gui::root::FolkRoot;
use crate::gui::theme::{
    collapse_ws, icon, truncate, Ico, Theme, MONO_FONT, T_CAPTION, T_MICRO, T_PROSE, T_SMALL,
};
use crate::gui::ui_kit::arc_spinner;
use gpui::{
    div, img, prelude::*, px, AnyElement, ClipboardItem, Context, FontWeight, ObjectFit,
    SharedString,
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

fn is_work_line(line: &str) -> bool {
    line.starts_with("Tool: ")
        || line.starts_with("@tool ")
        || line.starts_with("@thought ")
        || line.starts_with("@step ")
        || line.starts_with("@loop ")
        || line.starts_with("@preamble ")
}

impl FolkRoot {
    pub(crate) fn render_transcript_items(
        &self,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mut items: Vec<AnyElement> = Vec::new();
        let lines = &self.app.lines;
        let find_q = if self.app.thread_find.open && !self.app.thread_find.query.trim().is_empty() {
            Some(self.app.thread_find.query.trim().to_lowercase())
        } else {
            None
        };
        let last_final_idx = lines.iter().rposition(|l| l.starts_with("Final: "));
        let is_running = self.app.active_is_running();

        let mut i = 0usize;
        while i < lines.len() {
            let line = &lines[i];
            let is_match = find_q
                .as_ref()
                .is_some_and(|q| line.to_lowercase().contains(q));

            if let Some(rest) = line.strip_prefix("You: ") {
                items.push(self.render_you_bubble(i, rest, is_match, t, cx));
                i += 1;
                continue;
            }
            if let Some(rest) = line.strip_prefix("Final: ") {
                let is_latest = last_final_idx == Some(i);
                let show_regen = is_latest && !is_running;
                items.push(self.render_final_message(i, rest, is_latest, show_regen, is_match, t, cx));
                i += 1;
                continue;
            }
            if is_work_line(line) {
                let start = i;
                while i < lines.len() && is_work_line(&lines[i]) {
                    i += 1;
                }
                items.push(self.render_work_group(start, &lines[start..i], t, cx));
                continue;
            }
            if let Some(rest) = line.strip_prefix("@subagent ") {
                items.push(self.render_subagent_card(i, rest, t, cx));
                i += 1;
                continue;
            }
            if let Some(rest) = line.strip_prefix("@oracle ") {
                items.push(self.render_oracle_card(rest, t));
                i += 1;
                continue;
            }
            if let Some(rest) = line.strip_prefix("@compact ") {
                items.push(self.render_compact_divider(rest, t));
                i += 1;
                continue;
            }
            if let Some(rest) = line.strip_prefix("@summary ") {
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
                items.push(
                    div()
                        .my(px(4.0))
                        .px(px(12.0))
                        .py(px(7.0))
                        .rounded(px(t.r_ctrl))
                        .bg(t.raised)
                        .text_size(px(T_SMALL))
                        .text_color(t.muted)
                        .child(SharedString::from(rest.to_string()))
                        .into_any_element(),
                );
                i += 1;
                continue;
            }
            if let Some(rest) = line
                .strip_prefix("@error ")
                .or_else(|| line.strip_prefix("Error: "))
            {
                items.push(self.render_error_card(rest, t));
                i += 1;
                continue;
            }
            // Fallback plain line (assistant note / legacy)
            items.push(
                div()
                    .py(px(4.0))
                    .text_size(px(T_SMALL))
                    .text_color(t.soft)
                    .child(SharedString::from(line.clone()))
                    .into_any_element(),
            );
            i += 1;
        }

        if let Some(live) = self.render_live_run(t, cx) {
            items.push(live);
        }

        items
    }

    fn render_you_bubble(
        &self,
        idx: usize,
        rest: &str,
        is_match: bool,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (badges, body_text) = parse_you_attachments(rest);
        let sd = self.app.cfg.session_dir.as_deref();
        let wd = &self.app.cfg.workdir;
        let thumbs: Vec<(String, PathBuf)> = badges
            .iter()
            .filter(|(k, _)| k == "IMG")
            .filter_map(|(_, name)| {
                let p = resolve_attachment_path(sd, wd, name)?;
                Some((name.clone(), p))
            })
            .collect();

        let mut bubble = div()
            .max_w(gpui::relative(0.82))
            .rounded(px(t.r_modal))
            .bg(t.message)
            .when(is_match, |d| d.border_1().border_color(t.find_active))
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
            bubble = bubble.child(
                div()
                    .text_size(px(T_PROSE))
                    .line_height(px(22.0))
                    .text_color(t.ink)
                    .child(SharedString::from(body_text.to_string())),
            );
        }

        div()
            .w_full()
            .pt(px(if idx == 0 { 4.0 } else { 18.0 }))
            .pb(px(10.0))
            .flex()
            .justify_end()
            .child(bubble)
            .into_any_element()
    }

    fn render_final_message(
        &self,
        idx: usize,
        rest: &str,
        is_latest: bool,
        show_regen: bool,
        is_match: bool,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let salt = hash_str("final", rest).wrapping_add(idx as u64);
        let text_copy = rest.to_string();
        let text_quote = rest.to_string();

        let action_btn = |id: String, ico: Ico, label: &'static str| {
            div()
                .id(SharedString::from(id))
                .h(px(26.0))
                .px(px(6.0))
                .rounded(px(t.r_chip))
                .cursor_pointer()
                .hover(|s| s.bg(t.hover_side))
                .flex()
                .items_center()
                .gap(px(4.0))
                .child(icon(ico, 14.0, t.muted))
                .when(!label.is_empty(), |d| {
                    d.child(
                        div()
                            .text_size(px(T_CAPTION))
                            .text_color(t.muted)
                            .child(label),
                    )
                })
        };

        let mut bar = div()
            .pt(px(6.0))
            .flex()
            .items_center()
            .gap(px(2.0))
            .when(!is_latest, |d| d.opacity(0.65).hover(|s| s.opacity(1.0)))
            .child(
                action_btn(format!("msg-copy-{idx}"), Ico::Copy, "").on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(text_copy.clone()));
                        this.app.toast("Copied to clipboard", false);
                        cx.notify();
                    }),
                ),
            )
            .child(
                action_btn(format!("msg-branch-{idx}"), Ico::GitBranch, "").on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        this.app.branch_current_session(Some(idx));
                        cx.notify();
                    }),
                ),
            )
            .child(
                action_btn(format!("msg-quote-{idx}"), Ico::Reply, "").on_mouse_down(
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
                action_btn(format!("msg-regen-{idx}"), Ico::Refresh, "").on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.app.regenerate_last();
                        cx.notify();
                    }),
                ),
            );
        }

        div()
            .w_full()
            .py(px(6.0))
            .when(is_match, |d| {
                d.pl(px(10.0)).border_l_2().border_color(t.find_active)
            })
            .flex()
            .flex_col()
            .child(render_markdown(rest, salt, false, t))
            .child(bar)
            .into_any_element()
    }

    fn render_work_group(
        &self,
        start_idx: usize,
        slice: &[String],
        t: Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_open = self.app.expanded_tools.contains(&start_idx);
        let mut tool_count = 0usize;
        let mut thought_count = 0usize;
        let mut loop_notes: Vec<&str> = Vec::new();
        for l in slice {
            if l.starts_with("Tool: ") || l.starts_with("@tool ") {
                tool_count += 1;
            } else if l.starts_with("@thought ") {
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
            for (offset, entry) in slice.iter().enumerate() {
                if let Some(rest) = entry
                    .strip_prefix("@tool ")
                    .or_else(|| entry.strip_prefix("Tool: "))
                {
                    let (first, tail) = rest.split_once('\n').unwrap_or((rest, ""));
                    let row_key = ThoughtKey::Work(start_idx, offset);
                    let row_open = self.app.open_thoughts.contains(&row_key);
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
                                    ),
                            )
                            .when(row_open && !tail.trim().is_empty(), |d| {
                                d.child(
                                    div()
                                        .ml(px(18.0))
                                        .px(px(10.0))
                                        .py(px(6.0))
                                        .rounded(px(t.r_chip))
                                        .bg(t.code_bg)
                                        .font_family(MONO_FONT)
                                        .text_size(px(T_CAPTION))
                                        .text_color(t.muted)
                                        .child(SharedString::from(truncate(tail.trim(), 1200))),
                                )
                            }),
                    );
                } else if let Some(rest) = entry.strip_prefix("@thought ") {
                    let row_key = ThoughtKey::Work(start_idx, offset);
                    let row_open = self.app.open_thoughts.contains(&row_key);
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
                                d.child(
                                    div()
                                        .ml(px(18.0))
                                        .px(px(10.0))
                                        .py(px(6.0))
                                        .rounded(px(t.r_chip))
                                        .bg(t.raised)
                                        .text_size(px(T_MICRO))
                                        .text_color(t.muted)
                                        .child(SharedString::from(truncate(rest.trim(), 1800))),
                                )
                            }),
                    );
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
            }
            wrap = wrap.child(body);
        }
        wrap.into_any_element()
    }

    fn render_subagent_card(
        &self,
        idx: usize,
        rest: &str,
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
            .rounded(px(t.r_card))
            .bg(t.raised)
            .px(px(12.0))
            .py(px(9.0))
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(icon(Ico::GitBranch, 14.0, t.muted))
                    .child(
                        div()
                            .text_size(px(T_MICRO))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.soft)
                            .child(SharedString::from(title)),
                    ),
            );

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
                            .gap(px(8.0))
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
                            .child(
                                div()
                                    .size(px(6.5))
                                    .rounded(px(99.0))
                                    .bg(if *failed { t.red } else { t.ok }),
                            )
                            .child(
                                div()
                                    .text_size(px(T_SMALL))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(t.ink)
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
                            )
                            .child(icon(
                                if is_open { Ico::ChevDown } else { Ico::ChevRight },
                                13.0,
                                t.faint,
                            )),
                    )
                    .when(is_open && !reply.is_empty(), |d| {
                        let salt = hash_str("sub", reply).wrapping_add((idx * 17 + si) as u64);
                        d.child(
                            div()
                                .pl(px(18.0))
                                .pb(px(4.0))
                                .child(render_markdown(reply, salt, true, t)),
                        )
                    }),
            );
        }
        card.into_any_element()
    }

    fn render_oracle_card(&self, rest: &str, t: Theme) -> AnyElement {
        let (hdr, body) = match rest.split_once('\n') {
            Some((h, b)) => (h, b),
            None => (rest, ""),
        };
        let salt = hash_str("oracle", rest);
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
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(icon(Ico::ArrowUpRight, 14.0, t.muted))
                    .child(
                        div()
                            .text_size(px(T_MICRO))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.soft)
                            .child("Oracle"),
                    )
                    .child(
                        div()
                            .text_size(px(T_CAPTION))
                            .text_color(t.faint)
                            .child(SharedString::from(hdr.trim().to_string())),
                    ),
            )
            .when(!body.trim().is_empty(), |d| {
                d.child(render_markdown(body.trim(), salt, true, t))
            })
            .into_any_element()
    }

    fn render_compact_divider(&self, rest: &str, t: Theme) -> AnyElement {
        div()
            .w_full()
            .my(px(10.0))
            .flex()
            .items_center()
            .gap(px(10.0))
            .child(div().flex_1().h(px(1.0)).bg(t.hair))
            .child(
                div()
                    .text_size(px(T_CAPTION))
                    .text_color(t.faint)
                    .child(SharedString::from(format!("Compacted · {}", rest.trim()))),
            )
            .child(div().flex_1().h(px(1.0)).bg(t.hair))
            .into_any_element()
    }

    fn render_error_card(&self, rest: &str, t: Theme) -> AnyElement {
        div()
            .w_full()
            .my(px(6.0))
            .rounded(px(t.r_card))
            .bg(t.err_bg)
            .px(px(12.0))
            .py(px(9.0))
            .flex()
            .items_start()
            .gap(px(8.0))
            .child(div().mt(px(2.0)).child(icon(Ico::Shield, 14.0, t.red)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(T_SMALL))
                    .text_color(t.ink)
                    .child(SharedString::from(rest.trim().to_string())),
            )
            .into_any_element()
    }

    fn render_live_run(&self, t: Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let sd = self.app.cfg.session_dir.as_ref()?;
        let run = self.app.runs.get(sd)?;
        let phase = self.spinner_phase();

        let status_label = if let Some(ref st) = run.live_status {
            st.clone()
        } else if let Some(ref cmd) = run.live_tool_cmd {
            format!("Running {}", truncate(cmd, 56))
        } else if !run.partial.is_empty() {
            match run.last_tok_s {
                Some(tps) if tps > 0.5 => format!("Writing · {tps:.0} tok/s"),
                _ => "Writing…".to_string(),
            }
        } else if !run.reasoning.is_empty() {
            let head = latest_thinking_headline(&run.reasoning);
            if head.is_empty() {
                "Thinking…".to_string()
            } else {
                format!("Thinking · {}", truncate(&head, 64))
            }
        } else {
            "Working…".to_string()
        };

        let elapsed = run.started.elapsed().as_secs();
        let mut block = div()
            .w_full()
            .pt(px(8.0))
            .pb(px(14.0))
            .flex()
            .flex_col()
            .gap(px(8.0));

        // Status header with smooth GPU arc spinner
        block = block.child(
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(arc_spinner(15.0, 1.8, phase, t.link))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(T_SMALL))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(t.soft)
                        .child(SharedString::from(status_label)),
                )
                .child(
                    div()
                        .font_family(MONO_FONT)
                        .text_size(px(T_CAPTION))
                        .text_color(t.faint)
                        .child(SharedString::from(format!("{elapsed}s"))),
                ),
        );

        // Collapsible live reasoning stream
        if !run.reasoning.trim().is_empty() {
            let open = self.app.live_thinking_open;
            let tail = stable_thinking_tail(&run.reasoning, 900);
            block = block.child(
                div()
                    .rounded(px(t.r_card))
                    .bg(t.raised)
                    .px(px(11.0))
                    .py(px(7.0))
                    .flex()
                    .flex_col()
                    .gap(px(5.0))
                    .child(
                        div()
                            .id("live-think-toggle")
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.app.live_thinking_open = !this.app.live_thinking_open;
                                    cx.notify();
                                }),
                            )
                            .child(icon(
                                if open { Ico::ChevDown } else { Ico::ChevRight },
                                12.0,
                                t.muted,
                            ))
                            .child(
                                div()
                                    .text_size(px(T_CAPTION))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(t.muted)
                                    .child("Reasoning"),
                            ),
                    )
                    .when(open, |d| {
                        d.child(
                            div()
                                .text_size(px(T_MICRO))
                                .line_height(px(18.0))
                                .text_color(t.muted)
                                .child(SharedString::from(tail.to_string())),
                        )
                    }),
            );
        }

        // Live bash/tool output card
        if let Some(ref cmd) = run.live_tool_cmd {
            let out_tail = run.live_tool_out.trim();
            block = block.child(
                div()
                    .rounded(px(t.r_card))
                    .bg(t.code_bg)
                    .px(px(12.0))
                    .py(px(8.0))
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(icon(Ico::Terminal, 12.0, t.link))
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
                                .font_family(MONO_FONT)
                                .text_size(px(T_CAPTION))
                                .text_color(t.muted)
                                .child(SharedString::from(truncate(out_tail, 600))),
                        )
                    }),
            );
        }

        // Compact live subagents strip
        if !run.live_subagents.is_empty() {
            let mut srow = div().flex().flex_wrap().gap(px(6.0));
            for s in &run.live_subagents {
                let dot = match s.status {
                    SubagentState::Running => t.link,
                    SubagentState::Queued => t.warn,
                    SubagentState::Done => t.ok,
                    SubagentState::Error => t.red,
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
                        .child(if s.status == SubagentState::Running {
                            arc_spinner(11.0, 1.5, phase, t.link).into_any_element()
                        } else {
                            div().size(px(6.0)).rounded(px(99.0)).bg(dot).into_any_element()
                        })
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

        // Live streamed Markdown partial answer
        if !run.partial.trim().is_empty() {
            let salt = hash_str("live-partial", &run.partial);
            block = block.child(render_markdown(&run.partial, salt, false, t));
        }

        Some(block.into_any_element())
    }
}
