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
        let Ok(raw) = fs::read_to_string(dir.join("transcript.json")) else {
            let saved_window = read_session_context(dir).map(|s| s.window).unwrap_or(0);
            return LoadedSessionContext {
                window: saved_window,
                ..LoadedSessionContext::default()
            };
        };
        let msgs: Vec<Value> = raw
            .lines()
            .filter(|l| !l.trim().is_empty())
            .filter_map(|l| json::parse(l).ok())
            .collect();
        Self::read_session_context_state_from_messages(dir, oracle_enabled, &raw, &msgs)
    }

    pub(crate) fn read_session_context_state_from_messages(
        dir: &Path,
        oracle_enabled: bool,
        raw: &str,
        msgs: &[Value],
    ) -> LoadedSessionContext {
        let saved = read_session_context(dir);
        let saved_window = saved.as_ref().map(|s| s.window).unwrap_or(0);
        let sig = transcript_signature(raw);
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
        self.caches.canonical_path.clear();
        self.caches.attachments.clear();
        self.rp.list_cache.clear();
        self.rp.plan_cache = None;
        self.rp.goal_cache = None;
        self.side.expanded.clear();
        self.rp.file_index_at = None;
        self.rp.file_index_pending = false;
        self.git.next_refresh = Instant::now();
    }

    pub(crate) fn ensure_file_index(&mut self) {
        let root = self.cfg.workdir.clone();
        let same_root = self.rp.file_index_root.as_deref() == Some(root.as_path());
        let fresh = same_root
            && self
                .rp
                .file_index_at
                .map(|t| t.elapsed() < FILE_INDEX_TTL)
                .unwrap_or(false);
        if fresh {
            return;
        }
        if !same_root {
            self.rp.file_index.clear();
            self.rp.file_index_root = Some(root.clone());
        }
        if self.rp.file_index_pending {
            return;
        }
        #[cfg(test)]
        {
            let mut out = Vec::new();
            walk_files(&root, &root, &mut out, FILE_INDEX_CAP);
            self.rp.file_index = out;
            self.rp.file_index_root = Some(root);
            self.rp.file_index_at = Some(Instant::now());
            return;
        }
        #[cfg(not(test))]
        {
            self.rp.file_index_pending = true;
            let tx = self.rp.file_index_tx.clone();
            let wake = self.wake.clone();
            std::thread::spawn(move || {
                let mut out = Vec::new();
                walk_files(&root, &root, &mut out, FILE_INDEX_CAP);
                let _ = tx.send((root, out));
                wake.notify();
            });
        }
    }

    pub(crate) fn cached_attachment_path(&mut self, name: &str) -> Option<PathBuf> {
        let key = (self.cfg.session_dir.clone(), name.to_string());
        if let Some(hit) = self.caches.attachments.get(&key) {
            return hit.clone();
        }
        let resolved =
            resolve_attachment_path(self.cfg.session_dir.as_deref(), &self.cfg.workdir, name);
        if self.caches.attachments.len() >= 256 {
            self.caches.attachments.clear();
        }
        self.caches.attachments.insert(key, resolved.clone());
        resolved
    }

    pub(crate) fn close_all_popups(&mut self) {
        self.picker.open = false;
        self.composer.model_menu_open = false;
        self.composer.loop_menu_open = false;
        self.composer.stash_popup_open = false;
        self.oracle.picker_open = false;
        self.oracle.filter.clear();
        self.rp.add_widget_menu_open = false;
        self.rp.open_widget_menu = None;
    }

    pub(crate) fn close_inline_popups(&mut self) -> bool {
        let mut changed = false;
        if self.composer.stash_popup_open {
            self.composer.stash_popup_open = false;
            changed = true;
        }
        if self.rp.add_widget_menu_open {
            self.rp.add_widget_menu_open = false;
            changed = true;
        }
        if self.rp.open_widget_menu.take().is_some() {
            changed = true;
        }
        changed
    }

    pub(crate) fn close_settings(&mut self) {
        self.commit_settings_fields();
        self.oracle.picker_open = false;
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
        self.final_reply_ids.clear();
        self.rp.goal_cache = None;
        self.rp.plan_cache = None;
        self.close_all_popups();
        self.auto_expanded_tools.clear();
        self.thread_find.open = false;
        self.thread_find.query.clear();
        self.composer.last_prompt = None;
        self.last_timings = TurnTimings::default();
        self.rp.last_prompt_tokens = None;
        self.composer.pending_attachments.clear();
        self.composer.pending_attachment_sources.clear();
        self.composer.popup_dismissed_for = None;
        self.terminal.selection = None;
        self.terminal.selecting = false;
        self.dialogs.widget_agent_request = None;
    }

    pub(crate) fn mark_drafts_dirty(&mut self) {
        self.composer.drafts_dirty = true;
        if self.composer.drafts_dirty_at.is_none() {
            self.composer.drafts_dirty_at = Some(Instant::now());
        }
    }

    pub(crate) fn persist_drafts(&mut self) {
        if self.demo.mode {
            self.composer.drafts.clear();
            self.composer.drafts_dirty = false;
            self.composer.drafts_dirty_at = None;
            return;
        }
        let list: Vec<(String, String)> = self
            .side
            .pending_drafts
            .iter()
            .filter(|d| !d.text.trim().is_empty())
            .map(|d| (d.project.clone(), d.text.clone()))
            .collect();
        let mut saved = save_saved_drafts(&list).is_ok();
        let pending_sessions: Vec<(String, String)> = self
            .composer
            .drafts
            .iter()
            .map(|(session, draft)| (session.clone(), draft.clone()))
            .collect();
        let mut persisted_sessions = Vec::new();
        for (session, draft) in pending_sessions {
            if write_session_draft(Path::new(&session), &draft).is_ok() {
                persisted_sessions.push(session);
            } else {
                saved = false;
            }
        }
        for session in persisted_sessions {
            self.composer.drafts.remove(&session);
        }
        if saved {
            self.composer.drafts_dirty = false;
            self.composer.drafts_dirty_at = None;
        } else {
            self.composer.drafts_dirty_at = Some(Instant::now());
        }
    }

    pub(crate) fn save_current_input(&mut self) {
        self.sync_active_draft_text();
        if !self.demo.mode {
            if let Some(sd) = &self.cfg.session_dir {
                let key = sd.display().to_string();
                if write_session_draft(sd, &self.composer.input).is_ok() {
                    self.composer.drafts.remove(&key);
                } else {
                    self.composer
                        .drafts
                        .insert(key, self.composer.input.clone());
                    self.mark_drafts_dirty();
                }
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
        } else if let Some(sd) = &self.cfg.session_dir {
            let key = sd.display().to_string();
            let text = self.composer.input.clone();
            let previous = self
                .composer
                .drafts
                .get(&key)
                .cloned()
                .unwrap_or_else(|| read_session_draft(sd));
            let changed = previous != text;
            if changed {
                self.composer.drafts.insert(key, text);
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
        let draft = self.composer.drafts.get(&k).cloned().or_else(|| {
            self.cfg
                .session_dir
                .as_deref()
                .map(read_session_draft)
                .filter(|draft| !draft.is_empty())
        });
        self.composer.input = draft.unwrap_or_default();
    }

    pub(crate) fn activate_draft_inner(&mut self, id: u64) {
        let Some((project, text)) = self
            .side
            .pending_drafts
            .iter()
            .find(|d| d.id == id)
            .map(|d| (d.project.clone(), d.text.clone()))
        else {
            return;
        };
        let is_no_proj = project.is_empty() || is_scratch_workdir(Path::new(&project));
        self.side.active_draft = Some(id);
        self.cfg.session_dir = None;
        self.no_project_active = is_no_proj;
        if is_no_proj {
            self.cfg.workdir = ensure_scratch_workdir();
            self.git.status = None;
        } else {
            self.cfg.workdir = PathBuf::from(&project);
            self.default_project = project.clone();
            ensure_project(&mut self.projects, &project);
        }
        self.clear_project_caches();
        self.open_file = None;
        self.settings.open = false;
        self.reset_view_state();
        self.lines.clear();
        self.open_thoughts.clear();
        self.expanded_tools.clear();
        self.rp.expanded_subagent_rows.clear();
        self.lightbox_image = None;
        self.git.session_artifacts_cache = None;
        self.rp.ctx_tokens = 0;
        self.rp.ctx_measured = false;
        self.rp.ctx_breakdown = agent::ContextBreakdown::default();
        self.follow = true;
        self.composer.input = text;
        self.composer.reset_undo = true;
        self.side.find_text.clear();
        if is_no_proj {
            self.side.expanded_projects.insert(NO_PROJECT_KEY.to_string());
            self.side.scroll_to_project = Some(NO_PROJECT_KEY.to_string());
        } else {
            self.side.expanded_projects.insert(project.clone());
            self.side
                .expanded_projects
                .insert(self.default_project.clone());
            self.side.scroll_to_project = Some(project);
        }
        self.composer.want_focus = true;
        self.save_settings_live();
    }

    pub(crate) fn open_new_no_project_thread(&mut self) -> bool {
        self.save_current_input();
        if let Some(id) = self.side.active_draft {
            if let Some(d) = self.side.pending_drafts.iter().find(|d| d.id == id) {
                if d.project.is_empty() && d.text.trim().is_empty() && self.lines.is_empty() {
                    self.no_project_active = true;
                    self.cfg.workdir = ensure_scratch_workdir();
                    self.git.status = None;
                    self.composer.want_focus = true;
                    self.side.find_text.clear();
                    self.side.expanded_projects.insert(NO_PROJECT_KEY.to_string());
                    return true;
                }
            }
        }
        if let Some(id) = self
            .side
            .pending_drafts
            .iter()
            .find(|d| d.project.is_empty() && d.text.trim().is_empty())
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
            project: NO_PROJECT_KEY.to_string(),
            text: String::new(),
            created_seq: seq,
        });
        self.activate_draft_inner(id);
        true
    }

    #[allow(dead_code)]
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
            .side
            .pending_drafts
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
            if draft.project.is_empty() {
                let latest = self
                    .sessions
                    .iter()
                    .find_map(|(d, _, _)| session_is_no_project(d).then(|| d.clone()));
                if let Some(dir) = latest {
                    self.open_session(&dir);
                } else {
                    let _ = self.open_new_no_project_thread();
                }
                return;
            }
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

    pub(crate) fn materialize_active_draft(
        &mut self,
        fallback_title: Option<&str>,
    ) -> Result<(), String> {
        let Some(id) = self.side.active_draft else {
            return Err("No active draft".to_string());
        };
        self.sync_active_draft_text();
        let Some(project) = self
            .side
            .pending_drafts
            .iter()
            .find(|d| d.id == id)
            .map(|d| d.project.clone())
        else {
            return Err("No active draft".to_string());
        };
        let is_no_proj = project.is_empty() || is_scratch_workdir(Path::new(&project));
        let sd = agent::new_session_dir(None);
        let draft_title = self
            .side
            .pending_drafts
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
        if is_no_proj {
            let scratch = ensure_scratch_workdir();
            write_session_meta_no_project(&sd, &draft_title);
            if !sd.join("meta.json").exists() {
                return Err("Could not create the session folder".to_string());
            }
            self.migrate_pending_attachments(&sd);
            self.terminal
                .migrate_key(&format!("draft:{id}"), &format!("session:{}", sd.display()));
            self.no_project_active = true;
            self.cfg.workdir = scratch;
            self.cfg.session_dir = Some(sd);
            self.side.expanded_projects.insert(NO_PROJECT_KEY.to_string());
        } else {
            let canon = normalize_project(Path::new(&project))
                .map_err(|_| format!("Project folder missing — choose another project: {project}"))?;
            write_session_meta_title(&sd, Path::new(&canon), &draft_title);
            if !sd.join("meta.json").exists() {
                return Err("Could not create the session folder".to_string());
            }
            self.migrate_pending_attachments(&sd);
            self.terminal
                .migrate_key(&format!("draft:{id}"), &format!("session:{}", sd.display()));
            self.no_project_active = false;
            self.cfg.workdir = PathBuf::from(&canon);
            self.default_project = canon;
            self.cfg.session_dir = Some(sd);
            self.side
                .expanded_projects
                .insert(self.cfg.workdir.display().to_string());
        }
        self.side.pending_drafts.retain(|d| d.id != id);
        self.mark_drafts_dirty();
        self.side.active_draft = None;
        self.sessions = load_sessions(self.cfg.session_dir.as_deref());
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
            self.final_reply_ids = self
                .run_reply_ids
                .get(dir)
                .cloned()
                .unwrap_or_else(|| session_final_reply_ids(dir));
            self.rp.ctx_tokens = run.ctx_tokens;
            self.rp.ctx_measured = run.ctx_measured;
            self.rp.last_prompt_tokens = run.last_prompt_tokens;
            self.rp.ctx_breakdown = if run.ctx_breakdown.total() > 0 {
                run.ctx_breakdown
            } else {
                Self::read_session_wire_breakdown(dir, oracle_enabled)
            };
            self.last_timings = run.last_timings.clone();
            self.composer.last_prompt = Some(run.last_prompt.clone());
        } else {
            let tx_path = dir.join("transcript.json");
            let raw = fs::read_to_string(&tx_path).unwrap_or_default();
            let mut parsed = Vec::new();
            let mut parse_ok = !raw.is_empty();
            if parse_ok {
                for line in raw.lines().filter(|l| !l.trim().is_empty()) {
                    match json::parse(line) {
                        Ok(v) => parsed.push(v),
                        Err(_) => {
                            parse_ok = false;
                            break;
                        }
                    }
                }
            }
            let messages = if parse_ok && !parsed.is_empty() {
                parsed
            } else {
                agent::load_transcript_file(&tx_path)
            };
            self.lines = session_lines_from_messages(dir, &messages);
            self.final_reply_ids = session_final_reply_ids_from_messages(&messages);
            if session_title(dir).is_none() {
                if let Some(first) = self
                    .lines
                    .iter()
                    .find_map(|l| l.strip_prefix("You: ").map(clean_thread_title))
                {
                    if session_is_no_project(dir) {
                        write_session_meta_no_project(dir, &first);
                    } else {
                        let cwd = session_cwd(dir)
                            .map(PathBuf::from)
                            .unwrap_or_else(|| self.cfg.workdir.clone());
                        write_session_meta_title(dir, &cwd, &first);
                    }
                }
            }
            let loaded = Self::read_session_context_state_from_messages(
                dir,
                oracle_enabled,
                &raw,
                &messages,
            );
            self.rp.ctx_tokens = loaded.tokens;
            self.rp.ctx_measured = loaded.measured;
            self.rp.last_prompt_tokens = None;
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
        self.lightbox_image = None;
        self.git.session_artifacts_cache = None;
        self.unread_sessions.remove(dir);
        self.cfg.session_dir = Some(dir.to_path_buf());
        self.load_session_draft();
        self.composer.reset_undo = true;
        if session_is_no_project(dir) {
            self.no_project_active = true;
            self.cfg.workdir = ensure_scratch_workdir();
            self.git.status = None;
            self.clear_project_caches();
            self.side.expanded_projects.insert(NO_PROJECT_KEY.to_string());
        } else if let Some(cwd) = session_cwd(dir) {
            self.no_project_active = false;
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
        } else {
            self.no_project_active = false;
            self.side
                .expanded_projects
                .insert(self.cfg.workdir.display().to_string());
        }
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
        let mut cmd = std::process::Command::new("git");
        cmd.env("GIT_OPTIONAL_LOCKS", "0")
            .arg("-C")
            .arg(&self.cfg.workdir)
            .args(["show", "--stat", "-p", sha_clean]);
        let out = folk::agent::bounded_output_truncated(
            &mut cmd,
            std::time::Duration::from_secs(8),
            2 * 1024 * 1024,
        );
        match out {
            Ok((o, truncated)) if o.status.success() => {
                let mut text = String::from_utf8_lossy(&o.stdout).to_string();
                if text.trim().is_empty() {
                    self.toast(&format!("Commit {sha_clean} has no diff"), false);
                } else {
                    if truncated {
                        text.push_str("\n... [commit diff truncated at 2 MiB]\n");
                    }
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

    /// Cached session project key:
    /// - `Some("")` (`NO_PROJECT_KEY`): explicit "No project" thread
    /// - `Some(canon_path)`: thread belonging to a real project folder
    /// - `None`: no `meta.json` (legacy fallback to default project)
    pub(crate) fn cached_session_project_key(&mut self, dir: &Path) -> Option<String> {
        let now = Instant::now();
        if let Some((checked_at, mt, cached)) = self.caches.session_cwd.get(dir) {
            if checked_at.elapsed() < Duration::from_secs(3) {
                return cached.clone();
            }
            let cur_mt = mtime_of(&dir.join("meta.json"));
            if cur_mt == *mt {
                let res = cached.clone();
                self.caches
                    .session_cwd
                    .insert(dir.to_path_buf(), (now, cur_mt, res.clone()));
                return res;
            }
        }
        let mt = mtime_of(&dir.join("meta.json"));
        let val = if session_is_no_project(dir) {
            Some(NO_PROJECT_KEY.to_string())
        } else {
            session_cwd(dir)
        };
        self.caches
            .session_cwd
            .insert(dir.to_path_buf(), (now, mt, val.clone()));
        val
    }

    #[allow(dead_code)]
    pub(crate) fn cached_session_cwd(&mut self, dir: &Path) -> Option<String> {
        self.cached_session_project_key(dir)
            .filter(|s| !s.is_empty())
    }
}
