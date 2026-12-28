// Central chat view: header model switcher popover, scrollable composer with /slash and @file popups, queued follow-ups, live bash/subagent tail, and transcript.
use super::persistence::{ensure_project, project_name, session_title, PresetEntry};
use super::render::{render_error, render_live_markdown, render_message, render_work_group, MessageActions};
use super::theme::*;
use super::{AddProjectOrigin, FolkApp, LiveSubagent, SubagentState};
use eframe::egui::{
    self, Align, Align2, CornerRadius, Frame, Layout, Margin, RichText, Sense, Stroke, Vec2,
};
use std::path::PathBuf;

pub(crate) const SLASH_COMMANDS: [(&str, &str); 13] = [
    ("/passes", "Set background multi-pass mode (/passes single|auto|critique|parallel)"),
    ("/refine", "Switch to Auto (static checks + second look)"),
    ("/verify", "Enable Auto with optional static check (/verify [cmd])"),
    ("/compact", "Summarize older turns (/compact [focus])"),
    ("/effort", "Set reasoning effort (/effort low|high|xhigh|default)"),
    ("/oracle", "Consult bigger read-only model (/oracle <question>)"),
    ("/oracle-plan", "Plan with Oracle, then execute locally (/oracle-plan <task>)"),
    ("/branch", "Fork current thread into a new copy"),
    ("/stash", "Stash current draft or view stashed prompts"),
    ("/checkpoint", "Save git snapshot (/checkpoint [label])"),
    ("/undo", "Restore latest checkpoint (with confirmation)"),
    ("/clear", "Open a fresh draft thread in this project"),
    ("/help", "Show available slash commands"),
];

/// Returns the trailing `@prefix` token if the composer currently ends with one.
pub(crate) fn active_mention_prefix(input: &str) -> Option<&str> {
    let last_tok = input.split_whitespace().next_back()?;
    if input.ends_with(char::is_whitespace) {
        return None;
    }
    let rest = last_tok.strip_prefix('@')?;
    Some(rest)
}

/// Replace the trailing `@<prefix>` token with `@<path> `.
pub(crate) fn replace_mention_token(input: &str, rel_path: &str) -> String {
    if let Some(idx) = input.rfind('@') {
        format!("{}@{} ", &input[..idx], rel_path)
    } else {
        input.to_string()
    }
}

pub(crate) const MINIMAP_MIN_ITEMS: usize = 2;
const MINIMAP_ITEM_SPACING: f32 = 8.0;
const MINIMAP_MIN_MARK_SPACING: f32 = 5.0;
const MINIMAP_PERSISTENT_GUTTER: f32 = 46.0;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MinimapTurn {
    pub(crate) line_idx: usize,
    pub(crate) user_text: String,
    pub(crate) assistant_text: Option<String>,
}

fn strip_markdown_links(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'[' {
            if let Some(close_br) = s[i + 1..].find(']') {
                let after_br = i + 1 + close_br + 1;
                if bytes.get(after_br) == Some(&b'(') {
                    if let Some(close_par) = s[after_br + 1..].find(')') {
                        let label = &s[i + 1..i + 1 + close_br];
                        out.push_str(label);
                        i = after_br + 1 + close_par + 1;
                        continue;
                    }
                }
            }
        }
        let ch = s[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

pub(crate) fn clean_minimap_markdown(raw: &str) -> String {
    let mut parts: Vec<String> = Vec::new();
    let mut in_fence = false;
    for raw_line in raw.lines() {
        let mut line = raw_line.trim();
        if line.starts_with("```") {
            in_fence = !in_fence;
            continue;
        }
        if in_fence || line.is_empty() || line == "---" || line == "***" || line == "___" {
            continue;
        }
        // Strip markdown heading / blockquote / list prefixes
        let hashes = line.chars().take_while(|&c| c == '#').count();
        if (1..=6).contains(&hashes) && line[hashes..].starts_with(' ') {
            line = line[hashes + 1..].trim();
        }
        while let Some(rest) = line.strip_prefix('>') {
            line = rest.trim();
        }
        if let Some(rest) = line
            .strip_prefix("- ")
            .or_else(|| line.strip_prefix("* "))
            .or_else(|| line.strip_prefix("+ "))
        {
            line = rest.trim();
        } else {
            let digits = line.chars().take_while(|c| c.is_ascii_digit()).count();
            if digits > 0 && digits <= 3 {
                if let Some(rest) = line[digits..].strip_prefix(". ") {
                    line = rest.trim();
                }
            }
        }
        let no_links = strip_markdown_links(line);
        let cleaned = no_links
            .replace("**", "")
            .replace("__", "")
            .replace("~~", "")
            .replace('`', "");
        let collapsed = collapse_ws(&cleaned);
        if !collapsed.is_empty() {
            parts.push(collapsed);
        }
    }
    collapse_ws(&parts.join(" "))
}

pub(crate) fn derive_minimap_turns(lines: &[String]) -> Vec<MinimapTurn> {
    let mut turns = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        if let Some(rest) = lines[i].strip_prefix("You: ") {
            let body = if let Some((first_line, tail)) = rest.split_once('\n') {
                if first_line.starts_with('[')
                    && first_line.ends_with(']')
                    && (first_line.contains("[IMG ")
                        || first_line.contains("[FILE ")
                        || first_line.contains("[PDF ")
                        || first_line.contains("[DOC "))
                    && !tail.trim().is_empty()
                {
                    tail
                } else {
                    rest
                }
            } else {
                rest
            };
            let user_text = {
                let c = collapse_ws(body);
                if c.is_empty() {
                    "User message".to_string()
                } else {
                    c
                }
            };
            let mut assistant_text: Option<String> = None;
            let mut j = i + 1;
            while j < lines.len() && !lines[j].starts_with("You: ") {
                if let Some(final_body) = lines[j].strip_prefix("--- final ---\n") {
                    let cleaned = clean_minimap_markdown(final_body);
                    if !cleaned.is_empty() {
                        assistant_text = Some(cleaned);
                    }
                }
                j += 1;
            }
            turns.push(MinimapTurn {
                line_idx: i,
                user_text,
                assistant_text,
            });
            i = j;
        } else {
            i += 1;
        }
    }
    turns
}

pub(crate) fn minimap_mark_count(item_count: usize, rail_height: f32) -> usize {
    if item_count == 0 {
        return 0;
    }
    if rail_height <= 0.0 {
        return item_count;
    }
    let capacity = (rail_height / MINIMAP_MIN_MARK_SPACING).floor() as usize + 1;
    item_count.min(capacity.max(2))
}

pub(crate) fn minimap_mark_index(item_index: usize, item_count: usize, mark_count: usize) -> usize {
    if mark_count >= item_count || item_count <= 1 || mark_count <= 1 {
        return item_index.min(mark_count.saturating_sub(1));
    }
    ((item_index as f32 / (item_count - 1) as f32) * (mark_count - 1) as f32).round() as usize
}

pub(crate) fn minimap_index_from_pointer(
    item_count: usize,
    rail_top: f32,
    rail_height: f32,
    pointer_y: f32,
) -> Option<usize> {
    if item_count == 0 || rail_height <= 0.0 {
        return None;
    }
    if item_count == 1 {
        return Some(0);
    }
    let progress = ((pointer_y - rail_top) / rail_height).clamp(0.0, 1.0);
    Some((progress * (item_count - 1) as f32).round() as usize)
}

pub(crate) fn minimap_fisheye_width(distance: Option<usize>) -> f32 {
    match distance {
        Some(0) => 24.0,
        Some(1) => 16.0,
        Some(2) => 10.0,
        _ => 8.0,
    }
}

pub(crate) fn stable_thinking_tail(reasoning: &str, max_bytes: usize) -> &str {
    let trimmed = reasoning.trim();
    if trimmed.len() <= max_bytes {
        return trimmed;
    }
    let mut start = trimmed.len().saturating_sub(max_bytes);
    while start < trimmed.len() && !trimmed.is_char_boundary(start) {
        start += 1;
    }
    let slice = &trimmed[start..];
    if let Some(nl) = slice.find('\n') {
        let after = slice[nl + 1..].trim_start();
        if !after.is_empty() {
            return after;
        }
    }
    if let Some(ws) = slice.find(char::is_whitespace) {
        let after = slice[ws..].trim_start();
        if !after.is_empty() {
            return after;
        }
    }
    slice.trim_start()
}

pub(crate) fn latest_thinking_headline(reasoning: &str) -> String {
    let line = reasoning
        .lines()
        .rev()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("");
    let cleaned = line
        .trim_start_matches(|c: char| matches!(c, '#' | '-' | '*' | '>' | ' '))
        .replace("**", "")
        .replace('`', "");
    collapse_ws(&cleaned)
}

fn render_live_subagents(ui: &mut egui::Ui, subagents: &[LiveSubagent], col_w: f32) {
    if subagents.is_empty() {
        return;
    }
    ui.add_space(6.0);
    let card_w = (col_w - 2.0).max(160.0);
    Frame::new()
        .fill(theme().raised)
        .stroke(Stroke::new(1.0, theme().hair))
        .corner_radius(CornerRadius::same(theme().r_card))
        .inner_margin(Margin::symmetric(12, 9))
        .show(ui, |ui| {
            let inner_w = (card_w - 24.0).max(120.0);
            ui.set_width(inner_w);
            ui.set_max_width(inner_w);
            let done_cnt = subagents
                .iter()
                .filter(|s| s.status != SubagentState::Running)
                .count();
            let running_cnt = subagents.len().saturating_sub(done_cnt);
            let title = if subagents.len() == 1 {
                "Subagent"
            } else {
                "Subagents"
            };
            let summary = if subagents.len() == 1 {
                match subagents[0].status {
                    SubagentState::Running => "running".to_string(),
                    SubagentState::Done => "done".to_string(),
                    SubagentState::Error => "error".to_string(),
                }
            } else if running_cnt == 0 {
                format!("{}/{} done", done_cnt, subagents.len())
            } else {
                format!("{}/{} done · {} running", done_cnt, subagents.len(), running_cnt)
            };
            let (hrect, _) = ui.allocate_exact_size(Vec2::new(inner_w, 22.0), Sense::hover());
            stroke_icon(
                ui.painter(),
                egui::pos2(hrect.min.x + 8.0, hrect.center().y),
                15.0,
                Ico::GitBranch,
                theme().link,
            );
            ui.painter().text(
                egui::pos2(hrect.min.x + 22.0, hrect.center().y),
                Align2::LEFT_CENTER,
                title,
                fm(T_MICRO),
                theme().ink,
            );
            ui.painter().text(
                egui::pos2(hrect.max.x, hrect.center().y),
                Align2::RIGHT_CENTER,
                summary,
                mono(T_MONO_CAPTION),
                theme().faint,
            );
            ui.add_space(4.0);
            for (idx, sub) in subagents.iter().enumerate() {
                if idx > 0 {
                    let (sep, _) =
                        ui.allocate_exact_size(Vec2::new(inner_w, 1.0), Sense::hover());
                    ui.painter()
                        .rect_filled(sep, CornerRadius::ZERO, with_alpha(theme().hair, 180));
                }
                let subtitle = if !sub.detail.trim().is_empty() {
                    sub.detail.as_str()
                } else {
                    sub.task.as_str()
                };
                let has_detail = !subtitle.trim().is_empty();
                let row_h = if has_detail { 44.0 } else { 28.0 };
                let (r, _) = ui.allocate_exact_size(Vec2::new(inner_w, row_h), Sense::hover());
                let top_cy = r.min.y + 14.0;
                let dot_col = match sub.status {
                    SubagentState::Running => theme().link,
                    SubagentState::Done => theme().ok,
                    SubagentState::Error => theme().red,
                };
                ui.painter()
                    .circle_filled(egui::pos2(r.min.x + 8.0, top_cy), 3.5, dot_col);
                let elapsed = sub.finished_secs.unwrap_or_else(|| sub.started.elapsed().as_secs());
                let meta = if sub.steps > 0 {
                    format!(
                        "{} step{} · {elapsed}s",
                        sub.steps,
                        if sub.steps == 1 { "" } else { "s" }
                    )
                } else {
                    format!("{elapsed}s")
                };
                let meta_w = FolkApp::text_w(ui, &meta, mono(T_MONO_CAPTION));
                ui.painter().text(
                    egui::pos2(r.max.x, top_cy),
                    Align2::RIGHT_CENTER,
                    &meta,
                    mono(T_MONO_CAPTION),
                    theme().faint,
                );
                let wt_w = if sub.worktree { 62.0 } else { 0.0 };
                let role_max = (r.width() - 22.0 - meta_w - 12.0 - wt_w).max(40.0);
                let role_shown = ellipsize(ui.ctx(), &sub.role, fm(T_SMALL), role_max);
                let role_w = FolkApp::text_w(ui, &role_shown, fm(T_SMALL));
                ui.painter().text(
                    egui::pos2(r.min.x + 20.0, top_cy),
                    Align2::LEFT_CENTER,
                    &role_shown,
                    fm(T_SMALL),
                    theme().ink,
                );
                let mut header_end = r.min.x + 20.0 + role_w;
                if sub.worktree {
                    let pill = egui::Rect::from_min_size(
                        egui::pos2(header_end + 8.0, top_cy - 9.0),
                        Vec2::new(54.0, 18.0),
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
                        f(T_CAPTION - 1.0),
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
                    let detail_max = (r.width() - 22.0).max(40.0);
                    let shown_detail =
                        ellipsize(ui.ctx(), &collapse_ws(subtitle), mono(T_MONO_CAPTION), detail_max);
                    ui.painter().text(
                        egui::pos2(r.min.x + 20.0, r.min.y + 33.0),
                        Align2::LEFT_CENTER,
                        shown_detail,
                        mono(T_MONO_CAPTION),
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

fn centered_lane<R>(
    ui: &mut egui::Ui,
    lane_w: f32,
    add_contents: impl FnOnce(&mut egui::Ui, f32, f32) -> R,
) -> egui::InnerResponse<R> {
    let avail_w = ui.available_width();
    let col_w = avail_w.min(lane_w).max(160.0);
    let off = ((avail_w - col_w) * 0.5).max(0.0).round();
    let start = ui.cursor().min;
    let col_rect = egui::Rect::from_min_max(
        egui::pos2(start.x + off, start.y),
        egui::pos2(start.x + off + col_w, ui.max_rect().max.y.max(start.y + 1.0)),
    );
    ui.scope_builder(
        egui::UiBuilder::new()
            .max_rect(col_rect)
            .layout(Layout::top_down(Align::LEFT)),
        |ui| {
            ui.set_width(col_w);
            ui.set_max_width(col_w);
            add_contents(ui, col_w, off)
        },
    )
}

fn layout_clamped_preview(
    ctx: &egui::Context,
    text: &str,
    font: egui::FontId,
    color: egui::Color32,
    max_w: f32,
    max_lines: usize,
) -> std::sync::Arc<egui::Galley> {
    let full = ctx.fonts_mut(|fv| fv.layout(text.to_string(), font.clone(), color, max_w));
    if full.rows.len() <= max_lines || max_lines == 0 {
        return full;
    }
    let mut kept_lines: Vec<String> = Vec::with_capacity(max_lines);
    let mut consumed_chars = 0usize;
    for row in full.rows.iter().take(max_lines - 1) {
        let s = row.text().to_string();
        consumed_chars += s.chars().count();
        kept_lines.push(s.trim_end().to_string());
    }
    let rest: String = text.chars().skip(consumed_chars).collect();
    let last_line = ellipsize(ctx, rest.trim_start(), font.clone(), max_w);
    kept_lines.push(last_line);
    ctx.fonts_mut(|fv| fv.layout(kept_lines.join("\n"), font, color, max_w + 4.0))
}

impl FolkApp {
    pub(crate) fn header(&mut self, ui: &mut egui::Ui, rp_shown: bool) {
        egui::Panel::top("head")
            .frame(Frame::new().fill(theme().bg).inner_margin(Margin {
                left: 24,
                right: 24,
                top: 10,
                bottom: 10,
            }))
            .show(ui, |ui| {
                let pr = egui::Rect::from_min_max(
                    egui::pos2(ui.max_rect().min.x - 24.0, ui.max_rect().min.y - 10.0),
                    egui::pos2(ui.max_rect().max.x + 24.0, ui.max_rect().max.y + 10.0),
                );
                ui.painter().line_segment(
                    [
                        egui::pos2(pr.min.x, pr.max.y - 0.5),
                        egui::pos2(pr.max.x, pr.max.y - 0.5),
                    ],
                    Stroke::new(1.0, theme().hair),
                );
                let top = ui.min_rect().min.y;
                let row_avail = ui.available_width();
                let vw = ui.ctx().viewport_rect().width();
                let wd = self.cfg.workdir.display().to_string();
                let base_raw = std::path::Path::new(&wd)
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| wd.clone());
                let show_base_crumb = row_avail >= 520.0;
                let base_max = (row_avail * 0.24).clamp(72.0, 200.0);
                let base = ellipsize(ui.ctx(), &base_raw, f(T_SMALL), base_max);
                let base_w = if show_base_crumb {
                    Self::text_w(ui, &base, f(T_SMALL)) + 18.0
                } else {
                    0.0
                };
                let wd_eff = self.cfg.workdir.clone();
                let (eff_val, _) = self.effective_reasoning_effort_for(&wd_eff);
                let effort_tag = if eff_val.trim().is_empty() {
                    String::new()
                } else {
                    format!(" · {}", eff_val.trim())
                };
                let h_opt = self.server_health.as_ref();
                let is_loading = h_opt.map(|h| h.loading || h.starting).unwrap_or(false);
                let is_asleep = h_opt.map(|h| h.asleep).unwrap_or(false);
                let is_unloaded = h_opt
                    .map(|h| h.is_basalt && !h.loaded && !h.loading && !h.starting && !h.asleep)
                    .unwrap_or(false);
                let model_pill_txt = if is_loading {
                    match h_opt.and_then(|h| h.percent) {
                        Some(pct) => format!("Loading {pct}%…"),
                        None => "Starting…".to_string(),
                    }
                } else if is_asleep {
                    format!("{} · asleep", self.server_model)
                } else if is_unloaded {
                    format!("{} · unloaded", self.server_model)
                } else {
                    format!("{}{}", self.server_model, effort_tag)
                };
                let model_pill_cap = if row_avail < 460.0 {
                    (row_avail * 0.36).clamp(72.0, 148.0)
                } else {
                    230.0
                };
                let shown_pill_est = ellipsize(ui.ctx(), &model_pill_txt, fm(T_MICRO), model_pill_cap);
                let model_w = if self.server_model.is_empty() {
                    0.0
                } else {
                    Self::text_w(ui, &shown_pill_est, fm(T_MICRO)) + 44.0
                };
                let ctx_label = if self.ctx_window > 0 && !rp_shown {
                    let ratio = (self.ctx_tokens as f32 / self.ctx_window as f32).clamp(0.0, 1.0);
                    let pct = (ratio * 100.0).round() as u32;
                    if row_avail >= 920.0 {
                        format!("{pct}% · {}", fmt_tokens_compact(self.ctx_tokens))
                    } else {
                        format!("{pct}%")
                    }
                } else {
                    String::new()
                };
                let ctx_w = if ctx_label.is_empty() {
                    0.0
                } else {
                    16.0 + Self::text_w(ui, &ctx_label, mono(T_MONO_CAPTION)) + 18.0
                };
                let icons_w = if self.sidebar_open { 80.0 } else { 124.0 };
                let right_reserve =
                    14.0 + icons_w + model_w + if ctx_w > 0.0 { 8.0 + ctx_w } else { 0.0 } + 16.0;
                let left_prefix_w = 27.0 + base_w;
                let title_max = (row_avail - left_prefix_w - right_reserve).max(0.0);
                let raw_title = self
                    .cfg
                    .session_dir
                    .clone()
                    .and_then(|d| {
                        let t = self.cached(format!("title:{d:?}"), || {
                            session_title(&d).unwrap_or_default()
                        });
                        if t.is_empty() { None } else { Some(t) }
                    })
                    .or_else(|| {
                        self.lines
                            .iter()
                            .find_map(|l| l.strip_prefix("You: ").map(collapse_ws))
                    })
                    .unwrap_or_else(|| "New thread".to_string());
                let title = if title_max >= 28.0 {
                    ellipsize(ui.ctx(), &raw_title, fm(T_UI), title_max)
                } else {
                    String::new()
                };
                ui.horizontal(|ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(7.0, 0.0);
                        let (tr, _) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::hover());
                        paint_monogram_tile(ui.painter(), tr, &base_raw, T_CAPTION, theme().r_chip);
                        if show_base_crumb {
                            ui.label(RichText::new(&base).font(f(T_SMALL)).color(theme().muted));
                            if !title.is_empty() {
                                ui.label(RichText::new("/").font(f(T_SMALL)).color(theme().faint));
                            }
                        }
                        if !title.is_empty() {
                            ui.label(RichText::new(title).font(fm(T_UI)).color(theme().ink));
                        }
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
                        if !self.sidebar_open {
                            let (grect, gresp) =
                                ui.allocate_at_least(Vec2::new(36.0, 36.0), Sense::click());
                            let gresp = gresp
                                .on_hover_text("Settings (Ctrl+,)")
                                .on_hover_cursor(egui::CursorIcon::PointingHand);
                            let active = self.show_settings || gresp.hovered() || gresp.has_focus();
                            if active {
                                ui.painter().rect_filled(
                                    grect,
                                    CornerRadius::same(theme().r_ctrl),
                                    if self.show_settings {
                                        theme().sel_side
                                    } else {
                                        theme().hover_side
                                    },
                                );
                            }
                            stroke_icon(
                                ui.painter(),
                                grect.center(),
                                20.0,
                                Ico::Gear,
                                if active { theme().ink } else { theme().muted },
                            );
                            if gresp.has_focus() {
                                focus_ring(ui, grect, theme().r_ctrl);
                            }
                            if gresp.clicked() {
                                if self.show_settings {
                                    self.close_settings();
                                } else {
                                    self.open_settings();
                                }
                            }
                        }
                        let (irect0, presp0) =
                            ui.allocate_at_least(Vec2::new(36.0, 36.0), Sense::click());
                        let ptip = if rp_shown {
                            "Hide workspace panel (Ctrl+Shift+B)"
                        } else if self.right_panel_open {
                            "Workspace panel needs room — click to close the sidebar (Ctrl+B)"
                        } else {
                            "Show workspace panel (Ctrl+Shift+B)"
                        };
                        let presp0 = presp0
                            .on_hover_text(ptip)
                            .on_hover_cursor(egui::CursorIcon::PointingHand);
                        let hovered = presp0.hovered() || presp0.has_focus();
                        if hovered || rp_shown {
                            ui.painter().rect_filled(
                                irect0,
                                CornerRadius::same(theme().r_ctrl),
                                if hovered {
                                    theme().press_side
                                } else {
                                    theme().sel_side
                                },
                            );
                        }
                        stroke_icon(
                            ui.painter(),
                            irect0.center(),
                            19.0,
                            Ico::Panel,
                            if hovered || rp_shown {
                                theme().ink
                            } else {
                                theme().muted
                            },
                        );
                        if presp0.has_focus() {
                            focus_ring(ui, irect0, theme().r_ctrl);
                        }
                        if presp0.clicked() {
                            self.toggle_workspace_panel(vw);
                        }
                        let (crect0, cresp0) =
                            ui.allocate_at_least(Vec2::new(36.0, 36.0), Sense::click());
                        let cresp0 = cresp0
                            .on_hover_text("Toggle sidebar (Ctrl+B)")
                            .on_hover_cursor(egui::CursorIcon::PointingHand);
                        let hovered = cresp0.hovered() || cresp0.has_focus();
                        if hovered || self.sidebar_open {
                            ui.painter().rect_filled(
                                crect0,
                                CornerRadius::same(theme().r_ctrl),
                                if hovered {
                                    theme().press_side
                                } else {
                                    theme().sel_side
                                },
                            );
                        }
                        stroke_icon(
                            ui.painter(),
                            crect0.center(),
                            19.0,
                            Ico::Sidebar,
                            if hovered || self.sidebar_open {
                                theme().ink
                            } else {
                                theme().muted
                            },
                        );
                        if cresp0.has_focus() {
                            focus_ring(ui, crect0, theme().r_ctrl);
                        }
                        if cresp0.clicked() {
                            self.sidebar_open = !self.sidebar_open;
                            self.side_dirty = true;
                        }
                        if !self.server_model.is_empty() {
                            ui.add_space(6.0);
                            if !ctx_label.is_empty() {
                                let ratio = (self.ctx_tokens as f32 / self.ctx_window as f32)
                                    .clamp(0.0, 1.0);
                                let pct = (ratio * 100.0).round() as u32;
                                let ring_col = if ratio >= 0.9 {
                                    theme().red
                                } else if ratio >= 0.75 {
                                    theme().warn
                                } else {
                                    theme().link
                                };
                                let fg = if ratio >= 0.75 {
                                    ring_col
                                } else {
                                    theme().muted
                                };
                                let tw = Self::text_w(ui, &ctx_label, mono(T_MONO_CAPTION));
                                let (cr, cresp) = ui.allocate_exact_size(
                                    Vec2::new(16.0 + tw + 18.0, 30.0),
                                    Sense::click(),
                                );
                                let cresp =
                                    cresp.on_hover_cursor(egui::CursorIcon::PointingHand);
                                let active = cresp.hovered() || cresp.has_focus();
                                if active {
                                    ui.painter().rect_filled(
                                        cr,
                                        CornerRadius::same(theme().r_ctrl),
                                        theme().hover_side,
                                    );
                                }
                                if cresp.has_focus() {
                                    focus_ring(ui, cr, theme().r_ctrl);
                                }
                                paint_context_ring(
                                    ui.painter(),
                                    egui::pos2(cr.min.x + 13.0, cr.center().y),
                                    5.5,
                                    ratio,
                                    1.8,
                                    theme().track,
                                    ring_col,
                                );
                                ui.painter().text(
                                    egui::pos2(cr.min.x + 25.0, cr.center().y),
                                    Align2::LEFT_CENTER,
                                    &ctx_label,
                                    mono(T_MONO_CAPTION),
                                    if active { theme().ink } else { fg },
                                );
                                let tip = format!(
                                    "Context: {}{} / {} tokens ({pct}%)\nClick to open context breakdown",
                                    if self.ctx_measured { "" } else { "~" },
                                    fmt_k(self.ctx_tokens),
                                    fmt_k(self.ctx_window),
                                );
                                if cresp.on_hover_text(tip).clicked() {
                                    self.show_workspace_panel(vw);
                                    self.ctx_expanded = true;
                                }
                            }
                            // Clickable model/effort/preset switcher pill
                            let shown_pill =
                                ellipsize(ui.ctx(), &model_pill_txt, fm(T_MICRO), model_pill_cap);
                            let tw = Self::text_w(ui, &shown_pill, fm(T_MICRO));
                            let (pr, presp) = ui.allocate_exact_size(
                                Vec2::new(tw + 44.0, 32.0),
                                Sense::click(),
                            );
                            let active = self.model_menu_open || presp.hovered() || presp.has_focus();
                            if active {
                                ui.painter().rect_filled(
                                    pr,
                                    CornerRadius::same(theme().r_ctrl),
                                    theme().hover_side,
                                );
                            }
                            let dot_col = if is_loading || is_asleep || is_unloaded {
                                theme().warn
                            } else if !self.probed_once {
                                theme().faint
                            } else if self.server_ok {
                                theme().ok
                            } else {
                                theme().red
                            };
                            ui.painter()
                                .circle_filled(egui::pos2(pr.min.x + 12.0, pr.center().y), 3.5, dot_col);
                            ui.painter().text(
                                egui::pos2(pr.min.x + 22.0, pr.center().y),
                                Align2::LEFT_CENTER,
                                shown_pill,
                                fm(T_MICRO),
                                if active { theme().ink } else { theme().soft },
                            );
                            stroke_icon(
                                ui.painter(),
                                egui::pos2(pr.max.x - 12.0, pr.center().y),
                                14.0,
                                Ico::ChevDown,
                                if active { theme().soft } else { theme().muted },
                            );
                            if presp.has_focus() {
                                focus_ring(ui, pr, theme().r_ctrl);
                            }
                            let effort_disp = if eff_val.trim().is_empty() {
                                "server default".to_string()
                            } else {
                                eff_val.clone()
                            };
                            self.model_menu_anchor = Some(pr);
                            if presp
                                .on_hover_text(format!(
                                    "Switch model / effort / preset · {} · {} · reasoning: {}",
                                    self.cfg.base_url,
                                    if is_loading {
                                        "loading model"
                                    } else if is_asleep {
                                        "asleep (VRAM freed)"
                                    } else if is_unloaded {
                                        "model unloaded (VRAM free)"
                                    } else if self.probe_pending {
                                        "probing…"
                                    } else if self.server_ok {
                                        "reachable"
                                    } else {
                                        "unreachable"
                                    },
                                    effort_disp
                                ))
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .clicked()
                            {
                                let next_open = !self.model_menu_open;
                                self.close_all_popups();
                                self.model_menu_open = next_open;
                                self.model_menu_anchor = Some(pr);
                            }
                        }
                    });
                });
                let used = ui.cursor().min.y - top;
                if used < 36.0 {
                    ui.add_space(36.0 - used);
                }
            });
    }

    pub(crate) fn loop_menu_popup(&mut self, ctx: &egui::Context) {
        if !self.loop_menu_open {
            return;
        }
        let screen = ctx.viewport_rect();
        let w = 316.0f32.min(screen.width() - 32.0);
        let wd = self.cfg.workdir.clone();
        let (cur_mode, _) = self.effective_loop_mode_for(&wd);
        let (verify_lbl, verify_src) = self.effective_verify_for(&wd);
        let detected = (cur_mode != folk::agent::LoopMode::Off)
            .then(|| {
                if verify_src == "off" {
                    Some("checks off".to_string())
                } else {
                    verify_lbl
                }
            })
            .flatten();
        let est_h = 156.0;
        let (pos, pivot) = if let Some(a) = self.loop_menu_anchor {
            let x = a.min.x.clamp(screen.min.x + 16.0, (screen.max.x - w - 16.0).max(16.0));
            let top_y = self.loop_menu_card_top.unwrap_or(a.min.y).min(a.min.y);
            if top_y - est_h >= screen.min.y + 16.0 {
                (egui::pos2(x, top_y - 8.0), Align2::LEFT_BOTTOM)
            } else {
                (egui::pos2(x, (a.max.y + 8.0).min(screen.max.y - 16.0)), Align2::LEFT_TOP)
            }
        } else {
            (
                egui::pos2(
                    (screen.center().x - w * 0.5).max(16.0),
                    (screen.max.y - 120.0).max(80.0),
                ),
                Align2::LEFT_BOTTOM,
            )
        };
        let all_modes = folk::agent::LoopMode::all();
        let mut pick_mode: Option<folk::agent::LoopMode> = None;
        let (left_key, right_key) = ctx.input_mut(|i| {
            (
                i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowLeft),
                i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowRight),
            )
        });
        if left_key || right_key {
            let idx = all_modes.iter().position(|&m| m == cur_mode).unwrap_or(0) as isize;
            let delta = if right_key { 1 } else { -1 };
            let next_idx = (idx + delta).rem_euclid(all_modes.len() as isize) as usize;
            pick_mode = Some(all_modes[next_idx]);
        }
        let area = egui::Area::new(egui::Id::unique("loop-switcher"))
            .order(egui::Order::Foreground)
            .pivot(pivot)
            .fixed_pos(pos)
            .show(ctx, |ui| {
                let mut preview_mode: Option<folk::agent::LoopMode> = None;
                let _card = Frame::new()
                    .fill(theme().raised)
                    .stroke(Stroke::new(1.0, theme().hair))
                    .corner_radius(CornerRadius::same(theme().r_card))
                    .inner_margin(Margin::same(12))
                    .shadow(egui::epaint::Shadow {
                        offset: [0, 16],
                        blur: 36,
                        spread: 0,
                        color: theme().shadow,
                    })
                    .show(ui, |ui| {
                        let inner_w = w - 24.0;
                        ui.set_width(inner_w);
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("Multi-pass")
                                    .font(fm(T_CAPTION))
                                    .color(theme().muted),
                            );
                            if let Some(ref lbl) = detected {
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.label(
                                        RichText::new(lbl)
                                            .font(mono(T_MONO_CAPTION))
                                            .color(theme().faint),
                                    );
                                });
                            }
                        });
                        ui.label(
                            RichText::new("Extra background passes from different angles")
                                .font(f(T_CAPTION))
                                .color(theme().faint),
                        );
                        ui.add_space(8.0);
                        // Borderless recessed T3 segmented track (Single | Auto | Critique | Parallel)
                        let (track_r, _) = ui.allocate_exact_size(
                            Vec2::new(inner_w, 30.0),
                            Sense::hover(),
                        );
                        paint_segmented_track(ui.painter(), track_r);
                        let pad = 2.0;
                        let n = all_modes.len() as f32;
                        let seg_w = (track_r.width() - pad * 2.0) / n;
                        for (i, &mode) in all_modes.iter().enumerate() {
                            let seg_r = egui::Rect::from_min_size(
                                egui::pos2(track_r.min.x + pad + (i as f32) * seg_w, track_r.min.y + pad),
                                Vec2::new(seg_w, track_r.height() - pad * 2.0),
                            );
                            let is_sel = mode == cur_mode;
                            let resp = ui
                                .interact(
                                    seg_r,
                                    ui.make_persistent_id(("loop-seg", i)),
                                    Sense::click(),
                                )
                                .on_hover_cursor(egui::CursorIcon::PointingHand);
                            let active = resp.hovered() || resp.has_focus();
                            if active {
                                preview_mode = Some(mode);
                            }
                            paint_segmented_pill(ui.painter(), seg_r, is_sel, active);
                            if resp.has_focus() {
                                focus_ring(ui, seg_r, theme().r_chip);
                            }
                            ui.painter().text(
                                seg_r.center(),
                                Align2::CENTER_CENTER,
                                mode.label(),
                                if is_sel { fm(T_CAPTION) } else { f(T_CAPTION) },
                                if is_sel || active { theme().ink } else { theme().muted },
                            );
                            if resp.clicked() {
                                pick_mode = Some(mode);
                            }
                        }
                        ui.add_space(8.0);
                        let shown = preview_mode.unwrap_or(cur_mode);
                        ui.label(
                            RichText::new(shown.label())
                                .font(fm(T_SMALL))
                                .color(if shown == cur_mode { theme().ink } else { theme().soft }),
                        );
                        ui.add_space(2.0);
                        ui.allocate_ui_with_layout(
                            Vec2::new(inner_w, 42.0),
                            Layout::top_down(Align::LEFT),
                            |ui| {
                                ui.set_min_height(42.0);
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(shown.description())
                                            .font(f(T_CAPTION))
                                            .color(theme().muted),
                                    )
                                    .wrap(),
                                );
                            },
                        );
                    });
            });
        if let Some(m) = pick_mode {
            self.set_active_loop_mode(m);
            if !(left_key || right_key) {
                self.loop_menu_open = false;
            }
        }
        let clicked_out = ctx.input(|i| {
            i.pointer.any_pressed()
                && i.pointer
                    .interact_pos()
                    .map(|p| {
                        !area.response.rect.contains(p)
                            && !self
                                .loop_menu_anchor
                                .map(|a| a.contains(p))
                                .unwrap_or(false)
                    })
                    .unwrap_or(false)
        });
        if clicked_out {
            self.loop_menu_open = false;
        }
    }

    pub(crate) fn model_menu_popup(&mut self, ctx: &egui::Context) {
        if !self.model_menu_open {
            return;
        }
        let screen = ctx.viewport_rect();
        let w = 360.0f32.min(screen.width() - 32.0);
        let pos = if let Some(a) = self.model_menu_anchor {
            let x = (a.max.x - w).clamp(screen.min.x + 16.0, (screen.max.x - w - 16.0).max(16.0));
            egui::pos2(x, a.max.y + 8.0)
        } else {
            egui::pos2(screen.max.x - w - 24.0, 56.0)
        };
        let mut pick_model: Option<String> = None;
        let mut pick_effort: Option<String> = None;
        let mut pick_preset: Option<PresetEntry> = None;
        let mut basalt_act: Option<&'static str> = None;
        let mut open_settings = false;
        let is_local = folk::agent::is_local_url(&self.cfg.base_url);
        let h_opt = self.server_health.clone();
        let b_loading = h_opt.as_ref().map(|h| h.loading || h.starting).unwrap_or(false);
        let b_asleep = h_opt.as_ref().map(|h| h.asleep).unwrap_or(false);
        let b_is_basalt = h_opt.as_ref().map(|h| h.is_basalt).unwrap_or(false);
        let b_loaded = h_opt.as_ref().map(|h| h.loaded).unwrap_or(false);
        let b_unloaded = b_is_basalt && !b_loaded && !b_loading && !b_asleep;
        let b_pending = self.basalt_action_pending;
        let b_has_bin = self.basalt_bin_present;
        let b_server_ok = self.server_ok;
        let probed = self.probed_models.clone();
        let presets = self.presets.clone();
        let cur_model = self.cfg.model.clone();
        let cur_base = self.cfg.base_url.clone();
        let wd_mm = self.cfg.workdir.clone();
        let (cur_effort, _) = self.effective_reasoning_effort_for(&wd_mm);
        let effort_items: Vec<(&str, &str)> = if self.probed_efforts.is_empty() {
            vec![
                ("Default", ""),
                ("Low", "low"),
                ("High", "high"),
                ("Max", "xhigh"),
            ]
        } else {
            let mut v = vec![("Default", "")];
            for (lbl, key) in [
                ("Low", "low"),
                ("High", "high"),
                ("Max", "xhigh"),
            ] {
                if self.probed_efforts.iter().any(|x| x.eq_ignore_ascii_case(key)) {
                    v.push((lbl, key));
                }
            }
            v
        };
        let popup_div = |ui: &mut egui::Ui| {
            ui.add_space(6.0);
            let (div, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
            ui.painter().rect_filled(div, CornerRadius::ZERO, theme().hair);
            ui.add_space(6.0);
        };

        let area = egui::Area::new(egui::Id::unique("model-switcher"))
            .order(egui::Order::Foreground)
            .fixed_pos(pos)
            .show(ctx, |ui| {
                let _card = Frame::new()
                    .fill(theme().raised)
                    .stroke(Stroke::new(1.0, theme().hair))
                    .corner_radius(CornerRadius::same(theme().r_card))
                    .inner_margin(Margin::same(6))
                    .shadow(egui::epaint::Shadow {
                        offset: [0, 16],
                        blur: 36,
                        spread: 0,
                        color: theme().shadow,
                    })
                    .show(ui, |ui| {
                        let inner_w = w - 12.0;
                        ui.set_width(inner_w);
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            ui.add_space(6.0);
                            ui.label(
                                RichText::new("Reasoning effort")
                                    .font(fm(T_CAPTION))
                                    .color(theme().muted),
                            );
                        });
                        ui.add_space(6.0);
                        // Borderless recessed T3 segmented track for reasoning effort
                        let (track_r, _) = ui.allocate_exact_size(
                            Vec2::new(inner_w, 30.0),
                            Sense::hover(),
                        );
                        paint_segmented_track(ui.painter(), track_r);
                        let pad = 2.0;
                        let n = effort_items.len().max(1) as f32;
                        let seg_w = (track_r.width() - pad * 2.0) / n;
                        for (i, (lbl, val)) in effort_items.iter().enumerate() {
                            let seg_r = egui::Rect::from_min_size(
                                egui::pos2(track_r.min.x + pad + (i as f32) * seg_w, track_r.min.y + pad),
                                Vec2::new(seg_w, track_r.height() - pad * 2.0),
                            );
                            let is_sel = cur_effort == *val;
                            let resp = ui
                                .interact(
                                    seg_r,
                                    ui.make_persistent_id(("mm-eff-seg", i)),
                                    Sense::click(),
                                )
                                .on_hover_cursor(egui::CursorIcon::PointingHand);
                            let active = resp.hovered() || resp.has_focus();
                            paint_segmented_pill(ui.painter(), seg_r, is_sel, active);
                            if resp.has_focus() {
                                focus_ring(ui, seg_r, theme().r_chip);
                            }
                            ui.painter().text(
                                seg_r.center(),
                                Align2::CENTER_CENTER,
                                *lbl,
                                if is_sel { fm(T_CAPTION) } else { f(T_CAPTION) },
                                if is_sel || active { theme().ink } else { theme().muted },
                            );
                            if resp.clicked() {
                                pick_effort = Some((*val).to_string());
                            }
                        }
                        if !probed.is_empty() {
                            popup_div(ui);
                            ui.horizontal(|ui| {
                                ui.add_space(8.0);
                                ui.label(
                                    RichText::new("Models on server")
                                        .font(fm(T_CAPTION))
                                        .color(theme().muted),
                                );
                            });
                            ui.add_space(4.0);
                            egui::ScrollArea::vertical()
                                .id_salt("mm-models-scroll")
                                .auto_shrink([false, true])
                                .max_height(192.0)
                                .show(ui, |ui| {
                                    for m in &probed {
                                        let is_cur = m.id == cur_model;
                                        let (r, resp) = ui.allocate_exact_size(
                                            Vec2::new(ui.available_width(), 34.0),
                                            Sense::click(),
                                        );
                                        if is_cur || resp.hovered() || resp.has_focus() {
                                            ui.painter().rect(
                                                r,
                                                CornerRadius::same(theme().r_ctrl),
                                                if is_cur { theme().sel_side } else { theme().hover_side },
                                                Stroke::NONE,
                                                egui::StrokeKind::Inside,
                                            );
                                        }
                                        if resp.has_focus() {
                                            focus_ring(ui, r, theme().r_ctrl);
                                        }
                                        ui.painter().text(
                                            egui::pos2(r.min.x + 8.0, r.center().y),
                                            Align2::LEFT_CENTER,
                                            ellipsize(ui.ctx(), &m.id, f(T_SMALL), r.width() - 34.0),
                                            f(T_SMALL),
                                            if is_cur { theme().ink } else { theme().soft },
                                        );
                                        if is_cur {
                                            stroke_icon(
                                                ui.painter(),
                                                egui::pos2(r.max.x - 16.0, r.center().y),
                                                16.0,
                                                Ico::Check,
                                                theme().link_prose,
                                            );
                                        }
                                        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                            pick_model = Some(m.id.clone());
                                        }
                                    }
                                });
                        }
                        if !presets.is_empty() {
                            popup_div(ui);
                            ui.horizontal(|ui| {
                                ui.add_space(8.0);
                                ui.label(
                                    RichText::new("Presets")
                                        .font(fm(T_CAPTION))
                                        .color(theme().muted),
                                );
                            });
                            ui.add_space(4.0);
                            egui::ScrollArea::vertical()
                                .id_salt("mm-presets-scroll")
                                .auto_shrink([false, true])
                                .max_height(160.0)
                                .show(ui, |ui| {
                                    for p in &presets {
                                        let is_cur = p.base_url == cur_base && p.model == cur_model;
                                        let (r, resp) = ui.allocate_exact_size(
                                            Vec2::new(ui.available_width(), 34.0),
                                            Sense::click(),
                                        );
                                        if is_cur || resp.hovered() || resp.has_focus() {
                                            ui.painter().rect(
                                                r,
                                                CornerRadius::same(theme().r_ctrl),
                                                if is_cur { theme().sel_side } else { theme().hover_side },
                                                Stroke::NONE,
                                                egui::StrokeKind::Inside,
                                            );
                                        }
                                        if resp.has_focus() {
                                            focus_ring(ui, r, theme().r_ctrl);
                                        }
                                        ui.painter().text(
                                            egui::pos2(r.min.x + 8.0, r.center().y),
                                            Align2::LEFT_CENTER,
                                            ellipsize(ui.ctx(), &p.label, f(T_SMALL), r.width() - 34.0),
                                            f(T_SMALL),
                                            if is_cur { theme().ink } else { theme().soft },
                                        );
                                        if is_cur {
                                            stroke_icon(
                                                ui.painter(),
                                                egui::pos2(r.max.x - 16.0, r.center().y),
                                                16.0,
                                                Ico::Check,
                                                theme().link_prose,
                                            );
                                        }
                                        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                            pick_preset = Some(p.clone());
                                        }
                                    }
                                });
                        }
                        if is_local && (b_has_bin || b_is_basalt) {
                            popup_div(ui);
                            ui.horizontal(|ui| {
                                ui.add_space(8.0);
                                let status_lbl = if b_loading {
                                    match h_opt.as_ref().and_then(|h| h.percent) {
                                        Some(p) => format!("Basalt · Loading {p}%…"),
                                        None => "Basalt · Starting…".to_string(),
                                    }
                                } else if b_asleep {
                                    "Basalt · Asleep".to_string()
                                } else if b_unloaded {
                                    "Basalt · Unloaded".to_string()
                                } else if b_server_ok {
                                    "Basalt · Running".to_string()
                                } else {
                                    "Basalt · Stopped".to_string()
                                };
                                ui.label(
                                    RichText::new(status_lbl)
                                        .font(fm(T_CAPTION))
                                        .color(theme().muted),
                                );
                            });
                            ui.add_space(6.0);
                            ui.horizontal(|ui| {
                                ui.add_space(8.0);
                                ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
                                ui.add_enabled_ui(!b_pending, |ui| {
                                    if !b_server_ok && !b_loading && b_has_bin {
                                        if Self::s_button(ui, "mm-b-start", "Start Basalt", None, true) {
                                            basalt_act = Some("start");
                                        }
                                    } else if b_asleep {
                                        if Self::s_button(ui, "mm-b-wake", "Wake", None, true) {
                                            basalt_act = Some("wake");
                                        }
                                        if Self::s_button(ui, "mm-b-stop", "Stop", None, false) {
                                            basalt_act = Some("stop");
                                        }
                                    } else if b_unloaded {
                                        if Self::s_button(ui, "mm-b-load", "Load model", None, true) {
                                            basalt_act = Some("load");
                                        }
                                        if Self::s_button(ui, "mm-b-stop", "Stop", None, false) {
                                            basalt_act = Some("stop");
                                        }
                                    } else if b_server_ok && b_is_basalt {
                                        if Self::s_button(ui, "mm-b-sleep", "Sleep", None, false) {
                                            basalt_act = Some("sleep");
                                        }
                                        if Self::s_button(ui, "mm-b-unload", "Unload", None, false) {
                                            basalt_act = Some("unload");
                                        }
                                        if Self::s_button(ui, "mm-b-stop", "Stop", None, false) {
                                            basalt_act = Some("stop");
                                        }
                                    } else if b_loading {
                                        if Self::s_button(ui, "mm-b-stop", "Stop", None, false) {
                                            basalt_act = Some("stop");
                                        }
                                    }
                                });
                            });
                        }
                        popup_div(ui);
                        let (r, resp) = ui.allocate_exact_size(
                            Vec2::new(ui.available_width(), 34.0),
                            Sense::click(),
                        );
                        if resp.hovered() || resp.has_focus() {
                            ui.painter().rect(
                                r,
                                CornerRadius::same(theme().r_ctrl),
                                theme().hover_side,
                                Stroke::NONE,
                                egui::StrokeKind::Inside,
                            );
                        }
                        if resp.has_focus() {
                            focus_ring(ui, r, theme().r_ctrl);
                        }
                        stroke_icon(
                            ui.painter(),
                            egui::pos2(r.min.x + 16.0, r.center().y),
                            17.0,
                            Ico::Gear,
                            theme().muted,
                        );
                        ui.painter().text(
                            egui::pos2(r.min.x + 34.0, r.center().y),
                            Align2::LEFT_CENTER,
                            "Model settings…",
                            f(T_SMALL),
                            if resp.hovered() || resp.has_focus() { theme().ink } else { theme().soft },
                        );
                        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                            open_settings = true;
                        }
                    });
            });
        if let Some(e) = pick_effort {
            self.set_active_reasoning_effort(e);
            self.model_menu_open = false;
        } else if let Some(m) = pick_model {
            self.cfg.model = m.clone();
            self.model_field = m.clone();
            self.server_model = m;
            self.save_settings_live();
            self.model_menu_open = false;
        } else if let Some(p) = pick_preset {
            self.apply_preset_entry(&p);
            self.model_menu_open = false;
        } else if let Some(act) = basalt_act {
            self.trigger_basalt_action(act);
            self.model_menu_open = false;
        } else if open_settings {
            self.model_menu_open = false;
            self.open_settings();
            self.settings_tab = 0;
        }
        let card_rect = area.response.rect;
        if ctx.input(|i| i.pointer.any_pressed()) {
            if let Some(p) = ctx.input(|i| i.pointer.interact_pos()) {
                let on_anchor = self
                    .model_menu_anchor
                    .map(|a| a.contains(p))
                    .unwrap_or(false);
                if !card_rect.contains(p) && !on_anchor {
                    self.model_menu_open = false;
                }
            }
        }
    }

    pub(crate) fn dock(&mut self, ui: &mut egui::Ui) {
        if self.lines.is_empty() && !self.active_is_running() {
            return;
        }
        let lane_w = self.chat_max_w;
        egui::Panel::bottom("dock")
            .show_separator_line(false)
            .frame(Frame::new().fill(theme().bg).inner_margin(Margin {
                left: 32,
                right: 32,
                top: 0,
                bottom: if self.density_compact { 12 } else { 18 },
            }))
            .show(ui, |ui| {
                centered_lane(ui, lane_w, |ui, col, _| {
                    self.interactive_banners(ui, col);
                    self.stash_strip(ui);
                    self.queued_chips(ui);
                    self.composer_card(ui);
                });
            });
    }

    fn stash_strip(&mut self, ui: &mut egui::Ui) {
        if self.stashed_prompts.is_empty() && !self.stash_popup_open {
            return;
        }
        let n = self.stashed_prompts.len();
        let mut restore_idx: Option<usize> = None;
        let mut delete_idx: Option<usize> = None;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
            let label = if n == 1 {
                "1 stashed".to_string()
            } else {
                format!("{n} stashed")
            };
            let tw = Self::text_w(ui, &label, f(T_MICRO));
            let (br, bresp) = ui.allocate_exact_size(Vec2::new(tw + 32.0, 28.0), Sense::click());
            if self.stash_popup_open || bresp.hovered() || bresp.has_focus() {
                ui.painter().rect(
                    br,
                    CornerRadius::same(theme().r_ctrl),
                    if self.stash_popup_open { theme().sel_side } else { theme().hover_side },
                    Stroke::NONE,
                    egui::StrokeKind::Inside,
                );
            }
            if bresp.has_focus() {
                focus_ring(ui, br, theme().r_ctrl);
            }
            stroke_icon(
                ui.painter(),
                egui::pos2(br.min.x + 12.0, br.center().y),
                15.0,
                Ico::Bookmark,
                if self.stash_popup_open { theme().ink } else { theme().muted },
            );
            ui.painter().text(
                egui::pos2(br.min.x + 24.0, br.center().y),
                Align2::LEFT_CENTER,
                &label,
                f(T_MICRO),
                if self.stash_popup_open || bresp.hovered() || bresp.has_focus() { theme().ink } else { theme().muted },
            );
            if bresp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                let next_open = !self.stash_popup_open;
                self.close_all_popups();
                self.stash_popup_open = next_open;
            }
        });
        if self.stash_popup_open {
            ui.add_space(6.0);
            let card = Frame::new()
                .fill(theme().raised)
                .stroke(Stroke::new(1.0, theme().hair))
                .corner_radius(CornerRadius::same(theme().r_card))
                .inner_margin(Margin::same(6))
                .shadow(egui::epaint::Shadow {
                    offset: [0, 12],
                    blur: 28,
                    spread: 0,
                    color: theme().shadow,
                })
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    if self.stashed_prompts.is_empty() {
                        ui.label(RichText::new("No stashed drafts.").font(f(T_MICRO)).color(theme().muted));
                    } else {
                        egui::ScrollArea::vertical()
                            .id_salt("stash-scroll")
                            .auto_shrink([false, true])
                            .max_height(224.0)
                            .show(ui, |ui| {
                                for (idx, txt) in self.stashed_prompts.iter().enumerate() {
                                    let (r, _) = ui.allocate_exact_size(
                                        Vec2::new(ui.available_width(), 32.0),
                                        Sense::hover(),
                                    );
                                    let pick_zone = egui::Rect::from_min_max(
                                        r.min,
                                        egui::pos2(r.max.x - 28.0, r.max.y),
                                    );
                                    let presp = ui
                                        .interact(
                                            pick_zone,
                                            ui.make_persistent_id(("stash-pick", idx)),
                                            Sense::click(),
                                        )
                                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                                    if presp.hovered() || presp.has_focus() {
                                        ui.painter().rect(
                                            r,
                                            CornerRadius::same(theme().r_ctrl),
                                            theme().hover_side,
                                            Stroke::NONE,
                                            egui::StrokeKind::Inside,
                                        );
                                    }
                                    if presp.has_focus() {
                                        focus_ring(ui, r, theme().r_ctrl);
                                    }
                                    ui.painter().text(
                                        egui::pos2(r.min.x + 8.0, r.center().y),
                                        Align2::LEFT_CENTER,
                                        ellipsize(ui.ctx(), &collapse_ws(txt), f(T_SMALL), (r.width() - 44.0).max(40.0)),
                                        f(T_SMALL),
                                        if presp.hovered() || presp.has_focus() { theme().ink } else { theme().soft },
                                    );
                                    if presp.clicked() {
                                        restore_idx = Some(idx);
                                    }
                                    let del_zone = egui::Rect::from_center_size(
                                        egui::pos2(r.max.x - 14.0, r.center().y),
                                        Vec2::splat(24.0),
                                    );
                                    let dresp = ui
                                        .interact(
                                            del_zone,
                                            ui.make_persistent_id(("stash-del", idx)),
                                            Sense::click(),
                                        )
                                        .on_hover_text("Delete stashed draft")
                                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                                    if dresp.hovered() || dresp.has_focus() {
                                        ui.painter().rect(
                                            del_zone,
                                            CornerRadius::same(theme().r_chip),
                                            theme().hover_strong,
                                            Stroke::NONE,
                                            egui::StrokeKind::Inside,
                                        );
                                    }
                                    if dresp.has_focus() {
                                        focus_ring(ui, del_zone, theme().r_chip);
                                    }
                                    stroke_icon(
                                        ui.painter(),
                                        del_zone.center(),
                                        14.0,
                                        Ico::X,
                                        if dresp.hovered() || dresp.has_focus() { theme().red } else { theme().muted },
                                    );
                                    if dresp.clicked() {
                                        delete_idx = Some(idx);
                                    }
                                }
                            });
                    }
                });
            let _ = card;
        }
        ui.add_space(6.0);
        if let Some(i) = restore_idx {
            if i < self.stashed_prompts.len() {
                let text = self.stashed_prompts.remove(i);
                self.input = text;
                self.sync_active_draft_text();
                self.stash_popup_open = false;
                self.want_focus = true;
                self.save_settings_live();
            }
        } else if let Some(i) = delete_idx {
            if i < self.stashed_prompts.len() {
                self.stashed_prompts.remove(i);
                if self.stashed_prompts.is_empty() {
                    self.stash_popup_open = false;
                }
                self.save_settings_live();
            }
        }
    }

    fn interactive_banners(&mut self, ui: &mut egui::Ui, col_w: f32) {
        // 1. Oracle approval card (real run hook or visual audit demo state)
        let active_sd = self.cfg.session_dir.clone();
        let oracle_req = active_sd
            .as_ref()
            .and_then(|sd| {
                self.runs
                    .get(sd)
                    .and_then(|r| r.pending_oracle.as_ref().map(|(req, _)| req.clone()))
            })
            .or_else(|| self.demo_oracle_confirm.clone());
        if let Some(req) = oracle_req {
            let mut approve = false;
            let mut deny = false;
            let _out = Frame::new()
                .fill(theme().raised)
                .stroke(Stroke::new(1.0, theme().hair))
                .corner_radius(CornerRadius::same(theme().r_card))
                .inner_margin(Margin::same(14))
                .show(ui, |ui| {
                    let inner_w = (col_w - 30.0).max(160.0);
                    ui.set_width(inner_w);
                    let meta_txt = format!("{} · {}", req.kind, req.model_label);
                    let stack_meta =
                        18.0 + 8.0 + Self::text_w(ui, "Oracle approval", fm(T_SMALL)) + 16.0 + Self::text_w(ui, &meta_txt, f(T_MICRO))
                            > inner_w;
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
                        let (ir, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
                        stroke_icon(ui.painter(), ir.center(), 17.0, Ico::Shield, theme().warn);
                        ui.label(
                            RichText::new("Oracle approval")
                                .font(fm(T_SMALL))
                                .color(theme().ink),
                        );
                        if !stack_meta {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.label(
                                    RichText::new(&meta_txt)
                                        .font(f(T_MICRO))
                                        .color(theme().muted),
                                );
                            });
                        }
                    });
                    if stack_meta {
                        ui.add_space(3.0);
                        ui.add(
                            egui::Label::new(
                                RichText::new(&meta_txt)
                                    .font(f(T_MICRO))
                                    .color(theme().muted),
                            )
                            .wrap(),
                        );
                    }
                    ui.add_space(10.0);
                    Frame::new()
                        .fill(theme().bg)
                        .corner_radius(CornerRadius::same(theme().r_ctrl))
                        .inner_margin(Margin::symmetric(12, 9))
                        .show(ui, |ui| {
                            ui.set_width((col_w - 54.0).max(140.0));
                            ui.add(
                                egui::Label::new(
                                    RichText::new(truncate(&req.question, 360))
                                        .font(f(T_SMALL))
                                        .color(theme().soft),
                                )
                                .wrap(),
                            );
                        });
                    if !req.files.is_empty() || req.include_diff {
                        ui.add_space(7.0);
                        let mut ctx_parts: Vec<&str> = Vec::new();
                        if req.include_diff {
                            ctx_parts.push("git diff");
                        }
                        for file in &req.files {
                            ctx_parts.push(file.as_str());
                        }
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
                            let (fr, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                            stroke_icon(ui.painter(), fr.center(), 15.0, Ico::FileText, theme().faint);
                            ui.add(
                                egui::Label::new(
                                    RichText::new(ctx_parts.join("  ·  "))
                                        .font(mono(T_MONO_CAPTION))
                                        .color(theme().muted),
                                )
                                .wrap(),
                            );
                        });
                    }
                    ui.add_space(10.0);
                    ui.allocate_ui_with_layout(
                        Vec2::new(inner_w, 34.0),
                        Layout::right_to_left(Align::Center),
                        |ui| {
                            ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
                            if Self::s_button(ui, "oracle-approve", "Approve", None, true) {
                                approve = true;
                            }
                            if Self::s_button(ui, "oracle-deny", "Decline", None, false) {
                                deny = true;
                            }
                        },
                    );
                });
            ui.add_space(8.0);
            if approve || deny {
                if let Some(sd) = active_sd.as_ref() {
                    if let Some(run) = self.runs.get_mut(sd) {
                        if let Some((_, tx)) = run.pending_oracle.take() {
                            let _ = tx.send(approve);
                        }
                    }
                }
                self.demo_oracle_confirm = None;
            }
        }

        // 1b. Destructive bash approval card (real run hook or visual audit demo state)
        let bash_req = active_sd
            .as_ref()
            .and_then(|sd| {
                self.runs
                    .get(sd)
                    .and_then(|r| r.pending_bash.as_ref().map(|(req, _)| req.clone()))
            })
            .or_else(|| self.demo_bash_confirm.clone());
        if let Some(req) = bash_req {
            let mut approve = false;
            let mut deny = false;
            let _out = Frame::new()
                .fill(theme().raised)
                .stroke(Stroke::new(1.0, theme().hair))
                .corner_radius(CornerRadius::same(theme().r_card))
                .inner_margin(Margin::same(14))
                .show(ui, |ui| {
                    let inner_w = (col_w - 30.0).max(160.0);
                    ui.set_width(inner_w);
                    let stack_reason =
                        18.0 + 8.0 + Self::text_w(ui, "Confirm command", fm(T_SMALL)) + 16.0 + Self::text_w(ui, &req.reason, f(T_MICRO))
                            > inner_w;
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
                        let (ir, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
                        stroke_icon(ui.painter(), ir.center(), 17.0, Ico::Shield, theme().red);
                        ui.label(
                            RichText::new("Confirm command")
                                .font(fm(T_SMALL))
                                .color(theme().ink),
                        );
                        if !stack_reason {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.label(
                                    RichText::new(&req.reason)
                                        .font(f(T_MICRO))
                                        .color(theme().muted),
                                );
                            });
                        }
                    });
                    if stack_reason {
                        ui.add_space(3.0);
                        ui.add(
                            egui::Label::new(
                                RichText::new(&req.reason)
                                    .font(f(T_MICRO))
                                    .color(theme().muted),
                            )
                            .wrap(),
                        );
                    }
                    ui.add_space(10.0);
                    Frame::new()
                        .fill(theme().bg)
                        .corner_radius(CornerRadius::same(theme().r_ctrl))
                        .inner_margin(Margin::symmetric(12, 9))
                        .show(ui, |ui| {
                            ui.set_width((col_w - 54.0).max(140.0));
                            ui.add(
                                egui::Label::new(
                                    RichText::new(truncate(&req.command, 400))
                                        .font(mono(T_MONO_MICRO))
                                        .color(theme().soft),
                                )
                                .wrap(),
                            );
                        });
                    ui.add_space(10.0);
                    ui.allocate_ui_with_layout(
                        Vec2::new(inner_w, 34.0),
                        Layout::right_to_left(Align::Center),
                        |ui| {
                            ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
                            if Self::s_button_destructive(ui, "bash-run", "Run command") {
                                approve = true;
                            }
                            if Self::s_button(ui, "bash-deny", "Decline", None, false) {
                                deny = true;
                            }
                        },
                    );
                });
            ui.add_space(8.0);
            if approve || deny {
                if let Some(sd) = active_sd.as_ref() {
                    if let Some(run) = self.runs.get_mut(sd) {
                        if let Some((_, tx)) = run.pending_bash.take() {
                            let _ = tx.send(approve);
                        }
                    }
                }
                self.demo_bash_confirm = None;
            }
        }

        // 2. Interactive ask_user banner (real run hook or visual audit demo state)
        let mut submit_q: Option<Result<String, String>> = None;
        let is_real_q = active_sd
            .as_ref()
            .and_then(|sd| self.runs.get(sd))
            .map(|r| r.pending_question.is_some())
            .unwrap_or(false);
        let q_view = if is_real_q {
            active_sd.as_ref().and_then(|sd| {
                self.runs
                    .get_mut(sd)
                    .and_then(|r| r.pending_question.as_mut().map(|(req, _, sel, other)| (req.clone(), sel, other)))
            })
        } else {
            self.demo_question.as_mut().map(|(req, sel, other)| (req.clone(), sel, other))
        };
        if let Some((req, sel, other)) = q_view {
            if sel.len() != req.options.len() {
                sel.resize(req.options.len(), false);
            }
            let _out = Frame::new()
                .fill(theme().raised)
                .stroke(Stroke::new(1.0, theme().hair))
                .corner_radius(CornerRadius::same(theme().r_card))
                .inner_margin(Margin::same(14))
                .show(ui, |ui| {
                    let inner_w = (col_w - 30.0).max(160.0);
                    ui.set_width(inner_w);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&req.header).font(fm(T_MICRO)).color(theme().muted));
                        if req.multi_select {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.label(RichText::new("Select one or more").font(f(T_CAPTION)).color(theme().muted));
                            });
                        }
                    });
                    ui.add_space(4.0);
                    ui.add(
                        egui::Label::new(RichText::new(&req.question).font(fm(T_SMALL)).color(theme().ink))
                            .wrap(),
                    );
                    ui.add_space(8.0);
                    let digit_keys = [
                        egui::Key::Num1,
                        egui::Key::Num2,
                        egui::Key::Num3,
                        egui::Key::Num4,
                        egui::Key::Num5,
                        egui::Key::Num6,
                        egui::Key::Num7,
                        egui::Key::Num8,
                        egui::Key::Num9,
                    ];
                    let text_focused = ui.ctx().text_edit_focused();
                    for (idx, opt) in req.options.iter().enumerate() {
                        let chosen = sel[idx];
                        let row_h = if opt.description.is_empty() { 34.0 } else { 54.0 };
                        let (r, resp) = ui.allocate_exact_size(
                            Vec2::new(ui.available_width(), row_h),
                            Sense::click(),
                        );
                        if resp.hovered() || resp.has_focus() {
                            ui.painter().rect(
                                r,
                                CornerRadius::same(theme().r_ctrl),
                                theme().hover_side,
                                Stroke::NONE,
                                egui::StrokeKind::Inside,
                            );
                        }
                        if resp.has_focus() {
                            focus_ring(ui, r, theme().r_ctrl);
                        }
                        // T3 OptionRadio / CheckboxMark on the left
                        let ind_center = egui::pos2(r.min.x + 14.0, r.center().y);
                        if req.multi_select {
                            paint_checkbox(ui.painter(), ind_center, chosen, resp.hovered());
                        } else if chosen {
                            ui.painter().circle_filled(ind_center, 7.5, theme().link);
                            ui.painter().circle_filled(ind_center, 2.7, theme().primary_fg);
                        } else {
                            ui.painter()
                                .circle_stroke(ind_center, 7.5, Stroke::new(1.2, theme().faint));
                        }
                        let tx = r.min.x + 34.0;
                        let text_max = (r.width() - 72.0).max(40.0);
                        if opt.description.is_empty() {
                            ui.painter().text(
                                egui::pos2(tx, r.center().y),
                                Align2::LEFT_CENTER,
                                ellipsize(ui.ctx(), &opt.label, fm(T_SMALL), text_max),
                                fm(T_SMALL),
                                if chosen { theme().ink } else { theme().soft },
                            );
                        } else {
                            ui.painter().text(
                                egui::pos2(tx, r.min.y + 17.0),
                                Align2::LEFT_CENTER,
                                ellipsize(ui.ctx(), &opt.label, fm(T_SMALL), text_max),
                                fm(T_SMALL),
                                if chosen { theme().ink } else { theme().soft },
                            );
                            ui.painter().text(
                                egui::pos2(tx, r.min.y + 38.0),
                                Align2::LEFT_CENTER,
                                ellipsize(ui.ctx(), &opt.description, f(T_MICRO), text_max),
                                f(T_MICRO),
                                theme().muted,
                            );
                        }
                        // T3 subtle <Kbd> shortcut badge on the right
                        if idx < digit_keys.len() {
                            let kbd = egui::Rect::from_center_size(
                                egui::pos2(r.max.x - 16.0, r.center().y),
                                Vec2::splat(20.0),
                            );
                            ui.painter().rect_filled(
                                kbd,
                                CornerRadius::same(theme().r_chip),
                                theme().chip_subtle,
                            );
                            ui.painter().text(
                                kbd.center(),
                                Align2::CENTER_CENTER,
                                format!("{}", idx + 1),
                                mono(T_MONO_CAPTION),
                                theme().muted,
                            );
                        }
                        let key_hit = !text_focused
                            && idx < digit_keys.len()
                            && ui.input(|i| i.key_pressed(digit_keys[idx]));
                        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() || key_hit {
                            if req.multi_select {
                                sel[idx] = !sel[idx];
                            } else {
                                for s in sel.iter_mut() {
                                    *s = false;
                                }
                                sel[idx] = true;
                            }
                        }
                        ui.add_space(2.0);
                    }
                    ui.add_space(6.0);
                    let oid = ui.make_persistent_id("ask-other-input");
                    let ofoc = ui.memory(|m| m.has_focus(oid));
                    let oresp = ui.add(
                        egui::TextEdit::singleline(other)
                            .id(oid)
                            .hint_text(
                                RichText::new("Other answer (optional)…")
                                    .font(f(T_SMALL))
                                    .color(theme().faint),
                            )
                            .desired_width(ui.available_width().max(80.0))
                            .font(f(T_SMALL))
                            .text_color(theme().ink)
                            .align(Align2::LEFT_CENTER)
                            .frame(
                                Frame::new()
                                    .fill(if ofoc { theme().hover_bg } else { theme().bg })
                                    .corner_radius(CornerRadius::same(theme().r_ctrl))
                                    .inner_margin(Margin::symmetric(10, 7)),
                            ),
                    );
                    ui.add_space(10.0);
                    let mut picked: Vec<String> = req
                        .options
                        .iter()
                        .enumerate()
                        .filter(|(i, _)| sel[*i])
                        .map(|(_, o)| o.label.clone())
                        .collect();
                    if !other.trim().is_empty() {
                        picked.push(other.trim().to_string());
                    }
                    let can_send = !picked.is_empty();
                    if can_send
                        && (oresp.has_focus() || oresp.lost_focus())
                        && ui.input(|i| i.key_pressed(egui::Key::Enter))
                    {
                        submit_q = Some(Ok(picked.join(", ")));
                    }
                    ui.allocate_ui_with_layout(
                        Vec2::new(inner_w, 34.0),
                        Layout::right_to_left(Align::Center),
                        |ui| {
                            ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
                            ui.add_enabled_ui(can_send, |ui| {
                                if Self::s_button(ui, "ask-submit", "Submit", None, true) && can_send {
                                    submit_q = Some(Ok(picked.join(", ")));
                                }
                            });
                            if Self::s_button(ui, "ask-skip", "Skip", None, false) {
                                submit_q = Some(Err("User skipped the question.".to_string()));
                            }
                        },
                    );
                });
            ui.add_space(8.0);
        }
        if let Some(res) = submit_q {
            if is_real_q {
                if let Some(sd) = active_sd.as_ref() {
                    if let Some(run) = self.runs.get_mut(sd) {
                        if let Some((_, tx, _, _)) = run.pending_question.take() {
                            let _ = tx.send(res);
                        }
                    }
                }
            } else {
                self.demo_question = None;
            }
        }
    }

    fn queued_chips(&mut self, ui: &mut egui::Ui) {
        let Some(sd) = self.cfg.session_dir.clone() else {
            return;
        };
        let queued: Vec<(String, Vec<folk::agent::Attachment>)> = self
            .runs
            .get(&sd)
            .map(|r| r.queued.clone())
            .unwrap_or_default();
        if queued.is_empty() {
            return;
        }
        let mut remove_idx: Option<usize> = None;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
            for (idx, (item, atts)) in queued.iter().enumerate() {
                Frame::new()
                    .fill(theme().raised)
                    .corner_radius(CornerRadius::same(theme().r_ctrl))
                    .inner_margin(Margin::symmetric(10, 5))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
                            ui.label(RichText::new("Queued").font(fm(T_CAPTION)).color(theme().muted));
                            let disp = if item.trim().is_empty() && !atts.is_empty() {
                                format!("{} attachment{}", atts.len(), if atts.len() == 1 { "" } else { "s" })
                            } else if !atts.is_empty() {
                                format!("{} (+{})", truncate(&collapse_ws(item), 38), atts.len())
                            } else {
                                truncate(&collapse_ws(item), 48)
                            };
                            ui.label(
                                RichText::new(disp)
                                    .font(f(T_MICRO))
                                    .color(theme().soft),
                            );
                            let (xr, xresp) =
                                ui.allocate_exact_size(Vec2::splat(16.0), Sense::click());
                            if xresp.has_focus() {
                                focus_ring(ui, xr, theme().r_chip);
                            }
                            stroke_icon(
                                ui.painter(),
                                xr.center(),
                                14.0,
                                Ico::X,
                                if xresp.hovered() || xresp.has_focus() { theme().red } else { theme().muted },
                            );
                            if xresp
                                .on_hover_text("Remove queued message")
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .clicked()
                            {
                                remove_idx = Some(idx);
                            }
                        });
                    });
            }
        });
        ui.add_space(6.0);
        if let Some(i) = remove_idx {
            if let Some(run) = self.runs.get_mut(&sd) {
                if i < run.queued.len() {
                    run.queued.remove(i);
                }
            }
        }
    }

    pub(crate) fn composer_card(&mut self, ui: &mut egui::Ui) {
        let is_running = self.active_is_running();
        let has_text = !self.input.trim().is_empty();
        let has_payload = has_text || !self.pending_attachments.is_empty();

        // Slash-command / @file mention popups (dismissible via Esc without clearing input)
        let popup_dismissed =
            self.composer_popup_dismissed_for.as_deref() == Some(self.input.as_str());
        let custom_cmds = if !popup_dismissed
            && self.input.starts_with('/')
            && !self.input.contains('\n')
            && !self.input.contains(' ')
        {
            self.cached_custom_commands()
        } else {
            Vec::new()
        };
        let slash_matches: Vec<(String, String)> = if !popup_dismissed
            && self.input.starts_with('/')
            && !self.input.contains('\n')
            && !self.input.contains(' ')
        {
            let q = self.input.to_lowercase();
            let mut list: Vec<(String, String)> = SLASH_COMMANDS
                .iter()
                .filter(|(cmd, _)| cmd.starts_with(&q))
                .map(|(cmd, desc)| (cmd.to_string(), desc.to_string()))
                .collect();
            for cc in custom_cmds {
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
        } else {
            Vec::new()
        };
        let mention_matches: Vec<String> = if !popup_dismissed && slash_matches.is_empty() {
            if let Some(prefix) = active_mention_prefix(&self.input) {
                let p = prefix.to_lowercase();
                self.ensure_file_index();
                self.file_index
                    .iter()
                    .filter(|rel| p.is_empty() || rel.to_lowercase().contains(&p))
                    .take(8)
                    .cloned()
                    .collect()
            } else {
                Vec::new()
            }
        } else {
            Vec::new()
        };

        let composer_id = ui.make_persistent_id("composer-input");
        let was_focused = ui.memory(|m| m.has_focus(composer_id));
        let mut picked_slash: Option<String> = None;
        let mut slash_via_enter = false;
        let mut slash_nav_moved = false;
        let mut picked_mention: Option<String> = None;
        let mut mention_nav_moved = false;
        let mut popup_consumed_enter = false;
        let mut enter_submit = false;
        let mut queue_submit = false;
        fn consume_exact_key(
            i: &mut egui::InputState,
            modifiers: egui::Modifiers,
            logical_key: egui::Key,
        ) -> bool {
            let mut hit = false;
            i.events.retain(|e| {
                if let egui::Event::Key {
                    key,
                    pressed: true,
                    modifiers: m,
                    ..
                } = e
                {
                    if *key == logical_key && m.matches_exact(modifiers) {
                        hit = true;
                        return false;
                    }
                }
                true
            });
            hit
        }
        if was_focused {
            if !slash_matches.is_empty() {
                let sel = self.slash_sel.min(slash_matches.len() - 1);
                ui.ctx().input_mut(|i| {
                    if i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp) {
                        self.slash_sel = if sel == 0 {
                            slash_matches.len() - 1
                        } else {
                            sel - 1
                        };
                        slash_nav_moved = true;
                    }
                    if i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown) {
                        self.slash_sel = (sel + 1) % slash_matches.len();
                        slash_nav_moved = true;
                    }
                    let sel = self.slash_sel.min(slash_matches.len() - 1);
                    if i.consume_key(egui::Modifiers::NONE, egui::Key::Tab) {
                        picked_slash = Some(slash_matches[sel].0.clone());
                        popup_consumed_enter = true;
                    } else if consume_exact_key(i, egui::Modifiers::NONE, egui::Key::Enter) {
                        picked_slash = Some(slash_matches[sel].0.clone());
                        slash_via_enter = true;
                        popup_consumed_enter = true;
                    }
                });
            } else if !mention_matches.is_empty() {
                let sel = self.mention_sel.min(mention_matches.len() - 1);
                ui.ctx().input_mut(|i| {
                    if i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp) {
                        self.mention_sel = if sel == 0 {
                            mention_matches.len() - 1
                        } else {
                            sel - 1
                        };
                        mention_nav_moved = true;
                    }
                    if i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown) {
                        self.mention_sel = (sel + 1) % mention_matches.len();
                        mention_nav_moved = true;
                    }
                    let sel = self.mention_sel.min(mention_matches.len() - 1);
                    if i.consume_key(egui::Modifiers::NONE, egui::Key::Tab)
                        || consume_exact_key(i, egui::Modifiers::NONE, egui::Key::Enter)
                    {
                        picked_mention = Some(mention_matches[sel].clone());
                        popup_consumed_enter = true;
                    }
                });
            } else if has_payload {
                ui.ctx().input_mut(|i| {
                    if is_running && consume_exact_key(i, egui::Modifiers::COMMAND, egui::Key::Enter)
                    {
                        queue_submit = true;
                    } else if consume_exact_key(i, egui::Modifiers::NONE, egui::Key::Enter) {
                        enter_submit = true;
                    }
                });
            }
        }

        let mut composer_focused = false;
        let mut send_clicked = false;
        let mut stop_clicked = false;
        let mut remove_attach_idx: Option<usize> = None;
        let mut open_attach = false;
        let mut toggle_loop_menu = false;
        let mut loop_anchor: Option<egui::Rect> = None;
        let is_hovering_drop = ui.ctx().input(|i| !i.raw.hovered_files.is_empty());
        let out = Frame::new()
            .fill(theme().raised)
            .corner_radius(CornerRadius::same(theme().r_modal))
            .inner_margin(Margin {
                left: 16,
                right: 12,
                top: 12,
                bottom: 10,
            })
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                // Conditional attachment strip (0px when empty)
                if !self.pending_attachments.is_empty() {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(6.0, 4.0);
                        for (idx, att) in self.pending_attachments.iter().enumerate() {
                            let shown_name =
                                ellipsize(ui.ctx(), &att.name, mono(T_MONO_CAPTION), 200.0);
                            Frame::new()
                                .fill(theme().bg)
                                .corner_radius(CornerRadius::same(theme().r_chip))
                                .inner_margin(Margin::symmetric(8, 4))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing = Vec2::new(5.0, 0.0);
                                        ui.label(
                                            RichText::new(att.badge_kind())
                                                .font(mono(T_MONO_CAPTION))
                                                .color(if att.is_image() {
                                                    theme().link_prose
                                                } else {
                                                    theme().badge_accent
                                                }),
                                        );
                                        ui.label(
                                            RichText::new(shown_name)
                                                .font(mono(T_MONO_CAPTION))
                                                .color(theme().soft),
                                        )
                                        .on_hover_text(att.name.as_str());
                                        ui.label(
                                            RichText::new(att.meta_label())
                                                .font(mono(T_MONO_CAPTION))
                                                .color(theme().muted),
                                        );
                                        let (xr, xresp) = ui.allocate_exact_size(
                                            Vec2::splat(20.0),
                                            Sense::click(),
                                        );
                                        let xresp = xresp
                                            .on_hover_text("Remove attachment")
                                            .on_hover_cursor(egui::CursorIcon::PointingHand);
                                        if xresp.hovered() || xresp.has_focus() {
                                            ui.painter().rect(
                                                xr,
                                                CornerRadius::same(theme().r_chip),
                                                theme().hover_side,
                                                Stroke::NONE,
                                                egui::StrokeKind::Inside,
                                            );
                                        }
                                        if xresp.has_focus() {
                                            focus_ring(ui, xr, theme().r_chip);
                                        }
                                        stroke_icon(
                                            ui.painter(),
                                            xr.center(),
                                            14.0,
                                            Ico::X,
                                            if xresp.hovered() || xresp.has_focus() {
                                                theme().red
                                            } else {
                                                theme().muted
                                            },
                                        );
                                        if xresp.clicked() {
                                            remove_attach_idx = Some(idx);
                                        }
                                    });
                                });
                        }
                    });
                    ui.add_space(6.0);
                }

                let avail = ui.available_width();
                let te_w = avail.max(80.0);
                let hint_str = if is_hovering_drop {
                    "Drop files to attach"
                } else if is_running {
                    "Steer now (Enter) · Ctrl+Enter to queue"
                } else {
                    "Ask anything"
                };
                let hint = RichText::new(hint_str)
                    .font(f(T_PROSE))
                    .color(if is_hovering_drop { theme().link } else { theme().faint });
                let sample = if self.input.is_empty() {
                    "M".to_string()
                } else if self.input.ends_with('\n') {
                    format!("{} ", self.input)
                } else {
                    self.input.clone()
                };
                let galley_h = ui.ctx().fonts_mut(|fv| {
                    fv.layout(sample, f(T_PROSE), theme().ink, (te_w - 8.0).max(40.0))
                        .size()
                        .y
                });
                let want_h = (galley_h + 10.0).clamp(32.0, 200.0);
                let resp = ui
                    .allocate_ui_with_layout(
                        Vec2::new(te_w, want_h),
                        Layout::top_down(Align::LEFT),
                        |ui| {
                            egui::ScrollArea::vertical()
                                .id_salt("composer-scroll")
                                .min_scrolled_height(want_h)
                                .max_height(want_h)
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    ui.add(
                                        egui::TextEdit::multiline(&mut self.input)
                                            .id(composer_id)
                                            .return_key(egui::KeyboardShortcut::new(
                                                egui::Modifiers::SHIFT,
                                                egui::Key::Enter,
                                            ))
                                            .desired_rows(1)
                                            .desired_width(te_w)
                                            .hint_text(hint)
                                            .font(f(T_PROSE))
                                            .text_color(theme().ink)
                                            .frame(Frame::new().inner_margin(Margin {
                                                left: 2,
                                                right: 2,
                                                top: 3,
                                                bottom: 3,
                                            })),
                                    )
                                })
                                .inner
                        },
                    )
                    .inner;
                composer_focused = resp.has_focus();
                if self.want_focus {
                    resp.request_focus();
                    self.want_focus = false;
                }
                // Check Wayland PNG clipboard paste on Ctrl+V when no text paste event arrived.
                if composer_focused {
                    let (ctrl_v, had_text_paste) = ui.ctx().input(|i| {
                        let cv = i.events.iter().any(|e| {
                            matches!(
                                e,
                                egui::Event::Key {
                                    key: egui::Key::V,
                                    pressed: true,
                                    modifiers,
                                    ..
                                } if modifiers.command && !modifiers.shift
                            )
                        });
                        let tp = i.events.iter().any(|e| matches!(e, egui::Event::Paste(_)));
                        (cv, tp)
                    });
                    if ctrl_v && !had_text_paste {
                        self.paste_clipboard_image();
                    }
                }

                ui.add_space(8.0);
                // Quiet T3 utility footer bar (bounded height — never stretches)
                let (foot_r, _) = ui.allocate_exact_size(Vec2::new(avail, 36.0), Sense::hover());
                // Left: `+` attach icon button (32px, aligned to foot_r center)
                let plus_r =
                    egui::Rect::from_min_size(egui::pos2(foot_r.min.x, foot_r.min.y + 2.0), Vec2::splat(32.0));
                let plus_resp = ui
                    .interact(plus_r, ui.make_persistent_id("comp-attach"), Sense::click())
                    .on_hover_text("Attach image, PDF, or file")
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                if plus_resp.hovered() || plus_resp.has_focus() {
                    ui.painter().rect_filled(
                        plus_r,
                        CornerRadius::same(theme().r_ctrl),
                        theme().hover_side,
                    );
                }
                if plus_resp.has_focus() {
                    focus_ring(ui, plus_r, theme().r_ctrl);
                }
                stroke_icon(
                    ui.painter(),
                    plus_r.center(),
                    19.0,
                    Ico::Plus,
                    if plus_resp.hovered() || plus_resp.has_focus() {
                        theme().ink
                    } else {
                        theme().muted
                    },
                );
                if plus_resp.clicked() {
                    open_attach = true;
                }

                // Quiet T3 ghost Multi-pass trigger (32px, borderless at rest)
                let wd_lp = self.cfg.workdir.clone();
                let (lmode, _) = self.effective_loop_mode_for(&wd_lp);
                let loop_label = lmode.label();
                let max_pill_w = (avail - 128.0).max(72.0);
                let lshown = ellipsize(ui.ctx(), loop_label, fm(T_MICRO), (max_pill_w - 48.0).max(28.0));
                let ltw = Self::text_w(ui, &lshown, fm(T_MICRO));
                let lw = (ltw + 48.0).min(max_pill_w);
                let lr = egui::Rect::from_min_size(
                    egui::pos2(plus_r.max.x + 6.0, foot_r.min.y + 2.0),
                    Vec2::new(lw, 32.0),
                );
                let lresp = ui
                    .interact(lr, ui.make_persistent_id("comp-loop-pill"), Sense::click())
                    .on_hover_text("Background multi-pass reasoning (Single / Auto / Critique / Parallel)")
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                let l_active = self.loop_menu_open || lresp.hovered() || lresp.has_focus();
                if l_active {
                    ui.painter().rect_filled(
                        lr,
                        CornerRadius::same(theme().r_ctrl),
                        theme().hover_side,
                    );
                }
                if lresp.has_focus() {
                    focus_ring(ui, lr, theme().r_ctrl);
                }
                let l_on = lmode != folk::agent::LoopMode::Off;
                stroke_icon(
                    ui.painter(),
                    egui::pos2(lr.min.x + 14.0, lr.center().y),
                    16.0,
                    Ico::Refresh,
                    if l_on {
                        theme().link_prose
                    } else if l_active {
                        theme().ink
                    } else {
                        theme().muted
                    },
                );
                ui.painter().text(
                    egui::pos2(lr.min.x + 28.0, lr.center().y),
                    Align2::LEFT_CENTER,
                    &lshown,
                    fm(T_MICRO),
                    if l_active {
                        theme().ink
                    } else if l_on {
                        theme().soft
                    } else {
                        theme().muted
                    },
                );
                stroke_icon(
                    ui.painter(),
                    egui::pos2(lr.max.x - 11.0, lr.center().y),
                    14.0,
                    Ico::ChevDown,
                    if l_active { theme().soft } else { theme().muted },
                );
                loop_anchor = Some(lr);
                if lresp.clicked() {
                    toggle_loop_menu = true;
                }

                // Right: Send / Stop button cluster (36px T3 circular send button)
                let srect = egui::Rect::from_min_size(
                    egui::pos2(foot_r.max.x - 36.0, foot_r.min.y),
                    Vec2::splat(36.0),
                );
                if is_running && has_payload {
                    let st_r = egui::Rect::from_min_size(
                        egui::pos2(srect.min.x - 42.0, foot_r.min.y),
                        Vec2::splat(36.0),
                    );
                    let st_resp = ui
                        .interact(st_r, ui.make_persistent_id("comp-stop-inline"), Sense::click())
                        .on_hover_text("Stop (Esc)")
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    let fill = if st_resp.hovered() || st_resp.has_focus() {
                        theme().destructive_hover
                    } else {
                        theme().destructive
                    };
                    ui.painter().circle_filled(st_r.center(), 18.0, fill);
                    stroke_icon(
                        ui.painter(),
                        st_r.center(),
                        15.0,
                        Ico::Square,
                        theme().destructive_fg,
                    );
                    if st_resp.has_focus() {
                        focus_ring_color(ui, st_r, 18, theme().destructive_fg);
                    }
                    if st_resp.clicked() {
                        stop_clicked = true;
                    }
                }
                let stop_only = is_running && !has_payload;
                let empty = !is_running && !has_payload;
                let tip = if stop_only {
                    "Stop (Esc)"
                } else if is_running && has_payload {
                    "Click to steer now (Enter) · Ctrl+click to queue"
                } else if empty {
                    "Write a message or attach a file"
                } else {
                    "Send (Enter)"
                };
                let sresp = ui
                    .interact(srect, ui.make_persistent_id("comp-send-btn"), Sense::click())
                    .on_hover_text(tip)
                    .on_hover_cursor(if empty {
                        egui::CursorIcon::Default
                    } else {
                        egui::CursorIcon::PointingHand
                    });
                let (fill, glyph) = if empty {
                    (theme().track, theme().muted)
                } else if stop_only {
                    (
                        if sresp.hovered() || sresp.has_focus() {
                            theme().destructive_hover
                        } else {
                            theme().destructive
                        },
                        theme().destructive_fg,
                    )
                } else if sresp.hovered() || sresp.has_focus() {
                    (theme().send_hover, theme().primary_fg)
                } else {
                    (theme().link, theme().primary_fg)
                };
                ui.painter().circle_filled(srect.center(), 18.0, fill);
                stroke_icon(
                    ui.painter(),
                    srect.center(),
                    18.0,
                    if stop_only { Ico::Square } else { Ico::ArrowUp },
                    glyph,
                );
                if sresp.has_focus() {
                    focus_ring_color(
                        ui,
                        srect,
                        18,
                        if empty {
                            theme().link
                        } else if stop_only {
                            theme().destructive_fg
                        } else {
                            theme().primary_fg
                        },
                    );
                }
                if sresp.clicked() {
                    if stop_only {
                        stop_clicked = true;
                    } else if has_payload {
                        if is_running && ui.input(|i| i.modifiers.command) {
                            queue_submit = true;
                        } else {
                            send_clicked = true;
                        }
                    }
                }
            });
        if let Some(idx) = remove_attach_idx {
            if idx < self.pending_attachments.len() {
                self.pending_attachments.remove(idx);
            }
        }
        if open_attach {
            self.open_attach_picker();
        }
        if let Some(a) = loop_anchor {
            self.loop_menu_anchor = Some(a);
        }
        if toggle_loop_menu {
            let next_open = !self.loop_menu_open;
            self.close_all_popups();
            self.loop_menu_open = next_open;
        }
        let rect = out.response.rect;
        if loop_anchor.is_some() {
            self.loop_menu_card_top = Some(rect.min.y);
        }
        let _ = composer_focused;
        if is_hovering_drop {
            ui.painter().rect_filled(
                rect,
                CornerRadius::same(theme().r_modal),
                with_alpha(theme().link, 24),
            );
        }
        ui.painter().rect_stroke(
            rect.shrink(0.5),
            CornerRadius::same(theme().r_modal),
            Stroke::new(1.0, theme().hair),
            egui::StrokeKind::Inside,
        );

        // Floating bounded /slash and @mention popovers anchored directly to the composer card.
        if !slash_matches.is_empty() || !mention_matches.is_empty() {
            let screen = ui.ctx().viewport_rect();
            let popup_w = rect.width().clamp(240.0, (screen.width() - 32.0).max(240.0));
            let inner_w = (popup_w - 12.0).max(160.0);
            let space_above = (rect.min.y - screen.min.y - 64.0).max(0.0);
            let space_below = (screen.max.y - rect.max.y - 16.0).max(0.0);
            let open_above = space_above >= 180.0 || space_above >= space_below;
            let (pos, pivot, max_h) = if open_above {
                (
                    egui::pos2(rect.min.x, rect.min.y - 6.0),
                    Align2::LEFT_BOTTOM,
                    space_above.clamp(120.0, 490.0),
                )
            } else {
                (
                    egui::pos2(rect.min.x, rect.max.y + 6.0),
                    Align2::LEFT_TOP,
                    space_below.clamp(120.0, 490.0),
                )
            };
            if !slash_matches.is_empty() {
                let sel = self.slash_sel.min(slash_matches.len() - 1);
                let max_cmd_w = slash_matches
                    .iter()
                    .map(|(cmd, _)| Self::text_w(ui, cmd, mono(T_MONO_MICRO)))
                    .fold(0.0_f32, f32::max);
                let cmd_col_w = (max_cmd_w + 22.0).clamp(104.0, (inner_w * 0.40).max(104.0));
                egui::Area::new(egui::Id::unique("composer-slash-popup"))
                    .order(egui::Order::Foreground)
                    .fade_in(false)
                    .pivot(pivot)
                    .fixed_pos(pos)
                    .show(ui.ctx(), |ui| {
                        Frame::new()
                            .fill(theme().raised)
                            .stroke(Stroke::new(1.0, theme().hair))
                            .corner_radius(CornerRadius::same(theme().r_card))
                            .inner_margin(Margin::same(5))
                            .shadow(egui::epaint::Shadow {
                                offset: [0, 12],
                                blur: 28,
                                spread: 0,
                                color: theme().shadow,
                            })
                            .show(ui, |ui| {
                                ui.set_width(inner_w);
                                ui.set_max_width(inner_w);
                                ui.spacing_mut().item_spacing = Vec2::new(0.0, 2.0);
                                egui::ScrollArea::vertical()
                                    .id_salt("slash-popup-scroll")
                                    .auto_shrink([false, true])
                                    .max_height(max_h)
                                    .scroll_bar_visibility(
                                        egui::containers::scroll_area::ScrollBarVisibility::VisibleWhenNeeded,
                                    )
                                    .show(ui, |ui| {
                                        ui.set_width(inner_w);
                                        ui.set_max_width(inner_w);
                                        ui.spacing_mut().item_spacing = Vec2::new(0.0, 2.0);
                                        for (idx, (cmd, desc)) in slash_matches.iter().enumerate() {
                                            let (r, resp) = ui.allocate_exact_size(
                                                Vec2::new(inner_w, 32.0),
                                                Sense::click(),
                                            );
                                            if idx == sel && slash_nav_moved {
                                                ui.scroll_to_rect(r, None);
                                            }
                                            if idx == sel || resp.hovered() || resp.has_focus() {
                                                ui.painter().rect_filled(
                                                    r,
                                                    CornerRadius::same(theme().r_ctrl),
                                                    if idx == sel {
                                                        theme().sel_side
                                                    } else {
                                                        theme().hover_side
                                                    },
                                                );
                                            }
                                            if resp.has_focus() {
                                                focus_ring(ui, r, theme().r_ctrl);
                                            }
                                            let shown_cmd = ellipsize(
                                                ui.ctx(),
                                                cmd,
                                                mono(T_MONO_MICRO),
                                                (cmd_col_w - 16.0).max(40.0),
                                            );
                                            ui.painter().text(
                                                egui::pos2(r.min.x + 10.0, r.center().y),
                                                Align2::LEFT_CENTER,
                                                shown_cmd,
                                                mono(T_MONO_MICRO),
                                                theme().ink,
                                            );
                                            let desc_max = (inner_w - cmd_col_w - 12.0).max(40.0);
                                            ui.painter().text(
                                                egui::pos2(r.min.x + cmd_col_w, r.center().y),
                                                Align2::LEFT_CENTER,
                                                ellipsize(ui.ctx(), desc, f(T_MICRO), desc_max),
                                                f(T_MICRO),
                                                theme().muted,
                                            );
                                            if resp
                                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                                .clicked()
                                            {
                                                picked_slash = Some(cmd.clone());
                                            }
                                        }
                                    });
                            });
                    });
            } else if !mention_matches.is_empty() {
                let sel = self.mention_sel.min(mention_matches.len() - 1);
                egui::Area::new(egui::Id::unique("composer-mention-popup"))
                    .order(egui::Order::Foreground)
                    .fade_in(false)
                    .pivot(pivot)
                    .fixed_pos(pos)
                    .show(ui.ctx(), |ui| {
                        Frame::new()
                            .fill(theme().raised)
                            .stroke(Stroke::new(1.0, theme().hair))
                            .corner_radius(CornerRadius::same(theme().r_card))
                            .inner_margin(Margin::same(5))
                            .shadow(egui::epaint::Shadow {
                                offset: [0, 12],
                                blur: 28,
                                spread: 0,
                                color: theme().shadow,
                            })
                            .show(ui, |ui| {
                                ui.set_width(inner_w);
                                ui.set_max_width(inner_w);
                                ui.spacing_mut().item_spacing = Vec2::new(0.0, 2.0);
                                egui::ScrollArea::vertical()
                                    .id_salt("mention-popup-scroll")
                                    .auto_shrink([false, true])
                                    .max_height(max_h)
                                    .scroll_bar_visibility(
                                        egui::containers::scroll_area::ScrollBarVisibility::VisibleWhenNeeded,
                                    )
                                    .show(ui, |ui| {
                                        ui.set_width(inner_w);
                                        ui.set_max_width(inner_w);
                                        ui.spacing_mut().item_spacing = Vec2::new(0.0, 2.0);
                                        for (idx, rel) in mention_matches.iter().enumerate() {
                                            let (r, resp) = ui.allocate_exact_size(
                                                Vec2::new(inner_w, 32.0),
                                                Sense::click(),
                                            );
                                            if idx == sel && mention_nav_moved {
                                                ui.scroll_to_rect(r, None);
                                            }
                                            if idx == sel || resp.hovered() || resp.has_focus() {
                                                ui.painter().rect_filled(
                                                    r,
                                                    CornerRadius::same(theme().r_ctrl),
                                                    if idx == sel {
                                                        theme().sel_side
                                                    } else {
                                                        theme().hover_side
                                                    },
                                                );
                                            }
                                            if resp.has_focus() {
                                                focus_ring(ui, r, theme().r_ctrl);
                                            }
                                            stroke_icon(
                                                ui.painter(),
                                                egui::pos2(r.min.x + 15.0, r.center().y),
                                                16.0,
                                                Ico::FileText,
                                                theme().muted,
                                            );
                                            let rmax = (inner_w - 40.0).max(40.0);
                                            ui.painter().text(
                                                egui::pos2(r.min.x + 32.0, r.center().y),
                                                Align2::LEFT_CENTER,
                                                ellipsize(ui.ctx(), rel, mono(T_MONO_MICRO), rmax),
                                                mono(T_MONO_MICRO),
                                                if idx == sel || resp.hovered() || resp.has_focus() {
                                                    theme().ink
                                                } else {
                                                    theme().soft
                                                },
                                            );
                                            if resp
                                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                                .clicked()
                                            {
                                                picked_mention = Some(rel.clone());
                                            }
                                        }
                                    });
                            });
                    });
            }
        }

        if let Some(cmd) = picked_slash {
            if slash_via_enter && self.input.trim() == cmd {
                self.input.clear();
                self.run_slash_command(&cmd);
            } else if matches!(
                cmd.as_str(),
                "/compact" | "/effort" | "/checkpoint" | "/oracle" | "/oracle-plan" | "/plan-oracle" | "/passes" | "/loop" | "/verify"
            ) || !SLASH_COMMANDS.iter().any(|(name, _)| *name == cmd.as_str())
            {
                self.input = format!("{cmd} ");
            } else {
                self.input.clear();
                self.run_slash_command(&cmd);
            }
            self.want_focus = true;
            popup_consumed_enter = true;
        } else if let Some(rel) = picked_mention {
            self.input = replace_mention_token(&self.input, &rel);
            self.mention_sel = 0;
            self.want_focus = true;
            popup_consumed_enter = true;
        }

        if stop_clicked {
            self.stop_active_run();
        } else if queue_submit && has_payload {
            let task = self.input.trim_end().to_string();
            self.input.clear();
            self.queue_followup(task);
            self.want_focus = true;
        } else if (send_clicked || (enter_submit && !popup_consumed_enter)) && has_payload {
            if is_running && !self.input.trim_start().starts_with('/') {
                let text = self.input.trim_end().to_string();
                self.input.clear();
                self.steer_active_run(text);
                self.want_focus = true;
            } else {
                self.submit();
            }
        }
    }

    pub(crate) fn transcript(&mut self, ui: &mut egui::Ui) {
        let lane_w = self.chat_max_w;
        let compact = self.density_compact;
        egui::CentralPanel::default()
            .frame(Frame::new().fill(theme().bg).inner_margin(Margin {
                left: 32,
                right: 32,
                top: if compact { 10 } else { 16 },
                bottom: if compact { 14 } else { 24 },
            }))
            .show(ui, |ui| {
                let t_rect = ui.max_rect();
                let pointer_in = ui
                    .ctx()
                    .pointer_hover_pos()
                    .map(|p| t_rect.contains(p))
                    .unwrap_or(false);
                let wheel_up = ui.input(|i| i.smooth_scroll_delta.y) > 0.0;
                let mut follow = self.follow;
                if wheel_up && pointer_in {
                    follow = false;
                }
                let is_running = self.active_is_running() || self.demo_live_preview;
                let active_live = self
                    .cfg
                    .session_dir
                    .as_ref()
                    .and_then(|sd| {
                        self.runs.get(sd).map(|r| {
                            (
                                r.started,
                                r.partial.clone(),
                                r.reasoning.clone(),
                                r.live_tool_cmd.clone(),
                                r.live_tool_out.clone(),
                                r.live_status.clone(),
                                r.live_subagents.clone(),
                            )
                        })
                    })
                    .or_else(|| {
                        self.demo_live_preview.then(|| {
                            (
                                std::time::Instant::now() - std::time::Duration::from_secs(7),
                                String::new(),
                                "Inspecting composer slash popup bounds and checking how egui ScrollArea clamps selected rows when navigating with arrow keys.\nComparing live thinking tail slicing against T3 Code's single-line collapsible disclosure pattern to avoid token-by-token reflow flicker.".to_string(),
                                None,
                                String::new(),
                                None,
                                vec![
                                    LiveSubagent {
                                        role: "scout".to_string(),
                                        task: "Audit chat.rs slash popup and ScrollArea bounds".to_string(),
                                        worktree: false,
                                        status: SubagentState::Done,
                                        detail: "bash: rg -n slash-popup-scroll src/gui/chat.rs".to_string(),
                                        steps: 4,
                                        started: std::time::Instant::now(),
                                        finished_secs: Some(3),
                                    },
                                    LiveSubagent {
                                        role: "reviewer".to_string(),
                                        task: "Verify subagent card layout in dark and light themes".to_string(),
                                        worktree: true,
                                        status: SubagentState::Running,
                                        detail: "edit_file: src/gui/render.rs".to_string(),
                                        steps: 2,
                                        started: std::time::Instant::now() - std::time::Duration::from_secs(5),
                                        finished_secs: None,
                                    },
                                ],
                            )
                        })
                    });
                let mut actions = MessageActions::default();

                // Optional in-thread Ctrl+F bar
                let mut tf_matches: Vec<usize> = Vec::new();
                let mut tf_active_idx: Option<usize> = None;
                let mut tf_scroll_now = false;
                if self.thread_find_open {
                    let q_low = self.thread_find_query.trim().to_lowercase();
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
                    let mut step_delta: isize = 0;
                    let mut close_tf = false;
                    let mut q_changed = false;
                    centered_lane(ui, lane_w, |ui, tf_bar_w, _| {
                        let tcard = Frame::new()
                            .fill(theme().raised)
                            .stroke(Stroke::new(1.0, theme().hair))
                            .corner_radius(CornerRadius::same(theme().r_card))
                            .inner_margin(Margin::symmetric(10, 6))
                            .show(ui, |ui| {
                                ui.set_width((tf_bar_w - 22.0).max(160.0));
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
                                    let tid = ui.make_persistent_id("thread-find-input");
                                    let tfoc = ui.memory(|m| m.has_focus(tid));
                                    let resp = ui.add(
                                        egui::TextEdit::singleline(&mut self.thread_find_query)
                                            .id(tid)
                                            .hint_text(
                                                RichText::new("Find in thread…")
                                                    .font(f(T_SMALL))
                                                    .color(theme().faint),
                                            )
                                            .font(f(T_SMALL))
                                            .text_color(theme().ink)
                                            .align(Align2::LEFT_CENTER)
                                            .desired_width(240.0)
                                            .frame(
                                                Frame::new()
                                                    .fill(if tfoc { theme().hover_bg } else { theme().bg })
                                                    .corner_radius(CornerRadius::same(theme().r_ctrl))
                                                    .inner_margin(Margin::symmetric(10, 6)),
                                            ),
                                    );
                                    if self.thread_find_focus {
                                        resp.request_focus();
                                        self.thread_find_focus = false;
                                    }
                                    if resp.changed() {
                                        q_changed = true;
                                    }
                                    if (resp.has_focus() || resp.lost_focus())
                                        && ui.input(|i| i.key_pressed(egui::Key::Enter))
                                    {
                                        step_delta = if ui.input(|i| i.modifiers.shift) { -1 } else { 1 };
                                        resp.request_focus();
                                    }
                                    let counter = if self.thread_find_query.trim().is_empty() {
                                        String::new()
                                    } else if tf_matches.is_empty() {
                                        "0 matches".to_string()
                                    } else {
                                        format!(
                                            "{} / {}",
                                            self.thread_find_idx.min(tf_matches.len() - 1) + 1,
                                            tf_matches.len()
                                        )
                                    };
                                    if !counter.is_empty() {
                                        ui.label(
                                            RichText::new(counter)
                                                .font(f(T_MICRO))
                                                .color(if tf_matches.is_empty() { theme().red } else { theme().muted }),
                                        );
                                    }
                                    let tf_btn = |ui: &mut egui::Ui, _salt: &str, icon: Ico, tip: &str, enabled: bool| -> bool {
                                        let (br, bresp) = ui.allocate_exact_size(Vec2::splat(26.0), Sense::click());
                                        let bresp = bresp
                                            .on_hover_text(tip)
                                            .on_hover_cursor(if enabled {
                                                egui::CursorIcon::PointingHand
                                            } else {
                                                egui::CursorIcon::Default
                                            });
                                        let active = enabled && (bresp.hovered() || bresp.has_focus());
                                        if active {
                                            ui.painter().rect(
                                                br,
                                                CornerRadius::same(theme().r_ctrl),
                                                theme().hover_side,
                                                Stroke::NONE,
                                                egui::StrokeKind::Inside,
                                            );
                                        }
                                        if enabled && bresp.has_focus() {
                                            focus_ring(ui, br, theme().r_ctrl);
                                        }
                                        stroke_icon(
                                            ui.painter(),
                                            br.center(),
                                            16.0,
                                            icon,
                                            if !enabled {
                                                theme().faint
                                            } else if active {
                                                theme().ink
                                            } else {
                                                theme().muted
                                            },
                                        );
                                        enabled && bresp.clicked()
                                    };
                                    let has_m = !tf_matches.is_empty();
                                    if tf_btn(ui, "tf-prev", Ico::ChevUp, "Previous (Shift+Enter)", has_m) {
                                        step_delta = -1;
                                    }
                                    if tf_btn(ui, "tf-next", Ico::ChevDown, "Next (Enter)", has_m) {
                                        step_delta = 1;
                                    }
                                    if tf_btn(ui, "tf-close", Ico::X, "Close find (Esc)", true) {
                                        close_tf = true;
                                    }
                                });
                            });
                        let _ = tcard;
                    });
                    ui.add_space(6.0);
                    if close_tf {
                        self.thread_find_open = false;
                        self.thread_find_query.clear();
                    } else {
                        if q_changed {
                            self.thread_find_idx = 0;
                            self.thread_find_scroll_to = true;
                        }
                        if !tf_matches.is_empty() && step_delta != 0 {
                            let len = tf_matches.len() as isize;
                            let cur = self.thread_find_idx.min(tf_matches.len() - 1) as isize;
                            self.thread_find_idx = (cur + step_delta).rem_euclid(len) as usize;
                            self.thread_find_scroll_to = true;
                        }
                        tf_active_idx = tf_matches
                            .get(self.thread_find_idx.min(tf_matches.len().saturating_sub(1)))
                            .copied();
                        if self.thread_find_scroll_to && tf_active_idx.is_some() {
                            tf_scroll_now = true;
                            self.thread_find_scroll_to = false;
                            follow = false;
                        }
                    }
                }
                let (scroll_target_idx, scroll_target_top) = if tf_scroll_now {
                    (tf_active_idx, false)
                } else {
                    (self.scroll_to_line_idx.take(), true)
                };
                let scroll_bottom_now = self.scroll_to_bottom_now;
                self.scroll_to_bottom_now = false;
                if scroll_target_idx.is_some() {
                    follow = false;
                }
                let minimap_turns = derive_minimap_turns(&self.lines);

                let out = egui::ScrollArea::vertical()
                    .id_salt("chat-transcript-scroll")
                    .auto_shrink([false, false])
                    .scroll_bar_visibility(
                        egui::containers::scroll_area::ScrollBarVisibility::VisibleWhenNeeded,
                    )
                    .stick_to_bottom(follow)
                    .show(ui, |ui| {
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
                                    let est_content_h: f32 = 224.0;
                                    ui.add_space(((vh - est_content_h) / 2.0).max(20.0));
                                    ui.vertical_centered(|ui| {
                                        let (mrect, _) = ui.allocate_exact_size(
                                            Vec2::splat(44.0),
                                            Sense::hover(),
                                        );
                                        paint_folk_mark(ui.painter(), mrect, theme());
                                        ui.add_space(8.0);
                                        ui.label(
                                            RichText::new("folk")
                                                .font(fb(26.0))
                                                .color(theme().ink),
                                        );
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
                                        let block_resp = ui.scope(|ui| {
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
                                        }
                                        if block_match {
                                            let bar = egui::Rect::from_min_size(
                                                egui::pos2(block_resp.response.rect.min.x - 8.0, block_resp.response.rect.min.y),
                                                Vec2::new(2.5, block_resp.response.rect.height().max(18.0)),
                                            );
                                            ui.painter().rect_filled(bar, CornerRadius::same(2), theme().find_active);
                                        }
                                        if scroll_target_idx.map(|t| t >= start && t < end).unwrap_or(false) {
                                            ui.scroll_to_rect(block_resp.response.rect, Some(Align::Center));
                                        }
                                    } else if let Some(rest) = self.lines[i].strip_prefix("ERROR: ") {
                                        let can_retry = self.last_prompt.is_some() && !is_running;
                                        let err_resp = ui.scope(|ui| {
                                            render_error(ui, rest, col_w, can_retry)
                                        });
                                        let (retry, open_settings) = err_resp.inner;
                                        extend_turn(cur_turn_slot, err_resp.response.rect);
                                        actions.retry |= retry;
                                        actions.open_settings |= open_settings;
                                        i += 1;
                                    } else {
                                        let cur_final_ord = if self.lines[i].starts_with("--- final ---\n") {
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
                                        let row_resp = ui.scope(|ui| {
                                            let ctx = ui.ctx().clone();
                                            let sd_ref = self.cfg.session_dir.as_deref();
                                            let wd_ref = &self.cfg.workdir;
                                            let cache_ref = &mut self.thumb_cache;
                                            let mut lookup = |name: &str| {
                                                let path = super::resolve_attachment_path(sd_ref, wd_ref, name)?;
                                                let (tid, sz) = super::load_png_texture(&ctx, cache_ref, &path, 360)?;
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
                                        }
                                        extend_turn(cur_turn_slot, row_resp.response.rect);
                                        if is_find_active && !is_you {
                                            let bar = egui::Rect::from_min_size(
                                                egui::pos2(row_resp.response.rect.min.x - 8.0, row_resp.response.rect.min.y + 4.0),
                                                Vec2::new(2.5, (row_resp.response.rect.height() - 8.0).max(16.0)),
                                            );
                                            ui.painter().rect_filled(bar, CornerRadius::same(2), theme().find_active);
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
                                                ui.scroll_to_rect(row_resp.response.rect, Some(Align::Center));
                                            }
                                        }
                                        i += 1;
                                    }
                                }
                                if let Some((
                                    started,
                                    partial,
                                    reasoning,
                                    tool_cmd,
                                    tool_out,
                                    live_status,
                                    live_subagents,
                                )) = active_live
                                {
                                    let secs = started.elapsed().as_secs();
                                    if partial.is_empty()
                                        && reasoning.is_empty()
                                        && tool_cmd.is_none()
                                        && live_status.is_none()
                                        && live_subagents.is_empty()
                                    {
                                        ui.add_space(10.0);
                                        let (rrect, _) = ui.allocate_exact_size(
                                            Vec2::new(ui.available_width(), 28.0),
                                            Sense::hover(),
                                        );
                                        ui.painter().circle_filled(
                                            egui::pos2(rrect.min.x + 6.0, rrect.center().y),
                                            3.0,
                                            theme().link,
                                        );
                                        ui.painter().text(
                                            egui::pos2(rrect.min.x + 18.0, rrect.center().y),
                                            Align2::LEFT_CENTER,
                                            format!("Working… {secs}s"),
                                            f(T_SMALL),
                                            theme().muted,
                                        );
                                    }
                                    if !reasoning.is_empty() {
                                        ui.add_space(6.0);
                                        let open = self.live_thinking_open;
                                        let (rrect, rresp) = ui.allocate_exact_size(
                                            Vec2::new(col_w, 28.0),
                                            Sense::click(),
                                        );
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
                                                theme().hover_bg,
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
                                            theme().faint,
                                        );
                                        ui.painter().circle_filled(
                                            egui::pos2(rrect.min.x + 22.0, rrect.center().y),
                                            3.0,
                                            theme().link,
                                        );
                                        let lbl = if secs > 0 {
                                            format!("Thinking · {secs}s")
                                        } else {
                                            "Thinking".to_string()
                                        };
                                        let lbl_w = Self::text_w(ui, &lbl, f(T_SMALL));
                                        ui.painter().text(
                                            egui::pos2(rrect.min.x + 32.0, rrect.center().y),
                                            Align2::LEFT_CENTER,
                                            &lbl,
                                            f(T_SMALL),
                                            if rresp.hovered() || rresp.has_focus() {
                                                theme().ink
                                            } else {
                                                theme().muted
                                            },
                                        );
                                        if !open {
                                            let headline = latest_thinking_headline(&reasoning);
                                            if !headline.is_empty() {
                                                let px = rrect.min.x + 32.0 + lbl_w + 10.0;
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
                                        }
                                        if self.live_thinking_open {
                                            let shown = stable_thinking_tail(&reasoning, 4000);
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
                                                    egui::ScrollArea::vertical()
                                                        .id_salt("live-thinking-scroll")
                                                        .max_height(200.0)
                                                        .auto_shrink([false, true])
                                                        .stick_to_bottom(true)
                                                        .show(ui, |ui| {
                                                            ui.set_width(inner_w);
                                                            ui.set_max_width(inner_w);
                                                            ui.add(
                                                                egui::Label::new(
                                                                    RichText::new(shown)
                                                                        .font(f(T_SMALL))
                                                                        .color(theme().muted),
                                                                )
                                                                .selectable(true)
                                                                .wrap(),
                                                            );
                                                        });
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
                                    if !live_subagents.is_empty() {
                                        render_live_subagents(ui, &live_subagents, col_w);
                                    }
                                    if let Some(cmd) = tool_cmd {
                                        ui.add_space(6.0);
                                        Frame::new()
                                            .fill(theme().code_bg)
                                            .stroke(Stroke::new(1.0, theme().code_border))
                                            .corner_radius(CornerRadius::same(theme().r_ctrl))
                                            .inner_margin(Margin::ZERO)
                                            .show(ui, |ui| {
                                                let cw = (col_w - 2.0).max(160.0);
                                                ui.set_width(cw);
                                                ui.spacing_mut().item_spacing = Vec2::ZERO;
                                                Frame::new()
                                                    .fill(theme().code_header)
                                                    .corner_radius(CornerRadius {
                                                        nw: theme().r_ctrl,
                                                        ne: theme().r_ctrl,
                                                        sw: 0,
                                                        se: 0,
                                                    })
                                                    .inner_margin(Margin::symmetric(10, 5))
                                                    .show(ui, |ui| {
                                                        ui.set_width((cw - 20.0).max(80.0));
                                                        ui.horizontal(|ui| {
                                                            ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
                                                            let (dot, _) = ui.allocate_exact_size(
                                                                Vec2::splat(8.0),
                                                                Sense::hover(),
                                                            );
                                                            ui.painter().circle_filled(dot.center(), 3.0, theme().link);
                                                            ui.add(
                                                                egui::Label::new(
                                                                    RichText::new(format!("$ {cmd}"))
                                                                        .font(mono(T_MONO_MICRO))
                                                                        .color(theme().soft),
                                                                )
                                                                .selectable(true)
                                                                .wrap(),
                                                            );
                                                        });
                                                    });
                                                if !tool_out.is_empty() {
                                                    let (sep, _) = ui.allocate_exact_size(Vec2::new(cw, 1.0), Sense::hover());
                                                    ui.painter().rect_filled(sep, CornerRadius::ZERO, theme().code_border);
                                                    let tail: Vec<&str> = tool_out
                                                        .lines()
                                                        .rev()
                                                        .take(12)
                                                        .collect::<Vec<_>>()
                                                        .into_iter()
                                                        .rev()
                                                        .collect();
                                                    Frame::new().inner_margin(Margin::symmetric(10, 6)).show(ui, |ui| {
                                                        ui.add(
                                                            egui::Label::new(
                                                                RichText::new(tail.join("\n"))
                                                                    .font(mono(T_MONO_MICRO))
                                                                    .color(theme().muted),
                                                            )
                                                            .selectable(true)
                                                            .wrap(),
                                                        );
                                                    });
                                                }
                                            });
                                        ui.add_space(4.0);
                                    }
                                    if let Some(status) = live_status {
                                        ui.add_space(4.0);
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
                                            let (dot, _) = ui.allocate_exact_size(
                                                Vec2::splat(8.0),
                                                Sense::hover(),
                                            );
                                            ui.painter().circle_filled(dot.center(), 3.0, theme().warn);
                                            ui.label(
                                                RichText::new(status)
                                                    .font(f(T_MICRO))
                                                    .color(theme().muted),
                                            );
                                        });
                                    }
                                    if !partial.is_empty() {
                                        render_live_markdown(ui, &partial, col_w);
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

                let (turn_ranges, left_gutter_px) = out.inner;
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
                    if !self.input.is_empty() && !self.input.ends_with('\n') {
                        self.input.push('\n');
                    }
                    self.input.push_str(&snippet);
                    self.input.push('\n');
                    self.sync_active_draft_text();
                    self.want_focus = true;
                }
                if let Some(ord) = actions.branch_at_final {
                    self.branch_current_session(Some(ord));
                }
                if let Some(img) = actions.open_image {
                    self.lightbox_image = Some(img);
                }
                if actions.open_settings {
                    self.open_settings();
                    self.settings_tab = 0;
                }

                let at_bottom = out.state.unclamped_offset().y + out.inner_rect.height()
                    >= out.content_size.y - 4.0;
                let overflow = out.content_size.y > out.inner_rect.height() + 4.0;

                // T3-style left-edge fisheye timeline minimap with floating glass preview
                let overlay_blocking = self.show_settings
                    || self.palette_open
                    || self.add_project_open
                    || self.commit_modal_open
                    || self.model_menu_open
                    || self.loop_menu_open
                    || self.project_picker_open
                    || self.oracle_model_picker_open
                    || self.confirm_delete.is_some()
                    || self.confirm_undo.is_some()
                    || self.confirm_revert.is_some()
                    || self.lightbox_image.is_some();
                if minimap_turns.len() >= MINIMAP_MIN_ITEMS {
                    let vp = out.inner_rect;
                    let in_view: Vec<bool> = turn_ranges
                        .iter()
                        .map(|r| {
                            r.map(|(y0, y1)| y1 > vp.min.y + 8.0 && y0 < vp.max.y - 8.0)
                                .unwrap_or(false)
                        })
                        .collect();
                    let current_idx = turn_ranges
                        .iter()
                        .position(|r| r.map(|(_, y1)| y1 > vp.min.y + 24.0).unwrap_or(false))
                        .or_else(|| minimap_turns.len().checked_sub(1));
                    let prev_turn = current_idx
                        .and_then(|c| c.checked_sub(1))
                        .and_then(|p| minimap_turns.get(p));
                    let next_turn = if at_bottom {
                        None
                    } else {
                        current_idx.and_then(|c| minimap_turns.get(c + 1))
                    };
                    let n = minimap_turns.len();
                    let has_persistent_gutter = left_gutter_px >= MINIMAP_PERSISTENT_GUTTER;
                    let panel_left = t_rect.min.x - 32.0;
                    let rail_left = if has_persistent_gutter {
                        panel_left + 16.0
                    } else {
                        panel_left + 10.0
                    };
                    let max_rail_h = (vp.height() - 140.0).max(64.0);
                    let natural_h = ((n - 1) as f32 * MINIMAP_ITEM_SPACING).max(1.0);
                    let rail_h = natural_h.min(max_rail_h);
                    let rail_y0 = vp.center().y - rail_h * 0.5;
                    let mark_count = minimap_mark_count(n, rail_h);
                    let mut mark_in_view = vec![false; mark_count];
                    for (ti, &iv) in in_view.iter().enumerate() {
                        if iv {
                            let mi = minimap_mark_index(ti, n, mark_count);
                            if let Some(slot) = mark_in_view.get_mut(mi) {
                                *slot = true;
                            }
                        }
                    }

                    let area_x = (rail_left - 8.0).max(panel_left + 4.0);
                    let area_y = rail_y0 - 30.0;
                    let area_w = 40.0;
                    let area_h = rail_h + 60.0;
                    let mut jump_line: Option<usize> = None;
                    let mut active_idx: Option<usize> = None;

                    egui::Area::new(egui::Id::unique("chat-timeline-minimap"))
                        .order(egui::Order::Middle)
                        .fixed_pos(egui::pos2(area_x, area_y))
                        .show(ui.ctx(), |ui| {
                            let (bounds, _) =
                                ui.allocate_exact_size(Vec2::new(area_w, area_h), Sense::hover());
                            let rail_hit = egui::Rect::from_min_max(
                                egui::pos2(bounds.min.x, rail_y0 - 4.0),
                                egui::pos2(
                                    (rail_left + 30.0).min(bounds.max.x),
                                    rail_y0 + rail_h + 4.0,
                                ),
                            );
                            let prev_rect = egui::Rect::from_center_size(
                                egui::pos2(rail_left + 4.0, rail_y0 - 16.0),
                                Vec2::splat(22.0),
                            );
                            let next_rect = egui::Rect::from_center_size(
                                egui::pos2(rail_left + 4.0, rail_y0 + rail_h + 16.0),
                                Vec2::splat(22.0),
                            );

                            let mut any_hover = false;
                            let mut prev_hovered = false;
                            let mut next_hovered = false;
                            if !overlay_blocking {
                                let rail_resp = ui
                                    .interact(
                                        rail_hit,
                                        ui.make_persistent_id("minimap-rail-hit"),
                                        Sense::click(),
                                    )
                                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                                if rail_resp.hovered() {
                                    any_hover = true;
                                    if let Some(pos) = ui.ctx().pointer_hover_pos() {
                                        active_idx =
                                            minimap_index_from_pointer(n, rail_y0, rail_h, pos.y);
                                    }
                                }
                                if rail_resp.clicked() {
                                    let click_idx = rail_resp
                                        .interact_pointer_pos()
                                        .and_then(|p| {
                                            minimap_index_from_pointer(n, rail_y0, rail_h, p.y)
                                        })
                                        .or(active_idx)
                                        .or(current_idx);
                                    if let Some(ci) = click_idx {
                                        if let Some(turn) = minimap_turns.get(ci) {
                                            jump_line = Some(turn.line_idx);
                                        }
                                    }
                                }
                                let prev_resp = ui.interact(
                                    prev_rect,
                                    ui.make_persistent_id("minimap-prev-turn"),
                                    Sense::click(),
                                );
                                let prev_resp = if prev_turn.is_some() {
                                    prev_resp
                                        .on_hover_text("Previous turn")
                                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                                } else {
                                    prev_resp
                                };
                                if prev_resp.hovered() {
                                    any_hover = true;
                                    prev_hovered = true;
                                }
                                if prev_resp.clicked() {
                                    if let Some(t) = prev_turn {
                                        jump_line = Some(t.line_idx);
                                    }
                                }
                                let next_resp = ui.interact(
                                    next_rect,
                                    ui.make_persistent_id("minimap-next-turn"),
                                    Sense::click(),
                                );
                                let next_resp = if next_turn.is_some() {
                                    next_resp
                                        .on_hover_text("Next turn")
                                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                                } else {
                                    next_resp
                                };
                                if next_resp.hovered() {
                                    any_hover = true;
                                    next_hovered = true;
                                }
                                if next_resp.clicked() {
                                    if let Some(t) = next_turn {
                                        jump_line = Some(t.line_idx);
                                    }
                                }
                            }
                            if active_idx.is_none() && !overlay_blocking {
                                if let Some(di) = self.demo_minimap_hover {
                                    if di < n {
                                        active_idx = Some(di);
                                        any_hover = true;
                                    }
                                }
                            }

                            let vis = if has_persistent_gutter {
                                1.0
                            } else {
                                ui.ctx().animate_value_with_time(
                                    ui.make_persistent_id("minimap-vis"),
                                    if any_hover { 1.0 } else { 0.0 },
                                    0.15,
                                )
                            };
                            if vis > 0.01 {
                                let active_mark = active_idx
                                    .map(|ai| minimap_mark_index(ai, n, mark_count));
                                // Paint prev/next subtle chevrons on hover
                                let prev_vis = ui.ctx().animate_value_with_time(
                                    ui.make_persistent_id("minimap-prev-vis"),
                                    if prev_hovered && prev_turn.is_some() {
                                        1.0
                                    } else {
                                        0.0
                                    },
                                    0.15,
                                );
                                if prev_vis > 0.02 {
                                    ui.painter().rect_filled(
                                        prev_rect,
                                        CornerRadius::same(theme().r_chip),
                                        with_alpha(theme().hover_side, (220.0 * prev_vis) as u8),
                                    );
                                    stroke_icon(
                                        ui.painter(),
                                        prev_rect.center(),
                                        15.0,
                                        Ico::ChevUp,
                                        with_alpha(theme().ink, (230.0 * prev_vis) as u8),
                                    );
                                }
                                let next_vis = ui.ctx().animate_value_with_time(
                                    ui.make_persistent_id("minimap-next-vis"),
                                    if next_hovered && next_turn.is_some() {
                                        1.0
                                    } else {
                                        0.0
                                    },
                                    0.15,
                                );
                                if next_vis > 0.02 {
                                    ui.painter().rect_filled(
                                        next_rect,
                                        CornerRadius::same(theme().r_chip),
                                        with_alpha(theme().hover_side, (220.0 * next_vis) as u8),
                                    );
                                    stroke_icon(
                                        ui.painter(),
                                        next_rect.center(),
                                        15.0,
                                        Ico::ChevDown,
                                        with_alpha(theme().ink, (230.0 * next_vis) as u8),
                                    );
                                }

                                // Paint left-aligned fisheye horizontal bars
                                for mi in 0..mark_count {
                                    let frac = if mark_count <= 1 {
                                        0.5
                                    } else {
                                        mi as f32 / (mark_count - 1) as f32
                                    };
                                    let cy = rail_y0 + frac * rail_h;
                                    let dist = active_mark.map(|am| am.abs_diff(mi));
                                    let target_w = minimap_fisheye_width(dist);
                                    let anim_w = ui.ctx().animate_value_with_time(
                                        ui.make_persistent_id(("minimap-w", mi)),
                                        target_w,
                                        0.15,
                                    );
                                    let iv_t = ui.ctx().animate_value_with_time(
                                        ui.make_persistent_id(("minimap-iv", mi)),
                                        if mark_in_view[mi] { 1.0 } else { 0.0 },
                                        0.15,
                                    );
                                    let bar = egui::Rect::from_min_size(
                                        egui::pos2(rail_left, cy - 1.0),
                                        Vec2::new(anim_w, 2.0),
                                    );
                                    let base_alpha = if dist == Some(0) {
                                        if theme().is_light { 165.0 } else { 155.0 }
                                    } else if theme().is_light {
                                        80.0
                                    } else {
                                        68.0
                                    };
                                    ui.painter().rect_filled(
                                        bar,
                                        CornerRadius::same(1),
                                        with_alpha(theme().muted, (base_alpha * vis) as u8),
                                    );
                                    if iv_t > 0.01 {
                                        let iv_alpha = if theme().is_light { 160.0 } else { 155.0 };
                                        ui.painter().rect_filled(
                                            bar,
                                            CornerRadius::same(1),
                                            with_alpha(theme().ink, (iv_alpha * iv_t * vis) as u8),
                                        );
                                    }
                                }
                            }
                        });

                    if let Some(ai) = active_idx {
                        if let Some(item) = minimap_turns.get(ai) {
                            let card_w = 320.0_f32.min((t_rect.width() - 48.0).max(180.0));
                            let pad_x_card = 14.0;
                            let pad_y_card = 12.0;
                            let inner_w = (card_w - pad_x_card * 2.0).max(120.0);
                            let user_font = fm(T_SMALL - 1.0);
                            let user_shown = ellipsize(ui.ctx(), &item.user_text, user_font.clone(), inner_w);
                            let user_galley = ui.ctx().fonts_mut(|fv| {
                                fv.layout_no_wrap(user_shown, user_font, theme().ink)
                            });
                            let assistant_galley = item.assistant_text.as_deref().map(|a| {
                                layout_clamped_preview(
                                    ui.ctx(),
                                    a,
                                    f(T_MICRO - 1.0),
                                    theme().muted,
                                    inner_w,
                                    3,
                                )
                            });
                            let body_h = user_galley.size().y
                                + assistant_galley
                                    .as_ref()
                                    .map(|g| 4.0 + g.size().y)
                                    .unwrap_or(0.0);
                            let card_h = body_h + pad_y_card * 2.0;
                            let frac = if n <= 1 {
                                0.5
                            } else {
                                ai as f32 / (n - 1) as f32
                            };
                            let active_cy = rail_y0 + frac * rail_h;
                            let card_x = rail_left + 32.0;
                            let card_y = (active_cy - card_h * 0.5).clamp(
                                vp.min.y + 8.0,
                                (vp.max.y - card_h - 8.0).max(vp.min.y + 8.0),
                            );
                            let radius = 14u8;
                            let glass_fill = with_alpha(
                                theme().raised,
                                if theme().is_light { 246 } else { 236 },
                            );
                            let glass_stroke = Stroke::new(
                                1.0,
                                with_alpha(theme().ink, if theme().is_light { 24 } else { 32 }),
                            );
                            egui::Area::new(egui::Id::unique("chat-minimap-preview"))
                                .order(egui::Order::Middle)
                                .interactable(false)
                                .fixed_pos(egui::pos2(card_x, card_y))
                                .show(ui.ctx(), |ui| {
                                    let (rect, _) = ui.allocate_exact_size(
                                        Vec2::new(card_w, card_h),
                                        Sense::hover(),
                                    );
                                    ui.painter().add(
                                        egui::epaint::Shadow {
                                            offset: [0, 12],
                                            blur: 32,
                                            spread: 0,
                                            color: theme().shadow,
                                        }
                                        .as_shape(rect, CornerRadius::same(radius)),
                                    );
                                    ui.painter().rect(
                                        rect,
                                        CornerRadius::same(radius),
                                        glass_fill,
                                        glass_stroke,
                                        egui::StrokeKind::Inside,
                                    );
                                    let ux = rect.min.x + pad_x_card;
                                    let uy = rect.min.y + pad_y_card;
                                    let uh = user_galley.size().y;
                                    ui.painter().galley(egui::pos2(ux, uy), user_galley, theme().ink);
                                    if let Some(ag) = assistant_galley {
                                        ui.painter().galley(
                                            egui::pos2(ux, uy + uh + 4.0),
                                            ag,
                                            theme().muted,
                                        );
                                    }
                                });
                        }
                    }

                    if let Some(line_idx) = jump_line {
                        self.scroll_to_line_idx = Some(line_idx);
                        follow = false;
                    }
                }

                self.follow = follow;
                if !follow && overflow && !at_bottom {
                    let rect = out.inner_rect;
                    let text = "Scroll to end";
                    let tw = Self::text_w(ui, text, f(T_SMALL));
                    let pw = tw + 46.0;
                    let pos = egui::pos2(rect.center().x - pw / 2.0, rect.max.y - 42.0);
                    let mut want = false;
                    egui::Area::new(egui::Id::unique("jump-bottom"))
                        .order(egui::Order::Foreground)
                        .fixed_pos(pos)
                        .show(ui.ctx(), |ui| {
                            let (r, resp) =
                                ui.allocate_exact_size(Vec2::new(pw, 32.0), Sense::click());
                            let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                            let hovered = resp.hovered() || resp.has_focus();
                            ui.painter().add(
                                egui::epaint::Shadow {
                                    offset: [0, 8],
                                    blur: 20,
                                    spread: 0,
                                    color: theme().shadow,
                                }
                                .as_shape(r, CornerRadius::same(16)),
                            );
                            ui.painter().rect(
                                r,
                                CornerRadius::same(16),
                                if hovered { theme().hover_side } else { theme().raised },
                                Stroke::new(1.0, theme().hair),
                                egui::StrokeKind::Inside,
                            );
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
                                focus_ring(ui, r, 15);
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
            });
    }

    fn draft_project_heading(&mut self, ui: &mut egui::Ui) {
        let project = self
            .active_draft
            .and_then(|id| self.pending_drafts.iter().find(|d| d.id == id))
            .map(|d| d.project.clone())
            .unwrap_or_else(|| self.cfg.workdir.display().to_string());
        let name = project_name(Some(&project));
        let row_w = ui.available_width();
        let lead = "Start a thread in";
        let lead_font = f(24.0);
        let proj_font = fm(24.0);
        let lead_w = Self::text_w(ui, lead, lead_font.clone());
        let name_w = Self::text_w(ui, &name, proj_font.clone());
        let gap = 4.0;
        let chev_w = 18.0;
        let trig_w = 6.0 + name_w + 4.0 + chev_w + 6.0;
        let total = lead_w + gap + trig_w;
        let stacked = total > row_w - 8.0;
        let pad = if stacked { 8.0 } else { 6.0 };
        let inner_gap = if stacked { 6.0 } else { 4.0 };
        let (lead_font_draw, proj_font_draw, chev_size) = if stacked {
            (f(20.0), fm(22.0), 16.0)
        } else {
            (lead_font, proj_font, chev_w)
        };
        let (lead_w_s, trig_w_s) = if stacked {
            let lw = Self::text_w(ui, lead, lead_font_draw.clone());
            let nw = Self::text_w(ui, &name, proj_font_draw.clone());
            (lw, (pad * 2.0 + nw + inner_gap + chev_size).min(row_w))
        } else {
            (lead_w, trig_w)
        };
        let row_h = if stacked { 96.0 } else { 48.0 };
        let (rect, _) = ui.allocate_exact_size(Vec2::new(row_w, row_h), Sense::hover());
        let (lead_pos, trig_min) = if stacked {
            let lead_pos = egui::pos2(rect.center().x - lead_w_s / 2.0, rect.min.y + 18.0);
            let trig_min = egui::pos2(rect.center().x - trig_w_s / 2.0, rect.min.y + 42.0);
            (lead_pos, trig_min)
        } else {
            let x0 = rect.min.x + ((row_w - total) / 2.0).max(0.0);
            let cy = rect.center().y;
            (
                egui::pos2(x0, cy + 1.0),
                egui::pos2(x0 + lead_w + gap, cy - 24.0),
            )
        };
        ui.painter()
            .text(lead_pos, Align2::LEFT_CENTER, lead, lead_font_draw, theme().muted);
        let trig = egui::Rect::from_min_size(trig_min, Vec2::new(trig_w_s, 48.0));
        let cy = trig.center().y;
        let cresp = ui
            .interact(
                trig,
                ui.make_persistent_id("hero-project-chip"),
                Sense::click(),
            )
            .on_hover_text("Switch project")
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        if cresp.hovered() || self.project_picker_open {
            ui.painter().rect(
                trig,
                CornerRadius::same(theme().r_card),
                theme().hover_side,
                Stroke::NONE,
                egui::StrokeKind::Inside,
            );
        }
        if cresp.has_focus() {
            focus_ring(ui, trig, theme().r_card);
        }
        ui.painter().text(
            egui::pos2(trig.min.x + pad, cy),
            Align2::LEFT_CENTER,
            ellipsize(
                ui.ctx(),
                &name,
                proj_font_draw.clone(),
                (trig.width() - pad * 2.0 - chev_size - inner_gap).max(40.0),
            ),
            proj_font_draw,
            theme().ink,
        );
        stroke_icon(
            ui.painter(),
            egui::pos2(trig.max.x - pad - chev_size / 2.0, cy),
            chev_size,
            Ico::ChevDown,
            theme().muted,
        );
        if cresp.clicked() {
            let next_open = !self.project_picker_open;
            self.close_all_popups();
            self.project_picker_open = next_open;
            self.picker_anchor = Some(trig);
            if self.project_picker_open {
                self.picker_query.clear();
                self.picker_sel = 0;
                self.picker_focus = true;
            }
        }
    }

    pub(crate) fn project_picker_popup(&mut self, ctx: &egui::Context) {
        if !self.project_picker_open {
            return;
        }
        let screen = ctx.viewport_rect();
        let w = 400.0f32.min(screen.width() - 48.0);
        let pos = if let Some(a) = self.picker_anchor {
            let x = (a.min.x + a.width() / 2.0 - w / 2.0).clamp(
                screen.min.x + 24.0,
                (screen.max.x - w - 24.0).max(screen.min.x + 24.0),
            );
            let y = (a.max.y + 8.0).min((screen.max.y - 160.0).max(screen.min.y + 72.0));
            egui::pos2(x, y)
        } else {
            egui::pos2(
                screen.center().x - w / 2.0,
                (screen.center().y - 60.0).max(72.0),
            )
        };
        let list_max_h = (screen.max.y - pos.y - 130.0).clamp(110.0, 320.0);
        let current = self.cfg.workdir.display().to_string();
        let all_projects = self.projects.clone();
        let q = self.picker_query.trim().to_lowercase();
        let projects: Vec<String> = all_projects
            .iter()
            .filter(|p| {
                q.is_empty()
                    || p.to_lowercase().contains(&q)
                    || project_name(Some(p)).to_lowercase().contains(&q)
            })
            .cloned()
            .collect();
        let mut pick: Option<String> = None;
        let mut add = false;
        let area = egui::Area::new(egui::Id::unique("project-picker"))
            .order(egui::Order::Foreground)
            .fixed_pos(pos)
            .show(ctx, |ui| {
                let _card = Frame::new()
                    .fill(theme().raised)
                    .stroke(Stroke::new(1.0, theme().hair))
                    .corner_radius(CornerRadius::same(theme().r_card))
                    .inner_margin(Margin::same(6))
                    .shadow(egui::epaint::Shadow {
                        offset: [0, 16],
                        blur: 36,
                        spread: 0,
                        color: theme().shadow,
                    })
                    .show(ui, |ui| {
                        ui.set_width(w - 12.0);
                        ui.add_space(2.0);
                        let (srect, _) = ui.allocate_exact_size(
                            Vec2::new(ui.available_width(), 40.0),
                            Sense::hover(),
                        );
                        let qid = ui.make_persistent_id("picker-search");
                        ui.painter().line_segment(
                            [
                                egui::pos2(srect.min.x + 6.0, srect.max.y - 1.0),
                                egui::pos2(srect.max.x - 6.0, srect.max.y - 1.0),
                            ],
                            Stroke::new(1.0, theme().hair),
                        );
                        stroke_icon(
                            ui.painter(),
                            egui::pos2(srect.min.x + 14.0, srect.center().y),
                            18.0,
                            Ico::Search,
                            theme().muted,
                        );
                        let te_rect = egui::Rect::from_min_max(
                            egui::pos2(srect.min.x + 36.0, srect.min.y),
                            egui::pos2(srect.max.x - 10.0, srect.max.y),
                        );
                        let search_resp = ui
                            .scope_builder(
                                egui::UiBuilder::new()
                                    .max_rect(te_rect)
                                    .layout(Layout::left_to_right(Align::Center)),
                                |ui| {
                                    ui.add(
                                        egui::TextEdit::singleline(&mut self.picker_query)
                                            .id(qid)
                                            .hint_text(
                                                RichText::new("Search projects")
                                                    .font(f(T_SMALL))
                                                    .color(theme().faint),
                                            )
                                            .font(f(T_SMALL))
                                            .text_color(theme().ink)
                                            .align(Align2::LEFT_CENTER)
                                            .min_size(Vec2::new(te_rect.width(), srect.height()))
                                            .frame(Frame::NONE)
                                            .desired_width(te_rect.width()),
                                    )
                                },
                            )
                            .inner;
                        if self.picker_focus {
                            search_resp.request_focus();
                            self.picker_focus = false;
                        }
                        if search_resp.changed() {
                            self.picker_sel = 0;
                        }
                        ui.add_space(4.0);
                        let sel_clamped = if projects.is_empty() {
                            0
                        } else {
                            self.picker_sel.min(projects.len() - 1)
                        };
                        let (up, down, enter) = ui.ctx().input_mut(|i| {
                            (
                                i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp),
                                i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown),
                                i.consume_key(egui::Modifiers::NONE, egui::Key::Enter),
                            )
                        });
                        if !projects.is_empty() {
                            if up {
                                self.picker_sel = if sel_clamped == 0 {
                                    projects.len() - 1
                                } else {
                                    sel_clamped - 1
                                };
                            }
                            if down {
                                self.picker_sel = (sel_clamped + 1) % projects.len();
                            }
                            if enter {
                                pick = Some(projects[sel_clamped].clone());
                            }
                        }
                        let pointer_moved = ui.input(|i| i.pointer.delta().length_sq() > 0.25);
                        egui::ScrollArea::vertical()
                            .id_salt("picker-list-scroll")
                            .auto_shrink([false, true])
                            .max_height(list_max_h)
                            .show(ui, |ui| {
                                for (pi, p) in projects.iter().enumerate() {
                                    let name = project_name(Some(p));
                                    let is_cur = p == &current;
                                    let (rect, presp) = ui.allocate_exact_size(
                                        Vec2::new(ui.available_width(), 54.0),
                                        Sense::click(),
                                    );
                                    let hovered = presp.hovered();
                                    if hovered && pointer_moved {
                                        self.picker_sel = pi;
                                    }
                                    let is_sel = pi == self.picker_sel.min(projects.len().saturating_sub(1));
                                    if hovered || is_sel {
                                        ui.painter().rect_filled(
                                            rect,
                                            CornerRadius::same(theme().r_ctrl),
                                            if hovered {
                                                theme().sel_side
                                            } else {
                                                theme().hover_side
                                            },
                                        );
                                    }
                                    if is_sel && (up || down) {
                                        ui.scroll_to_rect(rect, None);
                                    }
                                    let cy = rect.center().y;
                                    let tile = egui::Rect::from_min_size(
                                        egui::pos2(rect.min.x + 10.0, cy - 12.0),
                                        Vec2::splat(24.0),
                                    );
                                    paint_monogram_tile(ui.painter(), tile, &name, T_MONOGRAM, theme().r_ctrl);
                                    ui.painter().text(
                                        egui::pos2(rect.min.x + 44.0, cy - 9.0),
                                        Align2::LEFT_CENTER,
                                        ellipsize(ui.ctx(), &name, fm(T_SMALL), rect.width() - 76.0),
                                        fm(T_SMALL),
                                        theme().ink,
                                    );
                                    ui.painter().text(
                                        egui::pos2(rect.min.x + 44.0, cy + 12.0),
                                        Align2::LEFT_CENTER,
                                        ellipsize(ui.ctx(), p, f(T_MICRO), rect.width() - 76.0),
                                        f(T_MICRO),
                                        theme().muted,
                                    );
                                    if is_cur {
                                        stroke_icon(
                                            ui.painter(),
                                            egui::pos2(rect.max.x - 18.0, cy),
                                            15.0,
                                            Ico::Check,
                                            theme().link_prose,
                                        );
                                    }
                                    if presp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                        pick = Some(p.clone());
                                    }
                                }
                            });
                        if projects.is_empty() {
                            ui.add_space(10.0);
                            ui.horizontal(|ui| {
                                ui.add_space(12.0);
                                ui.label(
                                    RichText::new("No matching projects")
                                        .font(f(T_SMALL))
                                        .color(theme().muted),
                                );
                            });
                            ui.add_space(10.0);
                        }
                        ui.add_space(6.0);
                        let (div, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
                        ui.painter().rect_filled(div, CornerRadius::ZERO, theme().hair);
                        ui.add_space(6.0);
                        let (rect, aresp) = ui.allocate_exact_size(
                            Vec2::new(ui.available_width(), 44.0),
                            Sense::click(),
                        );
                        let hovered = aresp.hovered() || aresp.has_focus();
                        if hovered {
                            ui.painter().rect(
                                rect,
                                CornerRadius::same(theme().r_ctrl),
                                theme().hover_side,
                                Stroke::NONE,
                                egui::StrokeKind::Inside,
                            );
                        }
                        if aresp.has_focus() {
                            focus_ring(ui, rect, theme().r_ctrl);
                        }
                        stroke_icon(
                            ui.painter(),
                            egui::pos2(rect.min.x + 22.0, rect.center().y),
                            18.0,
                            Ico::FolderPlus,
                            if hovered { theme().ink } else { theme().muted },
                        );
                        ui.painter().text(
                            egui::pos2(rect.min.x + 44.0, rect.center().y),
                            Align2::LEFT_CENTER,
                            "Add project…",
                            fm(T_SMALL),
                            if hovered { theme().ink } else { theme().soft },
                        );
                        if aresp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                            add = true;
                        }
                    });
            });
        if let Some(p) = pick {
            self.save_current_input();
            if self.active_draft.is_some() {
                if let Some(id) = self.active_draft {
                    if let Some(d) = self.pending_drafts.iter_mut().find(|d| d.id == id) {
                        d.project = p.clone();
                    }
                    self.mark_drafts_dirty();
                }
                self.cfg.workdir = PathBuf::from(&p);
                self.default_project = p.clone();
                ensure_project(&mut self.projects, &p);
                self.expanded_projects.insert(p.clone());
                self.clear_project_caches();
                self.open_file = None;
                self.save_settings_live();
                self.want_focus = true;
            } else {
                let _ = self.open_new_thread(&p);
            }
            self.project_picker_open = false;
        } else if add {
            self.project_picker_open = false;
            self.open_add_project(AddProjectOrigin::ProjectPicker);
        }
        let card_rect = area.response.rect;
        if ctx.input(|i| i.pointer.any_pressed()) {
            if let Some(p) = ctx.input(|i| i.pointer.interact_pos()) {
                let on_anchor = self
                    .picker_anchor
                    .map(|a| a.contains(p))
                    .unwrap_or(false);
                if !card_rect.contains(p) && !on_anchor {
                    self.project_picker_open = false;
                }
            }
        }
    }
}
