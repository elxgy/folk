// Rich visual widget renderer: formatted Markdown (bold/italic/code/links/tables/checklists/fences),
// syntax-highlighted code previews, structured JSON dashboards (metrics/progress/items/tables),
// interactive git commit logs (click to view diff), clickable file:line matches, and status/KV views.
use crate::gui::file_viewer::file_lang;
use crate::gui::render::highlight::hl_segments;
use crate::gui::render::inline::{prose_segs, render_selectable_inline};
use crate::gui::render::markdown::split_table_row;
use crate::gui::theme::*;
use crate::gui::ui_kit;
use eframe::egui::text::{LayoutJob, TextFormat};
use eframe::egui::{self, Align, Align2, Color32, CornerRadius, Frame, Layout, Margin, RichText, Sense, Vec2};
use folk::json::{self, Value};
use std::path::{Path, PathBuf};

pub(super) enum WidgetRenderEvent {
    OpenFile(PathBuf, String, Option<usize>),
    OpenCommit(String),
    CopyText(String, String),
}

/// Strip real HTML/XML tags (`<div>`, `</p>`, `<!-- ... -->`) while preserving Rust generics (`Vec<String>`).
pub(super) fn strip_html_tags(line: &str) -> String {
    let bytes = line.as_bytes();
    let mut out = String::with_capacity(line.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'<' {
            let next = bytes.get(i + 1).copied();
            let looks_html = match next {
                Some(b'/') | Some(b'!') => true,
                Some(c) if c.is_ascii_lowercase() => true,
                _ => false,
            };
            if looks_html {
                if let Some(rel_end) = line[i..].find('>') {
                    i += rel_end + 1;
                    continue;
                }
            }
        }
        let ch = line[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out.trim_end().to_string()
}

fn tone_colors(tone: Option<&str>) -> (Color32, Color32) {
    let t = theme();
    match tone.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        Some("ok" | "green" | "good" | "success" | "pass") => (with_alpha(t.ok, 28), t.ok),
        Some("warn" | "yellow" | "amber" | "caution") => (with_alpha(t.warn, 28), t.warn),
        Some("err" | "error" | "red" | "danger" | "fail") => (with_alpha(t.red, 30), t.red),
        Some("accent" | "link" | "blue" | "info" | "active") => {
            (with_alpha(t.link, 28), t.link_prose)
        }
        _ => (t.chip_subtle, t.soft),
    }
}

fn tone_fg(tone: Option<&str>) -> Color32 {
    let t = theme();
    match tone.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        Some("ok" | "green" | "good" | "success" | "pass") => t.ok,
        Some("warn" | "yellow" | "amber" | "caution") => t.warn,
        Some("err" | "error" | "red" | "danger" | "fail") => t.red,
        Some("accent" | "link" | "blue" | "info" | "active") => t.link_prose,
        _ => t.ink,
    }
}

fn paint_progress_bar(ui: &mut egui::Ui, w: f32, ratio: f32, fill: Color32) {
    let (track, _) = ui.allocate_exact_size(Vec2::new(w.max(32.0), 5.0), Sense::hover());
    ui.painter()
        .rect_filled(track, CornerRadius::same(3), theme().track);
    let r = ratio.clamp(0.0, 1.0);
    if r > 0.005 {
        let fw = (track.width() * r).clamp(4.0, track.width());
        ui.painter().rect_filled(
            egui::Rect::from_min_size(track.min, Vec2::new(fw, track.height())),
            CornerRadius::same(3),
            fill,
        );
    }
}

/// Extract a 0.0..=1.0 progress ratio from values like `"84%"`, `"18/20"`, `"12 / 15 done"`.
fn parse_inline_ratio(val: &str) -> Option<f32> {
    let trimmed = val.trim();
    // Percentage e.g. "84%" or "84.5%"
    for tok in trimmed.split_whitespace() {
        let clean = tok.trim_matches(|c: char| matches!(c, '(' | ')' | ',' | ';'));
        if let Some(num) = clean.strip_suffix('%') {
            if let Ok(p) = num.parse::<f32>() {
                if (0.0..=100.0).contains(&p) {
                    return Some((p / 100.0).clamp(0.0, 1.0));
                }
            }
        }
        if let Some((a, b)) = clean.split_once('/') {
            if let (Ok(done), Ok(total)) = (a.parse::<f32>(), b.parse::<f32>()) {
                if total > 0.0 && done >= 0.0 && done <= total * 1.01 {
                    return Some((done / total).clamp(0.0, 1.0));
                }
            }
        }
    }
    None
}

fn is_table_sep_row(line: &str) -> bool {
    let t = line.trim();
    if !t.contains('|') || !t.contains('-') {
        return false;
    }
    let cells = split_table_row(t);
    !cells.is_empty()
        && cells.iter().all(|c| {
            let s = c.trim();
            !s.is_empty()
                && s.chars().all(|ch| ch == '-' || ch == ':' || ch == ' ')
                && s.contains('-')
        })
}

/// Render a syntax-highlighted borderless code block inside a widget card.
fn render_widget_code_block(
    ui: &mut egui::Ui,
    id: &str,
    block_idx: usize,
    code: &str,
    lang: &str,
    w: f32,
    show_line_numbers: bool,
    clickable_file: Option<(&Path, &str)>,
) -> Option<WidgetRenderEvent> {
    let t = theme();
    let mut ev = None;
    let lines: Vec<&str> = code.lines().collect();
    if lines.is_empty() {
        return None;
    }
    Frame::new()
        .fill(t.code_bg)
        .corner_radius(CornerRadius::same(t.r_ctrl))
        .inner_margin(Margin::symmetric(8, 7))
        .show(ui, |ui| {
            let inner_w = (w - 16.0).max(60.0);
            ui.set_width(inner_w);
            ui.spacing_mut().item_spacing = Vec2::new(0.0, 2.0);
            if !lang.is_empty() && !show_line_numbers {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(lang)
                            .font(mono(T_MONO_CAPTION))
                            .color(t.faint),
                    );
                });
                ui.add_space(2.0);
            }
            if show_line_numbers {
                let digits = lines.len().max(1).to_string().len();
                let gutter_w = (digits as f32 * 7.2 + 12.0).max(24.0);
                let code_w = (inner_w - gutter_w).max(40.0);
                for (idx, line) in lines.iter().enumerate() {
                    let ln = idx + 1;
                    let mut job = LayoutJob::default();
                    job.wrap.max_width = code_w;
                    let segs = hl_segments(line, lang);
                    if segs.is_empty() {
                        job.append(
                            " ",
                            0.0,
                            TextFormat {
                                font_id: mono(T_MONO_CAPTION),
                                color: t.soft,
                                ..Default::default()
                            },
                        );
                    } else {
                        for (seg, tok) in segs {
                            job.append(
                                &seg,
                                0.0,
                                TextFormat {
                                    font_id: mono(T_MONO_CAPTION),
                                    color: tok.color(t),
                                    ..Default::default()
                                },
                            );
                        }
                    }
                    let galley = ui.painter().layout_job(job);
                    let row_h = galley.size().y.max(16.0);
                    let (r, _) = ui.allocate_exact_size(Vec2::new(inner_w, row_h), Sense::hover());
                    if let Some((path, rel)) = clickable_file {
                        let resp = ui
                            .interact(
                                r,
                                ui.make_persistent_id(("w-code-ln", id, block_idx, ln)),
                                Sense::click(),
                            )
                            .on_hover_text(format!("Open {rel}:{ln}"))
                            .on_hover_cursor(egui::CursorIcon::PointingHand);
                        if resp.hovered() || resp.has_focus() {
                            ui.painter().rect_filled(
                                r,
                                CornerRadius::same(t.r_chip.min(4)),
                                t.hover_tint,
                            );
                        }
                        if resp.clicked() {
                            ev = Some(WidgetRenderEvent::OpenFile(
                                path.to_path_buf(),
                                rel.to_string(),
                                Some(ln),
                            ));
                        }
                    }
                    ui.painter().text(
                        egui::pos2(r.min.x + gutter_w - 8.0, r.min.y + 8.0),
                        Align2::RIGHT_CENTER,
                        ln.to_string(),
                        mono(T_MONO_CAPTION),
                        t.faint,
                    );
                    ui.painter().galley(
                        egui::pos2(r.min.x + gutter_w, r.min.y),
                        galley,
                        t.soft,
                    );
                }
            } else {
                let mut job = LayoutJob::default();
                job.wrap.max_width = inner_w;
                for (li, l) in lines.iter().enumerate() {
                    if li > 0 {
                        job.append(
                            "\n",
                            0.0,
                            TextFormat {
                                font_id: mono(T_MONO_CAPTION),
                                color: t.soft,
                                ..Default::default()
                            },
                        );
                    }
                    for (seg, tok) in hl_segments(l, lang) {
                        job.append(
                            &seg,
                            0.0,
                            TextFormat {
                                font_id: mono(T_MONO_CAPTION),
                                color: tok.color(t),
                                ..Default::default()
                            },
                        );
                    }
                }
                ui.add(egui::Label::new(job).selectable(true));
            }
        });
    ev
}

fn render_widget_table(ui: &mut egui::Ui, rows: &[Vec<String>], w: f32) {
    if rows.is_empty() {
        return;
    }
    let cols = rows.iter().map(|r| r.len()).max().unwrap_or(0);
    if cols == 0 {
        return;
    }
    let t = theme();
    let pad_x = 6.0f32;
    let col_w = ((w - 4.0) / cols as f32).max(40.0);
    Frame::new()
        .fill(t.raised)
        .corner_radius(CornerRadius::same(t.r_ctrl))
        .inner_margin(Margin::symmetric(4, 4))
        .show(ui, |ui| {
            ui.set_width((w - 8.0).max(60.0));
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            let table_w = ui.available_width();
            let cw = (table_w / cols as f32).max(32.0);
            for (ri, row) in rows.iter().enumerate() {
                let is_hdr = ri == 0;
                // Measure row height across cells
                let mut row_h = 20.0f32;
                let mut galleys = Vec::with_capacity(cols);
                for ci in 0..cols {
                    let cell = row.get(ci).map(|s| s.as_str()).unwrap_or("");
                    let segs = prose_segs(cell);
                    let (job, _) = crate::gui::render::inline::build_inline_job(
                        ui,
                        &segs,
                        T_CAPTION,
                        if is_hdr { t.ink } else { t.soft },
                        is_hdr,
                        (cw - pad_x * 2.0).max(20.0),
                        1.15,
                    );
                    let g = ui.painter().layout_job(job);
                    row_h = row_h.max(g.size().y + 8.0);
                    galleys.push(g);
                }
                let (r, _) = ui.allocate_exact_size(Vec2::new(table_w, row_h), Sense::hover());
                if is_hdr {
                    ui.painter().rect_filled(
                        r,
                        CornerRadius::same(t.r_chip.min(4)),
                        t.pill_fill(10),
                    );
                }
                for (ci, g) in galleys.into_iter().enumerate() {
                    let x = r.min.x + ci as f32 * cw + pad_x;
                    let y = r.min.y + (row_h - g.size().y) * 0.5;
                    ui.painter().galley(egui::pos2(x, y), g, t.soft);
                }
                if ri + 1 < rows.len() {
                    let (sep, _) = ui.allocate_exact_size(Vec2::new(table_w, 1.0), Sense::hover());
                    ui.painter()
                        .rect_filled(sep, CornerRadius::ZERO, with_alpha(t.hair, 140));
                }
            }
        });
    let _ = col_w;
}

/// Full rich compact Markdown renderer for widgets (preserves bold, italic, code chips,
/// clickable links, syntax-highlighted fenced blocks, tables, blockquotes, and task lists).
pub(super) fn render_widget_markdown(ui: &mut egui::Ui, id: &str, raw: &str, w: f32) {
    let t = theme();
    ui.set_max_width(w);
    ui.spacing_mut().item_spacing = Vec2::new(0.0, 4.0);
    let lines: Vec<String> = raw.lines().map(strip_html_tags).collect();
    let mut i = 0usize;
    let mut fence_idx = 0usize;

    while i < lines.len() {
        let trimmed = lines[i].trim_start();
        if trimmed.is_empty() {
            i += 1;
            continue;
        }
        // Fenced code block
        if trimmed.starts_with("```") {
            let lang = trimmed.trim_start_matches("```").trim().to_string();
            i += 1;
            let mut body = Vec::new();
            while i < lines.len() && !lines[i].trim_start().starts_with("```") {
                body.push(lines[i].as_str());
                i += 1;
            }
            if i < lines.len() {
                i += 1;
            }
            let code = body.join("\n");
            if !code.trim().is_empty() {
                render_widget_code_block(ui, id, fence_idx, &code, &lang, w, false, None);
                fence_idx += 1;
            }
            continue;
        }
        // Horizontal rule
        if trimmed == "---" || trimmed == "***" || trimmed == "___" {
            ui.add_space(2.0);
            ui_kit::hairline(ui, 0.0);
            ui.add_space(2.0);
            i += 1;
            continue;
        }
        // Pipe table
        if trimmed.contains('|') && i + 1 < lines.len() && is_table_sep_row(&lines[i + 1]) {
            let mut rows = vec![split_table_row(trimmed)];
            i += 2;
            while i < lines.len() {
                let r = lines[i].trim();
                if r.is_empty() || !r.contains('|') {
                    break;
                }
                rows.push(split_table_row(r));
                i += 1;
            }
            render_widget_table(ui, &rows, w);
            continue;
        }
        // Heading (# .. ######)
        let hashes = trimmed.chars().take_while(|&c| c == '#').count();
        if (1..=6).contains(&hashes) && trimmed[hashes..].starts_with(' ') {
            let body = trimmed[hashes..].trim();
            let size = match hashes {
                1 => T_UI,
                2 => T_SMALL,
                _ => T_MICRO,
            };
            let col = if hashes >= 4 { t.muted } else { t.ink };
            if i > 0 {
                ui.add_space(2.0);
            }
            let segs = prose_segs(body);
            render_selectable_inline(ui, &segs, size, col, true, w, 1.15);
            i += 1;
            continue;
        }
        // Blockquote
        if trimmed.starts_with('>') {
            let mut quote_lines = Vec::new();
            while i < lines.len() && lines[i].trim_start().starts_with('>') {
                let q = lines[i].trim_start();
                let q = q[1..].strip_prefix(' ').unwrap_or(&q[1..]);
                quote_lines.push(q.to_string());
                i += 1;
            }
            let x0 = ui.cursor().min.x;
            let qw = (w - 14.0).max(60.0);
            let qresp = ui.horizontal(|ui| {
                ui.add_space(10.0);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(0.0, 2.0);
                    for ql in &quote_lines {
                        let segs = prose_segs(ql);
                        render_selectable_inline(ui, &segs, T_MICRO, t.muted, false, qw, 1.2);
                    }
                });
            });
            let r = qresp.response.rect;
            ui.painter().rect_filled(
                egui::Rect::from_min_size(
                    egui::pos2(x0 + 1.0, r.min.y + 1.0),
                    Vec2::new(2.5, (r.height() - 2.0).max(8.0)),
                ),
                CornerRadius::same(1),
                t.guide_line,
            );
            continue;
        }
        // Task / bullet / ordered list
        if let Some(rest) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
            .or_else(|| trimmed.strip_prefix("+ "))
        {
            if let Some(task_body) = rest
                .strip_prefix("[x] ")
                .or_else(|| rest.strip_prefix("[X] "))
            {
                ui.with_layout(Layout::left_to_right(Align::Min), |ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
                    let (mr, _) = ui.allocate_exact_size(Vec2::new(16.0, 18.0), Sense::hover());
                    paint_checkbox(ui.painter(), mr.center(), true, false);
                    let segs = prose_segs(task_body);
                    render_selectable_inline(
                        ui,
                        &segs,
                        T_MICRO,
                        t.muted,
                        false,
                        (w - 24.0).max(40.0),
                        1.2,
                    );
                });
            } else if let Some(task_body) = rest.strip_prefix("[ ] ") {
                ui.with_layout(Layout::left_to_right(Align::Min), |ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
                    let (mr, _) = ui.allocate_exact_size(Vec2::new(16.0, 18.0), Sense::hover());
                    paint_checkbox(ui.painter(), mr.center(), false, false);
                    let segs = prose_segs(task_body);
                    render_selectable_inline(
                        ui,
                        &segs,
                        T_MICRO,
                        t.soft,
                        false,
                        (w - 24.0).max(40.0),
                        1.2,
                    );
                });
            } else {
                ui.with_layout(Layout::left_to_right(Align::Min), |ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(5.0, 0.0);
                    let (mr, _) = ui.allocate_exact_size(Vec2::new(10.0, 18.0), Sense::hover());
                    ui.painter().circle_filled(mr.center(), 2.0, t.muted);
                    let segs = prose_segs(rest);
                    render_selectable_inline(
                        ui,
                        &segs,
                        T_MICRO,
                        t.soft,
                        false,
                        (w - 18.0).max(40.0),
                        1.2,
                    );
                });
            }
            i += 1;
            continue;
        }
        if let Some((num, rest)) = trimmed.split_once(". ") {
            if !num.is_empty() && num.chars().all(|c| c.is_ascii_digit()) {
                ui.with_layout(Layout::left_to_right(Align::Min), |ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(5.0, 0.0);
                    ui.label(
                        RichText::new(format!("{num}."))
                            .font(f(T_CAPTION))
                            .color(t.muted),
                    );
                    let segs = prose_segs(rest);
                    render_selectable_inline(
                        ui,
                        &segs,
                        T_MICRO,
                        t.soft,
                        false,
                        (w - 24.0).max(40.0),
                        1.2,
                    );
                });
                i += 1;
                continue;
            }
        }
        // Regular formatted paragraph line
        let segs = prose_segs(trimmed);
        render_selectable_inline(ui, &segs, T_MICRO, t.soft, false, w, 1.25);
        i += 1;
    }
}

/// Render a pinned text/code/markdown file or inline note with full formatting & syntax highlighting.
pub(super) fn render_widget_text(
    ui: &mut egui::Ui,
    id: &str,
    path: Option<&Path>,
    rel: Option<&str>,
    body: &str,
    w: f32,
) -> Option<WidgetRenderEvent> {
    if body.trim().is_empty() {
        ui.label(
            RichText::new("(empty)")
                .font(f(T_CAPTION))
                .color(theme().faint),
        );
        return None;
    }
    let ext = path
        .and_then(|p| p.extension())
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    let is_inline = path.is_none();
    let is_md = is_inline || matches!(ext.as_str(), "md" | "markdown");

    // If a `.json` file is pinned, render as structured dashboard/KV if valid JSON
    if ext == "json" {
        if let Ok(val) = json::parse(body.trim()) {
            return render_json_value(ui, id, path.and_then(|p| p.parent()), &val, w);
        }
    }
    if is_md {
        let preview: String = body.lines().take(120).collect::<Vec<_>>().join("\n");
        render_widget_markdown(ui, id, &preview, w);
        return None;
    }
    let lang = path.map(file_lang).unwrap_or("");
    if !lang.is_empty() {
        let preview: String = body.lines().take(60).collect::<Vec<_>>().join("\n");
        let click = path.zip(rel);
        return render_widget_code_block(ui, id, 0, &preview, lang, w, true, click);
    }
    // Plain text file — still pass through smart renderer so checklists/KV/logs look great!
    render_widget_list(
        ui,
        id,
        path.and_then(|p| p.parent()).unwrap_or_else(|| Path::new(".")),
        true,
        body,
        w,
    )
}

// ---------------------------------------------------------------------------
// Smart Auto-Renderer for `list` (Live Command) Widgets
// ---------------------------------------------------------------------------

struct ParsedCommit {
    sha: String,
    refs: Vec<String>,
    subject: String,
}

fn parse_commit_line(line: &str) -> Option<ParsedCommit> {
    let t = line.trim();
    let (sha, rest) = t.split_once(' ')?;
    if !(6..=12).contains(&sha.len()) || !sha.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let rest = rest.trim_start();
    if rest.is_empty() {
        return None;
    }
    let (refs, subject) = if let Some(after_open) = rest.strip_prefix('(') {
        if let Some((inside, tail)) = after_open.split_once(") ") {
            let rs: Vec<String> = inside
                .split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
            (rs, tail.trim().to_string())
        } else {
            (Vec::new(), rest.to_string())
        }
    } else {
        (Vec::new(), rest.to_string())
    };
    if subject.is_empty() {
        return None;
    }
    Some(ParsedCommit {
        sha: sha.to_string(),
        refs,
        subject,
    })
}

struct ParsedFileLine {
    rel: String,
    line: usize,
    snippet: String,
}

fn parse_file_line(raw: &str) -> Option<ParsedFileLine> {
    let t = raw.trim();
    if t.is_empty() || t.contains("://") {
        return None;
    }
    let first_colon = t.find(':')?;
    if first_colon == 0 {
        return None;
    }
    let raw_path = t[..first_colon].trim();
    if raw_path.contains(' ') || raw_path.contains('\t') {
        return None;
    }
    let rel = raw_path.strip_prefix("./").unwrap_or(raw_path);
    if rel.is_empty() || (!rel.contains('/') && !rel.contains('.')) {
        return None;
    }
    let after = &t[first_colon + 1..];
    let second_colon = after.find(':')?;
    let line_num = after[..second_colon].trim().parse::<usize>().ok()?;
    if line_num == 0 {
        return None;
    }
    let rest = &after[second_colon + 1..];
    // Skip optional `:col:` segment (e.g. `src/main.rs:42:10: error...`)
    let snippet = if let Some(third) = rest.find(':') {
        let maybe_col = rest[..third].trim();
        if !maybe_col.is_empty() && maybe_col.chars().all(|c| c.is_ascii_digit()) {
            rest[third + 1..].trim()
        } else {
            rest.trim()
        }
    } else {
        rest.trim()
    };
    Some(ParsedFileLine {
        rel: rel.to_string(),
        line: line_num,
        snippet: snippet.to_string(),
    })
}

enum StatusKind {
    Check(bool),
    Badge(&'static str, &'static str),
}

fn parse_status_line(raw: &str) -> Option<(StatusKind, String)> {
    let t = raw.trim();
    for (prefix, done) in [
        ("- [x] ", true),
        ("- [X] ", true),
        ("[x] ", true),
        ("[X] ", true),
        ("- [ ] ", false),
        ("[ ] ", false),
    ] {
        if let Some(rest) = t.strip_prefix(prefix) {
            return Some((StatusKind::Check(done), rest.trim().to_string()));
        }
    }
    for (prefix, lbl, tone) in [
        ("✓ ", "OK", "ok"),
        ("✔ ", "OK", "ok"),
        ("PASS ", "PASS", "ok"),
        ("PASS:", "PASS", "ok"),
        ("OK ", "OK", "ok"),
        ("OK:", "OK", "ok"),
        ("✗ ", "FAIL", "err"),
        ("✘ ", "FAIL", "err"),
        ("FAIL ", "FAIL", "err"),
        ("FAIL:", "FAIL", "err"),
        ("ERR ", "ERR", "err"),
        ("ERR:", "ERR", "err"),
        ("ERROR:", "ERR", "err"),
        ("WARN ", "WARN", "warn"),
        ("WARN:", "WARN", "warn"),
        ("TODO:", "TODO", "warn"),
    ] {
        if let Some(rest) = t.strip_prefix(prefix) {
            return Some((StatusKind::Badge(lbl, tone), rest.trim().to_string()));
        }
    }
    None
}

fn parse_kv_line(raw: &str) -> Option<(String, String)> {
    let t = raw.trim();
    if t.is_empty() || t.starts_with("http://") || t.starts_with("https://") {
        return None;
    }
    let idx = t.find(':')?;
    if idx == 0 || idx > 28 {
        return None;
    }
    let after = &t[idx + 1..];
    if after.starts_with("//") || after.starts_with(':') {
        return None;
    }
    let key = t[..idx].trim();
    let val = after.trim();
    if key.is_empty() || val.is_empty() {
        return None;
    }
    // Avoid confusing file paths (`src/a.rs:12`) with KV
    if key.contains('/') || key.contains('\\') {
        return None;
    }
    Some((key.to_string(), val.to_string()))
}

fn looks_like_markdown(raw: &str) -> bool {
    let lines: Vec<&str> = raw.lines().take(50).collect();
    // Pipe table?
    for i in 0..lines.len().saturating_sub(1) {
        if lines[i].contains('|') && is_table_sep_row(lines[i + 1]) {
            return true;
        }
    }
    let mut md_signals = 0usize;
    for l in &lines {
        let t = l.trim_start();
        if t.starts_with("# ") || t.starts_with("## ") || t.starts_with("### ") {
            md_signals += 2;
        } else if t.starts_with("```") {
            md_signals += 2;
        } else if t.contains("**") || (t.contains("](") && t.contains('[')) {
            md_signals += 1;
        }
    }
    md_signals >= 2
}

fn render_json_value(
    ui: &mut egui::Ui,
    id: &str,
    workdir: Option<&Path>,
    val: &Value,
    w: f32,
) -> Option<WidgetRenderEvent> {
    let t = theme();
    let mut ev = None;
    ui.spacing_mut().item_spacing = Vec2::new(0.0, 6.0);

    // Rich dashboard schema: {"metrics": [...], "progress": {...}|[...], "items": [...], "markdown": "..."}
    if let Value::Obj(_) = val {
        let has_dashboard = val.get("metrics").is_some()
            || val.get("progress").is_some()
            || val.get("items").is_some()
            || val.get("markdown").is_some()
            || val.get("md").is_some();
        if has_dashboard {
            if let Some(metrics) = val.get("metrics").and_then(Value::as_arr) {
                for metric in metrics {
                    let label = metric.get_str("label").unwrap_or("");
                    let value = metric.get("value").map(json_scalar_str).unwrap_or_default();
                    let detail = metric.get_str("sub").filter(|detail| !detail.is_empty());
                    let (row, response) = ui.allocate_exact_size(Vec2::new(w, 20.0), Sense::hover());
                    let value_font = f(T_CAPTION);
                    let value = ellipsize(ui.ctx(), &value, value_font.clone(), row.width() * 0.53);
                    let value_width = measure_text_w(ui, &value, value_font.clone());
                    ui.painter().text(
                        egui::pos2(row.left(), row.center().y),
                        Align2::LEFT_CENTER,
                        ellipsize(ui.ctx(), label, f(T_SMALL), (w - value_width - 8.0).max(0.0)),
                        f(T_SMALL),
                        t.muted,
                    );
                    let foreground = match metric.get_str("tone") {
                        Some("warn" | "err" | "error" | "red") => tone_fg(metric.get_str("tone")),
                        _ => t.ink,
                    };
                    ui.painter().text(
                        row.right_center(),
                        Align2::RIGHT_CENTER,
                        value, value_font, foreground,
                    );
                    if let Some(detail) = detail {
                        ui.add(egui::Label::new(RichText::new(detail).font(f(T_CAPTION)).color(t.faint)).wrap());
                    } else if !label.is_empty() {
                        response.on_hover_text(label);
                    }
                }
                ui.add_space(4.0);
            }
            // 2. Progress bars (object or array)
            if let Some(prog) = val.get("progress") {
                let list: Vec<&Value> = match prog {
                    Value::Arr(arr) => arr.iter().collect(),
                    Value::Obj(_) => vec![prog],
                    _ => Vec::new(),
                };
                for p in list {
                    let label = p.get_str("label").unwrap_or("Progress");
                    let done = p
                        .get("done")
                        .or_else(|| p.get("value"))
                        .and_then(|v| match v {
                            Value::Num(n) => Some(*n as f32),
                            _ => None,
                        })
                        .unwrap_or(0.0);
                    let total = p
                        .get("total")
                        .or_else(|| p.get("max"))
                        .and_then(|v| match v {
                            Value::Num(n) => Some(*n as f32),
                            _ => None,
                        })
                        .unwrap_or(100.0)
                        .max(0.0001);
                    let ratio = (done / total).clamp(0.0, 1.0);
                    let pct = (ratio * 100.0).round() as u32;
                    let tone = p.get_str("tone");
                    let bar_col = if tone.is_some() {
                        tone_fg(tone)
                    } else if ratio >= 0.99 {
                        t.ok
                    } else {
                        t.link
                    };
                    let val_txt = if (total - 100.0).abs() < 0.01 && p.get("total").is_none() {
                        format!("{pct}%")
                    } else {
                        format!("{:.0}/{:.0} · {pct}%", done, total)
                    };
                    let (hdr, _) = ui.allocate_exact_size(Vec2::new(w, 18.0), Sense::hover());
                    let vw = measure_text_w(ui, &val_txt, f(T_CAPTION));
                    ui.painter().text(
                        egui::pos2(hdr.min.x, hdr.center().y),
                        Align2::LEFT_CENTER,
                        ellipsize(ui.ctx(), label, f(T_CAPTION), (w - vw - 10.0).max(40.0)),
                        f(T_CAPTION),
                        t.soft,
                    );
                    ui.painter().text(
                        egui::pos2(hdr.max.x, hdr.center().y),
                        Align2::RIGHT_CENTER,
                        &val_txt,
                        f(T_CAPTION),
                        t.muted,
                    );
                    paint_progress_bar(ui, w, ratio, bar_col);
                    ui.add_space(2.0);
                }
            }
            // 3. Structured interactive items
            if let Some(items) = val.get("items").and_then(|v| v.as_arr()) {
                for (idx, it) in items.iter().take(30).enumerate() {
                    let title = it
                        .get_str("title")
                        .or_else(|| it.get_str("label"))
                        .unwrap_or("");
                    let meta = it
                        .get_str("meta")
                        .or_else(|| it.get_str("sub"))
                        .unwrap_or("");
                    let badge = it.get_str("badge");
                    let tone = it.get_str("tone");
                    let file = it.get_str("file");
                    let line = it.get("line").and_then(|v| match v {
                        Value::Num(n) => Some((*n).max(1.0) as usize),
                        _ => None,
                    });
                    let done_bool = it.get("done").and_then(|v| match v {
                        Value::Bool(b) => Some(*b),
                        _ => None,
                    });

                    let row_h = if meta.is_empty() { 28.0 } else { 42.0 };
                    let (r, _) = ui.allocate_exact_size(Vec2::new(w, row_h), Sense::hover());
                    let tip = match (file, line) {
                        (Some(f), Some(ln)) => format!("Open {f}:{ln}"),
                        (Some(f), None) => format!("Open {f}"),
                        _ => format!("{title} (click to copy)"),
                    };
                    let resp = ui
                        .interact(
                            r,
                            ui.make_persistent_id(("w-json-item", id, idx)),
                            Sense::click(),
                        )
                        .on_hover_text(tip)
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    let hov = resp.hovered() || resp.has_focus();
                    if hov {
                        ui.painter()
                            .rect_filled(r, CornerRadius::same(t.r_ctrl), t.hover_side);
                    }
                    let top_y = if meta.is_empty() {
                        r.center().y
                    } else {
                        r.min.y + 13.0
                    };
                    if let Some(done) = done_bool {
                        paint_checkbox(ui.painter(), egui::pos2(r.min.x + 12.0, top_y), done, false);
                    } else {
                        let (_, dot_col) = tone_colors(tone);
                        ui.painter().circle_filled(
                            egui::pos2(r.min.x + 11.0, top_y),
                            3.2,
                            if tone.is_some() { dot_col } else { t.link },
                        );
                    }
                    let mut right_used = 8.0f32;
                    if let Some(b) = badge {
                        let bw = measure_text_w(ui, b, fm(T_CAPTION)) + 12.0;
                        let br = egui::Rect::from_min_size(
                            egui::pos2(r.max.x - bw - 6.0, top_y - 9.0),
                            Vec2::new(bw, 18.0),
                        );
                        let (bg, fg) = tone_colors(tone);
                        ui.painter()
                            .rect_filled(br, CornerRadius::same(t.r_chip.min(4)), bg);
                        ui.painter()
                            .text(br.center(), Align2::CENTER_CENTER, b, fm(T_CAPTION), fg);
                        right_used = bw + 14.0;
                    }
                    let tx = r.min.x + 25.0;
                    let tmax = (r.width() - 25.0 - right_used).max(40.0);
                    let title_col = if done_bool == Some(true) {
                        t.muted
                    } else if hov {
                        t.ink
                    } else {
                        t.soft
                    };
                    ui.painter().text(
                        egui::pos2(tx, top_y),
                        Align2::LEFT_CENTER,
                        ellipsize(ui.ctx(), title, fm(T_MICRO), tmax),
                        fm(T_MICRO),
                        title_col,
                    );
                    if !meta.is_empty() {
                        ui.painter().text(
                            egui::pos2(tx, r.min.y + 30.0),
                            Align2::LEFT_CENTER,
                            ellipsize(ui.ctx(), meta, f(T_CAPTION), (r.width() - 32.0).max(40.0)),
                            f(T_CAPTION),
                            t.faint,
                        );
                    }
                    if resp.clicked() {
                        if let (Some(f), Some(wd)) = (file, workdir) {
                            let full = if Path::new(f).is_absolute() {
                                PathBuf::from(f)
                            } else {
                                wd.join(f)
                            };
                            ev = Some(WidgetRenderEvent::OpenFile(full, f.to_string(), line));
                        } else {
                            ev = Some(WidgetRenderEvent::CopyText(
                                title.to_string(),
                                "item".to_string(),
                            ));
                        }
                    }
                }
            }
            // 4. Optional rich markdown block
            if let Some(md) = val.get_str("markdown").or_else(|| val.get_str("md")) {
                render_widget_markdown(ui, id, md, w);
            }
            return ev;
        }

        // Generic JSON object -> crisp 2-column styled key-value rows
        if let Value::Obj(pairs) = val {
            for (idx, (k, v)) in pairs.iter().take(24).enumerate() {
                let (r, _) = ui.allocate_exact_size(Vec2::new(w, 24.0), Sense::hover());
                let val_s = json_scalar_str(v);
                let val_col = match v {
                    Value::Bool(true) => t.ok,
                    Value::Bool(false) => t.red,
                    Value::Num(_) => t.link_prose,
                    Value::Null => t.faint,
                    _ => t.soft,
                };
                let vw = measure_text_w(ui, &val_s, f(T_CAPTION)).min(w * 0.58);
                ui.painter().text(
                    egui::pos2(r.min.x + 2.0, r.center().y),
                    Align2::LEFT_CENTER,
                    ellipsize(ui.ctx(), k, f(T_CAPTION), (w - vw - 14.0).max(40.0)),
                    f(T_CAPTION),
                    t.muted,
                );
                ui.painter().text(
                    egui::pos2(r.max.x - 2.0, r.center().y),
                    Align2::RIGHT_CENTER,
                    ellipsize(ui.ctx(), &val_s, f(T_CAPTION), vw + 2.0),
                    f(T_CAPTION),
                    val_col,
                );
                if let Some(ratio) = parse_inline_ratio(&val_s) {
                    paint_progress_bar(ui, w, ratio, t.link);
                }
                if idx + 1 < pairs.len().min(24) {
                    let (sep, _) = ui.allocate_exact_size(Vec2::new(w, 1.0), Sense::hover());
                    ui.painter()
                        .rect_filled(sep, CornerRadius::ZERO, with_alpha(t.hair, 90));
                }
            }
            return ev;
        }
    }

    // Generic JSON array
    if let Value::Arr(arr) = val {
        // Array of uniform objects -> mini table (up to 4 cols)
        if let Some(Value::Obj(first_pairs)) = arr.first() {
            let headers: Vec<String> = first_pairs
                .iter()
                .take(4)
                .map(|(k, _)| k.clone())
                .collect();
            if !headers.is_empty() {
                let mut rows = vec![headers.clone()];
                for item in arr.iter().take(20) {
                    let row = headers
                        .iter()
                        .map(|h| item.get(h).map(json_scalar_str).unwrap_or_default())
                        .collect();
                    rows.push(row);
                }
                render_widget_table(ui, &rows, w);
                return ev;
            }
        }
        // Array of scalars -> compact rows
        for (idx, item) in arr.iter().take(30).enumerate() {
            let s = json_scalar_str(item);
            let (r, _) = ui.allocate_exact_size(Vec2::new(w, 24.0), Sense::hover());
            let resp = ui
                .interact(r, ui.make_persistent_id(("w-jarr", id, idx)), Sense::click())
                .on_hover_text(&s)
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            if resp.hovered() {
                ui.painter()
                    .rect_filled(r, CornerRadius::same(t.r_chip), t.hover_side);
            }
            ui.painter()
                .circle_filled(egui::pos2(r.min.x + 8.0, r.center().y), 2.2, t.muted);
            ui.painter().text(
                egui::pos2(r.min.x + 18.0, r.center().y),
                Align2::LEFT_CENTER,
                ellipsize(ui.ctx(), &s, f(T_MICRO), (w - 22.0).max(40.0)),
                f(T_MICRO),
                if resp.hovered() { t.ink } else { t.soft },
            );
            if resp.clicked() {
                ev = Some(WidgetRenderEvent::CopyText(s, "value".to_string()));
            }
        }
    }
    ev
}

fn json_scalar_str(v: &Value) -> String {
    match v {
        Value::Null => "null".to_string(),
        Value::Bool(b) => b.to_string(),
        Value::Num(n) => {
            if (n.fract()).abs() < 1e-9 && n.abs() < 1e15 {
                format!("{:.0}", n)
            } else {
                format!("{:.2}", n)
            }
        }
        Value::Str(s) => s.clone(),
        Value::Arr(a) => format!("{} items", a.len()),
        Value::Obj(o) => format!("{} keys", o.len()),
    }
}

/// Smart auto-renderer for `list` (Live Command) widgets.
pub(super) fn render_widget_list(
    ui: &mut egui::Ui,
    id: &str,
    workdir: &Path,
    ok: bool,
    raw: &str,
    w: f32,
) -> Option<WidgetRenderEvent> {
    let t = theme();
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        ui.label(
            RichText::new("No output")
                .font(f(T_CAPTION))
                .color(t.faint),
        );
        return None;
    }
    if !ok {
        Frame::new()
            .fill(t.err_bg)
            .corner_radius(CornerRadius::same(t.r_ctrl))
            .inner_margin(Margin::symmetric(9, 7))
            .show(ui, |ui| {
                ui.set_width((w - 18.0).max(60.0));
                let shown: String = trimmed.lines().take(12).collect::<Vec<_>>().join("\n");
                ui.add(
                    egui::Label::new(
                        RichText::new(shown)
                            .font(f(T_CAPTION))
                            .color(t.red),
                    )
                    .selectable(true)
                    .wrap(),
                );
            });
        return None;
    }

    // 1. Structured JSON (dashboards, metrics, progress, interactive items, tables, KV)
    if (trimmed.starts_with('{') && trimmed.ends_with('}'))
        || (trimmed.starts_with('[') && trimmed.ends_with(']'))
    {
        if let Ok(val) = json::parse(trimmed) {
            return render_json_value(ui, id, Some(workdir), &val, w);
        }
    }

    let non_empty: Vec<&str> = trimmed
        .lines()
        .map(str::trim_end)
        .filter(|l| !l.trim().is_empty())
        .take(40)
        .collect();
    if non_empty.is_empty() {
        return None;
    }

    // 2. Markdown tables / formatted markdown
    if looks_like_markdown(trimmed) {
        render_widget_markdown(ui, id, trimmed, w);
        return None;
    }

    // 3. Git commit logs (`git log --oneline [--decorate]`)
    let commits: Vec<Option<ParsedCommit>> =
        non_empty.iter().map(|l| parse_commit_line(l)).collect();
    let commit_hits = commits.iter().filter(|c| c.is_some()).count();
    if commit_hits > 0 && commit_hits * 5 >= non_empty.len() * 3 {
        let mut ev = None;
        ui.spacing_mut().item_spacing = Vec2::new(0.0, 2.0);
        for (idx, item) in commits.into_iter().enumerate() {
            let Some(c) = item else { continue };
            let has_refs = !c.refs.is_empty();
            let row_h = if has_refs { 36.0 } else { 25.0 };
            let (r, _) = ui.allocate_exact_size(Vec2::new(w, row_h), Sense::hover());
            let resp = ui
                .interact(
                    r,
                    ui.make_persistent_id(("w-commit", id, idx, &c.sha)),
                    Sense::click(),
                )
                .on_hover_text(format!("{}\nClick to view commit diff", c.subject))
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            let hov = resp.hovered() || resp.has_focus();
            if hov {
                ui.painter()
                    .rect_filled(r, CornerRadius::same(t.r_ctrl), t.hover_side);
            }
            let cy = if has_refs { r.top() + 25.0 } else { r.center().y };
            let sha_font = f(T_CAPTION);
            let left = r.left() + 4.0;
            let sha_w = measure_text_w(ui, &c.sha, sha_font.clone());
            ui.painter().text(
                egui::pos2(left, cy),
                Align2::LEFT_CENTER,
                &c.sha,
                sha_font,
                t.muted,
            );
            let subject_x = left + sha_w + 9.0;
            ui.painter().text(
                egui::pos2(subject_x, cy),
                Align2::LEFT_CENTER,
                ellipsize(ui.ctx(), &c.subject, f(T_SMALL), (r.right() - subject_x - 4.0).max(0.0)),
                f(T_SMALL),
                if hov { t.ink } else { t.soft },
            );
            if has_refs {
                let refs = c.refs.iter().take(3).map(|name| {
                    name.strip_prefix("HEAD -> ").map_or_else(
                        || name.to_string(),
                        |branch| format!("HEAD · {branch}"),
                    )
                }).collect::<Vec<_>>().join("  ·  ");
                let font = f(T_CAPTION);
                ui.painter().text(
                    egui::pos2(subject_x, r.top() + 8.0),
                    Align2::LEFT_CENTER,
                    ellipsize(ui.ctx(), &refs, font.clone(), (r.right() - subject_x - 4.0).max(0.0)),
                    font,
                    t.muted,
                );
            }
            if resp.has_focus() {
                ui_kit::focus_ring(ui, r, t.r_ctrl);
            }
            if resp.clicked() {
                ev = Some(WidgetRenderEvent::OpenCommit(c.sha));
            }
        }
        return ev;
    }

    // 4. Clickable File:Line matches / TODOs / diagnostics
    let fl_items: Vec<Option<ParsedFileLine>> =
        non_empty.iter().map(|l| parse_file_line(l)).collect();
    let fl_hits = fl_items.iter().filter(|f| f.is_some()).count();
    if fl_hits > 0 && fl_hits * 2 >= non_empty.len() {
        let mut ev = None;
        ui.spacing_mut().item_spacing = Vec2::new(0.0, 3.0);
        for (idx, item) in fl_items.into_iter().enumerate() {
            let Some(m) = item else { continue };
            let (r, _) = ui.allocate_exact_size(Vec2::new(w, 42.0), Sense::hover());
            let resp = ui
                .interact(
                    r,
                    ui.make_persistent_id(("w-fl", id, idx, &m.rel, m.line)),
                    Sense::click(),
                )
                .on_hover_text(format!("Open {}:{}\n{}", m.rel, m.line, m.snippet))
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            let hov = resp.hovered() || resp.has_focus();
            if hov {
                ui.painter()
                    .rect_filled(r, CornerRadius::same(t.r_ctrl), t.hover_side);
            }
            let top_y = r.min.y + 12.0;
            // Line 1: file path with its line number and any diagnostic severity.
            let ln_lbl = format!(":{}", m.line);
            let ln_w = measure_text_w(ui, &ln_lbl, f(T_CAPTION)) + 10.0;
            let ln_r = egui::Rect::from_min_size(
                egui::pos2(r.max.x - ln_w - 4.0, top_y - 8.5),
                Vec2::new(ln_w, 17.0),
            );
            ui.painter().text(
                ln_r.center(),
                Align2::CENTER_CENTER,
                &ln_lbl,
                f(T_CAPTION),
                t.muted,
            );
            // Detect semantic keyword badge from snippet (FIXME/BUG/ERROR/TODO/WARN)
            let upper = m.snippet.to_ascii_uppercase();
            let tag: Option<(&str, &str)> = if upper.contains("FIXME") {
                Some(("FIXME", "err"))
            } else if upper.contains("BUG") || upper.contains("ERROR") {
                Some(("ERR", "err"))
            } else if upper.contains("TODO") {
                Some(("TODO", "warn"))
            } else if upper.contains("WARN") {
                Some(("WARN", "warn"))
            } else if upper.contains("HACK") || upper.contains("NOTE") {
                Some(("NOTE", "accent"))
            } else {
                None
            };
            let mut right_edge = ln_r.min.x - 5.0;
            if let Some((tlbl, ttone)) = tag {
                let tw = measure_text_w(ui, tlbl, fm(T_CAPTION)) + 10.0;
                if right_edge - tw > r.min.x + 80.0 {
                    let tr = egui::Rect::from_min_size(
                        egui::pos2(right_edge - tw, top_y - 8.5),
                        Vec2::new(tw, 17.0),
                    );
                    let (bg, fg) = tone_colors(Some(ttone));
                    ui.painter()
                        .rect_filled(tr, CornerRadius::same(t.r_chip.min(4)), bg);
                    ui.painter()
                        .text(tr.center(), Align2::CENTER_CENTER, tlbl, fm(T_CAPTION), fg);
                    right_edge = tr.min.x - 5.0;
                }
            }
            stroke_icon(
                ui.painter(),
                egui::pos2(r.min.x + 11.0, top_y),
                13.0,
                Ico::FileText,
                if hov { t.ink } else { t.muted },
            );
            let name_x = r.min.x + 22.0;
            let name_max = (right_edge - name_x).max(32.0);
            let (dir, base) = match m.rel.rsplit_once('/') {
                Some((d, b)) => (Some(d), b),
                None => (None, m.rel.as_str()),
            };
            let base_disp = ellipsize(ui.ctx(), base, fm(T_CAPTION), name_max);
            let base_w = measure_text_w(ui, &base_disp, fm(T_CAPTION));
            ui.painter().text(
                egui::pos2(name_x, top_y),
                Align2::LEFT_CENTER,
                &base_disp,
                fm(T_CAPTION),
                if hov { t.ink } else { t.soft },
            );
            if let Some(d) = dir {
                let rem_w = name_max - base_w - 6.0;
                if rem_w >= 26.0 {
                    ui.painter().text(
                        egui::pos2(name_x + base_w + 6.0, top_y),
                        Align2::LEFT_CENTER,
                        ellipsize(ui.ctx(), d, f(T_CAPTION), rem_w),
                        f(T_CAPTION),
                        t.faint,
                    );
                }
            }
            // Line 2: syntax-highlighted code snippet
            let snip_w = (r.width() - 26.0).max(40.0);
            let lang = file_lang(Path::new(&m.rel));
            let snip_clean = collapse_ws(&m.snippet);
            let snip_shown = ellipsize(ui.ctx(), &snip_clean, mono(T_MONO_CAPTION), snip_w);
            let mut job = LayoutJob::default();
            for (seg, tok) in hl_segments(&snip_shown, lang) {
                job.append(
                    &seg,
                    0.0,
                    TextFormat {
                        font_id: mono(T_MONO_CAPTION),
                        color: tok.color(t),
                        ..Default::default()
                    },
                );
            }
            let galley = ui.painter().layout_job(job);
            ui.painter().galley(
                egui::pos2(r.min.x + 22.0, r.min.y + 23.0),
                galley,
                t.muted,
            );
            if resp.has_focus() {
                ui_kit::focus_ring(ui, r, t.r_ctrl);
            }
            if resp.clicked() {
                let full = if Path::new(&m.rel).is_absolute() {
                    PathBuf::from(&m.rel)
                } else {
                    workdir.join(&m.rel)
                };
                ev = Some(WidgetRenderEvent::OpenFile(full, m.rel, Some(m.line)));
            }
        }
        return ev;
    }

    // 5. Status / checklist lines
    let status_items: Vec<Option<(StatusKind, String)>> =
        non_empty.iter().map(|l| parse_status_line(l)).collect();
    let status_hits = status_items.iter().filter(|s| s.is_some()).count();
    if status_hits > 0 && status_hits * 2 >= non_empty.len() {
        let mut ev = None;
        ui.spacing_mut().item_spacing = Vec2::new(0.0, 2.0);
        for (idx, item) in status_items.into_iter().enumerate() {
            let Some((kind, text)) = item else { continue };
            let (r, _) = ui.allocate_exact_size(Vec2::new(w, 26.0), Sense::hover());
            let resp = ui
                .interact(r, ui.make_persistent_id(("w-stat", id, idx)), Sense::click())
                .on_hover_text(&text)
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            if resp.hovered() {
                ui.painter()
                    .rect_filled(r, CornerRadius::same(t.r_ctrl), t.hover_side);
            }
            let tx = match kind {
                StatusKind::Check(done) => {
                    paint_checkbox(ui.painter(), egui::pos2(r.min.x + 12.0, r.center().y), done, false);
                    r.min.x + 26.0
                }
                StatusKind::Badge(lbl, tone) => {
                    let bw = measure_text_w(ui, lbl, fm(T_CAPTION)) + 10.0;
                    let br = egui::Rect::from_min_size(
                        egui::pos2(r.min.x + 4.0, r.center().y - 8.5),
                        Vec2::new(bw, 17.0),
                    );
                    let (bg, fg) = tone_colors(Some(tone));
                    ui.painter()
                        .rect_filled(br, CornerRadius::same(t.r_chip.min(4)), bg);
                    ui.painter()
                        .text(br.center(), Align2::CENTER_CENTER, lbl, fm(T_CAPTION), fg);
                    br.max.x + 7.0
                }
            };
            ui.painter().text(
                egui::pos2(tx, r.center().y),
                Align2::LEFT_CENTER,
                ellipsize(ui.ctx(), &text, f(T_MICRO), (r.max.x - tx - 4.0).max(40.0)),
                f(T_MICRO),
                if resp.hovered() { t.ink } else { t.soft },
            );
            if resp.clicked() {
                ev = Some(WidgetRenderEvent::CopyText(text, "line".to_string()));
            }
        }
        return ev;
    }

    // 6. Key: Value metric rows (with automatic inline progress bars for `%` or `N/M`)
    let kv_items: Vec<Option<(String, String)>> =
        non_empty.iter().map(|l| parse_kv_line(l)).collect();
    let kv_hits = kv_items.iter().filter(|k| k.is_some()).count();
    if kv_hits >= 2 && kv_hits * 2 >= non_empty.len() {
        ui.spacing_mut().item_spacing = Vec2::new(0.0, 4.0);
        let valid: Vec<(String, String)> = kv_items.into_iter().flatten().collect();
        for (idx, (k, v)) in valid.iter().enumerate() {
            let (r, _) = ui.allocate_exact_size(Vec2::new(w, 22.0), Sense::hover());
            let vw = measure_text_w(ui, v, f(T_CAPTION)).min(w * 0.62);
            ui.painter().text(
                egui::pos2(r.min.x + 2.0, r.center().y),
                Align2::LEFT_CENTER,
                ellipsize(ui.ctx(), k, f(T_CAPTION), (w - vw - 12.0).max(40.0)),
                f(T_CAPTION),
                t.muted,
            );
            ui.painter().text(
                egui::pos2(r.max.x - 2.0, r.center().y),
                Align2::RIGHT_CENTER,
                ellipsize(ui.ctx(), v, f(T_CAPTION), vw + 2.0),
                f(T_CAPTION),
                t.ink,
            );
            if let Some(ratio) = parse_inline_ratio(v) {
                paint_progress_bar(ui, w, ratio, t.link);
            }
            if idx + 1 < valid.len() {
                let (sep, _) = ui.allocate_exact_size(Vec2::new(w, 1.0), Sense::hover());
                ui.painter()
                    .rect_filled(sep, CornerRadius::ZERO, with_alpha(t.hair, 90));
            }
        }
        return None;
    }

    // 7. Clean styled fallback rows (hoverable, click-to-copy)
    let mut ev = None;
    ui.spacing_mut().item_spacing = Vec2::new(0.0, 2.0);
    for (idx, l) in non_empty.iter().enumerate() {
        let (r, _) = ui.allocate_exact_size(Vec2::new(w, 22.0), Sense::hover());
        let resp = ui
            .interact(r, ui.make_persistent_id(("w-line", id, idx)), Sense::click())
            .on_hover_text(format!("{l}\nClick to copy"))
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        if resp.hovered() {
            ui.painter()
                .rect_filled(r, CornerRadius::same(t.r_chip), t.hover_side);
        }
        ui.painter().text(
            egui::pos2(r.min.x + 4.0, r.center().y),
            Align2::LEFT_CENTER,
            ellipsize(ui.ctx(), l, f(T_CAPTION), (w - 8.0).max(40.0)),
            f(T_CAPTION),
            if resp.hovered() { t.ink } else { t.soft },
        );
        if resp.clicked() {
            ev = Some(WidgetRenderEvent::CopyText(
                (*l).to_string(),
                "line".to_string(),
            ));
        }
    }
    ev
}
