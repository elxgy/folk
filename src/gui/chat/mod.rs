// Central chat view module root: shared text/layout helpers, slash registry, and re-exports.
pub(crate) mod banners;
pub(crate) mod composer;
pub(crate) mod composer_popups;
pub(crate) mod header;
pub(crate) mod menus;
pub(crate) mod minimap;
pub(crate) mod project_picker;
pub(crate) mod transcript;

#[allow(unused_imports)]
pub(crate) use minimap::{
    clean_minimap_markdown, derive_minimap_turns, minimap_fisheye_width,
    minimap_index_from_pointer, minimap_mark_count, minimap_mark_index, MinimapTurn,
    MINIMAP_MIN_ITEMS,
};

use crate::gui::theme::*;
use eframe::egui::{self, Align, Layout};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

pub(crate) const SLASH_COMMANDS: [(&str, &str); 15] = [
    (
        "/goal",
        "Run unbounded verified goal in isolated worktree (/goal <task> | resume | apply)",
    ),
    (
        "/passes",
        "Set background multi-pass mode (/passes single|auto|critique|parallel)",
    ),
    ("/refine", "Switch to Auto (static checks + second look)"),
    ("/verify", "Enable Auto with optional static check (/verify [cmd])"),
    ("/compact", "Summarize older turns (/compact [focus])"),
    ("/effort", "Set reasoning effort (/effort low|high|xhigh|default)"),
    ("/oracle", "Consult bigger read-only model (/oracle <question>)"),
    (
        "/oracle-plan",
        "Plan with Oracle, then execute locally (/oracle-plan <task>)",
    ),
    ("/branch", "Fork current thread into a new copy"),
    ("/stash", "Stash current draft or view stashed prompts"),
    ("/widget", "Build or edit a widget with the agent"),
    ("/checkpoint", "Save git snapshot (/checkpoint [label])"),
    ("/undo", "Restore latest checkpoint (with confirmation)"),
    ("/clear", "Open a fresh draft thread in this project"),
    ("/help", "Show available slash commands"),
];

pub(crate) fn lines_fingerprint(lines: &[String]) -> u64 {
    let mut h = DefaultHasher::new();
    lines.len().hash(&mut h);
    for l in lines {
        l.len().hash(&mut h);
        if let Some(prefix) = l.get(..l.floor_char_boundary(24)) {
            prefix.hash(&mut h);
        }
    }
    h.finish()
}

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

pub(crate) fn centered_lane<R>(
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
        egui::pos2(
            start.x + off + col_w,
            ui.max_rect().max.y.max(start.y + 1.0),
        ),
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

pub(crate) fn layout_clamped_preview(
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
