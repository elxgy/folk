// Drafts, sessions, file/diff/patch views, and view/cache resets.
use super::*;
use crate::gui::file_viewer::{self, load_diff_view, load_file_view, FileView};
use crate::gui::persistence::*;
use folk::agent;
use folk::json;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[derive(Clone, Debug, Default)]
pub(crate) struct LoadedSessionContext {
    pub(crate) tokens: usize,
    pub(crate) measured: bool,
    pub(crate) breakdown: agent::ContextBreakdown,
    pub(crate) timings: TurnTimings,
    pub(crate) window: usize,
}

impl FolkApp {
    pub(crate) fn read_session_wire_breakdown(
        dir: &Path,
        oracle_enabled: bool,
    ) -> agent::ContextBreakdown {
        fs::read_to_string(dir.join("transcript.json"))
            .ok()
            .map(|raw| {
                let msgs: Vec<Value> = raw
                    .lines()
                    .filter(|l| !l.trim().is_empty())
                    .filter_map(|l| json::parse(l).ok())
                    .collect();
                if msgs.is_empty() {
                    agent::ContextBreakdown::default()
                } else {
                    let tool_tok = agent::active_tool_schema_tokens(0, oracle_enabled, true);
                    agent::wire_context_breakdown(&msgs, tool_tok)
                }
            })
            .unwrap_or_default()
    }

    pub(crate) fn read_session_context_state_for(
        dir: &Path,
        oracle_enabled: bool,
    ) -> LoadedSessionContext {
        let saved = read_session_context(dir);
        let saved_window = saved.as_ref().map(|s| s.window).unwrap_or(0);
        let Ok(raw) = fs::read_to_string(dir.join("transcript.json")) else {
            return LoadedSessionContext {
                window: saved_window,
                ..LoadedSessionContext::default()
            };
        };
        let sig = transcript_signature(&raw);
        let msgs: Vec<Value> = raw
            .lines()
            .filter(|l| !l.trim().is_empty())
            .filter_map(|l| json::parse(l).ok())
            .collect();
        if msgs.is_empty() {
            return LoadedSessionContext {
                window: saved_window,
                ..LoadedSessionContext::default()
            };
        }
        let tool_tok = agent::active_tool_schema_tokens(0, oracle_enabled, true);
        let breakdown = agent::wire_context_breakdown(&msgs, tool_tok);
        if let Some(s) = saved {
            if s.transcript_sig == sig && s.tokens > 0 {
                return LoadedSessionContext {
                    tokens: s.tokens,
                    measured: s.measured,
                    breakdown,
                    timings: s.timings,
                    window: s.window,
                };
            }
        }
        LoadedSessionContext {
            tokens: breakdown.total(),
            measured: false,
            breakdown,
            timings: TurnTimings::default(),
            window: saved_window,
        }
    }

    pub(crate) fn read_session_context_state(&self, dir: &Path) -> LoadedSessionContext {
        Self::read_session_context_state_for(dir, self.cfg.oracle.is_enabled())
    }

    pub(crate) fn persist_session_context(
        &self,
        dir: &Path,
        tokens: usize,
        measured: bool,
        timings: &TurnTimings,
    ) {
        if self.demo.mode || tokens == 0 {
            return;
        }
        let Ok(raw) = fs::read_to_string(dir.join("transcript.json")) else {
            return;
        };
        if raw.trim().is_empty() {
            return;
        }
        let sig = transcript_signature(&raw);
        let existing_win = read_session_context(dir).map(|c| c.window).unwrap_or(0);
        let window = if self.server.ctx_window > 0 {
            self.server.ctx_window
        } else {
            existing_win
        };
        write_session_context(
            dir,
            &SessionContextMeta {
                tokens,
                measured,
                window,
                transcript_sig: sig,
                timings: timings.clone(),
            },
        );
    }


    pub(crate) fn open_diff_view(&mut self, rel: &str) {
        self.close_all_popups();
        self.open_file = Some(load_diff_view(&self.cfg.workdir, rel));
        self.settings.open = false;
    }


    pub(crate) fn clear_project_caches(&mut self) {
        self.caches.dir.clear();
        self.caches.io.clear();
        self.rp.list_cache.clear();
        self.side.expanded.clear();
        self.rp.file_index_at = None;
        self.git.next_refresh = Instant::now();
    }

    pub(crate) fn ensure_file_index(&mut self) {
        let root = &self.cfg.workdir;
        let fresh = self.rp.file_index_root.as_deref() == Some(root.as_path())
            && self
                .rp.file_index_at
                .map(|t| t.elapsed() < FILE_INDEX_TTL)
                .unwrap_or(false);
        if fresh {
            return;
        }
        let mut out = Vec::new();
        walk_files(root, root, &mut out, FILE_INDEX_CAP);
        self.rp.file_index = out;
        self.rp.file_index_root = Some(root.clone());
        self.rp.file_index_at = Some(Instant::now());
    }

    pub(crate) fn close_all_popups(&mut self) {
        self.picker.open = false;
        self.composer.model_menu_open = false;
        self.composer.loop_menu_open = false;
        self.composer.stash_popup_open = false;
        self.oracle.picker_open = false;
        self.oracle.filter.clear();
    }

    pub(crate) fn close_settings(&mut self) {
        self.commit_settings_fields();
        self.oracle.picker_open = false;
        self.oracle.picker_anchor = None;
        self.oracle.filter.clear();
        self.settings.oracle_revealed = false;
        self.settings.open = false;
    }

    pub(crate) fn save_settings_live(&self) {
        if !self.demo.mode {
            let _ = save_settings(&self.settings_snapshot());
        }
    }

    pub(crate) fn show_workspace_panel(&mut self, vw: f32) {
        if !self.rp.open {
            self.toggle_workspace_panel(vw);
        } else {
            let (shown, _, _, _) = self.rp_layout(vw);
            if !shown {
                self.side.open = false;
                self.side.dirty = true;
            }
        }
    }

    pub(crate) fn reset_view_state(&mut self) {
        self.close_all_popups();
        self.auto_expanded_tools.clear();
        self.thread_find.open = false;
        self.thread_find.query.clear();
        self.composer.last_prompt = None;
        self.last_timings = TurnTimings::default();
        self.thread_find.scroll_to_line_idx = None;
        self.composer.pending_attachments.clear();
        self.composer.popup_dismissed_for = None;
        self.dialogs.widget_agent_request = None;
    }


    pub(crate) fn mark_drafts_dirty(&mut self) {
        self.composer.drafts_dirty = true;
        if self.composer.drafts_dirty_at.is_none() {
            self.composer.drafts_dirty_at = Some(Instant::now());
        }
    }

    pub(crate) fn persist_drafts(&mut self) {
        if !self.demo.mode {
            let list: Vec<(String, String)> = self
                .side.pending_drafts
                .iter()
                .filter(|d| !d.text.trim().is_empty())
                .map(|d| (d.project.clone(), d.text.clone()))
                .collect();
            let _ = save_saved_drafts(&list);
        }
        self.composer.drafts_dirty = false;
        self.composer.drafts_dirty_at = None;
    }

    pub(crate) fn save_current_input(&mut self) {
        if let Some(id) = self.side.active_draft {
            let text = self.composer.input.clone();
            let mut changed = false;
            if let Some(d) = self.side.pending_drafts.iter_mut().find(|d| d.id == id) {
                if d.text != text {
                    d.text = text;
                    changed = true;
                }
            }
            if changed {
                self.mark_drafts_dirty();
            }
        } else if let Some(sd) = &self.cfg.session_dir {
            let k = sd.display().to_string();
            if self.composer.input.is_empty() {
                self.composer.drafts.remove(&k);
            } else {
                self.composer.drafts.insert(k, self.composer.input.clone());
            }
        }
    }

    pub(crate) fn sync_active_draft_text(&mut self) {
        if let Some(id) = self.side.active_draft {
            let text = self.composer.input.clone();
            let mut changed = false;
            if let Some(d) = self.side.pending_drafts.iter_mut().find(|d| d.id == id) {
                if d.text != text {
                    d.text = text;
                    changed = true;
                }
            }
            if changed {
                self.mark_drafts_dirty();
            }
        }
    }

    pub(crate) fn load_session_draft(&mut self) {
        let k = self
            .cfg
            .session_dir
            .as_ref()
            .map(|d| d.display().to_string())
            .unwrap_or_else(|| "none".into());
        self.composer.input = self.composer.drafts.get(&k).cloned().unwrap_or_default();
    }

    pub(crate) fn activate_draft_inner(&mut self, id: u64) {
        let Some((project, text)) = self
            .side.pending_drafts
            .iter()
            .find(|d| d.id == id)
            .map(|d| (d.project.clone(), d.text.clone()))
        else {
            return;
        };
        self.side.active_draft = Some(id);
        self.cfg.session_dir = None;
        self.cfg.workdir = PathBuf::from(&project);
        self.default_project = project.clone();
        ensure_project(&mut self.projects, &project);
        self.clear_project_caches();
        self.open_file = None;
        self.settings.open = false;
        self.reset_view_state();
        self.lines.clear();
        self.open_thoughts.clear();
        self.expanded_tools.clear();
        self.rp.expanded_subagent_rows.clear();
        self.caches.thumb.clear();
        self.caches.lightbox.clear();
        self.lightbox_image = None;
        self.git.session_artifacts_cache = None;
        self.rp.ctx_tokens = 0;
        self.rp.ctx_measured = false;
        self.rp.ctx_breakdown = agent::ContextBreakdown::default();
        self.follow = true;
        self.composer.input = text;
        self.composer.reset_undo = true;
        self.side.find_text.clear();
        self.side.expanded_projects.insert(project.clone());
        self.side.expanded_projects
            .insert(self.default_project.clone());
        self.side.scroll_to_project = Some(project);
        self.composer.want_focus = true;
        self.save_settings_live();
    }

    pub(crate) fn activate_draft(&mut self, id: u64) -> bool {
        self.save_current_input();
        self.activate_draft_inner(id);
        true
    }

    pub(crate) fn open_new_thread(&mut self, project: &str) -> bool {
        let path = match normalize_project(Path::new(project)) {
            Ok(p) => p,
            Err(e) => {
                self.toast(&format!("Cannot open project: {e}"), true);
                return false;
            }
        };
        self.save_current_input();
        if let Some(id) = self.side.active_draft {
            if let Some(d) = self.side.pending_drafts.iter().find(|d| d.id == id) {
                if d.project == path && d.text.trim().is_empty() && self.lines.is_empty() {
                    self.composer.want_focus = true;
                    self.side.find_text.clear();
                    self.side.expanded_projects.insert(path);
                    return true;
                }
            }
        }
        if let Some(id) = self
            .side.pending_drafts
            .iter()
            .find(|d| d.project == path && d.text.trim().is_empty())
            .map(|d| d.id)
        {
            self.activate_draft_inner(id);
            return true;
        }
        let id = self.side.next_draft_id;
        self.side.next_draft_id += 1;
        let seq = self.side.next_draft_id;
        self.side.pending_drafts.push(ProjectDraft {
            id,
            project: path.clone(),
            text: String::new(),
            created_seq: seq,
        });
        self.activate_draft_inner(id);
        true
    }

    pub(crate) fn discard_draft(&mut self, id: u64) {
        let Some(pos) = self.side.pending_drafts.iter().position(|d| d.id == id) else {
            return;
        };
        let draft = self.side.pending_drafts.remove(pos);
        self.mark_drafts_dirty();
        if self.side.active_draft == Some(id) {
            self.side.active_draft = None;
            let latest = self.sessions.iter().find_map(|(d, _, _)| {
                if session_cwd(d).as_deref() == Some(draft.project.as_str()) {
                    Some(d.clone())
                } else {
                    None
                }
            });
            if let Some(dir) = latest {
                self.open_session(&dir);
            } else {
                self.cfg.workdir = PathBuf::from(&draft.project);
                let _ = self.open_new_thread(&draft.project);
            }
        }
    }

    pub(crate) fn materialize_active_draft(&mut self, fallback_title: Option<&str>) -> Result<(), String> {
        let Some(id) = self.side.active_draft else {
            return Err("No active draft".to_string());
        };
        self.sync_active_draft_text();
        let Some(project) = self
            .side.pending_drafts
            .iter()
            .find(|d| d.id == id)
            .map(|d| d.project.clone())
        else {
            return Err("No active draft".to_string());
        };
        let canon = normalize_project(Path::new(&project))
            .map_err(|_| format!("Project folder missing — choose another project: {project}"))?;
        let sd = agent::new_session_dir(None);
        let draft_title = self
            .side.pending_drafts
            .iter()
            .find(|d| d.id == id)
            .and_then(|d| {
                d.text
                    .lines()
                    .find(|l| !l.trim().is_empty())
                    .map(clean_thread_title)
            })
            .or_else(|| {
                fallback_title.and_then(|t| {
                    t.lines()
                        .find(|l| !l.trim().is_empty())
                        .map(clean_thread_title)
                })
            })
            .unwrap_or_else(|| "New thread".to_string());
        write_session_meta_title(&sd, Path::new(&canon), &draft_title);
        if !sd.join("meta.json").exists() {
            return Err("Could not create the session folder".to_string());
        }
        self.migrate_pending_attachments(&sd);
        self.cfg.workdir = PathBuf::from(&canon);
        self.default_project = canon;
        self.cfg.session_dir = Some(sd);
        self.side.pending_drafts.retain(|d| d.id != id);
        self.mark_drafts_dirty();
        self.side.active_draft = None;
        self.sessions = load_sessions(self.cfg.session_dir.as_deref());
        self.side.expanded_projects
            .insert(self.cfg.workdir.display().to_string());
        let _ = save_settings(&self.settings_snapshot());
        Ok(())
    }

    pub(crate) fn open_session(&mut self, dir: &Path) {
        self.save_current_input();
        self.side.active_draft = None;
        self.open_file = None;
        self.settings.open = false;
        self.reset_view_state();
        let oracle_enabled = self.cfg.oracle.is_enabled();
        if let Some(run) = self.runs.get(dir) {
            self.lines = run.lines_cache.clone();
            self.rp.ctx_tokens = run.ctx_tokens;
            self.rp.ctx_measured = run.ctx_measured;
            self.rp.ctx_breakdown = if run.ctx_breakdown.total() > 0 {
                run.ctx_breakdown
            } else {
                Self::read_session_wire_breakdown(dir, oracle_enabled)
            };
            self.last_timings = run.last_timings.clone();
            self.composer.last_prompt = Some(run.last_prompt.clone());
        } else {
            self.lines = session_lines(dir);
            if session_title(dir).is_none() {
                if let Some(first) = self
                    .lines
                    .iter()
                    .find_map(|l| l.strip_prefix("You: ").map(clean_thread_title))
                {
                    let cwd = session_cwd(dir)
                        .map(PathBuf::from)
                        .unwrap_or_else(|| self.cfg.workdir.clone());
                    write_session_meta_title(dir, &cwd, &first);
                }
            }
            let loaded = self.read_session_context_state(dir);
            self.rp.ctx_tokens = loaded.tokens;
            self.rp.ctx_measured = loaded.measured;
            self.rp.ctx_breakdown = loaded.breakdown;
            self.last_timings = loaded.timings;
            if self.server.ctx_window == 0 && loaded.window > 0 {
                self.server.ctx_window = loaded.window;
            }
            self.composer.last_prompt = self
                .lines
                .iter()
                .rev()
                .find_map(|l| l.strip_prefix("You: ").map(|s| s.to_string()));
        }
        self.open_thoughts.clear();
        self.follow = true;
        self.scroll_to_bottom_now = true;
        self.expanded_tools.clear();
        self.rp.expanded_subagent_rows.clear();
        self.caches.thumb.clear();
        self.caches.lightbox.clear();
        self.lightbox_image = None;
        self.git.session_artifacts_cache = None;
        self.unread_sessions.remove(dir);
        self.cfg.session_dir = Some(dir.to_path_buf());
        self.load_session_draft();
        self.composer.reset_undo = true;
        if let Some(cwd) = session_cwd(dir) {
            if let Ok(canon) = fs::canonicalize(&cwd) {
                if canon.is_dir() {
                    let key = canon.display().to_string();
                    self.cfg.workdir = canon;
                    self.default_project = key.clone();
                    ensure_project(&mut self.projects, &key);
                    self.clear_project_caches();
                    self.side.expanded_projects.insert(key);
                    self.save_settings_live();
                }
            }
        }
        self.side.expanded_projects
            .insert(self.cfg.workdir.display().to_string());
        self.composer.want_focus = false;
    }

    pub(crate) fn open_file_view(&mut self, full: &Path, rel: &str) {
        self.close_all_popups();
        self.open_file = Some(load_file_view(full, rel));
        self.settings.open = false;
    }

    pub(crate) fn open_file_view_at_line(&mut self, full: &Path, rel: &str, line: usize) {
        self.close_all_popups();
        let mut fv = load_file_view(full, rel);
        let ln = line.max(1);
        fv.pending_scroll_logical = Some(ln);
        fv.sel_start = Some(ln);
        fv.sel_end = Some(ln);
        self.open_file = Some(fv);
        self.settings.open = false;
    }

    pub(crate) fn open_commit_diff(&mut self, sha: &str) {
        let sha_clean = sha.trim();
        if sha_clean.is_empty() || !sha_clean.chars().all(|c| c.is_ascii_hexdigit()) {
            return;
        }
        let out = std::process::Command::new("git")
            .arg("-C")
            .arg(&self.cfg.workdir)
            .args(["show", "--stat", "-p", sha_clean])
            .stdin(std::process::Stdio::null())
            .output();
        match out {
            Ok(o) if o.status.success() => {
                let text = String::from_utf8_lossy(&o.stdout).to_string();
                if text.trim().is_empty() {
                    self.toast(&format!("Commit {sha_clean} has no diff"), false);
                } else {
                    self.open_patch_view(&format!("commit {sha_clean}"), text);
                }
            }
            _ => self.toast(&format!("Could not inspect commit {sha_clean}"), true),
        }
    }

    pub(crate) fn open_patch_view(&mut self, title: &str, diff_text: String) {
        self.close_all_popups();
        let lines = diff_text.lines().count();
        let bytes = diff_text.len();
        let counts = file_viewer::count_diff_lines(&diff_text);
        self.open_file = Some(FileView {
            path: PathBuf::from(title),
            rel: title.to_string(),
            text: diff_text.clone(),
            lines,
            bytes,
            truncated: false,
            error: None,
            wrap: false,
            is_diff: true,
            is_virtual_patch: true,
            diff_text: Some(diff_text),
            diff_counts: Some(counts),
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
        });
        self.settings.open = false;
    }

    pub(crate) fn cached_session_cwd(&mut self, dir: &Path) -> Option<String> {
        let now = Instant::now();
        if let Some((checked_at, mt, cached)) = self.caches.session_cwd.get(dir) {
            if checked_at.elapsed() < Duration::from_secs(3) {
                return cached.clone();
            }
            let cur_mt = mtime_of(&dir.join("meta.json"));
            if cur_mt == *mt {
                let res = cached.clone();
                self.caches.session_cwd
                    .insert(dir.to_path_buf(), (now, cur_mt, res.clone()));
                return res;
            }
        }
        let mt = mtime_of(&dir.join("meta.json"));
        let val = session_cwd(dir);
        self.caches.session_cwd
            .insert(dir.to_path_buf(), (now, mt, val.clone()));
        val
    }
}
