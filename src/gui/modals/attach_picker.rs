// Compact T3-inspired in-app multi-select attachment picker modal:
// - Workspace mode reuses Folk's indexed project files (`rp.file_index`) for instant search
// - Folders mode browses Home / Downloads / Desktop / Pictures / any path right inside Folk
// - Multi-select checkboxes, direct path paste (`~/...`, `/...`), keyboard navigation,
//   and a one-click "Browse elsewhere…" fallback to the system dialog.
use crate::gui::app::{AttachDirEntry, FolkApp};
use crate::gui::root::FolkRoot;
use crate::gui::theme::{
    icon, spx as px, with_alpha, Ico, Theme, MONO_FONT, T_CAPTION, T_MICRO, T_SMALL,
};
use crate::gui::ui_kit::{
    btn, btn_compact, checkbox_box, folk_tooltip, hairline_h, input_box, modal_card,
    ScrollbarTarget,
};
use gpui::{div, prelude::*, AnyElement, Context, FontWeight, MouseButton, SharedString};
use std::fs;
use std::path::{Path, PathBuf};

const MAX_WORKSPACE_RESULTS: usize = 120;
const MAX_DIR_ENTRIES: usize = 2_000;

#[derive(Clone, Debug)]
pub(crate) struct AttachRow {
    pub(crate) path: PathBuf,
    pub(crate) name: String,
    pub(crate) subtitle: String,
    pub(crate) meta: String,
    pub(crate) is_dir: bool,
    pub(crate) is_parent: bool,
}

fn expand_user_path(raw: &str, workdir: &Path) -> Option<PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed == "~" {
        return std::env::var_os("HOME").map(PathBuf::from);
    }
    if let Some(rest) = trimmed.strip_prefix("~/") {
        return std::env::var_os("HOME").map(|h| PathBuf::from(h).join(rest));
    }
    if trimmed.starts_with('/') {
        return Some(PathBuf::from(trimmed));
    }
    if trimmed.starts_with("./") || trimmed.starts_with("../") {
        return Some(workdir.join(trimmed));
    }
    None
}

fn fmt_file_size(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{} KB", (bytes + 512) / 1024)
    } else {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}

fn file_badge(path: &Path, size: Option<u64>) -> String {
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_uppercase())
        .filter(|s| s.len() <= 5);
    match (ext, size) {
        (Some(e), Some(sz)) => format!("{e} · {}", fmt_file_size(sz)),
        (Some(e), None) => e,
        (None, Some(sz)) => fmt_file_size(sz),
        (None, None) => String::new(),
    }
}

fn dir_entry_matches(name: &str, query_lower: &str, show_hidden: bool) -> bool {
    (show_hidden || !name.starts_with('.'))
        && (query_lower.is_empty() || name.to_lowercase().contains(query_lower))
}

fn collect_dir_entries<I>(
    entries: I,
    query: &str,
    show_hidden: bool,
) -> (Vec<AttachDirEntry>, bool)
where
    I: IntoIterator<Item = AttachDirEntry>,
{
    let query = query.to_lowercase();
    let mut vis_dirs: Vec<AttachDirEntry> = Vec::new();
    let mut vis_files: Vec<AttachDirEntry> = Vec::new();
    let mut hid_dirs: Vec<AttachDirEntry> = Vec::new();
    let mut hid_files: Vec<AttachDirEntry> = Vec::new();
    let mut matched = 0;
    let mut truncated = false;
    for item in entries {
        if !dir_entry_matches(&item.name, &query, show_hidden) {
            continue;
        }
        if matched == MAX_DIR_ENTRIES {
            truncated = true;
            break;
        }
        matched += 1;
        let is_hidden = item.name.starts_with('.');
        let is_dir = item.is_dir;
        match (is_hidden, is_dir) {
            (false, true) => vis_dirs.push(item),
            (false, false) => vis_files.push(item),
            (true, true) => hid_dirs.push(item),
            (true, false) => hid_files.push(item),
        }
    }
    let cmp = |a: &AttachDirEntry, b: &AttachDirEntry| {
        a.name.to_lowercase().cmp(&b.name.to_lowercase())
    };
    vis_dirs.sort_by(cmp);
    hid_dirs.sort_by(cmp);
    vis_files.sort_by(cmp);
    hid_files.sort_by(cmp);
    let mut out = Vec::with_capacity(
        vis_dirs.len() + hid_dirs.len() + vis_files.len() + hid_files.len(),
    );
    out.extend(vis_dirs);
    out.extend(hid_dirs);
    out.extend(vis_files);
    out.extend(hid_files);
    (out, truncated)
}

fn read_dir_entries(
    dir: &Path,
    query: &str,
    show_hidden: bool,
) -> (Vec<AttachDirEntry>, bool) {
    let Ok(rd) = fs::read_dir(dir) else {
        return (Vec::new(), false);
    };
    let query = query.to_lowercase();
    let entries = rd.flatten().filter_map(|entry| {
        let name = entry.file_name().to_string_lossy().to_string();
        if !dir_entry_matches(&name, &query, show_hidden) {
            return None;
        }
        let path = entry.path();
        let meta = fs::metadata(&path).ok();
        let is_dir = meta.as_ref().is_some_and(|m| m.is_dir());
        let size = (!is_dir).then(|| meta.as_ref().map(|m| m.len()).unwrap_or(0));
        Some(AttachDirEntry {
            name,
            path,
            is_dir,
            size,
        })
    });
    collect_dir_entries(entries, "", true)
}

fn ensure_selected_path(selected: &mut Vec<PathBuf>, path: &Path) {
    if !selected.iter().any(|selected_path| selected_path == path) {
        selected.push(path.to_path_buf());
    }
}

fn short_path_label(path: &Path) -> String {
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        if path == home {
            return "~".to_string();
        }
        if let Ok(rel) = path.strip_prefix(&home) {
            return format!("~/{}", rel.display());
        }
    }
    path.display().to_string()
}

fn workspace_match_score(rel: &str, query_lower: &str) -> Option<u8> {
    if query_lower.is_empty() {
        return Some(1);
    }
    let rel_low = rel.to_lowercase();
    let base_low = Path::new(rel)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(rel)
        .to_lowercase();
    if base_low == query_lower {
        return Some(0);
    }
    if base_low.starts_with(query_lower) {
        return Some(1);
    }
    if base_low.contains(query_lower) {
        return Some(2);
    }
    if rel_low.contains(query_lower) {
        return Some(3);
    }
    // Simple ordered subsequence match for quick fuzzy typing (e.g. "ovr" -> "overview.rs")
    let mut chars = query_lower.chars();
    let mut want = chars.next()?;
    for ch in rel_low.chars() {
        if ch == want {
            match chars.next() {
                Some(next) => want = next,
                None => return Some(4),
            }
        }
    }
    None
}

impl FolkApp {
    pub(crate) fn open_attach_picker(&mut self) {
        self.close_all_popups();
        let has_project = !self.no_project_active && self.cfg.workdir.is_dir();
        if has_project {
            self.ensure_file_index();
        }
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_dir())
            .unwrap_or_else(|| self.cfg.workdir.clone());
        self.attach_picker.open = true;
        self.attach_picker.query.clear();
        self.attach_picker.sel = 0;
        self.attach_picker.selected.clear();
        self.attach_picker.browse_mode = !has_project;
        self.attach_picker.current_dir = if has_project {
            self.cfg.workdir.clone()
        } else {
            home
        };
        self.attach_picker.dir_cache_key = None;
        self.attach_picker.dir_cache.clear();
        self.attach_picker.dir_cache_truncated = false;
        self.any_modal_open = true;
    }

    pub(crate) fn close_attach_picker(&mut self) {
        self.attach_picker.open = false;
        self.attach_picker.query.clear();
        self.attach_picker.selected.clear();
        self.attach_picker.sel = 0;
        self.attach_picker.dir_cache_truncated = false;
        self.composer.want_focus = true;
        self.any_modal_open = self.has_any_modal();
    }

    pub(crate) fn attach_picker_navigate(&mut self, dir: PathBuf) {
        if !dir.is_dir() {
            return;
        }
        self.attach_picker.browse_mode = true;
        self.attach_picker.current_dir = dir;
        self.attach_picker.query.clear();
        self.attach_picker.sel = 0;
        self.attach_picker.dir_cache_key = None;
        self.attach_picker.dir_cache_truncated = false;
    }

    pub(crate) fn attach_picker_toggle_path(&mut self, path: PathBuf) {
        if let Some(pos) = self.attach_picker.selected.iter().position(|p| p == &path) {
            self.attach_picker.selected.remove(pos);
        } else {
            self.attach_picker.selected.push(path);
        }
    }

    pub(crate) fn attach_picker_commit_selected(&mut self, fallback: Option<PathBuf>) -> usize {
        let mut paths = std::mem::take(&mut self.attach_picker.selected);
        if paths.is_empty() {
            if let Some(p) = fallback {
                paths.push(p);
            }
        }
        let count = paths.len();
        for p in paths {
            self.attach_path(&p);
        }
        if count > 0 {
            self.close_attach_picker();
        }
        count
    }

    fn ensure_attach_dir_cache(&mut self, dir: &Path, query: &str, show_hidden: bool) {
        let key = (dir.to_path_buf(), query.to_string(), show_hidden);
        if self.attach_picker.dir_cache_key.as_ref() == Some(&key) {
            return;
        }
        let (entries, truncated) = read_dir_entries(dir, query, show_hidden);
        self.attach_picker.dir_cache = entries;
        self.attach_picker.dir_cache_truncated = truncated;
        self.attach_picker.dir_cache_key = Some(key);
    }

    pub(crate) fn attach_picker_limit_notice(&self, rows_len: usize) -> Option<String> {
        let has_project = !self.no_project_active && self.cfg.workdir.is_dir();
        let browse_mode = self.attach_picker.browse_mode || !has_project;
        let folder_view = browse_mode
            || expand_user_path(&self.attach_picker.query, &self.cfg.workdir).is_some();
        if self.attach_picker.dir_cache_truncated && rows_len >= MAX_DIR_ENTRIES && folder_view {
            Some(format!(
                "Showing up to {} entries. Search or refine the path to find others.",
                crate::gui::theme::fmt_k(MAX_DIR_ENTRIES)
            ))
        } else {
            None
        }
    }

    pub(crate) fn attach_picker_rows(&mut self) -> Vec<AttachRow> {
        let raw_q = self.attach_picker.query.trim().to_string();
        let q_low = raw_q.to_lowercase();
        let workdir = self.cfg.workdir.clone();

        // Direct path support (`~/...`, `/...`, `./...`, `../...`) works in either mode!
        if let Some(direct) = expand_user_path(&raw_q, &workdir) {
            if direct.is_file() {
                let name = direct
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or(&raw_q)
                    .to_string();
                let parent = direct
                    .parent()
                    .map(short_path_label)
                    .unwrap_or_default();
                let sz = fs::metadata(&direct).ok().map(|m| m.len());
                return vec![AttachRow {
                    meta: file_badge(&direct, sz),
                    path: direct,
                    name,
                    subtitle: parent,
                    is_dir: false,
                    is_parent: false,
                }];
            }
            if direct.is_dir() {
                let show_hidden = self.attach_picker.show_hidden;
                self.ensure_attach_dir_cache(&direct, "", show_hidden);
                return self
                    .attach_picker
                    .dir_cache
                    .iter()
                    .map(|e| AttachRow {
                        meta: if e.is_dir {
                            String::new()
                        } else {
                            file_badge(&e.path, e.size)
                        },
                        path: e.path.clone(),
                        name: e.name.clone(),
                        subtitle: short_path_label(&direct),
                        is_dir: e.is_dir,
                        is_parent: false,
                    })
                    .collect();
            }
            // Partial path like `~/Downloads/scr` -> filter parent directory by trailing prefix.
            if let (Some(parent), Some(stem)) = (direct.parent(), direct.file_name()) {
                if parent.is_dir() {
                    let stem_low = stem.to_string_lossy().to_lowercase();
                    let want_dot = self.attach_picker.show_hidden || stem_low.starts_with('.');
                    self.ensure_attach_dir_cache(parent, &stem_low, want_dot);
                    return self
                        .attach_picker
                        .dir_cache
                        .iter()
                        .map(|e| AttachRow {
                            meta: if e.is_dir {
                                String::new()
                            } else {
                                file_badge(&e.path, e.size)
                            },
                            path: e.path.clone(),
                            name: e.name.clone(),
                            subtitle: short_path_label(parent),
                            is_dir: e.is_dir,
                            is_parent: false,
                        })
                        .collect();
                }
            }
        }

        if self.attach_picker.browse_mode || self.no_project_active {
            let cur = self.attach_picker.current_dir.clone();
            let show_hidden = self.attach_picker.show_hidden || q_low.starts_with('.');
            self.ensure_attach_dir_cache(&cur, &q_low, show_hidden);
            let mut rows = Vec::new();
            if q_low.is_empty() {
                if let Some(parent) = cur.parent() {
                    rows.push(AttachRow {
                        path: parent.to_path_buf(),
                        name: "..".to_string(),
                        subtitle: short_path_label(parent),
                        meta: String::new(),
                        is_dir: true,
                        is_parent: true,
                    });
                }
            }
            for e in &self.attach_picker.dir_cache {
                rows.push(AttachRow {
                    meta: if e.is_dir {
                        String::new()
                    } else {
                        file_badge(&e.path, e.size)
                    },
                    path: e.path.clone(),
                    name: e.name.clone(),
                    subtitle: String::new(),
                    is_dir: e.is_dir,
                    is_parent: false,
                });
            }
            return rows;
        }

        // Workspace search mode: score & rank indexed project files.
        self.ensure_file_index();
        let mut scored: Vec<(u8, &String)> = self
            .rp
            .file_index
            .iter()
            .filter_map(|rel| workspace_match_score(rel, &q_low).map(|sc| (sc, rel)))
            .collect();
        if !q_low.is_empty() {
            scored.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.len().cmp(&b.1.len())));
        }
        scored
            .into_iter()
            .take(MAX_WORKSPACE_RESULTS)
            .map(|(_, rel)| {
                let full = workdir.join(rel);
                let p = Path::new(rel);
                let name = p
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or(rel)
                    .to_string();
                let subtitle = p
                    .parent()
                    .map(|d| d.to_string_lossy().to_string())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_default();
                AttachRow {
                    meta: file_badge(&full, None),
                    path: full,
                    name,
                    subtitle,
                    is_dir: false,
                    is_parent: false,
                }
            })
            .collect()
    }
}

impl FolkRoot {
    pub(crate) fn activate_attach_picker_selection(&mut self, toggle_only: bool) {
        let rows = self.app.attach_picker_rows();
        let idx = self.app.attach_picker.sel.min(rows.len().saturating_sub(1));
        if toggle_only {
            if let Some(row) = rows.get(idx) {
                if row.is_dir {
                    self.app.attach_picker_navigate(row.path.clone());
                } else {
                    self.app.attach_picker_toggle_path(row.path.clone());
                }
            }
            return;
        }
        // Pressing Enter on a highlighted folder always opens that folder instead of
        // unexpectedly closing the modal while browsing.
        if let Some(row) = rows.get(idx) {
            if row.is_dir {
                self.app.attach_picker_navigate(row.path.clone());
                return;
            }
        }
        if !self.app.attach_picker.selected.is_empty() {
            self.app.attach_picker_commit_selected(None);
            return;
        }
        if let Some(row) = rows.get(idx) {
            self.app.attach_picker_commit_selected(Some(row.path.clone()));
        }
    }

    pub(crate) fn scroll_attach_picker_to_sel(&self) {
        let row_h = f32::from(px(36.0));
        let vp_h = f32::from(px((self.last_vh - 240.0).clamp(64.0, 296.0)));
        let sel = self.app.attach_picker.sel as f32;
        let top = sel * row_h;
        let bot = top + row_h;
        let cur_y = -f32::from(self.scroll_attach_picker.offset().y);
        let max_y: f32 = self.scroll_attach_picker.max_offset().y.into();
        let next_y = if top < cur_y {
            top
        } else if bot > cur_y + vp_h {
            (bot - vp_h).max(0.0)
        } else {
            return;
        };
        let clamped = next_y.clamp(0.0, max_y.max(0.0));
        self.scroll_attach_picker
            .set_offset(gpui::point(gpui::px(0.0), gpui::px(-clamped)));
    }

    pub(crate) fn render_attach_picker_modal(
        &mut self,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let has_project = !self.app.no_project_active && self.app.cfg.workdir.is_dir();
        let browse_mode = self.app.attach_picker.browse_mode || !has_project;
        let cur_dir = self.app.attach_picker.current_dir.clone();
        let rows = self.app.attach_picker_rows();
        let sel_idx = if rows.is_empty() {
            0
        } else {
            self.app.attach_picker.sel.min(rows.len() - 1)
        };
        let selected_count = self.app.attach_picker.selected.len();
        let already_attached_paths: std::collections::HashSet<PathBuf> = self
            .app
            .composer
            .pending_attachment_sources
            .values()
            .cloned()
            .collect();

        // Compact segmented mode toggle (Workspace | Folders) when a project is active.
        let mode_pill = |id: &'static str, lbl: &'static str, active: bool| {
            div()
                .id(id)
                .h(px(24.0))
                .px(px(10.0))
                .rounded(px(t.r_chip))
                .bg(if active { t.sel_side } else { gpui::transparent_black() })
                .text_size(px(T_CAPTION))
                .font_weight(if active {
                    FontWeight::MEDIUM
                } else {
                    FontWeight::NORMAL
                })
                .text_color(if active { t.ink } else { t.muted })
                .flex()
                .items_center()
                .cursor_pointer()
                .hover(move |s| {
                    s.bg(if active { t.sel_side } else { t.hover_side })
                        .text_color(t.ink)
                })
                .child(lbl)
        };

        let header_bar = div()
            .w_full()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .child(
                        div()
                            .text_size(px(15.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.ink)
                            .child("Attach files"),
                    )
                    .when(has_project, |d| {
                        d.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(2.0))
                                .p(px(2.0))
                                .rounded(px(t.r_ctrl))
                                .bg(t.surface_ctrl)
                                .child(mode_pill("att-mode-ws", "Workspace", !browse_mode).on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.app.attach_picker.browse_mode = false;
                                        this.app.attach_picker.sel = 0;
                                        this.app.ensure_file_index();
                                        cx.notify();
                                    }),
                                ))
                                .child(mode_pill("att-mode-dir", "Folders", browse_mode).on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.app.attach_picker.browse_mode = true;
                                        this.app.attach_picker.sel = 0;
                                        this.app.attach_picker.dir_cache_key = None;
                                        cx.notify();
                                    }),
                                )),
                        )
                    }),
            )
            .child(
                crate::gui::ui_kit::icon_btn("att-close", Ico::X, 26.0, 14.0, false, false, t)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.app.close_attach_picker();
                            cx.notify();
                        }),
                    ),
            );

        // Quick-jump folder chips + current path breadcrumb in Folders mode.
        let mut quick_bar: Option<AnyElement> = None;
        if browse_mode {
            let mut places: Vec<(&'static str, PathBuf)> = Vec::new();
            if has_project {
                places.push(("Project", self.app.cfg.workdir.clone()));
            }
            if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
                if home.is_dir() {
                    places.push(("Home", home.clone()));
                }
                for (lbl, sub) in [
                    ("Downloads", "Downloads"),
                    ("Pictures", "Pictures"),
                    ("Desktop", "Desktop"),
                ] {
                    let p = home.join(sub);
                    if p.is_dir() {
                        places.push((lbl, p));
                    }
                }
            }
            let mut chips = div().flex().items_center().flex_wrap().gap(px(4.0));
            for (i, (lbl, target)) in places.into_iter().enumerate() {
                let active = cur_dir == target;
                let target_click = target.clone();
                chips = chips.child(
                    div()
                        .id(SharedString::from(format!("att-place-{i}")))
                        .h(px(22.0))
                        .px(px(8.0))
                        .rounded(px(t.r_chip))
                        .bg(if active { t.sel_side } else { t.chip_subtle })
                        .text_size(px(T_CAPTION))
                        .text_color(if active { t.ink } else { t.muted })
                        .flex()
                        .items_center()
                        .cursor_pointer()
                        .hover(move |s| s.bg(t.hover_side).text_color(t.ink))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                this.app.attach_picker_navigate(target_click.clone());
                                cx.notify();
                            }),
                        )
                        .child(lbl),
                );
            }
            let show_hidden = self.app.attach_picker.show_hidden;
            chips = chips.child(
                div()
                    .id("att-toggle-hidden")
                    .h(px(22.0))
                    .px(px(8.0))
                    .rounded(px(t.r_chip))
                    .bg(if show_hidden { t.sel_side } else { gpui::transparent_black() })
                    .border_1()
                    .border_color(if show_hidden { t.hair } else { with_alpha(t.hair, 180) })
                    .text_size(px(T_CAPTION))
                    .text_color(if show_hidden { t.ink } else { t.faint })
                    .flex()
                    .items_center()
                    .cursor_pointer()
                    .hover(move |s| s.bg(t.hover_side).text_color(t.ink))
                    .tooltip(folk_tooltip("Show dotfiles and hidden folders"))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.app.attach_picker.show_hidden = !this.app.attach_picker.show_hidden;
                            this.app.attach_picker.sel = 0;
                            cx.notify();
                        }),
                    )
                    .child("Hidden"),
            );
            quick_bar = Some(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(5.0))
                    .child(chips)
                    .child(
                        div()
                            .w_full()
                            .min_w_0()
                            .truncate()
                            .font_family(MONO_FONT)
                            .text_size(px(T_CAPTION))
                            .text_color(t.faint)
                            .child(SharedString::from(short_path_label(&cur_dir))),
                    )
                    .into_any_element(),
            );
        }

        let limit_notice = self.app.attach_picker_limit_notice(rows.len());

        // Scrollable result rows (direct children of `att-picker-scroll` so ScrollHandle
        // tracks exact window-space bounds per row).
        let mut scroller = div()
            .id("att-picker-scroll")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll_attach_picker)
            .pr(px(6.0))
            .flex()
            .flex_col()
            .gap(px(2.0));
        if rows.is_empty() {
            let empty_msg = if self.app.rp.file_index_pending && !browse_mode {
                "Indexing workspace files…"
            } else {
                "No matching files. Try another filter or switch to Folders."
            };
            scroller = scroller.child(
                div()
                    .w_full()
                    .flex_shrink_0()
                    .py(px(36.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(T_SMALL))
                    .text_color(t.muted)
                    .child(empty_msg),
            );
        } else {
            for (ri, row) in rows.iter().enumerate() {
                let is_hi = ri == sel_idx;
                let is_checked =
                    !row.is_dir && self.app.attach_picker.selected.iter().any(|p| p == &row.path);
                let is_attached = !row.is_dir
                    && !already_attached_paths.is_empty()
                    && (already_attached_paths.contains(&row.path)
                        || fs::canonicalize(&row.path)
                            .ok()
                            .is_some_and(|c| already_attached_paths.contains(&c)));
                let row_path = row.path.clone();
                let is_dir = row.is_dir;

                let mut item = div()
                    .id(SharedString::from(format!("att-row-{ri}")))
                    .w_full()
                    .h(px(34.0))
                    .flex_shrink_0()
                    .px(px(8.0))
                    .rounded(px(t.r_ctrl))
                    .bg(if is_hi {
                        t.hover_side
                    } else {
                        gpui::transparent_black()
                    })
                    .hover(move |s| s.bg(t.hover_side))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                            this.app.attach_picker.sel = ri;
                            if is_dir {
                                this.app.attach_picker_navigate(row_path.clone());
                            } else if ev.click_count >= 2 {
                                ensure_selected_path(&mut this.app.attach_picker.selected, &row_path);
                                this.app.attach_picker_commit_selected(Some(row_path.clone()));
                            } else {
                                this.app.attach_picker_toggle_path(row_path.clone());
                            }
                            cx.notify();
                        }),
                    );

                let mut left = div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(8.0));
                if is_dir {
                    left = left
                        .child(div().w(px(15.0)).flex_shrink_0())
                        .child(icon(
                            if row.is_parent {
                                Ico::ChevLeft
                            } else {
                                Ico::Folder
                            },
                            13.5,
                            t.muted,
                        ));
                } else {
                    left = left
                        .child(checkbox_box(is_checked, t))
                        .child(icon(Ico::FileText, 13.5, t.muted));
                }

                let name_el = if row.subtitle.is_empty() {
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(T_MICRO))
                        .font_weight(if is_checked || is_dir {
                            FontWeight::MEDIUM
                        } else {
                            FontWeight::NORMAL
                        })
                        .text_color(t.ink)
                        .child(SharedString::from(row.name.clone()))
                } else {
                    div()
                        .flex_shrink_0()
                        .max_w(px(230.0))
                        .truncate()
                        .text_size(px(T_MICRO))
                        .font_weight(if is_checked || is_dir {
                            FontWeight::MEDIUM
                        } else {
                            FontWeight::NORMAL
                        })
                        .text_color(t.ink)
                        .child(SharedString::from(row.name.clone()))
                };
                let mut label_col = div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_baseline()
                    .gap(px(7.0))
                    .child(name_el);
                if !row.subtitle.is_empty() {
                    label_col = label_col.child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(T_CAPTION))
                            .text_color(t.faint)
                            .child(SharedString::from(row.subtitle.clone())),
                    );
                }
                left = left.child(label_col);
                item = item.child(left);

                if is_dir && !row.is_parent {
                    item = item.child(icon(Ico::ChevRight, 12.0, t.faint));
                } else if is_attached {
                    item = item.child(
                        div()
                            .px(px(5.0))
                            .py(px(1.0))
                            .rounded(px(t.r_chip))
                            .bg(with_alpha(t.ok, 34))
                            .text_size(px(10.5))
                            .text_color(t.ok)
                            .flex_shrink_0()
                            .child("Attached"),
                    );
                } else if !row.meta.is_empty() {
                    item = item.child(
                        div()
                            .text_size(px(T_CAPTION))
                            .text_color(t.faint)
                            .flex_shrink_0()
                            .child(SharedString::from(row.meta.clone())),
                    );
                }

                scroller = scroller.child(item);
            }
        }

        let can_attach = selected_count > 0
            || rows.get(sel_idx).is_some_and(|r| !r.is_dir);
        let attach_lbl = if selected_count > 0 {
            format!("Attach ({selected_count})")
        } else {
            "Attach".to_string()
        };

        let body_h = (self.last_vh - if limit_notice.is_some() { 270.0 } else { 240.0 })
            .clamp(64.0, 296.0);
        let body_scroll = div()
            .relative()
            .w_full()
            .h(px(body_h))
            .child(scroller)
            .when_some(
                self.render_vscrollbar(ScrollbarTarget::AttachPicker, t, cx),
                |d, sb| d.child(sb),
            );

        let footer = div()
            .w_full()
            .pt(px(2.0))
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .child(
                btn_compact("att-sys-dialog", "Browse elsewhere…", Some(Ico::FolderOpen), false, t)
                    .tooltip(folk_tooltip("Open native system file picker"))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.app.close_attach_picker();
                            this.app.open_system_attach_picker();
                            cx.notify();
                        }),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        btn("att-cancel", "Cancel", None, false, true, t).on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.app.close_attach_picker();
                                cx.notify();
                            }),
                        ),
                    )
                    .child(
                        btn("att-confirm", attach_lbl, None, true, can_attach, t).on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.activate_attach_picker_selection(false);
                                cx.notify();
                            }),
                        ),
                    ),
            );

        let mut modal = modal_card(540.0, t)
            .gap(px(10.0))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(header_bar)
            .child(
                input_box(true, t)
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(icon(Ico::Search, 14.0, t.muted))
                    .child(div().flex_1().min_w_0().child(self.attach_picker_input.clone())),
            );
        if let Some(qb) = quick_bar {
            modal = modal.child(qb);
        }
        if let Some(notice) = limit_notice {
            modal = modal.child(
                div()
                    .id("att-limit-notice")
                    .w_full()
                    .px(px(8.0))
                    .py(px(5.0))
                    .rounded(px(t.r_ctrl))
                    .bg(with_alpha(t.warn, if t.is_light { 24 } else { 28 }))
                    .text_size(px(T_CAPTION))
                    .text_color(t.warn)
                    .child(SharedString::from(notice)),
            );
        }
        modal
            .child(body_scroll)
            .child(hairline_h(t))
            .child(footer)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{
        collect_dir_entries, dir_entry_matches, ensure_selected_path, AttachDirEntry,
        MAX_DIR_ENTRIES,
    };
    use crate::gui::app::FolkApp;
    use crate::gui::persistence::TEST_SETTINGS_LOCK;
    use crate::gui::root::{register_folk_keybindings, FolkRoot};
    use crate::gui::theme::FolkAssets;
    use folk::agent::Config;
    use gpui::{Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, TestApp};
    use std::fs;
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

    fn entry(name: impl Into<String>) -> AttachDirEntry {
        let name = name.into();
        AttachDirEntry {
            path: PathBuf::from(&name),
            name,
            is_dir: false,
            size: None,
        }
    }

    fn unique_test_dir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        std::env::temp_dir().join(format!("folk-{tag}-{}-{nanos}", std::process::id()))
    }

    #[test]
    fn folder_filter_applies_before_result_cap() {
        let entries = (0..MAX_DIR_ENTRIES)
            .map(|i| entry(format!("unrelated-{i}")))
            .chain(std::iter::once(entry("needle-after-cap")));

        let matching_entries = entries
            .filter(|item| dir_entry_matches(&item.name, "needle", false));
        let (matches, truncated) = collect_dir_entries(matching_entries, "", true);

        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].name, "needle-after-cap");
        assert!(!truncated);
    }

    #[test]
    fn hidden_entries_do_not_consume_visible_cap() {
        let entries = (0..MAX_DIR_ENTRIES)
            .map(|i| entry(format!(".hidden-{i}")))
            .chain(std::iter::once(entry("visible.txt")));

        let (matches, truncated) = collect_dir_entries(entries, "", false);

        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].name, "visible.txt");
        assert!(!truncated);
    }

    #[test]
    fn folder_results_report_when_matching_entries_are_capped() {
        let entries = (0..=MAX_DIR_ENTRIES).map(|i| entry(format!("match-{i}")));

        let (matches, truncated) = collect_dir_entries(entries, "match", false);

        assert_eq!(matches.len(), MAX_DIR_ENTRIES);
        assert!(truncated);
    }

    #[test]
    fn double_click_selection_is_idempotent() {
        let path = PathBuf::from("file.rs");
        let mut selected = vec![path.clone()];

        ensure_selected_path(&mut selected, &path);

        assert_eq!(selected, vec![path]);
    }

    #[test]
    fn attach_picker_double_click_with_multi_select_attaches_both_files() {
        let _g = TEST_SETTINGS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let base = unique_test_dir("att-dblclick");
        let files_dir = base.join("files");
        let sd = base.join("sess");
        fs::create_dir_all(&files_dir).unwrap();
        fs::create_dir_all(&sd).unwrap();
        let file_a = files_dir.join("alpha.rs");
        let file_b = files_dir.join("beta.md");
        fs::write(&file_a, "fn alpha() {}\n").unwrap();
        fs::write(&file_b, "# Beta\n").unwrap();

        let text_system = Arc::new(gpui_renderer_wgpu::CosmicTextSystem::new("Noto Sans"));
        let mut cx = TestApp::with_text_system_and_assets(text_system, Arc::new(FolkAssets));
        cx.update(register_folk_keybindings);

        let files_dir_open = files_dir.clone();
        let mut window = cx.open_window(|_, cx| {
            let mut app = FolkApp::new(Config {
                base_url: "http://127.0.0.1:1/v1".into(),
                workdir: base.clone(),
                session_dir: Some(sd.clone()),
                ..Config::default()
            });
            app.demo.mode = true;
            app.no_project_active = false;
            app.open_attach_picker();
            app.attach_picker_navigate(files_dir_open);
            FolkRoot::from_app(app, cx)
        });
        window.draw();

        // Rows in Folders mode: [0]="..", [1]="alpha.rs", [2]="beta.md".
        let (pt_a, pt_b) = window.update(|root, _, _| {
            let rows = root.app.attach_picker_rows();
            let idx_a = rows.iter().position(|r| r.path == file_a).expect("row A");
            let idx_b = rows.iter().position(|r| r.path == file_b).expect("row B");
            let ba = root
                .scroll_attach_picker
                .bounds_for_item(idx_a)
                .expect("bounds for row A");
            let bb = root
                .scroll_attach_picker
                .bounds_for_item(idx_b)
                .expect("bounds for row B");
            (ba.center(), bb.center())
        });

        // Single-click A then single-click B so both A and B are checked.
        window.simulate_click(pt_a, MouseButton::Left);
        window.draw();
        window.simulate_click(pt_b, MouseButton::Left);
        window.draw();
        window.update(|root, _, _| {
            assert_eq!(root.app.attach_picker.selected, vec![file_a.clone(), file_b.clone()]);
        });

        // Double-click B (real 2-click sequence: click_count 1 then click_count 2).
        // Even though click 1 fires first, click 2 must explicitly include B and attach BOTH A and B.
        window.simulate_event(MouseDownEvent {
            button: MouseButton::Left,
            position: pt_b,
            modifiers: Modifiers::none(),
            click_count: 1,
            first_mouse: false,
        });
        window.simulate_event(MouseUpEvent {
            button: MouseButton::Left,
            position: pt_b,
            modifiers: Modifiers::none(),
            click_count: 1,
        });
        window.draw();
        window.simulate_event(MouseDownEvent {
            button: MouseButton::Left,
            position: pt_b,
            modifiers: Modifiers::none(),
            click_count: 2,
            first_mouse: false,
        });
        window.simulate_event(MouseUpEvent {
            button: MouseButton::Left,
            position: pt_b,
            modifiers: Modifiers::none(),
            click_count: 2,
        });
        window.draw();

        let a_canon = fs::canonicalize(&file_a).unwrap();
        let b_canon = fs::canonicalize(&file_b).unwrap();
        window.update(|root, _, _| {
            assert!(
                !root.app.attach_picker.open,
                "double-click must commit and close picker"
            );
            let deadline = Instant::now() + Duration::from_secs(3);
            while Instant::now() < deadline && root.app.composer.pending_attachments.len() < 2 {
                root.app.poll_background();
                std::thread::sleep(Duration::from_millis(10));
            }
            assert_eq!(
                root.app.composer.pending_attachments.len(),
                2,
                "both checked files A and B must be attached"
            );
            let sources: Vec<PathBuf> = root
                .app
                .composer
                .pending_attachment_sources
                .values()
                .cloned()
                .collect();
            assert!(sources.contains(&a_canon), "missing A in {sources:?}");
            assert!(sources.contains(&b_canon), "missing B in {sources:?}");
        });

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn attach_picker_large_dir_filters_before_cap_and_surfaces_limit_notice() {
        let _g = TEST_SETTINGS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let base = unique_test_dir("att-largedir");
        let big_dir = base.join("many");
        let sd = base.join("sess");
        fs::create_dir_all(&big_dir).unwrap();
        fs::create_dir_all(&sd).unwrap();
        for i in 0..(MAX_DIR_ENTRIES + 4) {
            fs::File::create(big_dir.join(format!("item-{i:04}.txt"))).unwrap();
        }
        let needle = big_dir.join("zzz-needle.txt");
        fs::write(&needle, "found after cap\n").unwrap();

        let text_system = Arc::new(gpui_renderer_wgpu::CosmicTextSystem::new("Noto Sans"));
        let mut cx = TestApp::with_text_system_and_assets(text_system, Arc::new(FolkAssets));
        cx.update(register_folk_keybindings);

        let big_dir_open = big_dir.clone();
        let mut window = cx.open_window(|_, cx| {
            let mut app = FolkApp::new(Config {
                base_url: "http://127.0.0.1:1/v1".into(),
                workdir: base.clone(),
                session_dir: Some(sd.clone()),
                ..Config::default()
            });
            app.demo.mode = true;
            app.no_project_active = false;
            app.open_attach_picker();
            app.attach_picker_navigate(big_dir_open);
            FolkRoot::from_app(app, cx)
        });
        window.draw();

        let truncated_scroll_top = window.update(|root, _, _| {
            assert!(root.app.attach_picker.dir_cache_truncated);
            assert_eq!(root.app.attach_picker.dir_cache.len(), MAX_DIR_ENTRIES);
            let rows_len = root.scroll_attach_picker.children_count();
            assert!(rows_len >= MAX_DIR_ENTRIES);
            let notice = root
                .app
                .attach_picker_limit_notice(rows_len)
                .expect("limit notice must be active when directory exceeds cap");
            assert!(notice.contains("2,000"));
            root.scroll_attach_picker.bounds().top()
        });

        // Filtering must scan all directory entries before hitting MAX_DIR_ENTRIES,
        // find `zzz-needle.txt`, and clear the truncation notice banner.
        window.update(|root, _, cx| {
            root.app.attach_picker.query = "zzz-needle".into();
            root.app.attach_picker.sel = 0;
            cx.notify();
        });
        window.draw();

        let needle_pt = window.update(|root, _, _| {
            assert!(!root.app.attach_picker.dir_cache_truncated);
            assert_eq!(root.app.attach_picker.dir_cache.len(), 1);
            assert_eq!(root.app.attach_picker.dir_cache[0].name, "zzz-needle.txt");
            assert_eq!(root.scroll_attach_picker.children_count(), 1);
            assert!(root.app.attach_picker_limit_notice(1).is_none());
            assert!(
                root.scroll_attach_picker.bounds().top() < truncated_scroll_top,
                "removing the truncation banner must shift the scroll viewport upward"
            );
            root.scroll_attach_picker
                .bounds_for_item(0)
                .expect("bounds for filtered needle row")
                .center()
        });

        // Double-click the filtered match to verify end-to-end attachment.
        window.simulate_event(MouseDownEvent {
            button: MouseButton::Left,
            position: needle_pt,
            modifiers: Modifiers::none(),
            click_count: 1,
            first_mouse: false,
        });
        window.simulate_event(MouseUpEvent {
            button: MouseButton::Left,
            position: needle_pt,
            modifiers: Modifiers::none(),
            click_count: 1,
        });
        window.draw();
        window.simulate_event(MouseDownEvent {
            button: MouseButton::Left,
            position: needle_pt,
            modifiers: Modifiers::none(),
            click_count: 2,
            first_mouse: false,
        });
        window.simulate_event(MouseUpEvent {
            button: MouseButton::Left,
            position: needle_pt,
            modifiers: Modifiers::none(),
            click_count: 2,
        });
        window.draw();

        let needle_canon = fs::canonicalize(&needle).unwrap();
        window.update(|root, _, _| {
            assert!(!root.app.attach_picker.open);
            let deadline = Instant::now() + Duration::from_secs(3);
            while Instant::now() < deadline && root.app.composer.pending_attachments.is_empty() {
                root.app.poll_background();
                std::thread::sleep(Duration::from_millis(10));
            }
            assert_eq!(root.app.composer.pending_attachments.len(), 1);
            assert!(root
                .app
                .composer
                .pending_attachment_sources
                .values()
                .any(|p| p == &needle_canon));
        });

        let _ = fs::remove_dir_all(&base);
    }
}
