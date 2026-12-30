// Project configuration overrides, path validation, suggestions, and library CRUD.
use super::*;
use crate::gui::persistence::*;
use folk::agent;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

impl FolkApp {
    pub(crate) fn canonical_project_key(path: &Path) -> String {
        fs::canonicalize(path)
            .unwrap_or_else(|_| path.to_path_buf())
            .display()
            .to_string()
    }

    pub(crate) fn cached_project_key(&mut self, path: &Path) -> String {
        if let Some((at, val)) = self.caches.canonical_path.get(path) {
            if at.elapsed() < Duration::from_secs(5) {
                return val.clone();
            }
        }
        let val = Self::canonical_project_key(path);
        if self.caches.canonical_path.len() >= 128 {
            self.caches.canonical_path.clear();
        }
        self.caches
            .canonical_path
            .insert(path.to_path_buf(), (Instant::now(), val.clone()));
        val
    }

    pub(crate) fn cached_project_file(&mut self, path: &Path) -> Option<agent::ProjectConfig> {
        let key = self.cached_project_key(path);
        let ttl = Duration::from_millis(2000);
        if let Some((t, v)) = self.caches.project_file.get(&key) {
            if t.elapsed() < ttl {
                return v.clone();
            }
        }
        let v = agent::load_project_config(Path::new(&key));
        self.caches.project_file.insert(key, (Instant::now(), v.clone()));
        v
    }

    pub(crate) fn cached_auto_check_label(&mut self, path: &Path) -> Option<String> {
        let key = self.cached_project_key(path);
        let ttl = Duration::from_millis(2000);
        if let Some((t, v)) = self.caches.project_check.get(&key) {
            if t.elapsed() < ttl {
                return v.clone();
            }
        }
        let v = agent::detect_project_check_label(Path::new(&key));
        self.caches.project_check.insert(key, (Instant::now(), v.clone()));
        v
    }

    pub(crate) fn invalidate_project_caches(&mut self) {
        self.caches.project_file.clear();
        self.caches.project_check.clear();
        self.caches.canonical_path.clear();
    }

    pub(crate) fn effective_loop_mode_for(&mut self, workdir: &Path) -> (agent::LoopMode, &'static str) {
        let key = self.cached_project_key(workdir);
        if let Some(m) = self.project_settings.get(&key).and_then(|p| p.loop_mode) {
            return (m, "override");
        }
        if let Some(m) = self.cached_project_file(workdir).and_then(|p| p.loop_mode) {
            return (m, "folk.json");
        }
        (self.cfg.loop_cfg.mode, "global")
    }

    pub(crate) fn effective_reasoning_effort_for(&mut self, workdir: &Path) -> (String, &'static str) {
        let key = self.cached_project_key(workdir);
        if let Some(e) = self
            .project_settings
            .get(&key)
            .and_then(|p| p.reasoning_effort.clone())
        {
            return (e, "override");
        }
        if let Some(e) = self
            .cached_project_file(workdir)
            .and_then(|p| p.reasoning_effort)
        {
            return (e, "folk.json");
        }
        (self.cfg.reasoning_effort.clone(), "global")
    }

    pub(crate) fn effective_verify_for(&mut self, workdir: &Path) -> (Option<String>, &'static str) {
        let key = self.cached_project_key(workdir);
        let local = self
            .project_settings
            .get(&key)
            .and_then(|p| p.verify_cmd.clone());
        let pf = self.cached_project_file(workdir);
        let auto_lbl = self.cached_auto_check_label(workdir);
        agent::effective_verify_summary(
            workdir,
            local.as_deref(),
            pf.as_ref(),
            auto_lbl.as_deref(),
        )
    }

    pub(crate) fn set_active_loop_mode(&mut self, mode: agent::LoopMode) {
        let wd = self.cfg.workdir.clone();
        let key = Self::canonical_project_key(&wd);
        let has_local = self
            .project_settings
            .get(&key)
            .and_then(|p| p.loop_mode)
            .is_some();
        let has_file = self
            .cached_project_file(&wd)
            .and_then(|p| p.loop_mode)
            .is_some();
        if has_local || has_file {
            self.project_settings.entry(key).or_default().loop_mode = Some(mode);
        } else {
            self.cfg.loop_cfg.mode = mode;
        }
        self.save_settings_live();
    }

    pub(crate) fn set_active_verify_cmd(&mut self, cmd: Option<String>) {
        let wd = self.cfg.workdir.clone();
        let key = Self::canonical_project_key(&wd);
        let entry = self.project_settings.entry(key).or_default();
        entry.verify_cmd = cmd.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
        self.invalidate_project_caches();
        self.save_settings_live();
    }

    pub(crate) fn set_active_reasoning_effort(&mut self, effort: String) {
        let wd = self.cfg.workdir.clone();
        let key = Self::canonical_project_key(&wd);
        let norm = agent::normalize_reasoning_effort(&effort);
        let has_local = self
            .project_settings
            .get(&key)
            .and_then(|p| p.reasoning_effort.as_ref())
            .is_some();
        let has_file = self
            .cached_project_file(&wd)
            .and_then(|p| p.reasoning_effort)
            .is_some();
        if has_local || has_file {
            self.project_settings
                .entry(key)
                .or_default()
                .reasoning_effort = Some(norm);
        } else {
            self.cfg.reasoning_effort = norm.clone();
            self.settings.reasoning_effort_field = norm;
        }
        self.save_settings_live();
    }

    pub(crate) fn select_settings_project(&mut self, path: Option<String>) {
        self.settings.project = path.clone();
        if let Some(p) = path {
            let vc = self
                .project_settings
                .get(&p)
                .and_then(|c| c.verify_cmd.clone())
                .unwrap_or_default();
            let is_custom = !vc.is_empty() && vc != "auto" && vc != "off";
            self.settings.project_verify_field = if is_custom { vc } else { String::new() };
            self.settings.project_custom_verify = is_custom;
        } else {
            self.settings.project_verify_field.clear();
            self.settings.project_custom_verify = false;
        }
    }

    pub(crate) fn open_project_settings(&mut self, project_path: &str) {
        let canon = Self::canonical_project_key(Path::new(project_path));
        self.open_settings();
        self.settings.tab = 1;
        self.select_settings_project(Some(canon));
    }

    pub(crate) fn open_settings(&mut self) {
        self.close_all_popups();
        self.invalidate_project_caches();
        self.settings.project = None;
        self.settings.project_verify_field.clear();
        self.settings.project_custom_verify = false;
        self.settings.model_field = self.cfg.model.clone();
        self.settings.base_url_field = self.cfg.base_url.clone();
        self.settings.api_key_field = self.cfg.api_key.clone();
        self.settings.reasoning_effort_field = self.cfg.reasoning_effort.clone();
        self.settings.max_tokens_field = self.cfg.max_tokens.to_string();
        self.settings.max_turns_field = self.cfg.max_turns.to_string();
        self.settings.temperature_field = self.cfg.temperature.to_string();
        self.settings.compact_threshold_field = self.cfg.compact_threshold.to_string();
        self.oracle.model_field = self.cfg.oracle.model.clone();
        self.oracle.agent_field = self.cfg.oracle.agent.clone();
        self.oracle.max_calls_field = self.cfg.oracle.max_calls.to_string();
        self.settings.search_url_field = self.cfg.search_url.clone();
        self.settings.search_api_key_field = self.cfg.search_api_key.clone();
        self.settings.workdir_field = self.default_project.clone();
        self.settings.search.clear();
        self.settings.oracle_revealed = false;
        self.settings.pi_presets_available = pi_models_file().exists();
        self.oracle.picker_open = false;
        self.oracle.picker_sel = 0;
        self.oracle.filter.clear();
        self.settings.open = true;
        if self.cfg.oracle.mode != "off" && !self.oracle.probed_once && !self.oracle.probe_pending {
            self.start_oracle_probe(false);
        }
        if !self.demo.mode && !self.searxng.probe_pending {
            self.start_searxng_probe();
        }
    }

    pub(crate) fn open_add_project(&mut self, origin: AddProjectOrigin) {
        self.close_all_popups();
        self.add_project.origin = origin;
        self.add_project.open = true;
        self.add_project.field.clear();
        self.add_project.error.clear();
        self.add_project.sel = None;
        self.add_project.tried_submit = false;
        self.add_project.suggest_key.clear();
        self.add_project.suggestions.clear();
    }

    fn resolve_project_input(raw: &str, default_project: &str) -> String {
        let raw = raw.trim();
        let expanded = expand_tilde(raw);
        if expanded.is_empty() {
            return String::new();
        }
        if Path::new(&expanded).is_absolute() {
            expanded
        } else {
            format!(
                "{}/{}",
                default_project.trim_end_matches('/'),
                expanded.trim_start_matches("./")
            )
        }
    }

    pub(crate) fn check_project_path(
        raw: &str,
        projects: &[String],
        default_project: &str,
    ) -> ProjectPathState {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return ProjectPathState::Empty;
        }
        let resolved = Self::resolve_project_input(trimmed, default_project);
        let path = Path::new(&resolved);
        match fs::metadata(path) {
            Ok(md) if md.is_dir() => match fs::canonicalize(path) {
                Ok(c) => {
                    let p = c.display().to_string();
                    if projects.iter().any(|x| x == &p) {
                        ProjectPathState::Existing { path: p }
                    } else {
                        ProjectPathState::New { path: p }
                    }
                }
                Err(e) => ProjectPathState::Error {
                    msg: format!("Can't open that folder: {e}"),
                },
            },
            Ok(_) => ProjectPathState::File {
                raw: trimmed.to_string(),
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => ProjectPathState::NotFound {
                raw: trimmed.to_string(),
            },
            Err(e) => ProjectPathState::Error {
                msg: format!("Can't open that folder: {e}"),
            },
        }
    }

    pub(crate) fn compute_project_suggestions(
        raw: &str,
        default_project: &str,
        projects: &[String],
    ) -> Vec<ProjectSuggestion> {
        let expanded = expand_tilde(raw.trim());
        let (dir, leaf, show_parent) = if expanded.is_empty() {
            let base = Path::new(default_project);
            (
                base.parent()
                    .map(|p| p.to_path_buf())
                    .unwrap_or_else(|| PathBuf::from("/")),
                String::new(),
                false,
            )
        } else if expanded.ends_with('/') || Path::new(&expanded).is_dir() {
            (PathBuf::from(&expanded), String::new(), true)
        } else {
            let p = Path::new(&expanded);
            (
                p.parent()
                    .map(|x| x.to_path_buf())
                    .unwrap_or_else(|| PathBuf::from("/")),
                p.file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default(),
                true,
            )
        };
        let mut out = Vec::new();
        if show_parent {
            if let Some(parent) = dir.parent() {
                let complete = format!("{}/", parent.display().to_string().trim_end_matches('/'));
                out.push(ProjectSuggestion {
                    is_parent: true,
                    label: "Parent folder".to_string(),
                    complete,
                    existing: false,
                });
            }
        }
        let needle = leaf.to_lowercase();
        let mut dirs = Vec::new();
        if let Ok(rd) = fs::read_dir(&dir) {
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().to_string();
                if name.starts_with('.') && !needle.starts_with('.') {
                    continue;
                }
                let path = e.path();
                if !path.is_dir() {
                    continue;
                }
                if !needle.is_empty() && !name.to_lowercase().starts_with(&needle) {
                    continue;
                }
                let complete = format!("{}/", path.display().to_string().trim_end_matches('/'));
                dirs.push((name, complete));
            }
        }
        dirs.sort_by_key(|(n, _)| n.to_lowercase());
        for (name, complete) in dirs.into_iter().take(6usize.saturating_sub(out.len())) {
            let existing = fs::canonicalize(&complete)
                .map(|c| {
                    let s = c.display().to_string();
                    projects.iter().any(|p| p == &s)
                })
                .unwrap_or(false);
            out.push(ProjectSuggestion {
                is_parent: false,
                label: name,
                complete,
                existing,
            });
        }
        out
    }

    pub(crate) fn refresh_add_project_suggestions(&mut self) {
        let key = format!("{}\u{1}{}", self.add_project.field, self.default_project);
        if key == self.add_project.suggest_key {
            return;
        }
        self.add_project.suggest_key = key;
        self.add_project.suggestions = Self::compute_project_suggestions(
            &self.add_project.field,
            &self.default_project,
            &self.projects,
        );
        if self
            .add_project.sel
            .map(|i| i >= self.add_project.suggestions.len())
            .unwrap_or(false)
        {
            self.add_project.sel = None;
        }
    }

    pub(crate) fn complete_add_project_path(&mut self, complete: &str) {
        self.add_project.field = complete.to_string();
        self.add_project.error.clear();
        self.add_project.tried_submit = false;
        self.add_project.sel = None;
        self.add_project.suggest_key.clear();
    }

    pub(crate) fn set_default_project(&mut self, raw: &str) -> Result<String, String> {
        let state = Self::check_project_path(raw, &self.projects, &self.default_project);
        let path = match state {
            ProjectPathState::Existing { path } | ProjectPathState::New { path } => path,
            ProjectPathState::Empty => return Err("Default project cannot be empty".into()),
            ProjectPathState::NotFound { raw } => return Err(format!("Folder not found: {raw}")),
            ProjectPathState::File { raw } => {
                return Err(format!("That's a file, not a folder: {raw}"))
            }
            ProjectPathState::Error { msg } => return Err(msg),
        };
        ensure_project(&mut self.projects, &path);
        self.default_project = path.clone();
        self.settings.workdir_field = path.clone();
        if self.side.active_draft.is_some() && self.lines.is_empty() {
            if let Some(id) = self.side.active_draft {
                if let Some(d) = self.side.pending_drafts.iter_mut().find(|d| d.id == id) {
                    d.project = path.clone();
                    self.mark_drafts_dirty();
                }
            }
            self.cfg.workdir = PathBuf::from(&path);
            self.clear_project_caches();
            self.side.expanded_projects.insert(path.clone());
        }
        let _ = save_settings(&self.settings_snapshot());
        Ok(project_name(Some(&path)))
    }

    pub(crate) fn finish_added_project(
        &mut self,
        path: &str,
        existed: bool,
        origin: AddProjectOrigin,
    ) {
        if !existed {
            ensure_project(&mut self.projects, path);
        }
        match origin {
            AddProjectOrigin::Settings => {
                let _ = save_settings(&self.settings_snapshot());
                self.add_project.open = false;
                self.add_project.field.clear();
                self.add_project.error.clear();
                self.settings.open = true;
            }
            AddProjectOrigin::ProjectPicker => {
                if let Some(id) = self.side.active_draft {
                    if let Some(d) = self.side.pending_drafts.iter_mut().find(|d| d.id == id) {
                        d.project = path.to_string();
                    }
                    self.mark_drafts_dirty();
                    self.no_project_active = false;
                    self.cfg.workdir = PathBuf::from(path);
                    self.default_project = path.to_string();
                    self.cfg.session_dir = None;
                    self.lines.clear();
                    self.clear_project_caches();
                    self.side.expanded_projects.insert(path.to_string());
                    self.side.scroll_to_project = Some(path.to_string());
                    self.picker.open = false;
                    self.composer.want_focus = true;
                }
                self.save_settings_live();
                self.add_project.open = false;
                self.add_project.field.clear();
                self.add_project.error.clear();
            }
            AddProjectOrigin::Sidebar => {
                self.add_project.open = false;
                self.add_project.field.clear();
                self.add_project.error.clear();
                if !existed {
                    self.save_settings_live();
                }
                if !existed {
                    if self.side.active_draft.is_some() && self.lines.is_empty() {
                        if let Some(id) = self.side.active_draft {
                            if let Some(d) = self.side.pending_drafts.iter_mut().find(|d| d.id == id) {
                                d.project = path.to_string();
                            }
                            self.mark_drafts_dirty();
                        }
                        self.no_project_active = false;
                        self.cfg.workdir = PathBuf::from(path);
                        self.default_project = path.to_string();
                        self.clear_project_caches();
                        self.side.expanded_projects.insert(path.to_string());
                        self.side.scroll_to_project = Some(path.to_string());
                        self.side.find_text.clear();
                        self.open_file = None;
                        self.composer.want_focus = true;
                        self.save_settings_live();
                    } else {
                        let _ = self.open_new_thread(path);
                    }
                } else {
                    let same_draft = self.side.active_draft.is_some()
                        && self.lines.is_empty()
                        && self.cfg.workdir == Path::new(path);
                    if same_draft {
                        self.composer.want_focus = true;
                        self.side.expanded_projects.insert(path.to_string());
                        self.side.scroll_to_project = Some(path.to_string());
                    } else {
                        let latest = self.sessions.iter().find_map(|(d, _, _)| {
                            if session_cwd(d).as_deref() == Some(path) {
                                Some(d.clone())
                            } else {
                                None
                            }
                        });
                        if let Some(dir) = latest {
                            self.open_session(&dir);
                        } else {
                            let _ = self.open_new_thread(path);
                        }
                        self.side.expanded_projects.insert(path.to_string());
                        self.side.scroll_to_project = Some(path.to_string());
                    }
                }
            }
        }
    }

    pub(crate) fn submit_add_project(&mut self) {
        let raw = self.add_project.field.trim().to_string();
        let state = Self::check_project_path(&raw, &self.projects, &self.default_project);
        let (path, existed) = match state {
            ProjectPathState::Existing { path } => (path, true),
            ProjectPathState::New { path } => (path, false),
            ProjectPathState::Empty => {
                self.add_project.tried_submit = true;
                self.add_project.error = "Enter a folder path to add.".to_string();
                return;
            }
            ProjectPathState::NotFound { raw } => {
                self.add_project.tried_submit = true;
                self.add_project.error = format!("Folder not found: {raw}");
                return;
            }
            ProjectPathState::File { raw } => {
                self.add_project.tried_submit = true;
                self.add_project.error = format!("That's a file, not a folder: {raw}");
                return;
            }
            ProjectPathState::Error { msg } => {
                self.add_project.tried_submit = true;
                self.add_project.error = msg;
                return;
            }
        };
        let origin = self.add_project.origin;
        self.finish_added_project(&path, existed, origin);
    }

    pub(crate) fn remove_project(&mut self, path: &str) {
        if path == self.default_project {
            self.toast("Can't remove the default project", true);
            return;
        }
        if self.cfg.workdir == Path::new(path) {
            self.toast("Can't remove the project you're viewing", true);
            return;
        }
        self.projects.retain(|p| p != path);
        self.project_settings.remove(path);
        if self.settings.project.as_deref() == Some(path) {
            self.select_settings_project(None);
        }
        let prev_len = self.side.pending_drafts.len();
        self.side.pending_drafts.retain(|d| d.project != path);
        if self.side.pending_drafts.len() != prev_len {
            self.mark_drafts_dirty();
        }
        self.side.expanded_projects.remove(path);
        self.side.show_all_projects.remove(path);
        self.save_settings_live();
    }
}
