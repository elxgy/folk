// Virtualized file viewer with cached width-bucket wrap, syntax highlighting, and Ctrl+F search.
use super::render::hl_segments;
use super::theme::*;
use super::FolkApp;
use eframe::egui::text::{LayoutJob, TextFormat};
use eframe::egui::{
    self, Align, Align2, CornerRadius, Frame, Margin, RichText, Sense, Stroke, Vec2,
};
use std::fs;
use std::path::{Path, PathBuf};

pub(crate) const FILE_VIEW_MAX_BYTES: usize = 300_000;
pub(crate) const FILE_VIEW_MAX_LINES: usize = 6_000;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct DisplayLine {
    /// Visual gutter number: 1-based source line (or new/old line in diffs); `None` on hunk/header/wrapped continuation rows.
    pub(crate) line_no: Option<usize>,
    /// Underlying logical line number (propagated across wrapped continuations so line selection highlights all wrapped rows).
    pub(crate) logical_line: Option<usize>,
    pub(crate) show_line_no: bool,
    pub(crate) segs: Vec<(String, SynTok)>,
    /// Diff styling: 0 normal, 1 added (+), -1 removed (-), 2 hunk header (@@).
    pub(crate) diff_kind: i8,
}

pub(crate) struct FileView {
    pub(crate) path: PathBuf,
    pub(crate) rel: String,
    pub(crate) text: String,
    pub(crate) lines: usize,
    pub(crate) bytes: usize,
    pub(crate) truncated: bool,
    pub(crate) error: Option<String>,
    pub(crate) wrap: bool,
    pub(crate) is_diff: bool,
    pub(crate) diff_text: Option<String>,
    pub(crate) sel_start: Option<usize>,
    pub(crate) sel_end: Option<usize>,
    /// Cached display lines keyed by `(max_chars_bucket, wrap, is_diff)`.
    pub(crate) wrapped_cache: Option<(u32, bool, bool, Vec<DisplayLine>)>,
    pub(crate) search_open: bool,
    pub(crate) search_query: String,
    pub(crate) search_focus: bool,
    pub(crate) search_idx: usize,
    pub(crate) search_scroll_to: bool,
}

fn fetch_git_diff_text(workdir: &Path, rel: &str) -> Option<String> {
    let run = |args: &[&str]| -> Option<String> {
        let out = std::process::Command::new("git")
            .arg("-C")
            .arg(workdir)
            .args(args)
            .stdin(std::process::Stdio::null())
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        let s = String::from_utf8_lossy(&out.stdout).to_string();
        (!s.trim().is_empty()).then_some(s)
    };
    if let Some(d) = run(&["diff", "--", rel]) {
        return Some(d);
    }
    if let Some(d) = run(&["diff", "--cached", "--", rel]) {
        return Some(d);
    }
    // Check if untracked file and synthesize an addition diff.
    let untracked = std::process::Command::new("git")
        .arg("-C")
        .arg(workdir)
        .args(["ls-files", "--others", "--exclude-standard", "--", rel])
        .stdin(std::process::Stdio::null())
        .output()
        .ok()
        .map(|o| !String::from_utf8_lossy(&o.stdout).trim().is_empty())
        .unwrap_or(false);
    if untracked {
        let full = workdir.join(rel);
        if let Ok(raw) = fs::read_to_string(&full) {
            let mut out = format!("@@ -0,0 +1,{} @@ (new file)\n", raw.lines().count());
            for l in raw.lines().take(FILE_VIEW_MAX_LINES) {
                out.push('+');
                out.push_str(l);
                out.push('\n');
            }
            return Some(out);
        }
    }
    None
}

pub(crate) fn load_diff_view(workdir: &Path, rel: &str) -> FileView {
    let full = workdir.join(rel);
    let mut fv = load_file_view(&full, rel);
    if let Some(d) = fetch_git_diff_text(workdir, rel) {
        fv.diff_text = Some(d);
        fv.is_diff = true;
        fv.error = None;
        fv.wrapped_cache = None;
    } else if fv.error.is_none() {
        fv.diff_text = None;
        fv.is_diff = false;
    }
    fv
}

pub(crate) fn load_file_view(path: &Path, rel: &str) -> FileView {
    let bytes = match fs::metadata(path) {
        Ok(m) => m.len() as usize,
        Err(e) => {
            return FileView {
                path: path.to_path_buf(),
                rel: rel.to_string(),
                text: String::new(),
                lines: 0,
                bytes: 0,
                truncated: false,
                error: Some(format!("cannot open {}: {}", path.display(), e)),
                wrap: false,
                is_diff: false,
                diff_text: None,
                sel_start: None,
                sel_end: None,
                wrapped_cache: None,
                search_open: false,
                search_query: String::new(),
                search_focus: false,
                search_idx: 0,
                search_scroll_to: false,
            }
        }
    };
    match fs::read(path) {
        Ok(raw) => {
            let has_nul = raw.iter().take(8192).any(|b| *b == 0);
            let mut text = match String::from_utf8(raw) {
                Ok(t) if !has_nul => t,
                _ => {
                    return FileView {
                        path: path.to_path_buf(),
                        rel: rel.to_string(),
                        text: String::new(),
                        lines: 0,
                        bytes,
                        truncated: false,
                        error: Some(format!(
                            "Binary or non-UTF-8 file — preview unavailable ({})",
                            fmt_size(bytes)
                        )),
                        wrap: false,
                        is_diff: false,
                        diff_text: None,
                        sel_start: None,
                        sel_end: None,
                        wrapped_cache: None,
                        search_open: false,
                        search_query: String::new(),
                        search_focus: false,
                        search_idx: 0,
                        search_scroll_to: false,
                    }
                }
            };
            let mut truncated = false;
            if text.lines().count() > FILE_VIEW_MAX_LINES {
                let kept: Vec<&str> = text.lines().take(FILE_VIEW_MAX_LINES).collect();
                text = kept.join("\n");
                truncated = true;
            }
            if text.len() > FILE_VIEW_MAX_BYTES {
                let mut end = FILE_VIEW_MAX_BYTES;
                while end > 0 && !text.is_char_boundary(end) {
                    end -= 1;
                }
                text.truncate(end);
                truncated = true;
            }
            FileView {
                path: path.to_path_buf(),
                rel: rel.to_string(),
                lines: text.lines().count(),
                text,
                bytes,
                truncated,
                error: None,
                wrap: false,
                is_diff: false,
                diff_text: None,
                sel_start: None,
                sel_end: None,
                wrapped_cache: None,
                search_open: false,
                search_query: String::new(),
                search_focus: false,
                search_idx: 0,
                search_scroll_to: false,
            }
        }
        Err(e) => FileView {
            path: path.to_path_buf(),
            rel: rel.to_string(),
            text: String::new(),
            lines: 0,
            bytes,
            truncated: false,
            error: Some(format!("cannot read {}: {}", path.display(), e)),
            wrap: false,
            is_diff: false,
            diff_text: None,
            sel_start: None,
            sel_end: None,
            wrapped_cache: None,
            search_open: false,
            search_query: String::new(),
            search_focus: false,
            search_idx: 0,
            search_scroll_to: false,
        },
    }
}

pub(crate) fn file_lang(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
    {
        Some("rs") => "rust",
        Some("py") => "python",
        Some("js" | "mjs" | "cjs") => "js",
        Some("ts" | "mts" | "cts") => "ts",
        Some("tsx") => "tsx",
        Some("jsx") => "jsx",
        Some("sh" | "bash" | "zsh") => "sh",
        Some("toml") => "toml",
        Some("json") => "json",
        Some("md" | "markdown") => "md",
        Some("yaml" | "yml") => "yaml",
        Some("c" | "h") => "c",
        Some("cpp" | "cc" | "hpp") => "cpp",
        Some("go") => "go",
        Some("css") => "css",
        Some("html" | "htm") => "html",
        _ => "",
    }
}

/// Split highlighted segments into fixed-width visual rows when `wrap` is enabled.
#[cfg(test)]
pub(crate) fn build_display_lines(
    text: &str,
    lang: &str,
    wrap: bool,
    max_chars: usize,
) -> Vec<DisplayLine> {
    build_display_lines_mode(text, lang, wrap, max_chars, false)
}

fn parse_hunk_starts(line: &str) -> Option<(usize, usize)> {
    // Format: @@ -old_start[,old_count] +new_start[,new_count] @@ ...
    let rest = line.strip_prefix("@@ ")?;
    let mut parts = rest.split_whitespace();
    let old_part = parts.next()?.strip_prefix('-')?;
    let new_part = parts.next()?.strip_prefix('+')?;
    let old_start = old_part.split(',').next()?.parse::<usize>().ok()?;
    let new_start = new_part.split(',').next()?.parse::<usize>().ok()?;
    Some((old_start, new_start))
}

fn expand_tabs(s: &str) -> String {
    if !s.contains('\t') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len() + 8);
    let mut col = 0usize;
    for ch in s.chars() {
        if ch == '\t' {
            let spaces = 4 - (col % 4);
            for _ in 0..spaces {
                out.push(' ');
            }
            col += spaces;
        } else {
            out.push(ch);
            col += 1;
        }
    }
    out
}

pub(crate) fn build_display_lines_mode(
    text: &str,
    lang: &str,
    wrap: bool,
    max_chars: usize,
    is_diff: bool,
) -> Vec<DisplayLine> {
    let cap = max_chars.max(20);
    let mut out = Vec::new();
    let mut old_ln: usize = 0;
    let mut new_ln: usize = 0;
    let mut in_hunk = false;
    for (idx, raw_line) in text.lines().enumerate() {
        let line = expand_tabs(raw_line);
        let diff_kind: i8 = if !is_diff {
            0
        } else if line.starts_with("@@") {
            2
        } else if line.starts_with('+') && !line.starts_with("+++") {
            1
        } else if line.starts_with('-') && !line.starts_with("---") {
            -1
        } else {
            0
        };
        let logical_line: Option<usize> = if !is_diff {
            Some(idx + 1)
        } else {
            match diff_kind {
                2 => {
                    if let Some((o, n)) = parse_hunk_starts(&line) {
                        old_ln = o;
                        new_ln = n;
                        in_hunk = true;
                    }
                    None
                }
                1 if in_hunk => {
                    let n = new_ln;
                    new_ln += 1;
                    Some(n)
                }
                -1 if in_hunk => {
                    let o = old_ln;
                    old_ln += 1;
                    Some(o)
                }
                0 if in_hunk
                    && !(line.starts_with("diff ")
                        || line.starts_with("index ")
                        || line.starts_with("---")
                        || line.starts_with("+++")) =>
                {
                    let n = new_ln;
                    old_ln += 1;
                    new_ln += 1;
                    Some(n)
                }
                _ => None,
            }
        };
        let segs: Vec<(String, SynTok)> = if is_diff {
            match diff_kind {
                1 => {
                    let mut s = vec![("+".to_string(), SynTok::DiffAdd)];
                    if let Some(rest) = line.strip_prefix('+') {
                        s.extend(hl_segments(rest, lang));
                    }
                    s
                }
                -1 => {
                    let mut s = vec![("-".to_string(), SynTok::DiffDel)];
                    if let Some(rest) = line.strip_prefix('-') {
                        s.extend(hl_segments(rest, lang));
                    }
                    s
                }
                2 => vec![(line.clone(), SynTok::DiffHunk)],
                _ => {
                    if line.starts_with("diff ")
                        || line.starts_with("index ")
                        || line.starts_with("---")
                        || line.starts_with("+++")
                    {
                        vec![(line.clone(), SynTok::Comment)]
                    } else if let Some(rest) = line.strip_prefix(' ') {
                        let mut s = vec![(" ".to_string(), SynTok::Comment)];
                        s.extend(hl_segments(rest, lang));
                        s
                    } else {
                        vec![(line.clone(), SynTok::Plain)]
                    }
                }
            }
        } else {
            hl_segments(&line, lang)
        };
        if !wrap || line.chars().count() <= cap {
            out.push(DisplayLine {
                line_no: logical_line,
                logical_line,
                show_line_no: logical_line.is_some(),
                segs,
                diff_kind,
            });
            continue;
        }
        let mut cur_segs: Vec<(String, SynTok)> = Vec::new();
        let mut cur_len = 0usize;
        let mut first = true;
        for (seg_text, tok) in segs {
            let mut rem = seg_text.as_str();
            while !rem.is_empty() {
                let space = cap.saturating_sub(cur_len);
                if space == 0 {
                    out.push(DisplayLine {
                        line_no: if first { logical_line } else { None },
                        logical_line,
                        show_line_no: first && logical_line.is_some(),
                        segs: std::mem::take(&mut cur_segs),
                        diff_kind,
                    });
                    first = false;
                    cur_len = 0;
                    continue;
                }
                let rem_chars = rem.chars().count();
                if rem_chars <= space {
                    cur_segs.push((rem.to_string(), tok));
                    cur_len += rem_chars;
                    break;
                }
                let split_at = rem
                    .char_indices()
                    .nth(space)
                    .map(|(b, _)| b)
                    .unwrap_or(rem.len());
                let (head, tail) = rem.split_at(split_at);
                if !head.is_empty() {
                    cur_segs.push((head.to_string(), tok));
                }
                out.push(DisplayLine {
                    line_no: if first { logical_line } else { None },
                    logical_line,
                    show_line_no: first && logical_line.is_some(),
                    segs: std::mem::take(&mut cur_segs),
                    diff_kind,
                });
                first = false;
                cur_len = 0;
                rem = tail;
            }
        }
        if !cur_segs.is_empty() || first {
            out.push(DisplayLine {
                line_no: if first { logical_line } else { None },
                logical_line,
                show_line_no: first && logical_line.is_some(),
                segs: cur_segs,
                diff_kind,
            });
        }
    }
    if out.is_empty() && !text.is_empty() {
        out.push(DisplayLine {
            line_no: Some(1),
            logical_line: Some(1),
            show_line_no: true,
            segs: Vec::new(),
            diff_kind: 0,
        });
    }
    out
}

pub(crate) fn search_match_rows(lines: &[DisplayLine], query: &str) -> Vec<usize> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return Vec::new();
    }
    lines
        .iter()
        .enumerate()
        .filter_map(|(i, dl)| {
            let mut flat = String::new();
            for (s, _) in &dl.segs {
                flat.push_str(s);
            }
            if flat.to_lowercase().contains(&q) {
                Some(i)
            } else {
                None
            }
        })
        .collect()
}

impl FolkApp {
    pub(crate) fn file_view_page(&mut self, ui: &mut egui::Ui) {
        let Some(fv) = self.open_file.as_ref() else {
            return;
        };
        let rel = fv.rel.clone();
        let path_buf = fv.path.clone();
        let path_str = path_buf.display().to_string();
        let lines_count = fv.lines;
        let bytes = fv.bytes;
        let truncated = fv.truncated;
        let error = fv.error.clone();
        let mut wrap = fv.wrap;
        let mut is_diff = fv.is_diff;
        let has_diff = fv.diff_text.is_some();
        let diff_counts = fv.diff_text.as_deref().map(|d| {
            let (mut adds, mut dels) = (0usize, 0usize);
            for line in d.lines() {
                if line.starts_with('+') && !line.starts_with("+++") {
                    adds += 1;
                } else if line.starts_with('-') && !line.starts_with("---") {
                    dels += 1;
                }
            }
            (adds, dels)
        });
        let sel_range = match (fv.sel_start, fv.sel_end) {
            (Some(a), Some(b)) => Some((a.min(b), a.max(b))),
            (Some(a), None) | (None, Some(a)) => Some((a, a)),
            _ => None,
        };
        let mut search_open = fv.search_open;
        let mut close = false;
        let mut copy = false;
        let mut toggle_wrap = false;
        let mut toggle_search = false;
        let mut toggle_diff = false;
        let mut cite_selection: Option<String> = None;
        let mut clicked_line: Option<(usize, bool)> = None;
        let mut step_match: isize = 0;

        egui::CentralPanel::default()
            .frame(Frame::new().fill(theme().bg).inner_margin(Margin::ZERO))
            .show(ui, |ui| {
                // Header bar
                let w = ui.available_width();
                let (hrect, _) = ui.allocate_exact_size(Vec2::new(w, 48.0), Sense::hover());
                let hy = hrect.center().y;
                ui.painter().line_segment(
                    [
                        egui::pos2(hrect.min.x, hrect.max.y - 0.5),
                        egui::pos2(hrect.max.x, hrect.max.y - 0.5),
                    ],
                    Stroke::new(1.0, theme().hair),
                );
                let close_zone = egui::Rect::from_center_size(
                    egui::pos2(hrect.max.x - 28.0, hy),
                    Vec2::splat(32.0),
                );
                let copy_zone = egui::Rect::from_center_size(
                    egui::pos2(hrect.max.x - 64.0, hy),
                    Vec2::splat(32.0),
                );
                let search_zone = egui::Rect::from_center_size(
                    egui::pos2(hrect.max.x - 100.0, hy),
                    Vec2::splat(32.0),
                );
                let wrap_zone = egui::Rect::from_center_size(
                    egui::pos2(hrect.max.x - 136.0, hy),
                    Vec2::splat(32.0),
                );

                let meta = if is_diff {
                    match diff_counts {
                        Some((0, 0)) | None => String::new(),
                        Some((adds, dels)) => format!("+{adds}  -{dels}"),
                    }
                } else if truncated {
                    format!(
                        "{} lines · {} · truncated",
                        fmt_k(lines_count),
                        fmt_size(bytes)
                    )
                } else {
                    format!("{} lines · {}", fmt_k(lines_count), fmt_size(bytes))
                };
                let show_meta = error.is_none() && !meta.is_empty() && hrect.width() >= 520.0;
                let meta_w = if show_meta {
                    measure_text_w(ui, &meta, f(T_MICRO))
                } else {
                    0.0
                };
                let cite_label = sel_range.map(|(a, b)| {
                    if a == b {
                        format!("Cite L{a}")
                    } else {
                        format!("Cite L{a}-L{b}")
                    }
                });
                let cite_w = cite_label
                    .as_deref()
                    .map(|lbl| measure_text_w(ui, lbl, fm(T_MICRO)) + 26.0)
                    .unwrap_or(0.0);
                let toggle_w = if has_diff { 96.0 } else { 0.0 };
                let revert_w = if is_diff && error.is_none() && !rel.starts_with("patch:") && !rel.starts_with("wt-") {
                    62.0
                } else {
                    0.0
                };
                let mut request_revert = false;
                let right_extra = cite_w
                    + toggle_w
                    + revert_w
                    + if cite_w > 0.0 || toggle_w > 0.0 || revert_w > 0.0 {
                        20.0
                    } else {
                        0.0
                    };
                let title_max = (hrect.width() - 180.0 - meta_w - 24.0 - right_extra).max(80.0);
                // Real path breadcrumbs collapsing leading dirs to `…` when narrow.
                let parts: Vec<&str> = rel.split('/').filter(|p| !p.is_empty()).collect();
                let mut crumbs_x = hrect.min.x + 20.0;
                let crumb_font = f(T_SMALL);
                let leaf_font = fm(T_SMALL);
                if parts.len() <= 1 {
                    let shown_rel = ellipsize(ui.ctx(), &rel, leaf_font.clone(), title_max);
                    ui.painter().text(
                        egui::pos2(crumbs_x, hy),
                        Align2::LEFT_CENTER,
                        shown_rel,
                        leaf_font,
                        theme().ink,
                    );
                } else {
                    let mut display_parts: Vec<String> = parts.iter().map(|s| (*s).to_string()).collect();
                    let calc_w = |ps: &[String]| -> f32 {
                        let mut sum = 0.0f32;
                        for (i, p) in ps.iter().enumerate() {
                            let fn_id = if i + 1 == ps.len() { leaf_font.clone() } else { crumb_font.clone() };
                            sum += measure_text_w(ui, p, fn_id);
                            if i + 1 < ps.len() {
                                sum += 18.0;
                            }
                        }
                        sum
                    };
                    while display_parts.len() > 2 && calc_w(&display_parts) > title_max {
                        if display_parts[0] == "…" {
                            display_parts.remove(1);
                        } else {
                            display_parts[0] = "…".to_string();
                        }
                    }
                    let n_parts = display_parts.len();
                    for (i, p) in display_parts.iter().enumerate() {
                        let is_last = i + 1 == n_parts;
                        let fn_id = if is_last { leaf_font.clone() } else { crumb_font.clone() };
                        let col = if is_last { theme().ink } else { theme().muted };
                        let rem_w = (hrect.min.x + 20.0 + title_max - crumbs_x).max(32.0);
                        let shown = if is_last {
                            ellipsize(ui.ctx(), p, fn_id.clone(), rem_w)
                        } else {
                            p.clone()
                        };
                        let pw = measure_text_w(ui, &shown, fn_id.clone());
                        ui.painter().text(
                            egui::pos2(crumbs_x, hy),
                            Align2::LEFT_CENTER,
                            shown,
                            fn_id,
                            col,
                        );
                        crumbs_x += pw;
                        if !is_last {
                            stroke_icon(
                                ui.painter(),
                                egui::pos2(crumbs_x + 9.0, hy),
                                12.0,
                                Ico::ChevRight,
                                theme().faint,
                            );
                            crumbs_x += 18.0;
                        }
                    }
                }
                let mut rx = wrap_zone.min.x - 10.0;
                if let Some(lbl) = cite_label.as_deref() {
                    let cr = egui::Rect::from_min_size(
                        egui::pos2(rx - cite_w, hy - 14.0),
                        Vec2::new(cite_w, 28.0),
                    );
                    let cresp = ui
                        .interact(cr, ui.make_persistent_id("fv-cite"), Sense::click())
                        .on_hover_text("Insert line citation into composer")
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    ui.painter().rect(
                        cr,
                        CornerRadius::same(theme().r_ctrl),
                        if cresp.hovered() || cresp.has_focus() { theme().send_hover } else { theme().link },
                        Stroke::NONE,
                        egui::StrokeKind::Inside,
                    );
                    paint_top_sheen(ui.painter(), cr, theme().r_ctrl);
                    ui.painter().text(
                        cr.center(),
                        Align2::CENTER_CENTER,
                        lbl,
                        fm(T_MICRO),
                        theme().primary_fg,
                    );
                    if cresp.has_focus() {
                        focus_ring_color(ui, cr, theme().r_ctrl, theme().primary_fg);
                    }
                    if cresp.clicked() {
                        if let Some((a, b)) = sel_range {
                            let tag = if a == b {
                                format!("@{rel}:L{a} ")
                            } else {
                                format!("@{rel}:L{a}-L{b} ")
                            };
                            cite_selection = Some(tag);
                        }
                    }
                    rx = cr.min.x - 8.0;
                }
                if has_diff {
                    let seg_r = egui::Rect::from_min_size(
                        egui::pos2(rx - toggle_w, hy - 14.0),
                        Vec2::new(toggle_w, 28.0),
                    );
                    ui.painter().rect(
                        seg_r,
                        CornerRadius::same(theme().r_ctrl),
                        theme().raised,
                        Stroke::new(1.0, theme().hair),
                        egui::StrokeKind::Inside,
                    );
                    let half = seg_r.width() * 0.5;
                    let file_r = egui::Rect::from_min_max(
                        egui::pos2(seg_r.min.x + 2.0, seg_r.min.y + 2.0),
                        egui::pos2(seg_r.min.x + half - 1.0, seg_r.max.y - 2.0),
                    );
                    let diff_r = egui::Rect::from_min_max(
                        egui::pos2(seg_r.min.x + half + 1.0, seg_r.min.y + 2.0),
                        egui::pos2(seg_r.max.x - 2.0, seg_r.max.y - 2.0),
                    );
                    let fresp = ui
                        .interact(file_r, ui.make_persistent_id("fv-seg-file"), Sense::click())
                        .on_hover_text("View full file")
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    let dresp = ui
                        .interact(diff_r, ui.make_persistent_id("fv-seg-diff"), Sense::click())
                        .on_hover_text("View unified diff")
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    if !is_diff || fresp.hovered() {
                        ui.painter().rect_filled(
                            file_r,
                            CornerRadius::same(theme().r_chip),
                            if !is_diff { theme().sel_side } else { theme().hover_side },
                        );
                    }
                    if is_diff || dresp.hovered() {
                        ui.painter().rect_filled(
                            diff_r,
                            CornerRadius::same(theme().r_chip),
                            if is_diff { theme().sel_side } else { theme().hover_side },
                        );
                    }
                    ui.painter().text(
                        file_r.center(),
                        Align2::CENTER_CENTER,
                        "File",
                        if !is_diff { fm(T_CAPTION) } else { f(T_CAPTION) },
                        if !is_diff || fresp.hovered() { theme().ink } else { theme().muted },
                    );
                    ui.painter().text(
                        diff_r.center(),
                        Align2::CENTER_CENTER,
                        "Diff",
                        if is_diff { fm(T_CAPTION) } else { f(T_CAPTION) },
                        if is_diff || dresp.hovered() { theme().ink } else { theme().muted },
                    );
                    if fresp.has_focus() {
                        focus_ring(ui, file_r, theme().r_chip);
                    }
                    if dresp.has_focus() {
                        focus_ring(ui, diff_r, theme().r_chip);
                    }
                    if fresp.clicked() && is_diff {
                        toggle_diff = true;
                    } else if dresp.clicked() && !is_diff {
                        toggle_diff = true;
                    }
                    rx = seg_r.min.x - 10.0;
                }
                if revert_w > 0.0 {
                    let rr = egui::Rect::from_min_size(
                        egui::pos2(rx - revert_w, hy - 14.0),
                        Vec2::new(revert_w, 28.0),
                    );
                    let rresp = ui
                        .interact(rr, ui.make_persistent_id("fv-revert"), Sense::click())
                        .on_hover_text("Revert changes to this file (saves checkpoint)")
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    ui.painter().rect(
                        rr,
                        CornerRadius::same(theme().r_ctrl),
                        if rresp.hovered() || rresp.has_focus() {
                            theme().hover_side
                        } else {
                            theme().raised
                        },
                        Stroke::new(
                            1.0,
                            if rresp.hovered() {
                                theme().red
                            } else {
                                theme().hair
                            },
                        ),
                        egui::StrokeKind::Inside,
                    );
                    ui.painter().text(
                        rr.center(),
                        Align2::CENTER_CENTER,
                        "Revert",
                        f(T_CAPTION),
                        if rresp.hovered() { theme().red } else { theme().soft },
                    );
                    if rresp.clicked() {
                        request_revert = true;
                    }
                    rx = rr.min.x - 10.0;
                }
                if show_meta {
                    ui.painter().text(
                        egui::pos2(rx, hy),
                        Align2::RIGHT_CENTER,
                        meta,
                        f(T_MICRO),
                        if truncated { theme().warn } else { theme().faint },
                    );
                }

                let btn = |ui: &mut egui::Ui,
                           salt: &str,
                           zone: egui::Rect,
                           icon: Ico,
                           active: bool,
                           enabled: bool,
                           tip: &str|
                 -> bool {
                    let resp = ui
                        .interact(
                            zone,
                            ui.make_persistent_id(("fv-btn", salt)),
                            if enabled { Sense::click() } else { Sense::hover() },
                        )
                        .on_hover_text(tip);
                    let resp = if enabled {
                        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
                    } else {
                        resp
                    };
                    if enabled && (active || resp.hovered() || resp.has_focus()) {
                        ui.painter().rect(
                            zone,
                            CornerRadius::same(theme().r_ctrl),
                            if active { theme().sel_side } else { theme().hover_side },
                            Stroke::NONE,
                            egui::StrokeKind::Inside,
                        );
                    }
                    stroke_icon(
                        ui.painter(),
                        zone.center(),
                        18.0,
                        icon,
                        if !enabled {
                            theme().faint
                        } else if active || resp.hovered() || resp.has_focus() {
                            theme().ink
                        } else {
                            theme().muted
                        },
                    );
                    if enabled && resp.has_focus() {
                        focus_ring(ui, zone, theme().r_ctrl);
                    }
                    enabled && resp.clicked()
                };
                let ok = error.is_none();
                if btn(
                    ui,
                    "wrap",
                    wrap_zone,
                    Ico::Wrap,
                    wrap,
                    ok,
                    if wrap { "Disable line wrap" } else { "Wrap long lines" },
                ) {
                    toggle_wrap = true;
                }
                if btn(ui, "search", search_zone, Ico::Search, search_open, ok, "Find in file (Ctrl+F)") {
                    toggle_search = true;
                }
                if btn(
                    ui,
                    "copy",
                    copy_zone,
                    Ico::Copy,
                    false,
                    ok,
                    if is_diff { "Copy diff" } else { "Copy file text" },
                ) {
                    copy = true;
                }
                if btn(ui, "close", close_zone, Ico::X, false, true, "Close file (Esc)") {
                    close = true;
                }
                if request_revert {
                    let status = self
                        .git_status
                        .as_ref()
                        .and_then(|g| g.changed.iter().find(|c| c.rel == rel))
                        .map(|c| c.status.clone())
                        .unwrap_or_else(|| "M".to_string());
                    self.confirm_revert = Some((rel.clone(), status));
                }

                if let Some(err) = error {
                    ui.add_space(28.0);
                    ui.horizontal(|ui| {
                        ui.add_space(24.0);
                        ui.add(
                            egui::Label::new(RichText::new(err).font(f(T_SMALL)).color(theme().muted))
                                .selectable(true)
                                .wrap(),
                        );
                    });
                    return;
                }

                // Apply wrap/diff toggles before computing bucket so changes don't lag 1 frame.
                if toggle_wrap {
                    wrap = !wrap;
                }
                if toggle_diff && has_diff {
                    is_diff = !is_diff;
                }
                // Compute / reuse cached display lines.
                let code_font = mono(T_MONO);
                let char_w = ui.ctx().fonts_mut(|fv| {
                    fv.layout("M".to_string(), code_font.clone(), theme().ink, f32::INFINITY)
                        .size()
                        .x
                        .max(6.0)
                });
                let row_h = ui.ctx().fonts_mut(|fv| fv.row_height(&code_font)).max(16.0) * 1.18;
                let digits = lines_count.max(1).to_string().len().max(3);
                let gutter_w = digits as f32 * char_w + 26.0;
                let avail_code_w = (ui.available_width() - gutter_w - 36.0).max(160.0);
                let max_chars = ((avail_code_w / char_w).floor() as usize).max(20);
                let bucket = if wrap { (max_chars / 2).max(10) as u32 * 2 } else { 0 };
                let lang = file_lang(&path_buf);

                let (matches, active_match_row, cur_query, scroll_to) = {
                    let fv = self.open_file.as_mut().unwrap();
                    if toggle_wrap {
                        fv.wrap = wrap;
                    }
                    if toggle_diff && fv.diff_text.is_some() {
                        fv.is_diff = is_diff;
                        fv.sel_start = None;
                        fv.sel_end = None;
                    }
                    if toggle_search {
                        fv.search_open = !fv.search_open;
                        search_open = fv.search_open;
                        if fv.search_open {
                            fv.search_focus = true;
                        }
                    }
                    let need_rebuild = match &fv.wrapped_cache {
                        Some((b, w_cached, d_cached, _)) => {
                            *b != bucket || *w_cached != fv.wrap || *d_cached != fv.is_diff
                        }
                        None => true,
                    };
                    if need_rebuild {
                        let src = if fv.is_diff {
                            fv.diff_text.as_deref().unwrap_or(fv.text.as_str())
                        } else {
                            fv.text.as_str()
                        };
                        let disp = build_display_lines_mode(src, lang, fv.wrap, bucket as usize, fv.is_diff);
                        fv.wrapped_cache = Some((bucket, fv.wrap, fv.is_diff, disp));
                        if fv.search_open && !fv.search_query.trim().is_empty() {
                            fv.search_scroll_to = true;
                        }
                    }
                    // Optional search bar (bottom hairline only, computed once)
                    let mut q_changed = false;
                    let mut close_search = false;
                    let cached_matches = search_match_rows(
                        &fv.wrapped_cache.as_ref().unwrap().3,
                        &fv.search_query,
                    );
                    if fv.search_open {
                        let sbar = Frame::new()
                            .fill(theme().side)
                            .inner_margin(Margin::symmetric(16, 6))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
                                    let sid = ui.make_persistent_id("fv-search-input");
                                    let focused = ui.memory(|m| m.has_focus(sid));
                                    let resp = ui.add(
                                        egui::TextEdit::singleline(&mut fv.search_query)
                                            .id(sid)
                                            .hint_text(
                                                RichText::new("Find in file…")
                                                    .font(f(T_SMALL))
                                                    .color(theme().muted),
                                            )
                                            .font(f(T_SMALL))
                                            .text_color(theme().ink)
                                            .desired_width(240.0)
                                            .frame(
                                                Frame::new()
                                                    .fill(if focused { theme().hover_side } else { theme().raised })
                                                    .stroke(Stroke::new(
                                                        1.0,
                                                        if focused { theme().link } else { theme().input_border },
                                                    ))
                                                    .corner_radius(CornerRadius::same(theme().r_ctrl))
                                                    .inner_margin(Margin::symmetric(8, 5)),
                                            ),
                                    );
                                    if fv.search_focus {
                                        resp.request_focus();
                                        fv.search_focus = false;
                                    }
                                    if resp.changed() {
                                        q_changed = true;
                                    }
                                    if (resp.has_focus() || resp.lost_focus())
                                        && ui.input(|i| i.key_pressed(egui::Key::Enter))
                                    {
                                        let shift = ui.input(|i| i.modifiers.shift);
                                        step_match = if shift { -1 } else { 1 };
                                        resp.request_focus();
                                    }
                                    let counter = if fv.search_query.trim().is_empty() {
                                        String::new()
                                    } else if cached_matches.is_empty() {
                                        "0 matches".to_string()
                                    } else {
                                        format!(
                                            "{} / {}",
                                            fv.search_idx.min(cached_matches.len() - 1) + 1,
                                            cached_matches.len()
                                        )
                                    };
                                    if !counter.is_empty() {
                                        ui.label(
                                            RichText::new(counter)
                                                .font(f(T_MICRO))
                                                .color(if cached_matches.is_empty() {
                                                    theme().red
                                                } else {
                                                    theme().muted
                                                }),
                                        );
                                    }
                                    let sbtn = |ui: &mut egui::Ui, icon: Ico, tip: &str| -> bool {
                                        let (r, rresp) =
                                            ui.allocate_exact_size(Vec2::splat(26.0), Sense::click());
                                        let active = rresp.hovered() || rresp.has_focus();
                                        if active {
                                            ui.painter().rect_filled(
                                                r,
                                                CornerRadius::same(theme().r_ctrl),
                                                theme().hover_side,
                                            );
                                        }
                                        stroke_icon(
                                            ui.painter(),
                                            r.center(),
                                            14.0,
                                            icon,
                                            if active { theme().ink } else { theme().muted },
                                        );
                                        if rresp.has_focus() {
                                            focus_ring(ui, r, theme().r_ctrl);
                                        }
                                        rresp
                                            .on_hover_text(tip)
                                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                                            .clicked()
                                    };
                                    if sbtn(ui, Ico::ChevUp, "Previous (Shift+Enter)") {
                                        step_match = -1;
                                    }
                                    if sbtn(ui, Ico::ChevDown, "Next (Enter)") {
                                        step_match = 1;
                                    }
                                    if sbtn(ui, Ico::X, "Close find (Esc)") {
                                        close_search = true;
                                    }
                                });
                            });
                        ui.painter().line_segment(
                            [
                                egui::pos2(sbar.response.rect.min.x, sbar.response.rect.max.y - 0.5),
                                egui::pos2(sbar.response.rect.max.x, sbar.response.rect.max.y - 0.5),
                            ],
                            Stroke::new(1.0, theme().hair),
                        );
                    }
                    if close_search {
                        fv.search_open = false;
                        fv.search_query.clear();
                    }
                    if q_changed {
                        fv.search_idx = 0;
                        fv.search_scroll_to = true;
                    }
                    let matches = if q_changed || close_search {
                        let disp = &fv.wrapped_cache.as_ref().unwrap().3;
                        search_match_rows(disp, &fv.search_query)
                    } else {
                        cached_matches
                    };
                    if !matches.is_empty() && step_match != 0 {
                        let len = matches.len() as isize;
                        let cur = fv.search_idx.min(matches.len() - 1) as isize;
                        fv.search_idx = (cur + step_match).rem_euclid(len) as usize;
                        fv.search_scroll_to = true;
                    }
                    let active_row = matches
                        .get(fv.search_idx.min(matches.len().saturating_sub(1)))
                        .copied();
                    let do_scroll = fv.search_scroll_to && active_row.is_some();
                    fv.search_scroll_to = false;
                    (matches, active_row, fv.search_query.clone(), do_scroll)
                };

                let match_set: std::collections::HashSet<usize> = matches.into_iter().collect();
                let total_rows = self
                    .open_file
                    .as_ref()
                    .and_then(|fv| fv.wrapped_cache.as_ref())
                    .map(|(_, _, _, d)| d.len())
                    .unwrap_or(0);
                let scroll_y = if scroll_to {
                    active_match_row.map(|r| (r.saturating_sub(4) as f32) * row_h)
                } else {
                    None
                };

                let mut sa = if wrap {
                    egui::ScrollArea::vertical()
                } else {
                    egui::ScrollArea::both()
                }
                .id_salt(("fv-scroll", &path_str, wrap, is_diff))
                .auto_shrink([false, false]);
                if let Some(y) = scroll_y {
                    sa = sa.vertical_scroll_offset(y);
                }
                let q_low = cur_query.trim().to_lowercase();
                let disp_lines = self
                    .open_file
                    .as_ref()
                    .and_then(|fv| fv.wrapped_cache.as_ref())
                    .map(|(_, _, _, d)| d);
                let t = theme();
                if let Some(disp) = disp_lines {
                    let max_line_chars = if wrap {
                        0
                    } else {
                        disp.iter()
                            .map(|dl| dl.segs.iter().map(|(s, _)| s.chars().count()).sum::<usize>())
                            .max()
                            .unwrap_or(0)
                    };
                    let min_unwrapped_w = gutter_w + (max_line_chars as f32) * char_w + 48.0;
                    ui.scope(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::ZERO;
                        sa.show_rows(ui, row_h, total_rows, |ui, range| {
                            ui.spacing_mut().item_spacing = Vec2::ZERO;
                            for row_idx in range {
                                let dl = &disp[row_idx];
                                let is_active_match = active_match_row == Some(row_idx);
                                let is_match = match_set.contains(&row_idx);
                                let is_selected = dl
                                    .logical_line
                                    .and_then(|ln| sel_range.map(|(a, b)| ln >= a && ln <= b))
                                    .unwrap_or(false);
                                let row_w = if wrap {
                                    ui.available_width()
                                } else {
                                    ui.available_width().max(min_unwrapped_w)
                                };
                                let row_top = ui.cursor().min;
                                let diff_bg = match dl.diff_kind {
                                    1 => Some(t.diff_add_bg),
                                    -1 => Some(t.diff_del_bg),
                                    2 => Some(t.diff_hunk_bg),
                                    _ => None,
                                };
                                let bg = if is_active_match {
                                    Some(t.find_row_bg)
                                } else if is_selected {
                                    Some(t.sel_line_bg)
                                } else {
                                    diff_bg
                                };
                                if let Some(fill) = bg {
                                    ui.painter().rect_filled(
                                        egui::Rect::from_min_size(row_top, Vec2::new(row_w, row_h)),
                                        CornerRadius::ZERO,
                                        fill,
                                    );
                                }
                                if !is_selected {
                                    let gutter_bg = match dl.diff_kind {
                                        1 => Some(t.diff_add_gutter),
                                        -1 => Some(t.diff_del_gutter),
                                        _ => None,
                                    };
                                    if let Some(gfill) = gutter_bg {
                                        ui.painter().rect_filled(
                                            egui::Rect::from_min_size(row_top, Vec2::new(gutter_w, row_h)),
                                            CornerRadius::ZERO,
                                            gfill,
                                        );
                                    }
                                }
                                if is_active_match {
                                    ui.painter().rect_filled(
                                        egui::Rect::from_min_size(row_top, Vec2::new(2.5, row_h)),
                                        CornerRadius::ZERO,
                                        t.find_active,
                                    );
                                } else if is_selected {
                                    ui.painter().rect_filled(
                                        egui::Rect::from_min_size(row_top, Vec2::new(2.0, row_h)),
                                        CornerRadius::ZERO,
                                        t.link,
                                    );
                                }
                                ui.painter().line_segment(
                                    [
                                        egui::pos2(row_top.x + gutter_w - 0.5, row_top.y),
                                        egui::pos2(row_top.x + gutter_w - 0.5, row_top.y + row_h),
                                    ],
                                    Stroke::new(1.0, t.hair),
                                );
                                ui.allocate_ui_with_layout(
                                    Vec2::new(row_w, row_h),
                                    egui::Layout::left_to_right(Align::Center),
                                    |ui| {
                                        ui.spacing_mut().item_spacing = Vec2::ZERO;
                                        let (gr, gresp) = ui.allocate_exact_size(
                                            Vec2::new(gutter_w, row_h),
                                            if dl.show_line_no { Sense::click() } else { Sense::hover() },
                                        );
                                        if dl.show_line_no {
                                            if let Some(ln) = dl.line_no {
                                                ui.painter().text(
                                                    egui::pos2(gr.max.x - 14.0, gr.center().y),
                                                    Align2::RIGHT_CENTER,
                                                    ln.to_string(),
                                                    mono(T_MONO_MICRO),
                                                    if is_selected || gresp.hovered() {
                                                        t.ink
                                                    } else {
                                                        t.muted
                                                    },
                                                );
                                                if gresp
                                                    .on_hover_text("Click to select line (Shift+click range)")
                                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                                    .clicked()
                                                {
                                                    let shift = ui.input(|i| i.modifiers.shift);
                                                    clicked_line = Some((ln, shift));
                                                }
                                            }
                                        }
                                        ui.add_space(10.0);
                                        let mut job = LayoutJob::default();
                                        if !q_low.is_empty() && is_match {
                                            let mut flat = String::new();
                                            let mut char_cols: Vec<egui::Color32> = Vec::new();
                                            for (seg, tok) in &dl.segs {
                                                let col = tok.color(t);
                                                flat.push_str(seg);
                                                for _ in seg.chars() {
                                                    char_cols.push(col);
                                                }
                                            }
                                            let flat_low = flat.to_lowercase();
                                            let chars: Vec<char> = flat.chars().collect();
                                            let mut is_hit = vec![false; chars.len()];
                                            let q_chars_len = q_low.chars().count();
                                            if q_chars_len > 0 && flat_low.chars().count() == chars.len() {
                                                let mut from = 0usize;
                                                while let Some(pos) = flat_low[from..].find(&q_low) {
                                                    let byte_pos = from + pos;
                                                    let c_start = flat_low[..byte_pos].chars().count();
                                                    for k in c_start..(c_start + q_chars_len).min(is_hit.len()) {
                                                        is_hit[k] = true;
                                                    }
                                                    from = byte_pos + q_low.len();
                                                }
                                            }
                                            let mut ci = 0usize;
                                            while ci < chars.len() {
                                                let hit = is_hit[ci];
                                                let col = char_cols[ci];
                                                let start = ci;
                                                while ci < chars.len() && is_hit[ci] == hit && char_cols[ci] == col {
                                                    ci += 1;
                                                }
                                                let chunk: String = chars[start..ci].iter().collect();
                                                let fmt = if hit {
                                                    TextFormat {
                                                        font_id: code_font.clone(),
                                                        color: t.ink,
                                                        background: if is_active_match {
                                                            with_alpha(t.find_active, 110)
                                                        } else {
                                                            t.find_bg
                                                        },
                                                        ..Default::default()
                                                    }
                                                } else {
                                                    TextFormat {
                                                        font_id: code_font.clone(),
                                                        color: col,
                                                        ..Default::default()
                                                    }
                                                };
                                                job.append(&chunk, 0.0, fmt);
                                            }
                                        } else {
                                            for (seg, tok) in &dl.segs {
                                                job.append(
                                                    seg,
                                                    0.0,
                                                    TextFormat {
                                                        font_id: code_font.clone(),
                                                        color: tok.color(t),
                                                        ..Default::default()
                                                    },
                                                );
                                            }
                                        }
                                        ui.add(
                                            egui::Label::new(job)
                                                .selectable(true)
                                                .wrap_mode(egui::TextWrapMode::Extend),
                                        );
                                    },
                                );
                            }
                        });
                    });
                    ui.add_space(6.0);
                }
            });

        if let Some((ln, shift)) = clicked_line {
            if let Some(fv) = self.open_file.as_mut() {
                if shift && fv.sel_start.is_some() {
                    fv.sel_end = Some(ln);
                } else if fv.sel_start == Some(ln) && fv.sel_end == Some(ln) {
                    fv.sel_start = None;
                    fv.sel_end = None;
                } else {
                    fv.sel_start = Some(ln);
                    fv.sel_end = Some(ln);
                }
            }
        }
        if let Some(tag) = cite_selection {
            if !self.input.is_empty() && !self.input.ends_with(char::is_whitespace) {
                self.input.push(' ');
            }
            self.input.push_str(&tag);
            self.sync_active_draft_text();
            self.open_file = None;
            self.want_focus = true;
            self.toast(&format!("Cited {}", tag.trim()), false);
            return;
        }
        if copy {
            if let Some(fv) = self.open_file.as_ref() {
                let text = if fv.is_diff {
                    fv.diff_text.as_deref().unwrap_or(&fv.text).to_string()
                } else {
                    fv.text.clone()
                };
                ui.ctx().copy_text(text);
                self.toast("Copied", false);
            }
        }
        if close {
            self.open_file = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_display_lines_wraps_without_repeating_line_number() {
        let src = "abcdefghij\nshort";
        let unwrapped = build_display_lines(src, "", false, 4);
        assert_eq!(unwrapped.len(), 2);
        assert_eq!(unwrapped[0].line_no, Some(1));
        assert_eq!(unwrapped[1].line_no, Some(2));

        let wrapped = build_display_lines(src, "", true, 20);
        assert_eq!(wrapped.len(), 2);
        let long_src = "a".repeat(55);
        let w2 = build_display_lines(&long_src, "", true, 20);
        assert_eq!(w2.len(), 3);
        assert_eq!(w2[0].line_no, Some(1));
        assert_eq!(w2[1].line_no, None);
        assert_eq!(w2[2].line_no, None);
    }

    #[test]
    fn search_match_rows_finds_case_insensitive_hits() {
        let dl = build_display_lines("Hello world\nfoo BAR\nhello again", "", false, 80);
        assert_eq!(search_match_rows(&dl, "hello"), vec![0, 2]);
        assert_eq!(search_match_rows(&dl, "bar"), vec![1]);
        assert!(search_match_rows(&dl, "   ").is_empty());
        assert!(search_match_rows(&dl, "zzz").is_empty());
    }

    #[test]
    fn file_lang_maps_extensions() {
        assert_eq!(file_lang(Path::new("src/main.rs")), "rust");
        assert_eq!(file_lang(Path::new("app.tsx")), "tsx");
        assert_eq!(file_lang(Path::new("notes.unknown")), "");
    }

    #[test]
    fn build_display_lines_marks_diff_kinds() {
        let diff = "@@ -10,2 +24,2 @@\n-old\n+new\n ctx";
        let dl = build_display_lines_mode(diff, "", false, 80, true);
        assert_eq!(dl[0].diff_kind, 2);
        assert_eq!(dl[0].line_no, None);
        assert_eq!(dl[1].diff_kind, -1);
        assert_eq!(dl[1].line_no, Some(10));
        assert_eq!(dl[2].diff_kind, 1);
        assert_eq!(dl[2].line_no, Some(24));
        assert_eq!(dl[3].diff_kind, 0);
        assert_eq!(dl[3].line_no, Some(25));
    }

    #[test]
    fn build_display_lines_expands_tabs_and_preserves_logical_line_on_wrap() {
        let dl = build_display_lines("a\tb", "", false, 80);
        let flat: String = dl[0].segs.iter().map(|(s, _)| s.as_str()).collect();
        assert_eq!(flat, "a   b");

        let long_src = "x".repeat(55);
        let w = build_display_lines(&long_src, "", true, 20);
        assert_eq!(w.len(), 3);
        assert_eq!(w[0].logical_line, Some(1));
        assert_eq!(w[1].logical_line, Some(1));
        assert_eq!(w[2].logical_line, Some(1));
        assert!(w[0].show_line_no);
        assert!(!w[1].show_line_no);
        assert!(!w[2].show_line_no);
    }
}
