// Settings persistence/commit, presets, server/OpenCode probes, Basalt control, and toasts.
use super::*;
use crate::gui::persistence::*;
use crate::gui::theme::fmt_k;
use folk::agent;
use folk::http::parse_base_url;
use std::thread;
use std::time::{Duration, Instant};

impl FolkApp {
    pub(crate) fn start_oracle_probe(&mut self, toast_on_finish: bool) {
        if self.oracle.probe_pending {
            return;
        }
        self.oracle.probe_pending = true;
        self.oracle.probe_toast = toast_on_finish;
        let tx = self.oracle.probe_tx.clone();
        let workdir = self.cfg.workdir.clone();
        let wake = self.wake.clone();
        thread::spawn(move || {
            let res = agent::probe_opencode(&workdir);
            let _ = tx.send(res);
            wake.notify();
        });
    }

    pub(crate) fn apply_oracle_probe(&mut self, res: Result<agent::OpenCodeCatalog, String>) {
        self.oracle.probe_pending = false;
        self.oracle.probed_once = true;
        let toast = std::mem::take(&mut self.oracle.probe_toast);
        match res {
            Ok(cat) => {
                let ver = cat.version.clone();
                let n = cat.models.len();
                self.oracle.catalog = Some(cat);
                self.oracle.probe_error = None;
                if toast {
                    self.toast(
                        &format!(
                            "OpenCode {} · {} model{}",
                            if ver.is_empty() { "ready" } else { ver.as_str() },
                            n,
                            if n == 1 { "" } else { "s" }
                        ),
                        false,
                    );
                }
            }
            Err(err) => {
                self.oracle.catalog = None;
                self.oracle.probe_error = Some(err.clone());
                if toast {
                    let first = err.lines().next().unwrap_or("OpenCode probe failed");
                    self.toast(first, true);
                }
            }
        }
    }

    pub(crate) fn toast(&mut self, msg: &str, is_error: bool) {
        if let Some(pos) = self.toasts.iter().position(|t| t.msg == msg && t.is_error == is_error) {
            self.toasts.remove(pos);
        }
        if self.toasts.len() >= 3 {
            if let Some(non_err) = self.toasts.iter().position(|t| !t.is_error) {
                self.toasts.remove(non_err);
            } else {
                self.toasts.pop_front();
            }
        }
        self.toasts.push_back(ToastEntry {
            msg: msg.to_string(),
            is_error,
            at: Instant::now(),
        });
    }

    pub(crate) fn settings_snapshot(&self) -> GuiSettings {
        GuiSettings {
            base_url: self.cfg.base_url.clone(),
            model: self.cfg.model.clone(),
            api_key: self.cfg.api_key.clone(),
            max_turns: self.cfg.max_turns,
            temperature: self.cfg.temperature,
            reasoning_effort: self.cfg.reasoning_effort.clone(),
            max_tokens: self.cfg.max_tokens,
            compact: self.cfg.compact,
            compact_threshold: self.cfg.compact_threshold,
            workdir: self.default_project.clone(),
            projects: self.projects.clone(),
            projects_known: true,
            presets: self.presets.clone(),
            presets_known: true,
            ui_scale: self.theme_ui.ui_scale,
            chat_max_w: self.theme_ui.chat_max_w,
            density_compact: self.theme_ui.density_compact,
            theme_id: self.theme_ui.theme_id.clone(),
            appearance: self.theme_ui.appearance.as_str().to_string(),
            sidebar_open: self.side.open,
            sidebar_w: self.side.width,
            right_panel_open: self.rp.open,
            right_panel_w: self.rp.width.unwrap_or(0.0),
            terminal_height: self.terminal.height,
            oracle_mode: self.cfg.oracle.mode.clone(),
            oracle_model: self.cfg.oracle.model.clone(),
            oracle_agent: self.cfg.oracle.agent.clone(),
            oracle_max_calls: self.cfg.oracle.max_calls.max(1),
            loop_mode: self.cfg.loop_cfg.mode.as_str().to_string(),
            loop_max_passes: self.cfg.loop_cfg.max_passes.clamp(2, 4),
            loop_verify_cmd: self.cfg.loop_cfg.verify_cmd.clone(),
            search_provider: self.cfg.search_provider.clone(),
            search_url: self.cfg.search_url.clone(),
            search_api_key: self.cfg.search_api_key.clone(),
            project_settings: self.project_settings.clone(),
            stashed_prompts: self.composer.stashed_prompts.clone(),
            last_ctx_window: self.server.ctx_window,
            last_ctx_slots: self.server.slots,
            last_ctx_base_url: self.server.last_ctx_window_base.clone(),
            last_ctx_model: self.server.last_ctx_window_model.clone(),
            floating_widgets: self.rp.floating_widgets.clone(),
        }
    }

    pub(crate) fn commit_settings_fields(&mut self) {
        let mut changed = false;
        let mut base_changed = false;
        let mut errors: Vec<String> = Vec::new();
        let v = self.settings.base_url_field.trim().to_string();
        if v.is_empty() {
            if self.settings.base_url_field != self.cfg.base_url {
                errors.push("Base URL cannot be empty".into());
                self.settings.base_url_field = self.cfg.base_url.clone();
            }
        } else if parse_base_url(&v).is_err() {
            errors.push("Base URL must be a valid http:// or https:// URL".into());
            self.settings.base_url_field = self.cfg.base_url.clone();
        } else if v != self.cfg.base_url {
            self.cfg.base_url = v;
            changed = true;
            base_changed = true;
        }
        let v = self.settings.model_field.trim().to_string();
        if v.is_empty() {
            if self.settings.model_field != self.cfg.model {
                errors.push("Model cannot be empty".into());
                self.settings.model_field = self.cfg.model.clone();
            }
        } else if v != self.cfg.model {
            self.cfg.model = v;
            changed = true;
        }
        let v = self.settings.api_key_field.trim().to_string();
        if v != self.cfg.api_key {
            self.cfg.api_key = v;
            changed = true;
            base_changed = true;
        }
        let v = self.settings.reasoning_effort_field.trim().to_string();
        if v != self.cfg.reasoning_effort {
            self.cfg.reasoning_effort = v;
            changed = true;
        }
        let raw = self.settings.max_tokens_field.trim().to_string();
        match raw.parse::<usize>() {
            Ok(n) if n > 0 => {
                if n != self.cfg.max_tokens {
                    self.cfg.max_tokens = n;
                    changed = true;
                }
                self.settings.max_tokens_field = n.to_string();
            }
            _ => {
                if raw != self.cfg.max_tokens.to_string() {
                    errors.push("Max tokens must be a positive integer".into());
                    self.settings.max_tokens_field = self.cfg.max_tokens.to_string();
                }
            }
        }
        let raw = self.settings.max_turns_field.trim().to_string();
        match raw.parse::<usize>() {
            Ok(n) if n > 0 => {
                if n != self.cfg.max_turns {
                    self.cfg.max_turns = n;
                    changed = true;
                }
                self.settings.max_turns_field = n.to_string();
            }
            _ => {
                if raw != self.cfg.max_turns.to_string() {
                    errors.push("Max turns must be a positive integer".into());
                    self.settings.max_turns_field = self.cfg.max_turns.to_string();
                }
            }
        }
        let raw = self.settings.temperature_field.trim().to_string();
        match raw.parse::<f64>() {
            Ok(n) if n.is_finite() && (0.0..=2.0).contains(&n) => {
                if n != self.cfg.temperature {
                    self.cfg.temperature = n;
                    changed = true;
                }
                self.settings.temperature_field = format!("{n}");
            }
            _ => {
                if raw != format!("{}", self.cfg.temperature) {
                    errors.push("Temperature must be a number between 0 and 2".into());
                    self.settings.temperature_field = format!("{}", self.cfg.temperature);
                }
            }
        }
        let raw = self.settings.compact_threshold_field.trim().to_string();
        match raw.parse::<usize>() {
            Ok(n) => {
                if n != self.cfg.compact_threshold {
                    self.cfg.compact_threshold = n;
                    changed = true;
                }
                self.settings.compact_threshold_field = n.to_string();
            }
            _ => {
                if raw != self.cfg.compact_threshold.to_string() {
                    errors.push("Compact threshold must be 0 or a positive integer".into());
                    self.settings.compact_threshold_field = self.cfg.compact_threshold.to_string();
                }
            }
        }
        let v = self.oracle.model_field.trim().to_string();
        if v != self.cfg.oracle.model {
            self.cfg.oracle.model = v;
            changed = true;
        }
        let v = self.oracle.agent_field.trim().to_string();
        if v != self.cfg.oracle.agent {
            self.cfg.oracle.agent = v;
            changed = true;
        }
        let raw = self.oracle.max_calls_field.trim().to_string();
        match raw.parse::<usize>() {
            Ok(n) if (1..=20).contains(&n) => {
                if n != self.cfg.oracle.max_calls {
                    self.cfg.oracle.max_calls = n;
                    changed = true;
                }
                self.oracle.max_calls_field = n.to_string();
            }
            _ => {
                if raw != self.cfg.oracle.max_calls.to_string() {
                    errors.push("Oracle max calls must be between 1 and 20".into());
                    self.oracle.max_calls_field = self.cfg.oracle.max_calls.to_string();
                }
            }
        }
        let v = self.settings.search_url_field.trim().to_string();
        if v.is_empty() {
            let def = agent::DEFAULT_SEARXNG_URL.to_string();
            if self.cfg.search_url != def {
                self.cfg.search_url = def.clone();
                self.start_searxng_probe();
                changed = true;
            }
            self.settings.search_url_field = def;
        } else if folk::agent::validate_web_url(&v).is_err() {
            errors.push("Search URL must be a valid http:// or https:// URL".into());
            self.settings.search_url_field = self.cfg.search_url.clone();
        } else if v != self.cfg.search_url {
            self.cfg.search_url = v;
            changed = true;
            self.start_searxng_probe();
        }
        let v = self.settings.search_api_key_field.trim().to_string();
        if v != self.cfg.search_api_key {
            self.cfg.search_api_key = v;
            changed = true;
        }
        let raw = self.settings.workdir_field.trim().to_string();
        let current = self.default_project.clone();
        let expanded = expand_tilde(&raw);
        let points_here = !raw.is_empty()
            && fs::canonicalize(Path::new(&expanded))
                .map(|c| c.display().to_string() == current)
                .unwrap_or(false);
        let mut workdir_saved = false;
        if raw.is_empty() {
            if self.settings.workdir_field != current {
                self.settings.workdir_field = current;
                errors.push("Default project cannot be empty".into());
            }
        } else if !points_here {
            match self.set_default_project(&raw) {
                Ok(_) => workdir_saved = true,
                Err(e) => {
                    self.settings.workdir_field = current;
                    errors.push(format!("Cannot set default project: {e}"));
                }
            }
        } else if raw != current {
            self.settings.workdir_field = current;
        }
        if let Some(proj_key) = self.settings.project.clone() {
            let trimmed = self.settings.project_verify_field.trim().to_string();
            let prev_vc = self
                .project_settings
                .get(&proj_key)
                .and_then(|c| c.verify_cmd.clone());
            let next_vc = if trimmed.is_empty() {
                if self.settings.project_custom_verify {
                    None
                } else {
                    prev_vc.clone()
                }
            } else {
                Some(trimmed)
            };
            if prev_vc != next_vc {
                self.project_settings.entry(proj_key).or_default().verify_cmd = next_vc.clone();
                self.settings.project_custom_verify = next_vc
                    .as_deref()
                    .is_some_and(|v| !v.is_empty() && v != "auto" && v != "off");
                self.invalidate_project_caches();
                changed = true;
            }
        }
        if changed && !self.demo.mode {
            match save_settings(&self.settings_snapshot()) {
                Ok(()) => {
                    if errors.is_empty() {
                        self.toast("Saved", false);
                    }
                }
                Err(e) => self.toast(&format!("Could not save settings: {e}"), true),
            }
            if base_changed {
                self.reset_server_caps();
                self.start_probe(&self.cfg.base_url.clone(), false, "");
            }
        } else if workdir_saved && errors.is_empty() {
            self.toast("Saved", false);
        }
        for err in errors {
            self.toast(&err, true);
        }
    }

    pub(crate) fn reset_server_caps(&mut self) {
        self.server.ok = false;
        self.server.probed_once = false;
        self.server.health = None;
        self.server.ctx_window = 0;
        self.server.slots = 0;
        self.server.slots_busy = None;
        self.server.probed_models.clear();
        self.server.probed_efforts.clear();
        self.server.last_ctx_window_base.clear();
        self.server.last_ctx_window_model.clear();
    }

    /// Return `(server_observed_busy, local_active_busy, total_slots)` separately
    /// so telemetry views can distinguish real server observations from local activity.
    pub(crate) fn slot_telemetry(&self) -> (Option<usize>, usize, usize) {
        let total = self.server.slots;
        let mut local_busy = 0usize;
        for run in self.runs.values() {
            let sub_busy = run
                .live_subagents
                .iter()
                .filter(|s| s.status == SubagentState::Running)
                .count();
            if sub_busy > 0 {
                local_busy += sub_busy;
            } else if run.pending_question.is_none()
                && run.pending_oracle.is_none()
                && run.pending_bash.is_none()
                && run.live_tool_cmd.is_none()
            {
                local_busy += 1;
            }
        }
        (self.server.slots_busy, local_busy, total)
    }

    /// Return `(busy_slots, total_slots)` combining live server `/slots` telemetry with
    /// active local agent runs and running subagents across all sessions.
    pub(crate) fn live_slot_usage(&self) -> (usize, usize) {
        let (server_busy, local_busy, total) = self.slot_telemetry();
        let combined = server_busy
            .map(|sb| sb.max(local_busy))
            .unwrap_or(local_busy);
        let busy = if total > 0 {
            combined.min(total)
        } else {
            combined
        };
        (busy, total)
    }

    pub(crate) fn apply_preset_entry(&mut self, p: &PresetEntry) {
        let base_changed = self.cfg.base_url != p.base_url;
        self.cfg.base_url = p.base_url.clone();
        self.cfg.model = p.model.clone();
        self.settings.base_url_field = self.cfg.base_url.clone();
        self.settings.model_field = self.cfg.model.clone();
        if base_changed {
            self.reset_server_caps();
        }
        if let Err(e) = save_settings(&self.settings_snapshot()) {
            self.toast(&format!("Could not save settings: {e}"), true);
        }
        self.start_probe(
            &self.cfg.base_url.clone(),
            true,
            &format!("Preset {}", p.label),
        );
    }

    pub(crate) fn start_probe(&mut self, base_url: &str, map_model: bool, label: &str) {
        self.server.probe_pending = true;
        if map_model {
            self.server.probe_explicit = true;
        }
        let base = base_url.trim().to_string();
        let previous = self.cfg.model.clone();
        let mut cfg = self.cfg.clone();
        cfg.base_url = base.clone();
        let api_key = if cfg.api_key.is_empty() {
            None
        } else {
            Some(cfg.api_key.clone())
        };
        let tx = self.server.probe_tx.clone();
        let wake = self.wake.clone();
        let label = label.to_string();
        thread::spawn(move || {
            let health = agent::fetch_health_timeout(
                &base,
                Duration::from_millis(1200),
                api_key.as_deref(),
            );
            let live_slots = if agent::is_local_url(&base) {
                agent::fetch_slot_status_timeout(
                    &base,
                    Duration::from_millis(1200),
                    api_key.as_deref(),
                )
            } else {
                None
            };
            let result = agent::fetch_models_with_key(&base, api_key.as_deref()).map(|mut models| {
                let fallback_total = live_slots
                    .map(|s| s.total)
                    .filter(|&n| n > 0)
                    .or_else(|| health.as_ref().and_then(|h| h.slots_total))
                    .unwrap_or(0);
                if fallback_total > 0 {
                    for item in &mut models {
                        if item.slots == 0 {
                            item.slots = fallback_total;
                        }
                    }
                }
                let m = models
                    .iter()
                    .find(|x| x.loaded)
                    .or_else(|| models.first())
                    .cloned();
                let ctx = match &m {
                    Some(info) if info.context_length > 0 => info.context_length,
                    _ => {
                        let from_health = health.as_ref().map(|h| h.max_context).unwrap_or(0);
                        if from_health > 0 {
                            from_health
                        } else {
                            match parse_base_url(&base) {
                                Ok(mut c) => {
                                    if let Some(k) = api_key.as_deref() {
                                        c = c.with_api_key(Some(k.to_string()));
                                    }
                                    agent::resolve_window(&c, &cfg)
                                }
                                Err(_) => 0,
                            }
                        }
                    }
                };
                (models, ctx)
            });
            let _ = tx.send(ProbeDone {
                base,
                map_model,
                previous,
                label,
                health,
                slot_status: live_slots,
                result,
            });
            wake.notify();
        });
    }

    pub(crate) fn trigger_basalt_action(&mut self, action: &'static str) {
        if self.server.basalt_action_pending {
            return;
        }
        self.server.basalt_action_pending = true;
        if matches!(action, "start" | "load" | "wake") {
            self.server.next_auto_probe = Instant::now() + Duration::from_millis(800);
        }
        let base = self.cfg.base_url.clone();
        let api_key = (!self.cfg.api_key.is_empty()).then(|| self.cfg.api_key.clone());
        let tx = self.server.basalt_action_tx.clone();
        let wake = self.wake.clone();
        thread::spawn(move || {
            let res = match action {
                "start" => agent::start_local_basalt().map(|pid| format!("Starting Basalt (PID {pid})…")),
                "stop" => agent::stop_local_basalt().map(|n| {
                    if n > 0 {
                        "Basalt stopping…".to_string()
                    } else {
                        "Basalt was not running".to_string()
                    }
                }),
                other => agent::basalt_control(&base, other, api_key.as_deref())
                    .map(|st| format!("Basalt: {st}")),
            };
            let _ = tx.send(res);
            wake.notify();
        });
    }

    pub(crate) fn start_searxng_probe(&mut self) {
        if self.searxng.probe_pending {
            return;
        }
        self.searxng.probe_pending = true;
        let url = agent::normalized_searxng_url(&self.cfg.search_url);
        let tx = self.searxng.probe_tx.clone();
        let wake = self.wake.clone();
        thread::spawn(move || {
            let st = agent::searxng_status(&url);
            let _ = tx.send(st);
            wake.notify();
        });
    }

    pub(crate) fn trigger_searxng_action(&mut self, action: &'static str) {
        if self.searxng.action_pending.is_some() {
            return;
        }
        self.searxng.action_pending = Some(action);
        let url = agent::normalized_searxng_url(&self.cfg.search_url);
        let tx = self.searxng.action_tx.clone();
        let wake = self.wake.clone();
        thread::spawn(move || {
            let res = match action {
                "install" | "start" => agent::start_searxng(&url, true, None),
                "stop" => agent::stop_searxng(),
                "remove" => agent::remove_searxng_data(),
                other => Err(format!("unknown SearXNG action: {other}")),
            };
            let _ = tx.send(res);
            wake.notify();
        });
    }

    pub(crate) fn apply_probe(&mut self, d: ProbeDone) {
        self.server.probe_pending = false;
        self.server.probe_explicit = false;
        self.server.probed_once = true;
        let now = Instant::now();
        let prefix = if d.label.is_empty() {
            String::new()
        } else {
            format!("{} — ", d.label)
        };
        let is_loading_or_starting = d
            .health
            .as_ref()
            .map(|h| h.loading || h.starting)
            .unwrap_or(false);
        self.server.health = d.health.clone();
        if is_loading_or_starting {
            if let Some(h) = &d.health {
                if let Some(ref m) = h.model {
                    self.server.model = m.clone();
                }
                let window = if self.cfg.context_window > 0 {
                    self.cfg.context_window
                } else {
                    h.max_context
                };
                if window > 0 {
                    let win_changed = self.server.ctx_window != window
                        || self.server.last_ctx_window_base != d.base
                        || self.server.last_ctx_window_model != self.server.model;
                    self.server.ctx_window = window;
                    self.server.last_ctx_window_base = d.base.clone();
                    self.server.last_ctx_window_model = self.server.model.clone();
                    if win_changed {
                        self.save_settings_live();
                    }
                }
            }
            self.server.ok = false;
            self.server.slots_busy = None;
            self.server.next_auto_probe = now + Duration::from_millis(1500);
            return;
        }
        match d.result {
            Ok((models, ctx)) => {
                self.server.ok = true;
                self.server.next_auto_probe = now
                    + if self.runs.is_empty() {
                        PROBE_REFRESH_ONLINE
                    } else {
                        PROBE_REFRESH_ACTIVE
                    };
                self.server.probed_models = models.clone();
                let Some(m) = models
                    .iter()
                    .find(|x| x.loaded)
                    .or_else(|| models.first())
                    .cloned()
                else {
                    self.server.slots_busy = None;
                    if !d.label.is_empty() {
                        self.toast(&format!("{prefix}Server at {} lists no models", d.base), true);
                    }
                    return;
                };
                let mapped = d.map_model && !m.id.is_empty() && d.previous != m.id;
                if d.map_model && !m.id.is_empty() {
                    self.cfg.model = m.id.clone();
                    self.settings.model_field = m.id.clone();
                }
                self.server.model = m.id.clone();
                self.server.probed_efforts = m.reasoning_efforts.clone();
                if let Some(h) = self.server.health.as_mut() {
                    if m.asleep {
                        h.asleep = true;
                    }
                    if h.is_basalt && m.loaded {
                        h.loaded = true;
                    }
                }
                let effective_ctx = if self.cfg.context_window > 0 {
                    self.cfg.context_window
                } else if ctx > 0 {
                    ctx
                } else {
                    d.health.as_ref().map(|h| h.max_context).unwrap_or(0)
                };
                let mut win_changed = false;
                if effective_ctx > 0 {
                    win_changed = self.server.ctx_window != effective_ctx
                        || self.server.last_ctx_window_base != d.base
                        || self.server.last_ctx_window_model != m.id;
                    self.server.ctx_window = effective_ctx;
                    self.server.last_ctx_window_base = d.base.clone();
                    self.server.last_ctx_window_model = m.id.clone();
                }
                let reported_slots = d
                    .slot_status
                    .map(|s| s.total)
                    .filter(|&n| n > 0)
                    .or_else(|| d.health.as_ref().and_then(|h| h.slots_total))
                    .unwrap_or(m.slots);
                if reported_slots > 0 {
                    if self.server.slots != reported_slots {
                        self.server.slots = reported_slots;
                        win_changed = true;
                    }
                } else if !agent::is_local_url(&d.base) && self.server.slots != 0 {
                    self.server.slots = 0;
                    win_changed = true;
                }
                let asleep_or_unloaded = self.server.health.as_ref().is_some_and(|h| {
                    h.asleep || (h.is_basalt && !h.loaded && !h.loading && !h.starting)
                });
                self.server.slots_busy = if asleep_or_unloaded {
                    None
                } else {
                    d.slot_status
                        .and_then(|s| s.busy)
                        .or_else(|| d.health.as_ref().and_then(|h| h.slots_busy))
                        .map(|b| {
                            if self.server.slots > 0 {
                                b.min(self.server.slots)
                            } else {
                                b
                            }
                        })
                };
                let slots_tag = if self.server.slots > 0 {
                    format!(
                        " · {} slot{}",
                        self.server.slots,
                        if self.server.slots == 1 { "" } else { "s" }
                    )
                } else {
                    String::new()
                };
                let efforts = if m.reasoning_efforts.is_empty() {
                    String::new()
                } else {
                    format!(
                        " · effort: {} (default {})",
                        m.reasoning_efforts.join("/"),
                        m.default_effort.as_deref().unwrap_or("?")
                    )
                };
                let core = if mapped {
                    format!(
                        "Mapped {} → {} · {} tok{slots_tag}{efforts}",
                        d.previous,
                        m.id,
                        fmt_k(self.server.ctx_window)
                    )
                } else {
                    format!(
                        "{} · {} tok{slots_tag}{efforts}",
                        m.id,
                        fmt_k(self.server.ctx_window)
                    )
                };
                if !d.label.is_empty() {
                    self.toast(&format!("{prefix}{core}"), false);
                }
                if d.map_model || win_changed {
                    self.save_settings_live();
                }
            }
            Err(e) => {
                self.server.ok = false;
                self.server.slots_busy = None;
                self.server.next_auto_probe = now + PROBE_RETRY_OFFLINE;
                self.server.model = self.cfg.model.clone();
                if !d.label.is_empty() {
                    self.toast(
                        &format!("{prefix}Server unreachable at {} — {e}", d.base),
                        true,
                    );
                }
            }
        }
    }
}
