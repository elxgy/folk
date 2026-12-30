// Virtualized file viewer data model, bounded UTF-8/git-diff loading, syntax/diff line layout, and search indexing.
#![allow(dead_code)]
use crate::gui::render::hl_segments;
use crate::gui::theme::{fmt_size, SynTok};
use std::collections::HashSet;
use std::fs;
use std::io::Read;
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
    pub(crate) is_virtual_patch: bool,
    pub(crate) diff_text: Option<String>,
    pub(crate) diff_counts: Option<(usize, usize)>,
    pub(crate) sel_start: Option<usize>,
    pub(crate) sel_end: Option<usize>,
    pub(crate) sel_is_deleted: bool,
    /// Cached display lines: `(bucket, wrap, is_diff, lines, max_line_chars, max_line_no)`.
    pub(crate) wrapped_cache: Option<(u32, bool, bool, Vec<DisplayLine>, usize, usize)>,
    /// Cached search matches: `(bucket, wrap, is_diff, query, match_rows, match_set)`.
    pub(crate) search_cache: Option<(u32, bool, bool, String, Vec<usize>, HashSet<usize>)>,
    pub(crate) last_top_logical: Option<usize>,
    pub(crate) pending_scroll_logical: Option<usize>,
    pub(crate) search_open: bool,
    pub(crate) search_query: String,
    pub(crate) search_focus: bool,
    pub(crate) search_idx: usize,
    pub(crate) search_scroll_to: bool,
}

impl FileView {
    fn with_error(path: &Path, rel: &str, bytes: usize, error: String) -> Self {
        Self {
            path: path.to_path_buf(),
            rel: rel.to_string(),
            text: String::new(),
            lines: 0,
            bytes,
            truncated: false,
            error: Some(error),
            wrap: false,
            is_diff: false,
            is_virtual_patch: false,
            diff_text: None,
            diff_counts: None,
            sel_start: None,
            sel_end: None,
            sel_is_deleted: false,
            wrapped_cache: None,
            search_cache: None,
            last_top_logical: None,
            pending_scroll_logical: None,
            search_open: false,
            search_query: String::new(),
            search_focus: false,
            search_idx: 0,
            search_scroll_to: false,
        }
    }

    pub(crate) fn sel_range(&self) -> Option<(usize, usize)> {
        match (self.sel_start, self.sel_end) {
            (Some(a), Some(b)) => Some((a.min(b), a.max(b))),
            (Some(a), None) | (None, Some(a)) => Some((a, a)),
            _ => None,
        }
    }

    pub(crate) fn select_line(&mut self, line: usize, deleted: bool, extend: bool) {
        if !extend || self.sel_start.is_none() || self.sel_is_deleted != deleted {
            self.sel_start = Some(line);
            self.sel_is_deleted = deleted;
        }
        self.sel_end = Some(line);
    }

    pub(crate) fn line_is_selected(&self, line: &DisplayLine) -> bool {
        let Some((first, last)) = self.sel_range() else {
            return false;
        };
        let Some(number) = line.logical_line else {
            return false;
        };
        (first..=last).contains(&number)
            && (!self.is_diff || (line.diff_kind == -1) == self.sel_is_deleted)
    }

    /// Return the text covered by the active selected line range (for Ctrl+C copy).
    pub(crate) fn selected_lines_text(&self) -> Option<String> {
        let (a, b) = self.sel_range()?;
        if self.is_diff {
            let (_, _, _, rows, _, _) = self.wrapped_cache.as_ref()?;
            let mut result = String::new();
            let mut last_line = None;
            for row in rows.iter().filter(|row| self.line_is_selected(row)) {
                if last_line.is_some() && last_line != row.logical_line {
                    result.push('\n');
                }
                for (text, _) in &row.segs {
                    result.push_str(text);
                }
                last_line = row.logical_line;
            }
            return last_line.map(|_| result);
        }
        let picked: Vec<&str> = self
            .text
            .lines()
            .skip(a.saturating_sub(1))
            .take(b.saturating_sub(a).saturating_add(1))
            .collect();
        (!picked.is_empty()).then(|| picked.join("\n"))
    }
}

pub(crate) fn count_diff_lines(diff: &str) -> (usize, usize) {
    let (mut adds, mut dels) = (0usize, 0usize);
    let mut in_hunk = false;
    for line in diff.lines() {
        if line.starts_with("diff ") {
            in_hunk = false;
        } else if line.starts_with("@@") {
            in_hunk = true;
        } else if in_hunk {
            if line.starts_with('+') {
                adds += 1;
            } else if line.starts_with('-') {
                dels += 1;
            }
        } else if line.starts_with('+') && !line.starts_with("+++") {
            adds += 1;
        } else if line.starts_with('-') && !line.starts_with("---") {
            dels += 1;
        }
    }
    (adds, dels)
}

fn read_bounded_utf8(path: &Path, max_bytes: usize) -> Result<(String, bool), String> {
    let file = fs::File::open(path).map_err(|e| format!("cannot open {}: {}", path.display(), e))?;
    let mut raw = Vec::new();
    file.take((max_bytes as u64).saturating_add(1))
        .read_to_end(&mut raw)
        .map_err(|e| format!("cannot read {}: {}", path.display(), e))?;
    let truncated = raw.len() > max_bytes;
    if truncated {
        raw.truncate(max_bytes);
    }
    if raw.iter().take(8192).any(|b| *b == 0) {
        return Err("binary".to_string());
    }
    match String::from_utf8(raw) {
        Ok(text) => Ok((text, truncated)),
        Err(e) if truncated => {
            let valid = e.utf8_error().valid_up_to();
            let err_len = e.utf8_error().error_len();
            let mut bytes = e.into_bytes();
            if err_len.is_none() && bytes.len().saturating_sub(valid) <= 3 {
                bytes.truncate(valid);
                String::from_utf8(bytes)
                    .map(|t| (t, true))
                    .map_err(|_| "binary".to_string())
            } else {
                Err("binary".to_string())
            }
        }
        Err(_) => Err("binary".to_string()),
    }
}

fn fetch_git_diff_text(workdir: &Path, rel: &str) -> Option<String> {
    let run = |args: &[&str]| -> Option<String> {
        let mut cmd = std::process::Command::new("git");
        cmd.env("GIT_OPTIONAL_LOCKS", "0")
            .arg("--literal-pathspecs")
            .arg("-C")
            .arg(workdir)
            .args(args);
        let (out, truncated) = folk::agent::bounded_output_truncated(
            &mut cmd,
            std::time::Duration::from_secs(5),
            2 * FILE_VIEW_MAX_BYTES,
        )
        .ok()?;
        if !out.status.success() {
            return None;
        }
        let mut s = String::from_utf8_lossy(&out.stdout).to_string();
        if s.trim().is_empty() {
            return None;
        }
        if truncated {
            s.push_str("\n... [diff truncated at preview limit]\n");
        }
        Some(s)
    };
    if let Some(d) = run(&["diff", "HEAD", "--", rel]) {
        return Some(d);
    }
    if let Some(d) = run(&["diff", "--", rel]) {
        return Some(d);
    }
    if let Some(d) = run(&["diff", "--cached", "--", rel]) {
        return Some(d);
    }
    // Check if untracked file and synthesize a bounded addition diff.
    let mut ls_cmd = std::process::Command::new("git");
    ls_cmd
        .env("GIT_OPTIONAL_LOCKS", "0")
        .arg("--literal-pathspecs")
        .arg("-C")
        .arg(workdir)
        .args(["ls-files", "--others", "--exclude-standard", "--", rel]);
    let untracked = folk::agent::bounded_output(&mut ls_cmd, std::time::Duration::from_secs(3), 64 * 1024)
        .ok()
        .map(|o| o.status.success() && !String::from_utf8_lossy(&o.stdout).trim().is_empty())
        .unwrap_or(false);
    if untracked {
        let full = workdir.join(rel);
        if let Ok((raw, _)) = read_bounded_utf8(&full, FILE_VIEW_MAX_BYTES) {
            let line_cnt = raw.lines().take(FILE_VIEW_MAX_LINES).count();
            let mut out = format!("@@ -0,0 +1,{line_cnt} @@ (new file)\n");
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
        fv.diff_counts = Some(count_diff_lines(&d));
        fv.diff_text = Some(d);
        fv.is_diff = true;
        fv.error = None;
        fv.wrapped_cache = None;
        fv.search_cache = None;
    } else if fv.error.is_none() {
        fv.diff_text = None;
        fv.diff_counts = None;
        fv.is_diff = false;
    }
    fv
}

pub(crate) fn load_file_view(path: &Path, rel: &str) -> FileView {
    let bytes = match fs::metadata(path) {
        Ok(m) => m.len() as usize,
        Err(e) => {
            return FileView::with_error(
                path,
                rel,
                0,
                format!("cannot open {}: {}", path.display(), e),
            );
        }
    };
    match read_bounded_utf8(path, FILE_VIEW_MAX_BYTES) {
        Ok((mut text, mut truncated)) => {
            if text.lines().count() > FILE_VIEW_MAX_LINES {
                let kept: Vec<&str> = text.lines().take(FILE_VIEW_MAX_LINES).collect();
                text = kept.join("\n");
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
                is_virtual_patch: false,
                diff_text: None,
                diff_counts: None,
                sel_start: None,
                sel_end: None,
                sel_is_deleted: false,
                wrapped_cache: None,
                search_cache: None,
                last_top_logical: None,
                pending_scroll_logical: None,
                search_open: false,
                search_query: String::new(),
                search_focus: false,
                search_idx: 0,
                search_scroll_to: false,
            }
        }
        Err(ref kind) if kind == "binary" => FileView::with_error(
            path,
            rel,
            bytes,
            format!(
                "Binary or non-UTF-8 file — preview unavailable ({})",
                fmt_size(bytes)
            ),
        ),
        Err(e) => FileView::with_error(path, rel, bytes, e),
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
        let is_file_header = is_diff
            && (line.starts_with("diff ")
                || (!in_hunk
                    && (line.starts_with("index ")
                        || line.starts_with("--- ")
                        || line == "---"
                        || line.starts_with("+++ ")
                        || line == "+++"
                        || line.starts_with("new file mode")
                        || line.starts_with("deleted file mode")
                        || line.starts_with("old mode")
                        || line.starts_with("new mode")
                        || line.starts_with("similarity index")
                        || line.starts_with("rename from ")
                        || line.starts_with("rename to "))));
        if is_diff && line.starts_with("diff ") {
            in_hunk = false;
        }
        let is_no_newline = is_diff && in_hunk && line.starts_with("\\ ");
        let diff_kind: i8 = if !is_diff {
            0
        } else if line.starts_with("@@") {
            2
        } else if is_file_header || is_no_newline {
            0
        } else if in_hunk && line.starts_with('+') {
            1
        } else if in_hunk && line.starts_with('-') {
            -1
        } else if !in_hunk && line.starts_with('+') && !line.starts_with("+++") {
            1
        } else if !in_hunk && line.starts_with('-') && !line.starts_with("---") {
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
                0 if in_hunk && !is_file_header && !is_no_newline => {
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
                    if is_file_header || is_no_newline {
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    #[test]
    fn diff_includes_staged_and_unstaged_edits_to_the_same_file() {
        let dir = std::env::temp_dir().join(format!("folk-mixed-diff-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let git = |args: &[&str]| {
            let output = Command::new("git")
                .current_dir(&dir)
                .args(args)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
        };
        git(&["init", "-q"]);
        let path = dir.join("example.txt");
        fs::write(&path, "original\n").unwrap();
        git(&["add", "example.txt"]);
        assert!(fetch_git_diff_text(&dir, "example.txt")
            .unwrap()
            .contains("+original"));
        git(&[
            "-c",
            "user.name=Folk Test",
            "-c",
            "user.email=test@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "core.hooksPath=/dev/null",
            "commit",
            "-qm",
            "Initial",
        ]);
        fs::write(&path, "original\nstaged\n").unwrap();
        git(&["add", "example.txt"]);
        fs::write(&path, "original\nstaged\nunstaged\n").unwrap();
        let patch = fetch_git_diff_text(&dir, "example.txt").unwrap();
        assert!(patch.contains("\n+staged\n+unstaged\n"), "{patch}");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn diff_selection_copies_only_the_selected_side() {
        let patch = "@@ -1,2 +1,2 @@\n-previous text with a wrapped continuation\n+replacement text with a wrapped continuation\n trailing context\n";
        let rows = build_display_lines_mode(patch, "text", true, 23, true);
        let mut file =
            FileView::with_error(Path::new("example.txt"), "example.txt", 0, String::new());
        file.is_diff = true;
        file.wrapped_cache = Some((23, true, true, rows, 0, 2));

        file.select_line(1, true, false);
        assert_eq!(
            file.selected_lines_text().as_deref(),
            Some("-previous text with a wrapped continuation")
        );
        file.select_line(1, false, true);
        file.select_line(2, false, true);
        assert_eq!(
            file.selected_lines_text().as_deref(),
            Some("+replacement text with a wrapped continuation\n trailing context")
        );

        file.is_diff = false;
        file.text = "\tleading tab\n  two spaces\n".into();
        assert_eq!(
            file.selected_lines_text().as_deref(),
            Some("\tleading tab\n  two spaces")
        );
    }
}
