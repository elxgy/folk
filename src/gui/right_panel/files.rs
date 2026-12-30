// Right panel Files tab: virtualized O(visible-rows) collapsible folder tree with git status
// dots, instant Refresh button, and automatic flat search mode when filtering.
use crate::gui::root::FolkRoot;
use crate::gui::theme::{icon, spx as px, with_alpha, Ico, Theme, MONO_FONT, T_CAPTION, T_MICRO};
use crate::gui::ui_kit::{folk_tooltip, icon_btn, ScrollbarTarget};
use gpui::{div, prelude::*, uniform_list, AnyElement, Context, Hsla, SharedString};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FileTreeRow {
    pub(crate) rel: String,
    pub(crate) name: String,
    pub(crate) depth: usize,
    pub(crate) is_dir: bool,
    pub(crate) is_open: bool,
}

#[derive(Default)]
struct DirNode {
    dirs: BTreeMap<String, DirNode>,
    files: Vec<String>,
}

/// Build flattened visible folder/file tree rows from a sorted workspace file index
/// (zero filesystem I/O inside `render()`).
pub(crate) fn flatten_file_tree(
    files: &[String],
    expanded: &HashSet<String>,
) -> Vec<FileTreeRow> {
    let mut root = DirNode::default();
    for rel in files {
        let parts: Vec<&str> = rel.split('/').filter(|s| !s.is_empty()).collect();
        if parts.is_empty() {
            continue;
        }
        let mut cur = &mut root;
        for &dir in &parts[..parts.len() - 1] {
            cur = cur.dirs.entry(dir.to_string()).or_default();
        }
        cur.files.push(parts[parts.len() - 1].to_string());
    }

    fn walk(
        node: &DirNode,
        prefix: &str,
        depth: usize,
        expanded: &HashSet<String>,
        out: &mut Vec<FileTreeRow>,
    ) {
        let mut dir_names: Vec<&String> = node.dirs.keys().collect();
        dir_names.sort_by_key(|a| a.to_lowercase());
        for dname in dir_names {
            let rel = if prefix.is_empty() {
                dname.clone()
            } else {
                format!("{prefix}/{dname}")
            };
            let is_open = expanded.contains(&rel);
            out.push(FileTreeRow {
                rel: rel.clone(),
                name: dname.clone(),
                depth,
                is_dir: true,
                is_open,
            });
            if is_open {
                if let Some(child) = node.dirs.get(dname) {
                    walk(child, &rel, depth + 1, expanded, out);
                }
            }
        }
        let mut file_names = node.files.clone();
        file_names.sort_by_key(|a| a.to_lowercase());
        file_names.dedup();
        for fname in file_names {
            let rel = if prefix.is_empty() {
                fname.clone()
            } else {
                format!("{prefix}/{fname}")
            };
            out.push(FileTreeRow {
                rel,
                name: fname,
                depth,
                is_dir: false,
                is_open: false,
            });
        }
    }

    let mut out = Vec::new();
    walk(&root, "", 0, expanded, &mut out);
    out
}

fn git_dot_color(status: &str, t: Theme) -> Hsla {
    match status {
        "A" | "?" => t.ok,
        "D" => t.red,
        _ => t.diff_mod,
    }
}

impl FolkRoot {
    pub(crate) fn render_rp_files(&mut self, t: Theme, cx: &mut Context<Self>) -> AnyElement {
        if self.app.no_project_active {
            return div()
                .size_full()
                .px(px(20.0))
                .py(px(36.0))
                .flex()
                .flex_col()
                .items_center()
                .gap(px(6.0))
                .child(icon(Ico::CircleDot, 18.0, t.faint))
                .child(
                    div()
                        .text_size(px(T_MICRO))
                        .text_color(t.muted)
                        .child("No project selected"),
                )
                .child(
                    div()
                        .text_size(px(T_CAPTION))
                        .text_color(t.faint)
                        .child("Pick a project to browse workspace files."),
                )
                .into_any_element();
        }
        self.app.ensure_file_index();
        let filter = self.app.rp.files_filter.trim().to_lowercase();
        let has_filter = !filter.is_empty();
        let active_rel = self.app.open_file.as_ref().map(|fv| fv.rel.clone());
        let indexing = self.app.rp.file_index_pending && self.app.rp.file_index.is_empty();
        let workspace_empty = !indexing && self.app.rp.file_index.is_empty();

        // Build per-file and parent-folder git status lookup maps
        let mut git_file_status: HashMap<String, String> = HashMap::new();
        let mut git_dirty_dirs: HashSet<String> = HashSet::new();
        if let Some(snap) = self
            .app
            .git
            .status
            .as_ref()
            .filter(|g| g.workdir == self.app.cfg.workdir)
        {
            for cf in &snap.changed {
                git_file_status.insert(cf.rel.clone(), cf.status.clone());
                let mut p = Path::new(&cf.rel).parent();
                while let Some(dir) = p {
                    let s = dir.display().to_string();
                    if s.is_empty() {
                        break;
                    }
                    git_dirty_dirs.insert(s);
                    p = dir.parent();
                }
            }
        }
        let git_file_status = Arc::new(git_file_status);
        let git_dirty_dirs = Arc::new(git_dirty_dirs);

        let search = div()
            .flex_shrink_0()
            .pl(px(12.0))
            .pr(px(16.0))
            .pt(px(8.0))
            .pb(px(10.0))
            .flex()
            .items_center()
            .gap(px(6.0))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h(px(30.0))
                    .px(px(9.0))
                    .rounded(px(t.r_ctrl))
                    .bg(t.bg)
                    .border_1()
                    .border_color(with_alpha(
                        t.input_border,
                        if t.is_light { 130 } else { 95 },
                    ))
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(icon(Ico::Search, 13.0, t.faint))
                    .child(div().flex_1().min_w_0().child(self.rp_files_filter.clone()))
                    .when(has_filter, |d| {
                        d.child(
                            div()
                                .id("rp-files-clear")
                                .size(px(18.0))
                                .rounded(px(t.r_chip))
                                .cursor_pointer()
                                .tooltip(folk_tooltip("Clear filter"))
                                .hover(|s| s.bg(t.hover_side))
                                .flex()
                                .items_center()
                                .justify_center()
                                .on_mouse_down(
                                    gpui::MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.app.rp.files_filter.clear();
                                        cx.notify();
                                    }),
                                )
                                .child(icon(Ico::X, 11.0, t.muted)),
                        )
                    }),
            )
            .child(
                icon_btn("rp-files-refresh", Ico::Refresh, 28.0, 14.0, false, false, t)
                    .tooltip(folk_tooltip("Refresh files & git status"))
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.app.caches.dir.clear();
                            this.app.caches.io.clear();
                            this.app.rp.file_index_at = None;
                            this.app.git.session_artifacts_cache = None;
                            this.app.request_git_refresh(true);
                            this.app.ensure_file_index();
                            cx.notify();
                        }),
                    ),
            );

        let body: AnyElement = if has_filter {
            let matches: Arc<Vec<String>> = Arc::new(
                self.app
                    .rp
                    .file_index
                    .iter()
                    .filter(|rel| rel.to_lowercase().contains(&filter))
                    .cloned()
                    .collect(),
            );
            if matches.is_empty() {
                div()
                    .flex_1()
                    .py(px(24.0))
                    .flex()
                    .justify_center()
                    .text_size(px(T_CAPTION))
                    .text_color(t.faint)
                    .child("No matching files")
                    .into_any_element()
            } else {
                let count = matches.len();
                let items = matches.clone();
                let g_files = git_file_status.clone();
                let list = uniform_list(
                    "rp-files-filtered",
                    count,
                    cx.processor(move |_this, range: std::ops::Range<usize>, _, cx| {
                        let mut out = Vec::with_capacity(range.len());
                        for i in range {
                            let Some(rel) = items.get(i) else {
                                continue;
                            };
                            let is_open = active_rel.as_deref() == Some(rel.as_str());
                            let p = Path::new(rel);
                            let fname = p
                                .file_name()
                                .map(|n| n.to_string_lossy().to_string())
                                .unwrap_or_else(|| rel.clone());
                            let dir = p
                                .parent()
                                .map(|d| d.display().to_string())
                                .filter(|s| !s.is_empty());
                            let gdot = g_files.get(rel).map(|st| git_dot_color(st, t));
                            let rel_open = rel.clone();

                            out.push(
                                div()
                                    .w_full()
                                    .h(px(28.0))
                                    .pl(px(12.0))
                                    .pr(px(16.0))
                                    .pb(px(1.0))
                                    .child(
                                        div()
                                            .id(SharedString::from(format!("rp-flt-{i}")))
                                            .size_full()
                                            .px(px(7.0))
                                            .rounded(px(t.r_chip))
                                            .cursor_pointer()
                                            .bg(if is_open {
                                                t.sel_side
                                            } else {
                                                gpui::transparent_black()
                                            })
                                            .hover(|s| {
                                                s.bg(if is_open { t.sel_side } else { t.hover_side })
                                            })
                                            .flex()
                                            .items_center()
                                            .gap(px(6.0))
                                            .on_mouse_down(
                                                gpui::MouseButton::Left,
                                                cx.listener(move |this, _, _, cx| {
                                                    let full = this.app.cfg.workdir.join(&rel_open);
                                                    this.app.open_file_view(&full, &rel_open);
                                                    cx.notify();
                                                }),
                                            )
                                            .child(icon(
                                                Ico::FileText,
                                                12.5,
                                                if is_open { t.link_prose } else { t.faint },
                                            ))
                                            .child(
                                                div()
                                                    .text_size(px(T_MICRO))
                                                    .text_color(if is_open { t.ink } else { t.soft })
                                                    .flex_shrink_0()
                                                    .child(SharedString::from(fname)),
                                            )
                                            .when_some(dir, |d, dp| {
                                                d.child(
                                                    div()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .truncate()
                                                        .font_family(MONO_FONT)
                                                        .text_size(px(10.5))
                                                        .text_color(t.faint)
                                                        .child(SharedString::from(dp)),
                                                )
                                            })
                                            .when_some(gdot, |d, col| {
                                                d.child(
                                                    div()
                                                        .size(px(5.5))
                                                        .rounded_full()
                                                        .flex_shrink_0()
                                                        .bg(col),
                                                )
                                            }),
                                    ),
                            );
                        }
                        out
                    }),
                )
                .track_scroll(&self.scroll_rp_files)
                .size_full()
                .pb(px(12.0));

                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(list)
                    .when_some(
                        self.render_vscrollbar(ScrollbarTarget::RightPanelFiles, t, cx),
                        |d, sb| d.child(sb),
                    )
                    .into_any_element()
            }
        } else if indexing {
            div()
                .flex_1()
                .py(px(24.0))
                .flex()
                .justify_center()
                .text_size(px(T_CAPTION))
                .text_color(t.faint)
                .child("Indexing workspace files…")
                .into_any_element()
        } else if workspace_empty {
            div()
                .flex_1()
                .py(px(24.0))
                .flex()
                .flex_col()
                .items_center()
                .gap(px(6.0))
                .child(icon(Ico::Folder, 18.0, t.faint))
                .child(
                    div()
                        .text_size(px(T_CAPTION))
                        .text_color(t.muted)
                        .child("No files in this folder"),
                )
                .into_any_element()
        } else {
            let tree_rows = Arc::new(flatten_file_tree(
                &self.app.rp.file_index,
                &self.app.side.expanded,
            ));
            let count = tree_rows.len();
            let g_files = git_file_status.clone();
            let g_dirs = git_dirty_dirs.clone();

            let list = uniform_list(
                "rp-files-tree",
                count,
                cx.processor(move |_this, range: std::ops::Range<usize>, _, cx| {
                    let mut out = Vec::with_capacity(range.len());
                    for i in range {
                        let Some(row) = tree_rows.get(i) else {
                            continue;
                        };
                        let indent = (row.depth as f32) * 14.0;
                        let is_open_file = !row.is_dir && active_rel.as_deref() == Some(row.rel.as_str());
                        let gdot = if row.is_dir {
                            (!row.is_open && g_dirs.contains(&row.rel)).then_some(t.diff_mod)
                        } else {
                            g_files.get(&row.rel).map(|st| git_dot_color(st, t))
                        };
                        let rel_act = row.rel.clone();
                        let is_dir = row.is_dir;

                        out.push(
                            div()
                                .w_full()
                                .h(px(28.0))
                                .pl(px(12.0))
                                .pr(px(16.0))
                                .pb(px(1.0))
                                .child(
                                    div()
                                        .id(SharedString::from(format!("rp-tr-{i}")))
                                        .size_full()
                                        .pl(px(6.0 + indent))
                                        .pr(px(7.0))
                                        .rounded(px(t.r_chip))
                                        .cursor_pointer()
                                        .bg(if is_open_file {
                                            t.sel_side
                                        } else {
                                            gpui::transparent_black()
                                        })
                                        .hover(|s| {
                                            s.bg(if is_open_file {
                                                t.sel_side
                                            } else {
                                                t.hover_side
                                            })
                                        })
                                        .flex()
                                        .items_center()
                                        .gap(px(5.0))
                                        .on_mouse_down(
                                            gpui::MouseButton::Left,
                                            cx.listener(move |this, _, _, cx| {
                                                if is_dir {
                                                    if this.app.side.expanded.contains(&rel_act) {
                                                        this.app.side.expanded.remove(&rel_act);
                                                    } else {
                                                        this.app.side.expanded.insert(rel_act.clone());
                                                    }
                                                } else {
                                                    let full = this.app.cfg.workdir.join(&rel_act);
                                                    this.app.open_file_view(&full, &rel_act);
                                                }
                                                cx.notify();
                                            }),
                                        )
                                        .when(is_dir, |d| {
                                            d.child(icon(
                                                if row.is_open {
                                                    Ico::ChevDown
                                                } else {
                                                    Ico::ChevRight
                                                },
                                                11.5,
                                                t.faint,
                                            ))
                                            .child(icon(
                                                if row.is_open {
                                                    Ico::FolderOpen
                                                } else {
                                                    Ico::Folder
                                                },
                                                13.5,
                                                t.muted,
                                            ))
                                        })
                                        .when(!is_dir, |d| {
                                            d.child(div().w(px(11.5)).flex_shrink_0()).child(icon(
                                                Ico::FileText,
                                                13.0,
                                                if is_open_file {
                                                    t.link_prose
                                                } else {
                                                    t.faint
                                                },
                                            ))
                                        })
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .truncate()
                                                .text_size(px(T_MICRO))
                                                .text_color(if is_open_file { t.ink } else { t.soft })
                                                .child(SharedString::from(row.name.clone())),
                                        )
                                        .when_some(gdot, |d, col| {
                                            d.child(
                                                div()
                                                    .size(px(5.5))
                                                    .rounded_full()
                                                    .flex_shrink_0()
                                                    .bg(col),
                                            )
                                        }),
                                ),
                        );
                    }
                    out
                }),
            )
            .track_scroll(&self.scroll_rp_files)
            .size_full()
            .pb(px(12.0));

            div()
                .relative()
                .flex_1()
                .min_h_0()
                .child(list)
                .when_some(
                    self.render_vscrollbar(ScrollbarTarget::RightPanelFiles, t, cx),
                    |d, sb| d.child(sb),
                )
                .into_any_element()
        };

        div()
            .size_full()
            .flex()
            .flex_col()
            .child(search)
            .child(body)
            .into_any_element()
    }
}
