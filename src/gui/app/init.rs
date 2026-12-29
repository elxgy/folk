// Configuration precedence, FolkApp initialization, demo hooks, and egui theme/style setup.
use super::*;
use crate::gui::file_viewer::load_diff_view;
use crate::gui::persistence::*;
use crate::gui::right_panel::{fetch_git_status, ChangedFile};
use crate::gui::theme::*;
use eframe::egui::{self, CornerRadius, Stroke};
use folk::agent::{self, Config, OracleRequest, TurnTimings, UserQuestionOption, UserQuestionRequest};
use std::collections::{HashMap, HashSet, VecDeque};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Pure settings/env/CLI precedence resolver:
/// `defaults → settings.json → FOLK_* env vars → CLI flags`.
pub(crate) fn resolve_gui_config(
    args: &[String],
    settings: &GuiSettings,
    cwd: &Path,
    env_get: impl Fn(&str) -> Option<String>,
) -> Config {
    let env_fm = |suffix: &str| -> Option<String> {
        env_get(&format!("FOLK_{suffix}"))
    };
    let default_workdir = if !settings.workdir.trim().is_empty()
        && PathBuf::from(settings.workdir.trim()).is_dir()
    {
        PathBuf::from(settings.workdir.trim())
    } else {
        cwd.to_path_buf()
    };
    let mut cfg = Config {
        base_url: settings.base_url.clone(),
        model: settings.model.clone(),
        api_key: settings.api_key.clone(),
        workdir: default_workdir,
        max_turns: settings.max_turns,
        temperature: settings.temperature,
        reasoning_effort: settings.reasoning_effort.clone(),
        max_tokens: if settings.max_tokens > 0 {
            settings.max_tokens
        } else {
            agent::DEFAULT_MAX_TOKENS
        },
        compact: settings.compact,
        compact_threshold: settings.compact_threshold,
        oracle: agent::OracleConfig {
            mode: settings.oracle_mode.clone(),
            model: settings.oracle_model.clone(),
            agent: settings.oracle_agent.clone(),
            max_calls: settings.oracle_max_calls.max(1),
            timeout_secs: 180,
        },
        loop_cfg: agent::LoopConfig {
            mode: agent::LoopMode::parse_opt(&settings.loop_mode).unwrap_or(agent::LoopMode::Auto),
            max_passes: settings.loop_max_passes.clamp(2, 5),
            verify_cmd: settings.loop_verify_cmd.clone(),
        },
        search_provider: settings.search_provider.clone(),
        search_url: settings.search_url.clone(),
        search_api_key: settings.search_api_key.clone(),
        ..Config::default()
    };
    // Layer 3: FOLK_* env overrides
    if let Some(v) = env_fm("SEARCH_PROVIDER") {
        let p = v.trim().to_ascii_lowercase();
        if matches!(p.as_str(), "" | "auto" | "searxng" | "brave" | "tavily" | "exa") {
            cfg.search_provider = p;
        }
    }
    if let Some(v) = env_fm("SEARCH_URL") {
        if !v.trim().is_empty() {
            cfg.search_url = v.trim().to_string();
        }
    }
    if let Some(v) = env_fm("SEARCH_API_KEY") {
        cfg.search_api_key = v.trim().to_string();
    } else if cfg.search_api_key.is_empty() {
        if let Some(v) = env_fm("BRAVE_API_KEY") {
            if !v.trim().is_empty() {
                cfg.search_provider = "brave".to_string();
                cfg.search_api_key = v.trim().to_string();
            }
        } else if let Some(v) = env_fm("TAVILY_API_KEY") {
            if !v.trim().is_empty() {
                cfg.search_provider = "tavily".to_string();
                cfg.search_api_key = v.trim().to_string();
            }
        } else if let Some(v) = env_fm("EXA_API_KEY") {
            if !v.trim().is_empty() {
                cfg.search_provider = "exa".to_string();
                cfg.search_api_key = v.trim().to_string();
            }
        }
    }
    if let Some(v) = env_fm("LOOP_MODE") {
        if let Some(m) = agent::LoopMode::parse_opt(&v) {
            cfg.loop_cfg.mode = m;
        }
    }
    if let Some(v) = env_fm("LOOP_PASSES").and_then(|s| s.parse::<usize>().ok()) {
        cfg.loop_cfg.max_passes = v.clamp(2, 5);
    }
    if let Some(v) = env_fm("LOOP_VERIFY_CMD") {
        cfg.loop_cfg.verify_cmd = v.trim().to_string();
    }
    if let Some(v) = env_fm("ORACLE_MODE") {
        let m = v.trim().to_ascii_lowercase();
        if matches!(m.as_str(), "off" | "confirm" | "auto") {
            cfg.oracle.mode = m;
        }
    }
    if let Some(v) = env_fm("ORACLE_MODEL") {
        cfg.oracle.model = v.trim().to_string();
    }
    if let Some(v) = env_fm("ORACLE_AGENT") {
        cfg.oracle.agent = v.trim().to_string();
    }
    if let Some(v) = env_fm("ORACLE_MAX_CALLS").and_then(|s| s.parse::<usize>().ok()) {
        cfg.oracle.max_calls = v.clamp(1, 20);
    }
    if let Some(v) = env_fm("BASE_URL").filter(|s| !s.trim().is_empty()) {
        cfg.base_url = v;
    }
    if let Some(v) = env_fm("MODEL").filter(|s| !s.trim().is_empty()) {
        cfg.model = v;
    }
    if let Some(v) = env_fm("API_KEY") {
        cfg.api_key = v.trim().to_string();
    }
    if let Some(v) = env_fm("REASONING_EFFORT") {
        cfg.reasoning_effort = v.trim().to_string();
    }
    if let Some(v) = env_fm("MAX_TURNS").and_then(|s| s.parse().ok()) {
        if v > 0 {
            cfg.max_turns = v;
        }
    }
    if let Some(v) = env_fm("TEMPERATURE").and_then(|s| s.parse::<f64>().ok()) {
        if v.is_finite() && (0.0..=2.0).contains(&v) {
            cfg.temperature = v;
        }
    }
    if let Some(v) = env_fm("MAX_TOKENS").and_then(|s| s.parse().ok()) {
        if v > 0 {
            cfg.max_tokens = v;
        }
    }
    if let Some(v) = env_fm("COMPACT") {
        let low = v.trim().to_ascii_lowercase();
        if matches!(low.as_str(), "0" | "false" | "off" | "no") {
            cfg.compact = false;
        } else if matches!(low.as_str(), "1" | "true" | "on" | "yes") {
            cfg.compact = true;
        }
    }
    if let Some(v) = env_fm("COMPACT_THRESHOLD").and_then(|s| s.parse().ok()) {
        cfg.compact_threshold = v;
    }
    if let Some(v) = env_fm("WORKDIR").filter(|s| !s.trim().is_empty()) {
        cfg.workdir = PathBuf::from(v);
    }
    // Layer 4: explicit CLI flags
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--base-url" => {
                if let Some(v) = args.get(i + 1) {
                    cfg.base_url = v.clone();
                }
                i += 2;
            }
            "--model" => {
                if let Some(v) = args.get(i + 1) {
                    cfg.model = v.clone();
                }
                i += 2;
            }
            "--api-key" => {
                if let Some(v) = args.get(i + 1) {
                    cfg.api_key = v.clone();
                }
                i += 2;
            }
            "--reasoning-effort" => {
                if let Some(v) = args.get(i + 1) {
                    cfg.reasoning_effort = v.clone();
                }
                i += 2;
            }
            "--workdir" => {
                if let Some(v) = args.get(i + 1) {
                    cfg.workdir = PathBuf::from(v);
                }
                i += 2;
            }
            "--session" => {
                if let Some(v) = args.get(i + 1) {
                    cfg.session_dir = Some(PathBuf::from(v));
                }
                i += 2;
            }
            "--max-turns" => {
                if let Some(v) = args.get(i + 1).and_then(|s| s.parse().ok()) {
                    cfg.max_turns = v;
                }
                i += 2;
            }
            "--temperature" => {
                if let Some(v) = args.get(i + 1).and_then(|s| s.parse().ok()) {
                    cfg.temperature = v;
                }
                i += 2;
            }
            "--max-tokens" => {
                if let Some(v) = args.get(i + 1).and_then(|s| s.parse().ok()) {
                    cfg.max_tokens = v;
                }
                i += 2;
            }
            _ => i += 1,
        }
    }
    if let Ok(c) = fs::canonicalize(&cfg.workdir) {
        cfg.workdir = c;
    }
    cfg
}


impl FolkApp {
    pub(crate) fn new(mut cfg: Config) -> Self {
        let launch_workdir = fs::canonicalize(&cfg.workdir).unwrap_or_else(|_| cfg.workdir.clone());
        if let Some(d) = &cfg.session_dir {
            if let Some(cwd) = session_cwd(d) {
                if let Ok(c) = fs::canonicalize(&cwd) {
                    if c.is_dir() {
                        cfg.workdir = c;
                    }
                }
            }
        }
        let (probe_tx, probe_rx) = std::sync::mpsc::channel();
        let (oracle_probe_tx, oracle_probe_rx) = std::sync::mpsc::channel();
        let (list_tx, list_rx) = std::sync::mpsc::channel();
        let (nw_test_tx, nw_test_rx) = std::sync::mpsc::channel();
        let (git_tx, git_rx) = std::sync::mpsc::channel();
        let (attach_tx, attach_rx) = std::sync::mpsc::channel();
        let (attach_ready_tx, attach_ready_rx) = std::sync::mpsc::channel();
        let (basalt_action_tx, basalt_action_rx) = std::sync::mpsc::channel();
        let (commit_draft_tx, commit_draft_rx) = std::sync::mpsc::channel();
        let (worktree_tx, worktree_rx) = std::sync::mpsc::channel();
        let basalt_bin_present = agent::find_basalt_bin().is_some();
        let sessions = load_sessions(cfg.session_dir.as_deref());
        let server_model = cfg.model.clone();
        let gui_settings = load_settings();
        let cached_matches = gui_settings.last_ctx_base_url == cfg.base_url
            && (gui_settings.last_ctx_model.is_empty() || gui_settings.last_ctx_model == cfg.model);
        let cached_window = if gui_settings.last_ctx_window > 0 && cached_matches {
            gui_settings.last_ctx_window
        } else {
            0
        };
        let server_slots = if cfg.server_slots > 0 {
            cfg.server_slots
        } else if gui_settings.last_ctx_slots > 0 && cached_matches {
            gui_settings.last_ctx_slots
        } else {
            0
        };
        let wd_key = fs::canonicalize(&cfg.workdir)
            .unwrap_or_else(|_| cfg.workdir.clone())
            .display()
            .to_string();
        let mut projects = if gui_settings.projects_known {
            gui_settings.projects.clone()
        } else {
            let mut seeded = Vec::new();
            ensure_project(&mut seeded, &wd_key);
            for (d, _, _) in &sessions {
                if let Some(c) = session_cwd(d) {
                    ensure_project(&mut seeded, &c);
                }
            }
            seeded
        };
        ensure_project(&mut projects, &wd_key);
        let mut default_project = launch_workdir.display().to_string();
        if !Path::new(&default_project).is_dir() {
            default_project = wd_key.clone();
        }
        ensure_project(&mut projects, &default_project);
        let demo_env = |suffix: &str| -> Option<String> {
            env::var(format!("FOLK_UI_DEMO_{suffix}")).ok()
        };
        let ui_scale = gui_settings.ui_scale.clamp(0.85, 1.5);
        let chat_max_w = gui_settings.chat_max_w.clamp(680.0, 1200.0);
        let density_compact = gui_settings.density_compact;
        let themes = all_themes();
        let raw_theme_id = demo_env("THEME")
            .or_else(|| agent::env_var("THEME"))
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| gui_settings.theme_id.clone());
        let raw_appearance = demo_env("APPEARANCE")
            .or_else(|| agent::env_var("APPEARANCE"))
            .and_then(|s| Appearance::parse_opt(&s))
            .unwrap_or_else(|| {
                Appearance::parse_opt(&gui_settings.appearance).unwrap_or(Appearance::Dark)
            });
        let (theme_id, active_theme) = resolve_theme(&themes, &raw_theme_id, raw_appearance);
        set_active_theme(active_theme);
        let sidebar_open = gui_settings.sidebar_open;
        let sidebar_w = gui_settings.sidebar_w.clamp(240.0, 420.0);
        let right_panel_open = demo_env("RIGHT")
            .map(|v| v != "0")
            .unwrap_or(gui_settings.right_panel_open);
        let right_panel_w = if gui_settings.right_panel_w >= 260.0 {
            Some(gui_settings.right_panel_w.clamp(260.0, 600.0))
        } else {
            None
        };
        let demo_mode = demo_env("THEME").is_some()
            || demo_env("APPEARANCE").is_some()
            || demo_env("RIGHT").is_some()
            || demo_env("ATTACH").is_some()
            || demo_env("LOOP_MENU").is_some()
            || demo_env("MODEL_MENU").is_some()
            || demo_env("SETTINGS").is_some()
            || demo_env("SETTINGS_TAB").is_some()
            || demo_env("SETTINGS_PROJECT").is_some()
            || demo_env("SETTINGS_ADV").is_some()
            || demo_env("PALETTE").is_some()
            || demo_env("ADD_PROJECT").is_some()
            || demo_env("NEWWIDGET").is_some()
            || demo_env("ASK_USER").is_some()
            || demo_env("ORACLE_CONFIRM").is_some()
            || demo_env("BASH_CONFIRM").is_some()
            || demo_env("MINIMAP_HOVER").is_some()
            || demo_env("LIVE_PREVIEW").is_some()
            || demo_env("COMMIT").is_some()
            || demo_env("TOAST").is_some()
            || demo_env("CONFIRM_DELETE").is_some()
            || demo_env("PICKER").is_some();
        let has_session = cfg.session_dir.is_some();
        let mut pending_drafts = if has_session {
            Vec::new()
        } else {
            vec![ProjectDraft {
                id: 0,
                project: wd_key.clone(),
                text: String::new(),
                created_seq: 0,
            }]
        };
        let mut next_draft_id = 1u64;
        for (p, t) in load_saved_drafts() {
            ensure_project(&mut projects, &p);
            pending_drafts.push(ProjectDraft {
                id: next_draft_id,
                project: p,
                text: t,
                created_seq: next_draft_id,
            });
            next_draft_id += 1;
        }
        let active_draft = if has_session { None } else { Some(0) };
        let initial_lines = cfg
            .session_dir
            .as_ref()
            .map(|d| session_lines(d))
            .unwrap_or_default();
        let initial_ctx = cfg
            .session_dir
            .as_deref()
            .map(|d| Self::read_session_context_state_for(d, cfg.oracle.is_enabled()))
            .unwrap_or_default();
        let ctx_window = if cfg.context_window > 0 {
            cfg.context_window
        } else if cached_window > 0 {
            cached_window
        } else {
            initial_ctx.window
        };
        let last_ctx_window_base = if cached_window > 0 {
            gui_settings.last_ctx_base_url.clone()
        } else if ctx_window > 0 {
            cfg.base_url.clone()
        } else {
            String::new()
        };
        let last_ctx_window_model = if cached_window > 0 {
            gui_settings.last_ctx_model.clone()
        } else if ctx_window > 0 {
            cfg.model.clone()
        } else {
            String::new()
        };
        let demo_settings_tab = demo_env("SETTINGS_TAB")
            .and_then(|s| s.parse::<u8>().ok())
            .map(|t| t.min(4));
        let mut app = FolkApp {
            lines: initial_lines,
            follow: demo_env("NOSCROLL").is_none(),
            scroll_to_bottom_now: demo_env("NOSCROLL").is_none(),
            live_thinking_open: demo_env("THINKING_OPEN").map(|v| v == "1").unwrap_or(false),
            open_thoughts: HashSet::new(),
            expanded_tools: HashSet::new(),
            auto_expanded_tools: HashSet::new(),
            last_timings: initial_ctx.timings,
            default_project: default_project.clone(),
            projects,
            project_settings: gui_settings.project_settings,
            presets: gui_settings.presets,
            sessions,
            unread_sessions: HashSet::new(),
            runs: HashMap::new(),
            egui_ctx: None,
            any_modal_open: false,
            was_focused: true,
            last_window_title: String::new(),
            toasts: VecDeque::new(),
            open_file: None,
            lightbox_image: None,
            composer: ComposerState {
                input: String::new(),
                focused: false,
                want_focus: false,
                reset_undo: false,
                cursor_end: false,
                last_dock_h: None,
                popup_dismissed_for: None,
                slash_sel: 0,
                mention_sel: 0,
                pending_attachments: Vec::new(),
                clipboard_paste_seq: 0,
                last_paste_event: None,
                v_key_pressed_seen: false,
                attach_tx,
                attach_rx,
                attach_ready_tx,
                attach_ready_rx,
                stashed_prompts: gui_settings.stashed_prompts,
                stash_popup_open: false,
                loop_menu_open: false,
                loop_menu_anchor: None,
                loop_menu_card_top: None,
                model_menu_open: false,
                model_menu_anchor: None,
                last_prompt: None,
                drafts: HashMap::new(),
                drafts_dirty: false,
                drafts_dirty_at: None,
            },
            side: SidebarState {
                open: sidebar_open,
                width: sidebar_w,
                dirty: false,
                find_text: demo_env("FIND").unwrap_or_default(),
                expanded: {
                    let mut e = HashSet::new();
                    e.insert(cfg.workdir.to_string_lossy().to_string());
                    if let Some(extra) = demo_env("EXPAND") {
                        for p in extra.split(',') {
                            if !p.is_empty() {
                                e.insert(p.to_string());
                            }
                        }
                    }
                    e
                },
                show_all: HashSet::new(),
                expanded_projects: HashSet::new(),
                show_all_projects: HashSet::new(),
                scroll_to_project: None,
                pending_drafts,
                next_draft_id,
                active_draft,
            },
            rp: RightPanelState {
                open: right_panel_open,
                width: right_panel_w,
                left: f32::INFINITY,
                dirty: false,
                tab: RpTab::Overview,
                widgets_unseen: false,
                tasks_collapsed: false,
                plan_completed_at: HashMap::new(),
                goal_collapsed: false,
                goal_cache: None,
                subagents_collapsed: false,
                expanded_subagent_rows: HashSet::new(),
                ctx_tokens: initial_ctx.tokens,
                ctx_measured: initial_ctx.measured,
                ctx_breakdown: initial_ctx.breakdown,
                ctx_expanded: demo_env("CTX_OPEN").is_none_or(|value| value == "1"),
                overview_scroll_to_top: false,
                files_filter: String::new(),
                file_index: Vec::new(),
                file_index_root: None,
                file_index_at: None,
                custom: agent::load_custom_widgets(),
                native_widgets: Default::default(),
                widgets_mtime: mtime_of(&agent::widgets_path()),
                last_widgets_poll: Instant::now(),
                widgets_collapsed: HashSet::new(),
                list_tx,
                list_rx,
                list_pending: HashSet::new(),
                list_cache: HashMap::new(),
            },
            server: ServerProbeState {
                probe_tx,
                probe_rx,
                probe_pending: false,
                probe_explicit: false,
                next_auto_probe: Instant::now() + Duration::from_secs(1),
                health: None,
                basalt_action_pending: false,
                basalt_action_tx,
                basalt_action_rx,
                basalt_bin_present,
                ctx_window,
                slots: server_slots,
                last_ctx_window_base,
                last_ctx_window_model,
                model: server_model,
                probed_models: Vec::new(),
                probed_efforts: Vec::new(),
                ok: false,
                probed_once: false,
            },
            git: GitWorkspaceState {
                tx: git_tx,
                rx: git_rx,
                pending: false,
                status: None,
                next_refresh: Instant::now(),
                worktree_tx,
                worktree_rx,
                worktree_pending: false,
                session_artifacts_cache: None,
            },
            theme_ui: ThemeUiState {
                ui_scale,
                chat_max_w,
                density_compact,
                themes,
                theme_id,
                appearance: raw_appearance,
                active_theme,
                fonts_ready: false,
                styles_done: false,
            },
            caches: UiCaches {
                minimap: (0, 0, Vec::new()),
                session_cwd: HashMap::new(),
                custom_commands: None,
                project_file: HashMap::new(),
                project_check: HashMap::new(),
                search: HashMap::new(),
                io: HashMap::new(),
                dir: HashMap::new(),
                thumb: HashMap::new(),
                lightbox: HashMap::new(),
            },
            settings: SettingsUiState {
                open: demo_env("SETTINGS").is_some() || demo_settings_tab.is_some(),
                tab: demo_settings_tab.unwrap_or(0),
                model_field: cfg.model.clone(),
                base_url_field: cfg.base_url.clone(),
                api_key_field: cfg.api_key.clone(),
                reasoning_effort_field: cfg.reasoning_effort.clone(),
                max_turns_field: cfg.max_turns.to_string(),
                temperature_field: cfg.temperature.to_string(),
                max_tokens_field: cfg.max_tokens.to_string(),
                compact_threshold_field: cfg.compact_threshold.to_string(),
                search_url_field: cfg.search_url.clone(),
                search_api_key_field: cfg.search_api_key.clone(),
                workdir_field: default_project,
                project: None,
                project_verify_field: String::new(),
                project_custom_verify: false,
                advanced_open: HashSet::new(),
                search: String::new(),
                focus_search: false,
                jump: demo_env("SETTINGS_JUMP")
                    .filter(|s| !s.trim().is_empty())
                    .map(|s| (s, Instant::now())),
                jump_need_scroll: demo_env("SETTINGS_JUMP")
                    .map(|s| !s.trim().is_empty())
                    .unwrap_or(false),
                oracle_revealed: false,
                reset_scroll: false,
            },
            oracle: OracleUiState {
                model_field: cfg.oracle.model.clone(),
                agent_field: cfg.oracle.agent.clone(),
                max_calls_field: cfg.oracle.max_calls.to_string(),
                probe_tx: oracle_probe_tx,
                probe_rx: oracle_probe_rx,
                probe_pending: false,
                probe_toast: false,
                probed_once: false,
                catalog: None,
                probe_error: None,
                picker_open: false,
                picker_anchor: None,
                filter: String::new(),
                focus_search: false,
            },
            widget_editor: WidgetEditorState {
                open: demo_env("NEWWIDGET").is_some(),
                edit_id: None,
                name: String::new(),
                kind: "text".to_string(),
                scope: "project".to_string(),
                spec: String::new(),
                file_mode: false,
                show_source: true,
                command: String::new(),
                refresh_secs: 0,
                error: String::new(),
                focus: false,
                test_tx: nw_test_tx,
                test_rx: nw_test_rx,
                test_pending: false,
                test_epoch: 0,
                test_output: None,
            },
            commit: CommitModalState {
                open: false,
                message: String::new(),
                unsigned: true,
                selected: HashSet::new(),
                focus: false,
                draft_pending: false,
                draft_tx: commit_draft_tx,
                draft_rx: commit_draft_rx,
            },
            add_project: AddProjectState {
                open: false,
                origin: AddProjectOrigin::Sidebar,
                field: String::new(),
                error: String::new(),
                focus: false,
                cursor_end: false,
                sel: None,
                tried_submit: false,
                suggest_key: String::new(),
                suggestions: Vec::new(),
            },
            palette: PaletteState {
                open: false,
                query: String::new(),
                sel: 0,
                focus: false,
            },
            picker: ProjectPickerState {
                open: false,
                anchor: None,
                query: String::new(),
                sel: 0,
                focus: false,
            },
            thread_find: ThreadFindState {
                open: false,
                query: String::new(),
                focus: false,
                idx: 0,
                scroll_to: false,
                scroll_to_line_idx: None,
            },
            dialogs: DialogsState {
                rename_target: None,
                rename_text: String::new(),
                rename_focus: false,
                confirm_delete: None,
                confirm_undo: None,
                confirm_revert: None,
                widget_agent_request: None,
                goal_modal: None,
            },
            demo: DemoState {
                mode: demo_mode,
                task: None,
                script: Vec::new(),
                next_run_at: None,
                question: None,
                oracle_confirm: None,
                bash_confirm: None,
                minimap_hover: demo_env("MINIMAP_HOVER").and_then(|v| v.parse::<usize>().ok()),
                live_preview: demo_env("LIVE_PREVIEW").map(|v| v == "1").unwrap_or(false),
            },
            cfg,
        };
        app.side.expanded_projects
            .insert(app.cfg.workdir.display().to_string());
        app.side.expanded_projects.insert(app.default_project.clone());
        if app.side.active_draft.is_some() {
            app.composer.want_focus = true;
        }
        if let Some(d) = &app.cfg.session_dir {
            if let Some(cwd) = session_cwd(d) {
                app.side.expanded_projects.insert(cwd);
            }
        }
        // Env-only visual audit hooks (no effect when unset).
        if let Some(rel) = demo_env("FILE") {
            let trimmed = rel.trim();
            if !trimmed.is_empty() {
                let full = app.cfg.workdir.join(trimmed);
                app.open_file_view(&full, trimmed);
                if let Some(fv) = app.open_file.as_mut() {
                    if demo_env("FILE_WRAP")
                        .map(|v| v == "1")
                        .unwrap_or(false)
                    {
                        fv.wrap = true;
                    }
                    if let Some(q) = demo_env("FILE_SEARCH") {
                        if !q.trim().is_empty() {
                            fv.search_open = true;
                            fv.search_query = q;
                            fv.search_scroll_to = true;
                        }
                    }
                }
            }
        }
        if demo_env("PALETTE").map(|v| v == "1").unwrap_or(false) {
            app.palette.open = true;
            app.palette.focus = true;
        }
        if app.widget_editor.open {
            app.widget_editor.focus = true;
        }
        if demo_env("ADD_PROJECT").map(|v| v == "1").unwrap_or(false) {
            app.open_add_project(AddProjectOrigin::Sidebar);
        }
        if demo_env("MODEL_MENU").map(|v| v == "1").unwrap_or(false) {
            app.composer.model_menu_open = true;
        }
        if demo_env("LOOP_MENU").map(|v| v == "1").unwrap_or(false) {
            app.composer.loop_menu_open = true;
        }
        if demo_env("ORACLE_PICKER").map(|v| v == "1").unwrap_or(false) {
            app.oracle.picker_open = true;
            app.oracle.focus_search = true;
        }
        if demo_env("PICKER").map(|v| v == "1").unwrap_or(false) {
            app.picker.open = true;
            app.picker.focus = true;
        }
        if let Some(proj_demo) = demo_env("SETTINGS_PROJECT") {
            let trimmed = proj_demo.trim();
            if !trimmed.is_empty() && trimmed != "0" {
                let target = if trimmed == "1" {
                    wd_key.clone()
                } else {
                    Self::canonical_project_key(Path::new(trimmed))
                };
                app.settings.open = true;
                app.settings.tab = 1;
                app.select_settings_project(Some(target));
            }
        }
        if demo_env("SETTINGS_ADV").map(|v| v == "1").unwrap_or(false) {
            app.settings.advanced_open.insert("server-adv".to_string());
        }
        if let Some((ref jt, _)) = app.settings.jump.clone() {
            if matches!(
                jt.as_str(),
                "API key"
                    | "Max tokens"
                    | "Max turns"
                    | "Temperature"
                    | "Auto-compact"
                    | "Compact threshold"
            ) {
                app.settings.advanced_open.insert("server-adv".to_string());
            } else if app.settings.tab == 1
                && matches!(
                    jt.as_str(),
                    "Static check"
                        | "Pass mode"
                        | "Reasoning effort"
                        | "AGENTS.md"
                        | "folk.json"
                )
                && app.settings.project.is_none()
            {
                app.select_settings_project(Some(wd_key.clone()));
            }
        }
        if demo_env("ATTACH").map(|v| v == "1").unwrap_or(false) {
            app.composer.pending_attachments.push(agent::Attachment {
                name: "layout-bug.png".to_string(),
                saved_path: PathBuf::from("/tmp/demo-layout-bug.png"),
                bytes: 48_200,
                kind: agent::AttachmentKind::Image {
                    mime: "image/png".to_string(),
                    width: Some(1280),
                    height: Some(720),
                },
                inline_text: None,
            });
            app.composer.pending_attachments.push(agent::Attachment {
                name: "design-spec.pdf".to_string(),
                saved_path: PathBuf::from("/tmp/demo-design-spec.pdf"),
                bytes: 184_000,
                kind: agent::AttachmentKind::Document {
                    format: "pdf".to_string(),
                    pages: Some(4),
                },
                inline_text: Some("demo".to_string()),
            });
        }
        if demo_env("LOOP_LOG").map(|v| v == "1").unwrap_or(false) {
            app.lines
                .push("@loop auto · 2/2 — critic approved (LGTM)".to_string());
        }
        if let Some(inp) = demo_env("INPUT") {
            app.composer.input = inp;
            app.sync_active_draft_text();
        }
        if demo_env("CHANGES").map(|v| v == "1").unwrap_or(false) {
            app.set_rp_tab(RpTab::Changes);
            let cur_git = fetch_git_status(&app.cfg.workdir);
            if !cur_git.changed.is_empty() {
                app.git.status = Some(cur_git);
            } else {
                app.git.status = Some(GitStatusSnapshot {
                    workdir: app.cfg.workdir.clone(),
                    branch: if cur_git.branch.is_empty() {
                        "main".to_string()
                    } else {
                        cur_git.branch
                    },
                    changed: vec![
                        ChangedFile {
                            rel: "src/agent/mod.rs".into(),
                            status: "M".into(),
                            added: 84,
                            removed: 19,
                        },
                        ChangedFile {
                            rel: "src/agent/oracle.rs".into(),
                            status: "?".into(),
                            added: 295,
                            removed: 0,
                        },
                        ChangedFile {
                            rel: "src/gui/file_viewer.rs".into(),
                            status: "M".into(),
                            added: 112,
                            removed: 14,
                        },
                    ],
                });
            }
            app.git.next_refresh = Instant::now() + Duration::from_secs(3600);
        }
        if let Some(rel) = demo_env("DIFF") {
            let trimmed = rel.trim();
            if !trimmed.is_empty() {
                let mut fv = load_diff_view(&app.cfg.workdir, trimmed);
                if !fv.is_diff {
                    fv.diff_text = Some(
                        "@@ -1,6 +1,8 @@\n fn main() {\n-    let old = 1;\n+    let fast = true;\n+    let kv_hit = 0.94;\n     println!(\"ok\");\n }"
                            .to_string(),
                    );
                    fv.is_diff = true;
                    fv.error = None;
                }
                if let Some(q) = demo_env("FILE_SEARCH") {
                    if !q.trim().is_empty() {
                        fv.search_open = true;
                        fv.search_query = q;
                        fv.search_scroll_to = true;
                    }
                }
                fv.sel_start = Some(2);
                fv.sel_end = Some(5);
                app.open_file = Some(fv);
            }
        }
        if let Some(q) = demo_env("THREAD_FIND") {
            if !q.trim().is_empty() {
                app.thread_find.open = true;
                app.thread_find.query = q;
                app.thread_find.scroll_to = true;
            }
        }
        if demo_env("TELEMETRY").map(|v| v == "1").unwrap_or(false) {
            app.server.ctx_window = 262_144;
            app.rp.ctx_tokens = 44_800;
            app.rp.ctx_measured = true;
            app.rp.ctx_breakdown = agent::ContextBreakdown {
                system_tokens: 2_600,
                chat_tokens: 16_400,
                tool_tokens: 25_800,
                prunable_count: 2,
                prunable_tokens: 14_200,
            };
            app.server.ok = true;
            app.server.probed_once = true;
            app.last_timings = TurnTimings {
                cache_n: 42_000,
                prompt_n: 2_800,
                predicted_n: 312,
                prompt_per_second: 418.0,
                predicted_per_second: 56.2,
            };
            if app.git.status.is_none() {
                app.git.status = Some(GitStatusSnapshot {
                    workdir: app.cfg.workdir.clone(),
                    branch: "main".to_string(),
                    changed: vec![],
                });
                app.git.next_refresh = Instant::now() + Duration::from_secs(3600);
            }
        }
        if demo_env("ASK_USER").map(|v| v == "1").unwrap_or(false) {
            app.demo.question = Some((
                UserQuestionRequest {
                    header: "Strategy".to_string(),
                    question: "Should parallel workers run in isolated git worktrees?".to_string(),
                    options: vec![
                        UserQuestionOption {
                            label: "Yes, detached worktrees".to_string(),
                            description: "Prevents concurrent write conflicts; auto-cleans if unchanged.".to_string(),
                        },
                        UserQuestionOption {
                            label: "No, shared checkout".to_string(),
                            description: "Faster startup; best for read-only scouts.".to_string(),
                        },
                    ],
                    multi_select: false,
                },
                vec![true, false],
                String::new(),
            ));
        }
        if demo_env("ORACLE_CONFIRM").map(|v| v == "1").unwrap_or(false) {
            app.demo.oracle_confirm = Some(OracleRequest {
                kind: "debug".to_string(),
                question: "After 3 local retries, SSE framing still drops the final usage chunk when Transfer-Encoding is chunked. Any bug in SseSplitter::finish?".to_string(),
                files: vec!["src/http.rs".to_string(), "src/agent/chat.rs".to_string()],
                include_diff: true,
                model_label: app.cfg.oracle.model_display(),
            });
        }
        if demo_env("BASH_CONFIRM").map(|v| v == "1").unwrap_or(false) {
            app.demo.bash_confirm = Some(agent::DestructiveCommand {
                command: "git reset --hard HEAD~2".to_string(),
                reason: "destructive git reset --hard".to_string(),
            });
        }
        if demo_env("COMMIT").map(|v| v == "1").unwrap_or(false) {
            app.open_commit_modal();
        }
        if let Some(msg) = demo_env("TOAST") {
            let is_err = demo_env("TOAST_ERR").map(|v| v == "1").unwrap_or(false);
            app.toast(&msg, is_err);
        }
        if demo_env("CONFIRM_DELETE").map(|v| v == "1").unwrap_or(false) {
            app.dialogs.confirm_delete = app.cfg.session_dir.clone().or_else(|| {
                app.sessions.first().map(|(d, _, _)| d.clone())
            });
        }
        app.start_probe(&app.cfg.base_url.clone(), false, "");
        if app.settings.open
            && app.cfg.oracle.mode != "off"
            && std::env::var("FOLK_NO_ORACLE_PROBE")
                .map(|v| v != "1")
                .unwrap_or(true)
        {
            app.start_oracle_probe(false);
        }
        app
    }

    pub(crate) fn init_ctx(&mut self, ctx: &egui::Context) {
        self.egui_ctx = Some(ctx.clone());
        if !self.theme_ui.fonts_ready {
            ensure_fonts(ctx);
            self.theme_ui.fonts_ready = true;
        }
        self.style(ctx);
        ctx.set_zoom_factor(self.theme_ui.ui_scale);
        self.theme_ui.styles_done = true;
    }

    pub(crate) fn apply_theme(
        &mut self,
        ctx: &egui::Context,
        id: &str,
        appearance: Appearance,
        persist: bool,
    ) {
        let (resolved_id, resolved_theme) = resolve_theme(&self.theme_ui.themes, id, appearance);
        self.theme_ui.theme_id = resolved_id;
        self.theme_ui.appearance = appearance;
        self.theme_ui.active_theme = resolved_theme;
        set_active_theme(resolved_theme);
        if let Some(fv) = self.open_file.as_mut() {
            fv.wrapped_cache = None;
        }
        self.style(ctx);
        if persist {
            self.save_settings_live();
        }
        ctx.request_repaint();
    }

    pub(crate) fn style(&self, ctx: &egui::Context) {
        let t = self.theme_ui.active_theme;
        set_active_theme(t);
        ctx.set_theme(if t.is_light {
            egui::ThemePreference::Light
        } else {
            egui::ThemePreference::Dark
        });
        let mut v = if t.is_light {
            egui::Visuals::light()
        } else {
            egui::Visuals::dark()
        };
        v.override_text_color = None;
        v.panel_fill = t.bg;
        v.window_fill = t.raised;
        v.window_stroke = Stroke::new(1.0, t.hair);
        v.window_corner_radius = CornerRadius::same(t.r_modal);
        v.menu_corner_radius = CornerRadius::same(t.r_card);
        v.popup_shadow = popup_shadow(t);
        v.window_shadow = modal_shadow(t);
        v.faint_bg_color = t.side;
        v.extreme_bg_color = t.code_bg;
        v.text_edit_bg_color = Some(t.bg);
        v.code.bg_color = t.code_bg;
        v.code.stroke = Stroke::NONE;
        v.selection.bg_fill = t.select;
        v.selection.stroke = Stroke::new(1.0, t.ink);
        v.text_cursor.stroke = Stroke::new(2.0, t.link);
        v.hyperlink_color = t.link;
        v.warn_fg_color = t.warn;
        v.error_fg_color = t.red;
        v.weak_text_color = Some(t.faint);
        v.interact_cursor = Some(egui::CursorIcon::PointingHand);
        let rc = CornerRadius::same(t.r_ctrl);
        v.widgets.noninteractive.bg_fill = t.raised;
        v.widgets.noninteractive.weak_bg_fill = t.raised;
        v.widgets.noninteractive.bg_stroke = Stroke::NONE;
        v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, t.ink);
        v.widgets.noninteractive.corner_radius = rc;
        v.widgets.inactive.bg_fill = t.surface_ctrl;
        v.widgets.inactive.weak_bg_fill = t.raised;
        v.widgets.inactive.bg_stroke = Stroke::NONE;
        v.widgets.inactive.fg_stroke = Stroke::new(1.0, t.soft);
        v.widgets.inactive.corner_radius = rc;
        v.widgets.hovered.bg_fill = t.hover_side;
        v.widgets.hovered.weak_bg_fill = t.hover_side;
        v.widgets.hovered.bg_stroke = Stroke::NONE;
        v.widgets.hovered.fg_stroke = Stroke::new(1.0, t.ink);
        v.widgets.hovered.corner_radius = rc;
        v.widgets.active.bg_fill = t.press_side;
        v.widgets.active.weak_bg_fill = t.press_side;
        v.widgets.active.bg_stroke = Stroke::NONE;
        v.widgets.active.fg_stroke = Stroke::new(1.0, t.ink);
        v.widgets.active.corner_radius = rc;
        v.widgets.open.bg_fill = t.sel_side;
        v.widgets.open.weak_bg_fill = t.sel_side;
        v.widgets.open.bg_stroke = Stroke::NONE;
        v.widgets.open.fg_stroke = Stroke::new(1.0, t.ink);
        v.widgets.open.corner_radius = rc;
        ctx.options_mut(|o| {
            o.max_passes = std::num::NonZeroUsize::new(3).unwrap();
        });
        ctx.all_styles_mut(|s| {
            s.visuals = v.clone();
            s.text_styles.insert(egui::TextStyle::Small, f(T_CAPTION));
            s.text_styles.insert(egui::TextStyle::Body, f(T_MICRO));
            s.text_styles.insert(egui::TextStyle::Monospace, mono(T_MONO));
            s.text_styles.insert(egui::TextStyle::Button, fm(T_SMALL));
            s.text_styles.insert(egui::TextStyle::Heading, fb(T_TITLE));
            s.spacing.tooltip_width = 320.0;
            s.spacing.menu_margin = egui::Margin::symmetric(10, 6);
            s.interaction.tooltip_delay = 0.30;
            s.interaction.tooltip_grace_time = 0.35;
            let mut sc = egui::style::ScrollStyle::floating();
            sc.bar_width = 6.0;
            sc.floating_width = 4.0;
            sc.bar_inner_margin = 3.0;
            sc.bar_outer_margin = 4.0;
            sc.handle_min_length = 28.0;
            sc.active_background_opacity = 0.0;
            sc.interact_background_opacity = 0.0;
            sc.active_handle_opacity = 0.36;
            sc.interact_handle_opacity = 0.58;
            s.spacing.scroll = sc;
        });
    }
}
