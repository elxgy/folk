// Virtualized file viewer module: public re-exports, page coordinator, and unit tests.
mod header;
mod model;
mod viewport;

#[cfg(test)]
pub(crate) use model::build_display_lines;
#[allow(unused_imports)]
pub(crate) use model::{
    build_display_lines_mode, count_diff_lines, file_lang, load_diff_view, load_file_view,
    search_match_rows, DisplayLine, FileView, FILE_VIEW_MAX_BYTES, FILE_VIEW_MAX_LINES,
};

use super::theme::{f, theme, T_SMALL};
use super::FolkApp;
use eframe::egui::{self, Frame, Margin, RichText};
use header::{HeaderActions, HeaderState};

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
        let wrap = fv.wrap;
        let is_diff = fv.is_diff;
        let is_virtual_patch = fv.is_virtual_patch;
        let has_diff = fv.diff_text.is_some();
        let diff_counts = fv.diff_counts;
        let sel_is_deleted = fv.sel_is_deleted;
        let sel_range = fv.sel_range();
        let search_open = fv.search_open;

        let mut header_actions = HeaderActions::default();
        let mut clicked_line: Option<(usize, bool, bool)> = None;

        egui::CentralPanel::default()
            .frame(Frame::new().fill(theme().bg).inner_margin(Margin::ZERO))
            .show(ui, |ui| {
                let hstate = HeaderState {
                    rel: &rel,
                    path_str: &path_str,
                    lines_count,
                    bytes,
                    truncated,
                    has_error: error.is_some(),
                    wrap,
                    is_diff,
                    is_virtual_patch,
                    has_diff,
                    diff_counts,
                    sel_range,
                    sel_is_deleted,
                    search_open,
                };
                header_actions = header::render_header(ui, &hstate);

                if header_actions.request_revert {
                    let status = self
                        .git.status
                        .as_ref()
                        .and_then(|g| g.changed.iter().find(|c| c.rel == rel))
                        .map(|c| c.status.clone())
                        .unwrap_or_else(|| "M".to_string());
                    self.dialogs.confirm_revert = Some((rel.clone(), status));
                }

                if let Some(err) = error {
                    ui.add_space(28.0);
                    ui.horizontal(|ui| {
                        ui.add_space(24.0);
                        ui.add(
                            egui::Label::new(
                                RichText::new(err).font(f(T_SMALL)).color(theme().muted),
                            )
                            .selectable(true)
                            .wrap(),
                        );
                    });
                    return;
                }

                if let Some(fv_mut) = self.open_file.as_mut() {
                    clicked_line = viewport::render_viewport(
                        ui,
                        fv_mut,
                        &path_buf,
                        &path_str,
                        &header_actions,
                    );
                }
            });

        if let Some((ln, is_del, shift)) = clicked_line {
            if let Some(fv) = self.open_file.as_mut() {
                apply_line_selection(fv, ln, is_del, shift);
            }
        }
        if header_actions.copy_path {
            ui.ctx().copy_text(rel);
            self.toast("Copied path", false);
        }
        if let Some(tag) = header_actions.cite_selection {
            if !self.composer.input.is_empty() && !self.composer.input.ends_with(char::is_whitespace) {
                self.composer.input.push(' ');
            }
            self.composer.input.push_str(&tag);
            self.composer.cursor_end = true;
            self.sync_active_draft_text();
            self.open_file = None;
            self.composer.want_focus = true;
            self.toast(&format!("Cited {}", tag.trim()), false);
            return;
        }
        if header_actions.copy_body {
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
        if header_actions.close {
            self.open_file = None;
        }
    }
}

fn apply_line_selection(fv: &mut FileView, ln: usize, is_del: bool, shift: bool) {
    let side_del = fv.is_diff && is_del;
    if shift && fv.sel_start.is_some() && fv.sel_is_deleted == side_del {
        fv.sel_end = Some(ln);
    } else if fv.sel_start == Some(ln) && fv.sel_end == Some(ln) && fv.sel_is_deleted == side_del {
        fv.sel_start = None;
        fv.sel_end = None;
        fv.sel_is_deleted = false;
    } else {
        fv.sel_start = Some(ln);
        fv.sel_end = Some(ln);
        fv.sel_is_deleted = side_del;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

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
    fn diff_hunk_preserves_triple_plus_and_minus_lines() {
        let diff = "--- a/doc.md\n+++ b/doc.md\n@@ -5,2 +5,2 @@\n----\n++++\n ctx";
        let dl = build_display_lines_mode(diff, "md", false, 80, true);
        assert_eq!(dl[0].diff_kind, 0);
        assert_eq!(dl[0].line_no, None);
        assert_eq!(dl[1].diff_kind, 0);
        assert_eq!(dl[1].line_no, None);
        assert_eq!(dl[2].diff_kind, 2);
        assert_eq!(dl[3].diff_kind, -1);
        assert_eq!(dl[3].line_no, Some(5));
        assert_eq!(dl[4].diff_kind, 1);
        assert_eq!(dl[4].line_no, Some(5));
        assert_eq!(dl[5].diff_kind, 0);
        assert_eq!(dl[5].line_no, Some(6));
        assert_eq!(count_diff_lines(diff), (1, 1));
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

    #[test]
    fn header_and_viewport_render_diff_controls_and_find_bar() {
        let diff = "@@ -1,3 +1,4 @@\n fn main() {\n-    let old = 1;\n+    let fast = true;\n+    let ok = true;\n }\n";
        let mut fv = FileView {
            path: std::path::PathBuf::from("/workspace/src/gui/file_viewer/mod.rs"),
            rel: "src/gui/file_viewer/mod.rs".to_string(),
            text: "fn main() {\n    let fast = true;\n    let ok = true;\n}\n".to_string(),
            lines: 4,
            bytes: 60,
            truncated: false,
            error: None,
            wrap: false,
            is_diff: true,
            is_virtual_patch: false,
            diff_text: Some(diff.to_string()),
            diff_counts: Some(count_diff_lines(diff)),
            sel_start: Some(2),
            sel_end: Some(3),
            sel_is_deleted: false,
            wrapped_cache: None,
            search_cache: None,
            last_top_logical: None,
            pending_scroll_logical: None,
            search_open: true,
            search_query: "fast".to_string(),
            search_focus: false,
            search_idx: 0,
            search_scroll_to: false,
        };
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1200.0, 720.0));
        let mut raw = egui::RawInput::default();
        raw.screen_rect = Some(screen);
        let path_buf = fv.path.clone();
        let path_str = path_buf.display().to_string();
        let mut out = ctx.run_ui(raw, |ui| {
            let hstate = HeaderState {
                rel: &fv.rel,
                path_str: &path_str,
                lines_count: fv.lines,
                bytes: fv.bytes,
                truncated: fv.truncated,
                has_error: false,
                wrap: fv.wrap,
                is_diff: fv.is_diff,
                is_virtual_patch: fv.is_virtual_patch,
                has_diff: fv.diff_text.is_some(),
                diff_counts: fv.diff_counts,
                sel_range: fv.sel_range(),
                sel_is_deleted: fv.sel_is_deleted,
                search_open: fv.search_open,
            };
            let actions = header::render_header(ui, &hstate);
            let _ = viewport::render_viewport(ui, &mut fv, &path_buf, &path_str, &actions);
        });
        out.textures_delta.clear();
        let texts: Vec<String> = out
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Text(t) => Some(t.galley.text().to_string()),
                _ => None,
            })
            .collect();
        for expected in ["mod.rs", "+2", "-1", "Revert", "File", "Diff", "Cite L2-L3", "1 / 1"] {
            assert!(
                texts.iter().any(|t| t == expected),
                "expected `{expected}` in rendered file viewer texts: {texts:?}"
            );
        }
    }
}
