use crate::gui::*;
use crate::gui::persistence::{default_presets, GuiSettings, TEST_SETTINGS_LOCK};
use crate::gui::theme::DEFAULT_THEME_ID;
use folk::agent::{self, Config};
use folk::json::Value;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[test]
fn app_state_defaults_when_server_unreachable() {
    let _g = TEST_SETTINGS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut cfg = Config::default();
    cfg.base_url = "http://127.0.0.1:1/v1".to_string();
    cfg.workdir = std::env::temp_dir().join("folk-gui-test-workdir");
    let app = FolkApp::new(cfg);
    assert!(!app.server.ok);
    assert_eq!(app.server.model, "Qwen4-35B-A3B");
    assert_eq!(app.server.ctx_window, 0);
    assert_eq!(app.rp.ctx_tokens, 0);
    assert!(app.rp.open);
    assert!(!app.settings.open);
    assert!(app.open_file.is_none());
    assert!(app.side.open);
    assert!(app.lines.is_empty());
    assert!(app.cfg.session_dir.is_none());
    assert!(app.side.active_draft.is_some());
    assert!(!app.side.pending_drafts.is_empty());
    assert_eq!(app.settings.base_url_field, "http://127.0.0.1:1/v1");
    assert_eq!(app.settings.model_field, "Qwen4-35B-A3B");
}

#[test]
fn offline_probe_retries_fast_and_success_maps_model_and_context() {
    let _g = TEST_SETTINGS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut cfg = Config::default();
    cfg.base_url = "http://127.0.0.1:1/v1".to_string();
    cfg.workdir = std::env::temp_dir().join("folk-gui-test-workdir");
    let mut app = FolkApp::new(cfg);
    let now = Instant::now();
    app.apply_probe(ProbeDone {
        base: "http://127.0.0.1:1/v1".to_string(),
        map_model: false,
        previous: app.cfg.model.clone(),
        label: String::new(),
        health: None,
        result: Err("connection refused".to_string()),
    });
    assert!(!app.server.ok);
    assert!(app.server.next_auto_probe <= now + PROBE_RETRY_OFFLINE + Duration::from_millis(200));
    let model = agent::ModelInfo {
        id: "Qwen4-35B-A3B".to_string(),
        context_length: 262144,
        slots: 4,
        loaded: true,
        asleep: false,
        reasoning_efforts: vec!["high".to_string()],
        default_effort: Some("high".to_string()),
    };
    app.apply_probe(ProbeDone {
        base: "http://127.0.0.1:8082/v1".to_string(),
        map_model: false,
        previous: app.cfg.model.clone(),
        label: String::new(),
        health: None,
        result: Ok((vec![model], 262144)),
    });
    assert!(app.server.ok);
    assert_eq!(app.server.model, "Qwen4-35B-A3B");
    assert_eq!(app.server.ctx_window, 262144);
    assert_eq!(app.server.probed_models.len(), 1);
    assert!(app.toasts.is_empty());
    assert!(app.server.next_auto_probe >= now + PROBE_REFRESH_ONLINE);
}

#[test]
fn workspace_panel_responsive_geometry() {
    let mut cfg = Config::default();
    cfg.base_url = "http://127.0.0.1:1/v1".to_string();
    cfg.workdir = std::env::temp_dir().join("folk-gui-test-workdir");
    let mut app = FolkApp::new(cfg);
    app.side.open = true;
    app.side.width = 320.0;
    app.rp.open = true;
    app.rp.width = None;
    let (shown, lo, hi, want) = app.rp_layout(1896.0);
    assert!(shown);
    assert_eq!((lo, hi), (320.0, 600.0));
    assert_eq!(want, 384.0);
    assert!(!app.rp_layout(938.0).0);
    assert!(!app.rp_layout(800.0).0);
    app.side.open = false;
    let (shown, lo, hi, want) = app.rp_layout(900.0);
    assert!(shown);
    assert_eq!((lo, hi), (320.0, 520.0));
    assert_eq!(want, 384.0);
}

#[test]
fn project_path_validation_states() {
    let base = std::env::temp_dir().join(format!("folk-path-test-{}", std::process::id()));
    let a = base.join("proj-a");
    let b = base.join("proj-b");
    let sub = a.join("sub");
    let file = base.join("note.txt");
    let _ = fs::create_dir_all(&sub);
    let _ = fs::create_dir_all(&b);
    let _ = fs::write(&file, "x");
    let a_canon = fs::canonicalize(&a).unwrap().display().to_string();
    let b_canon = fs::canonicalize(&b).unwrap().display().to_string();
    let sub_canon = fs::canonicalize(&sub).unwrap().display().to_string();
    let projects = vec![a_canon.clone()];
    assert!(matches!(
        FolkApp::check_project_path("", &projects, &a_canon),
        ProjectPathState::Empty
    ));
    assert!(matches!(
        FolkApp::check_project_path(&a_canon, &projects, &a_canon),
        ProjectPathState::Existing { .. }
    ));
    match FolkApp::check_project_path(&b_canon, &projects, &a_canon) {
        ProjectPathState::New { path } => assert_eq!(path, b_canon),
        _ => panic!("expected New"),
    }
    assert!(matches!(
        FolkApp::check_project_path(&format!("{b_canon}/missing"), &projects, &a_canon),
        ProjectPathState::NotFound { .. }
    ));
    assert!(matches!(
        FolkApp::check_project_path(
            &fs::canonicalize(&file).unwrap().display().to_string(),
            &projects,
            &a_canon
        ),
        ProjectPathState::File { .. }
    ));
    match FolkApp::check_project_path("sub", &projects, &a_canon) {
        ProjectPathState::New { path } => assert_eq!(path, sub_canon),
        _ => panic!("expected relative path under default project"),
    }
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn project_suggestions_prefix_and_parent() {
    let base = std::env::temp_dir().join(format!("folk-sug-test-{}", std::process::id()));
    let alpha = base.join("alpha");
    let beta = base.join("beta");
    let hidden = base.join(".hidden");
    let _ = fs::create_dir_all(&alpha);
    let _ = fs::create_dir_all(&beta);
    let _ = fs::create_dir_all(&hidden);
    let _ = fs::write(base.join("afile.txt"), "x");
    let base_canon = fs::canonicalize(&base).unwrap().display().to_string();
    let alpha_canon = fs::canonicalize(&alpha).unwrap().display().to_string();
    let projects = vec![alpha_canon.clone()];
    let sug = FolkApp::compute_project_suggestions(
        &format!("{base_canon}/al"),
        &base_canon,
        &projects,
    );
    assert!(sug[0].is_parent);
    assert_eq!(sug[1].label, "alpha");
    assert!(sug[1].existing);
    assert_eq!(sug[1].complete, format!("{alpha_canon}/"));
    let sug_all = FolkApp::compute_project_suggestions("", &base_canon, &projects);
    assert!(sug_all.iter().all(|s| !s.label.starts_with('.')));
    assert!(sug_all.iter().all(|s| s.label != "afile.txt"));
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn folk_env_overrides_settings_and_cli_overrides_env() {
    let s = GuiSettings {
        base_url: "http://settings:8082/v1".into(),
        model: "settings-model".into(),
        api_key: "sk-settings".into(),
        max_turns: 40,
        temperature: 0.2,
        reasoning_effort: "low".into(),
        max_tokens: 8192,
        compact: true,
        compact_threshold: 0,
        workdir: String::new(),
        projects: Vec::new(),
        projects_known: false,
        presets: default_presets(),
        presets_known: false,
        ui_scale: 1.1,
        chat_max_w: 1000.0,
        density_compact: true,
        theme_id: DEFAULT_THEME_ID.into(),
        appearance: "dark".into(),
        sidebar_open: false,
        sidebar_w: 360.0,
        right_panel_open: false,
        right_panel_w: 420.0,
        oracle_mode: "off".into(),
        oracle_model: String::new(),
        oracle_agent: String::new(),
        oracle_max_calls: 3,
        loop_mode: "auto".into(),
        loop_max_passes: 2,
        loop_verify_cmd: String::new(),
        search_provider: String::new(),
        search_url: String::new(),
        search_api_key: String::new(),
        project_settings: HashMap::new(),
        stashed_prompts: Vec::new(),
        last_ctx_window: 0,
        last_ctx_slots: 0,
        last_ctx_base_url: String::new(),
        last_ctx_model: String::new(),
    };
    let env_map = |k: &str| match k {
        "FOLK_BASE_URL" => Some("http://folk-env:8084/v1".to_string()),
        "FOLK_API_KEY" => Some("sk-env".to_string()),
        "FOLK_COMPACT" => Some("off".to_string()),
        _ => None,
    };
    let args = vec![
        "--model".to_string(),
        "cli-model".to_string(),
        "--max-tokens".to_string(),
        "4096".to_string(),
    ];
    let cfg = resolve_gui_config(&args, &s, Path::new("."), env_map);
    assert_eq!(cfg.base_url, "http://folk-env:8084/v1");
    assert_eq!(cfg.model, "cli-model");
    assert_eq!(cfg.api_key, "sk-env");
    assert!(!cfg.compact);
    assert_eq!(cfg.max_tokens, 4096);
}

#[test]
fn active_run_queues_followups_and_allows_switching() {
    let _g = TEST_SETTINGS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut cfg = Config::default();
    cfg.base_url = "http://127.0.0.1:1/v1".to_string();
    cfg.workdir = std::env::temp_dir().join("folk-gui-test-workdir");
    let mut app = FolkApp::new(cfg);
    let sd = std::env::temp_dir().join("folk-fake-run-session");
    let (_tx, rx) = std::sync::mpsc::channel();
    let (stx, _srx) = std::sync::mpsc::channel();
    app.runs.insert(
        sd.clone(),
        ActiveRun {
            rx,
            steer_tx: stx,
            cancel: Arc::new(AtomicBool::new(false)),
            started: Instant::now(),
            partial: String::new(),
            reasoning: String::new(),
            live_tool_cmd: None,
            live_tool_out: String::new(),
            live_status: None,
            live_subagents: Vec::new(),
            active_delegate_header: None,
            turn_count: 0,
            tok_chars: 0,
            first_tok_at: None,
            last_tok_s: None,
            ctx_tokens: 0,
            ctx_measured: false,
            ctx_breakdown: agent::ContextBreakdown::default(),
            last_timings: agent::TurnTimings::default(),
            lines_cache: vec!["You: running task".into()],
            queued: Vec::new(),
            last_prompt: "running task".into(),
            pending_question: None,
            pending_oracle: None,
            pending_bash: None,
        },
    );
    app.cfg.session_dir = Some(sd.clone());
    assert!(app.active_is_running());
    // Queuing while running pushes onto queued (capturing pending attachments) instead of starting a second run.
    app.composer.pending_attachments.push(agent::Attachment {
        name: "shot.png".to_string(),
        saved_path: sd.join("shot.png"),
        bytes: 42,
        kind: agent::AttachmentKind::Image {
            mime: "image/png".to_string(),
            width: Some(10),
            height: Some(10),
        },
        inline_text: None,
    });
    app.run_task("follow up".into());
    assert!(app.composer.pending_attachments.is_empty());
    let q = &app.runs.get(&sd).unwrap().queued;
    assert_eq!(q.len(), 1);
    assert_eq!(q[0].0, "follow up");
    assert_eq!(q[0].1.len(), 1);
    assert_eq!(q[0].1[0].name, "shot.png");
    // Switching away to another draft works freely without blocking.
    assert!(app.activate_draft(0));
    assert!(!app.active_is_running());
    assert!(app.runs.contains_key(&sd));
}

#[test]
fn mention_token_detection_and_replacement() {
    use crate::gui::chat::{active_mention_prefix, replace_mention_token};
    assert_eq!(active_mention_prefix("check @src/ma"), Some("src/ma"));
    assert_eq!(active_mention_prefix("check @"), Some(""));
    assert_eq!(active_mention_prefix("check @src/main.rs "), None);
    assert_eq!(active_mention_prefix("plain text"), None);
    assert_eq!(
        replace_mention_token("check @src/ma", "src/main.rs"),
        "check @src/main.rs "
    );
}

#[test]
fn slash_help_and_effort_update_state() {
    let _g = TEST_SETTINGS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut cfg = Config::default();
    cfg.base_url = "http://127.0.0.1:1/v1".to_string();
    cfg.workdir = std::env::temp_dir().join("folk-gui-test-workdir");
    let mut app = FolkApp::new(cfg);
    assert!(app.run_slash_command("/help"));
    assert!(app.lines.last().unwrap().contains("/compact"));
    assert!(app.run_slash_command("/effort high"));
    assert_eq!(app.cfg.reasoning_effort, "high");
    assert!(app.run_slash_command("/effort default"));
    assert_eq!(app.cfg.reasoning_effort, "");
    assert!(!app.run_slash_command("/not-a-command"));
}

#[test]
fn migrate_pending_attachments_moves_files_into_session_dir() {
    let _g = TEST_SETTINGS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut cfg = Config::default();
    cfg.base_url = "http://127.0.0.1:1/v1".to_string();
    cfg.workdir = std::env::temp_dir().join("folk-gui-test-workdir");
    let mut app = FolkApp::new(cfg);

    let pending_dir = std::env::temp_dir()
        .join(format!("folk-pending-{}", std::process::id()))
        .join("attachments");
    fs::create_dir_all(&pending_dir).unwrap();
    let src = pending_dir.join("clip-test.png");
    fs::write(&src, b"fake-png").unwrap();

    app.composer.pending_attachments.push(agent::Attachment {
        name: "clip-test.png".to_string(),
        saved_path: src.clone(),
        bytes: 8,
        kind: agent::AttachmentKind::Image {
            mime: "image/png".to_string(),
            width: Some(1),
            height: Some(1),
        },
        inline_text: None,
    });

    let sess = std::env::temp_dir().join(format!(
        "folk-migrate-sess-{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&sess);
    fs::create_dir_all(&sess).unwrap();

    app.migrate_pending_attachments(&sess);
    let moved = &app.composer.pending_attachments[0].saved_path;
    assert!(moved.starts_with(&sess));
    assert!(moved.is_file());
    assert!(!src.exists());
    assert_eq!(fs::read(moved).unwrap(), b"fake-png");

    let _ = fs::remove_dir_all(&sess);
    let _ = fs::remove_dir_all(pending_dir.parent().unwrap());
}

#[test]
fn apply_oracle_probe_updates_catalog_and_clears_error() {
    let _g = TEST_SETTINGS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut cfg = Config::default();
    cfg.base_url = "http://127.0.0.1:1/v1".to_string();
    cfg.workdir = std::env::temp_dir().join("folk-gui-test-workdir");
    let mut app = FolkApp::new(cfg);

    app.oracle.probe_pending = true;
    app.apply_oracle_probe(Err("opencode not found".to_string()));
    assert!(!app.oracle.probe_pending);
    assert!(app.oracle.probed_once);
    assert!(app.oracle.catalog.is_none());
    assert_eq!(app.oracle.probe_error.as_deref(), Some("opencode not found"));

    app.oracle.probe_pending = true;
    let cat = agent::OpenCodeCatalog {
        version: "2.6.7".to_string(),
        default_model: Some("opencode-go/glm-5.4".to_string()),
        models: vec![agent::OpenCodeModelInfo {
            slug: "opencode-go/glm-5.4".to_string(),
            name: "GLM-5.4".to_string(),
            provider: "OpenCode Go".to_string(),
            variants: vec!["low".to_string(), "high".to_string()],
            is_default: true,
            deprecated: false,
        }],
        agents: vec![agent::OpenCodeAgentInfo {
            id: "plan".to_string(),
            name: "Plan".to_string(),
            mode: "primary".to_string(),
            read_only: true,
        }],
    };
    app.apply_oracle_probe(Ok(cat.clone()));
    assert!(!app.oracle.probe_pending);
    assert!(app.oracle.probe_error.is_none());
    assert_eq!(app.oracle.catalog, Some(cat));

    app.oracle.probe_pending = true;
    app.apply_oracle_probe(Err("daemon busy".to_string()));
    assert!(app.oracle.catalog.is_none());
    assert_eq!(app.oracle.probe_error.as_deref(), Some("daemon busy"));
}

#[test]
fn verify_slash_command_scopes_to_active_project_only() {
    let _g = TEST_SETTINGS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir_a = std::env::temp_dir().join(format!("folk-ver-a-{}", std::process::id()));
    let dir_b = std::env::temp_dir().join(format!("folk-ver-b-{}", std::process::id()));
    let _ = fs::create_dir_all(&dir_a);
    let _ = fs::create_dir_all(&dir_b);
    let mut cfg = Config::default();
    cfg.base_url = "http://127.0.0.1:1/v1".to_string();
    cfg.workdir = dir_a.clone();
    let mut app = FolkApp::new(cfg);
    app.demo.mode = true;

    assert!(app.run_slash_command("/verify cargo clippy --tests"));
    assert!(app.cfg.loop_cfg.verify_cmd.is_empty());
    let key_a = FolkApp::canonical_project_key(&dir_a);
    let key_b = FolkApp::canonical_project_key(&dir_b);
    assert_eq!(
        app.project_settings.get(&key_a).and_then(|p| p.verify_cmd.as_deref()),
        Some("cargo clippy --tests")
    );
    assert!(app.project_settings.get(&key_b).and_then(|p| p.verify_cmd.as_deref()).is_none());

    assert!(app.run_slash_command("/verify"));
    assert!(app.project_settings.get(&key_a).and_then(|p| p.verify_cmd.as_deref()).is_none());
    let _ = fs::remove_dir_all(&dir_a);
    let _ = fs::remove_dir_all(&dir_b);
}

#[test]
fn resolve_attachment_path_prefers_session_attachments_and_blocks_traversal() {
    let base = std::env::temp_dir().join(format!("folk-att-resolve-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    let sd = base.join("session");
    let wd = base.join("repo");
    fs::create_dir_all(sd.join("attachments")).unwrap();
    fs::create_dir_all(wd.join("assets")).unwrap();
    let sess_img = sd.join("attachments/1700-icon.png");
    let repo_img = wd.join("assets/icon.png");
    let other = wd.join("assets/other.png");
    fs::write(&sess_img, b"sess").unwrap();
    fs::write(&repo_img, b"repo").unwrap();
    fs::write(&other, b"other").unwrap();

    assert_eq!(
        resolve_attachment_path(Some(&sd), &wd, "assets/icon.png"),
        Some(sess_img)
    );
    assert_eq!(
        resolve_attachment_path(Some(&sd), &wd, "assets/other.png"),
        Some(other)
    );
    assert_eq!(
        resolve_attachment_path(Some(&sd), &wd, "../secret.png"),
        None
    );
    assert_eq!(resolve_attachment_path(Some(&sd), &wd, ""), None);
    assert_eq!(resolve_attachment_path(None, &wd, "/etc/passwd"), None);

    let _ = fs::remove_dir_all(&base);
}


#[test]
fn timeline_minimap_derives_turns_fisheye_and_pointer_mapping() {
    let lines = vec![
        "You: [IMG shot.png]\nCheck the **header** layout".to_string(),
        "$ bash ls".to_string(),
        "--- final ---\n## Summary\n- Fixed [chat.rs](file:///tmp/chat.rs) and `theme.rs`.\n```rust\nlet x = 1;\n```".to_string(),
        "You: resizing the right sidebar isnt working".to_string(),
        "You: third turn".to_string(),
        "--- final ---\nDone.".to_string(),
    ];
    let turns = chat::derive_minimap_turns(&lines);
    assert_eq!(turns.len(), 3);
    assert_eq!(turns[0].line_idx, 0);
    assert_eq!(turns[0].user_text, "Check the **header** layout");
    assert_eq!(
        turns[0].assistant_text.as_deref(),
        Some("Summary Fixed chat.rs and theme.rs.")
    );
    assert_eq!(turns[1].line_idx, 3);
    assert_eq!(turns[1].assistant_text, None);
    assert_eq!(turns[2].line_idx, 4);
    assert_eq!(turns[2].assistant_text.as_deref(), Some("Done."));

    assert_eq!(chat::minimap_fisheye_width(Some(0)), 24.0);
    assert_eq!(chat::minimap_fisheye_width(Some(1)), 16.0);
    assert_eq!(chat::minimap_fisheye_width(Some(2)), 10.0);
    assert_eq!(chat::minimap_fisheye_width(Some(3)), 8.0);
    assert_eq!(chat::minimap_fisheye_width(None), 8.0);

    assert_eq!(chat::minimap_mark_count(10, 200.0), 10);
    assert_eq!(chat::minimap_mark_count(100, 100.0), 21);
    assert_eq!(chat::minimap_mark_index(0, 100, 21), 0);
    assert_eq!(chat::minimap_mark_index(99, 100, 21), 20);
    assert_eq!(chat::minimap_index_from_pointer(5, 100.0, 40.0, 100.0), Some(0));
    assert_eq!(chat::minimap_index_from_pointer(5, 100.0, 40.0, 120.0), Some(2));
    assert_eq!(chat::minimap_index_from_pointer(5, 100.0, 40.0, 140.0), Some(4));
    assert!(theme::T_PROSE < 18.0 && theme::T_PROSE >= 16.0);
}


#[test]
fn thinking_tail_snaps_cleanly_and_subagent_progress_tracks_parallel_roles() {
    let long = (0..80)
        .map(|i| format!("Step {i}: analyzing module layout and checking invariants."))
        .collect::<Vec<_>>()
        .join("\n");
    let tail = chat::stable_thinking_tail(&long, 500);
    assert!(
        tail.starts_with("Step "),
        "tail should snap to a clean newline boundary, got: {:?}",
        &tail[..tail.len().min(30)]
    );
    assert_eq!(
        chat::latest_thinking_headline("First line\n\n- **Checking** `chat.rs` bounds\n"),
        "Checking chat.rs bounds"
    );

    let mut subs = Vec::new();
    apply_subagent_progress(&mut subs, "scout", "started: inspect gui");
    apply_subagent_progress(&mut subs, "reviewer", "started [worktree]: check diffs");
    apply_subagent_progress(&mut subs, "scout", "bash: rg -n slash src/gui/");
    apply_subagent_progress(&mut subs, "reviewer", "edit_file: src/gui/chat.rs");
    apply_subagent_progress(&mut subs, "scout", "done");
    assert_eq!(subs.len(), 2);
    assert_eq!(subs[0].role, "scout");
    assert_eq!(subs[0].status, SubagentState::Done);
    assert_eq!(subs[0].steps, 1);
    assert!(!subs[0].worktree);
    assert_eq!(subs[1].role, "reviewer");
    assert_eq!(subs[1].status, SubagentState::Running);
    assert_eq!(subs[1].steps, 1);
    assert!(subs[1].worktree);

    let sections = render::parse_subagent_sections(
        "parallel (2): scout, reviewer",
        "=== [1] scout ===\nFound 3 issues.\n\n=== [2] reviewer ===\nsubagent failed: timeout",
    );
    assert_eq!(sections.len(), 2);
    assert_eq!(sections[0], ("scout".into(), "Found 3 issues.".into(), false));
    assert_eq!(
        sections[1],
        ("reviewer".into(), "subagent failed: timeout".into(), true)
    );
}


#[test]
fn completed_plan_clears_automatically_on_new_turn() {
    let sd = std::env::temp_dir().join(format!("folk-plan-clear-{}", std::process::id()));
    let _ = fs::remove_dir_all(&sd);
    fs::create_dir_all(&sd).unwrap();
    let mut cfg = Config::default();
    cfg.session_dir = Some(sd.clone());
    let done_steps = Value::arr(vec![
        Value::obj(vec![
            ("id".into(), Value::str("1")),
            ("goal".into(), Value::str("Finish audit")),
            ("status".into(), Value::str("completed")),
        ]),
    ]);
    agent::save_plan(&cfg, &done_steps).unwrap();
    assert!(sd.join("plan.json").is_file());
    assert!(agent::clear_completed_plan(&cfg));
    assert!(!sd.join("plan.json").exists());

    // Incomplete plans must NOT be cleared.
    let active_steps = Value::arr(vec![
        Value::obj(vec![
            ("id".into(), Value::str("1")),
            ("goal".into(), Value::str("Still running")),
            ("status".into(), Value::str("in_progress")),
        ]),
    ]);
    agent::save_plan(&cfg, &active_steps).unwrap();
    assert!(!agent::clear_completed_plan(&cfg));
    assert!(sd.join("plan.json").is_file());
    let _ = fs::remove_dir_all(&sd);
}

#[test]
fn thought_keys_do_not_collide_and_settings_commit_persists_verify_cmd() {
    let mut set = HashSet::new();
    set.insert(ThoughtKey::Top(1));
    set.insert(ThoughtKey::Work(0, 0));
    set.insert(ThoughtKey::Subagent(0, 0));
    assert_eq!(set.len(), 3);

    let workdir = std::env::temp_dir().join(format!("folk-set-verify-{}", std::process::id()));
    let _ = fs::create_dir_all(&workdir);
    let mut cfg = Config::default();
    cfg.workdir = workdir.clone();
    let mut app = FolkApp::new(cfg);
    let key = FolkApp::canonical_project_key(&workdir);
    app.select_settings_project(Some(key.clone()));
    app.settings.project_custom_verify = true;
    app.settings.project_verify_field = "cargo clippy --tests".to_string();
    app.commit_settings_fields();
    assert_eq!(
        app.project_settings
            .get(&key)
            .and_then(|c| c.verify_cmd.as_deref()),
        Some("cargo clippy --tests")
    );
    let _ = fs::remove_dir_all(&workdir);
}

#[test]
fn context_persists_across_thread_switch_and_app_reopen() {
    let _g = TEST_SETTINGS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let base = std::env::temp_dir().join(format!("folk-ctx-persist-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    let sd_a = base.join("sess-a");
    let sd_b = base.join("sess-b");
    let wd = base.join("repo");
    fs::create_dir_all(&sd_a).unwrap();
    fs::create_dir_all(&sd_b).unwrap();
    fs::create_dir_all(&wd).unwrap();

    let big_tool = "x".repeat(2400);
    let tx_a = [
        Value::obj(vec![
            ("role".into(), Value::str("system")),
            ("content".into(), Value::str("You are a coding agent.")),
        ]),
        Value::obj(vec![
            ("role".into(), Value::str("user")),
            ("content".into(), Value::str("Inspect the parser")),
        ]),
        Value::obj(vec![
            ("role".into(), Value::str("assistant")),
            ("reasoning_content".into(), Value::str("R".repeat(8000))),
            ("content".into(), Value::str("Checked the parser.")),
        ]),
        Value::obj(vec![
            ("role".into(), Value::str("tool")),
            ("content".into(), Value::str(big_tool)),
        ]),
        Value::obj(vec![
            ("role".into(), Value::str("user")),
            ("content".into(), Value::str("Now fix the edge case")),
        ]),
        Value::obj(vec![
            ("role".into(), Value::str("assistant")),
            ("content".into(), Value::str("Fixed.")),
        ]),
    ]
    .iter()
    .map(Value::to_json)
    .collect::<Vec<_>>()
    .join("\n");
    fs::write(sd_a.join("transcript.json"), &tx_a).unwrap();

    let tx_b = [
        Value::obj(vec![
            ("role".into(), Value::str("system")),
            ("content".into(), Value::str("System")),
        ]),
        Value::obj(vec![
            ("role".into(), Value::str("user")),
            ("content".into(), Value::str("Short hello")),
        ]),
        Value::obj(vec![
            ("role".into(), Value::str("assistant")),
            ("content".into(), Value::str("Hi there")),
        ]),
    ]
    .iter()
    .map(Value::to_json)
    .collect::<Vec<_>>()
    .join("\n");
    fs::write(sd_b.join("transcript.json"), &tx_b).unwrap();

    let mut cfg = Config::default();
    cfg.base_url = "http://127.0.0.1:8099/v1".to_string();
    cfg.model = "Qwen4-35B-Test".to_string();
    cfg.workdir = wd.clone();
    let mut app = FolkApp::new(cfg.clone());
    app.open_session(&sd_a);

    // Probe reports 262,144 context window and caches it in settings.json.
    app.apply_probe(ProbeDone {
        base: cfg.base_url.clone(),
        map_model: false,
        previous: cfg.model.clone(),
        label: String::new(),
        health: None,
        result: Ok((
            vec![agent::ModelInfo {
                id: cfg.model.clone(),
                context_length: 262_144,
                slots: 4,
                loaded: true,
                asleep: false,
                reasoning_efforts: Vec::new(),
                default_effort: None,
            }],
            262_144,
        )),
    });
    assert_eq!(app.server.ctx_window, 262_144);

    // Simulate a measured turn + completion on sd_a.
    let (tx, rx) = std::sync::mpsc::channel();
    let (stx, _srx) = std::sync::mpsc::channel();
    app.runs.insert(
        sd_a.clone(),
        ActiveRun {
            rx,
            steer_tx: stx,
            cancel: Arc::new(AtomicBool::new(false)),
            started: Instant::now(),
            partial: String::new(),
            reasoning: String::new(),
            live_tool_cmd: None,
            live_tool_out: String::new(),
            live_status: None,
            live_subagents: Vec::new(),
            active_delegate_header: None,
            turn_count: 1,
            tok_chars: 0,
            first_tok_at: None,
            last_tok_s: None,
            ctx_tokens: 0,
            ctx_measured: false,
            ctx_breakdown: agent::ContextBreakdown::default(),
            last_timings: agent::TurnTimings::default(),
            lines_cache: app.lines.clone(),
            queued: Vec::new(),
            last_prompt: "Now fix the edge case".into(),
            pending_question: None,
            pending_oracle: None,
            pending_bash: None,
        },
    );
    let timings = agent::TurnTimings {
        cache_n: 46_000,
        prompt_n: 2_200,
        predicted_n: 180,
        prompt_per_second: 410.0,
        predicted_per_second: 64.2,
    };
    tx.send(GuiEvent::Agent(agent::AgentEvent::Turn {
        n: 1,
        context_tokens: 48_200,
        prompt_tokens: 47_500,
        completion_tokens: 180,
        elapsed_secs: 3,
        timings: timings.clone(),
    }))
    .unwrap();
    tx.send(GuiEvent::Done).unwrap();
    app.drain_events();

    assert_eq!(app.rp.ctx_tokens, 48_200);
    assert!(app.rp.ctx_measured);
    assert_eq!(app.last_timings.cache_n, 46_000);
    assert_eq!(app.rp.ctx_breakdown.prunable_count, 1);
    assert!(
        app.rp.ctx_breakdown.system_tokens >= agent::active_tool_schema_tokens(0, false, true),
        "system_tokens should include tool schema overhead"
    );

    // Switch to sd_b: must NOT leak sd_a's measured context or timings.
    app.open_session(&sd_b);
    assert!(!app.rp.ctx_measured);
    assert!(!app.last_timings.has_data());
    let expected_b = agent::estimate_wire_tokens(
        &agent::load_transcript_file(&sd_b.join("transcript.json")),
        agent::active_tool_schema_tokens(0, false, true),
    );
    assert_eq!(app.rp.ctx_tokens, expected_b);

    // Switch back to sd_a: must restore exact measured context & timings from meta.json.
    app.open_session(&sd_a);
    assert_eq!(app.rp.ctx_tokens, 48_200);
    assert!(app.rp.ctx_measured);
    assert_eq!(app.last_timings.cache_n, 46_000);
    assert!((app.last_timings.predicted_per_second - 64.2).abs() < 0.01);

    // Close and reopen Folk directly into sd_a: restores cached ctx_window + measured context immediately!
    let mut reopen_cfg = cfg.clone();
    reopen_cfg.session_dir = Some(sd_a.clone());
    let mut reopened = FolkApp::new(reopen_cfg);
    assert_eq!(reopened.server.ctx_window, 262_144);
    assert_eq!(reopened.rp.ctx_tokens, 48_200);
    assert!(reopened.rp.ctx_measured);
    assert_eq!(reopened.last_timings.cache_n, 46_000);

    // External modification of transcript.json invalidates the saved measured snapshot.
    let edited = format!(
        "{tx_a}\n{}",
        Value::obj(vec![
            ("role".into(), Value::str("user")),
            ("content".into(), Value::str("Added externally")),
        ])
        .to_json()
    );
    fs::write(sd_a.join("transcript.json"), &edited).unwrap();
    reopened.open_session(&sd_a);
    assert!(!reopened.rp.ctx_measured);
    assert!(!reopened.last_timings.has_data());
    let expected_a_edited = agent::estimate_wire_tokens(
        &agent::load_transcript_file(&sd_a.join("transcript.json")),
        agent::active_tool_schema_tokens(0, false, true),
    );
    assert_eq!(reopened.rp.ctx_tokens, expected_a_edited);

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn background_run_persists_context_and_preserves_live_timings_on_switch() {
    let _g = TEST_SETTINGS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let base = std::env::temp_dir().join(format!("folk-ctx-bg-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    let sd_a = base.join("sess-a");
    let sd_b = base.join("sess-b");
    let wd = base.join("repo");
    fs::create_dir_all(&sd_a).unwrap();
    fs::create_dir_all(&sd_b).unwrap();
    fs::create_dir_all(&wd).unwrap();

    let tx_body = [
        Value::obj(vec![
            ("role".into(), Value::str("system")),
            ("content".into(), Value::str("System")),
        ]),
        Value::obj(vec![
            ("role".into(), Value::str("user")),
            ("content".into(), Value::str("Run background task")),
        ]),
    ]
    .iter()
    .map(Value::to_json)
    .collect::<Vec<_>>()
    .join("\n");
    fs::write(sd_a.join("transcript.json"), &tx_body).unwrap();
    fs::write(sd_b.join("transcript.json"), &tx_body).unwrap();

    let mut cfg = Config::default();
    cfg.base_url = "http://127.0.0.1:1/v1".to_string();
    cfg.workdir = wd.clone();
    let mut app = FolkApp::new(cfg);
    app.server.ctx_window = 131_072;
    app.open_session(&sd_a);

    let (tx, rx) = std::sync::mpsc::channel();
    let (stx, _srx) = std::sync::mpsc::channel();
    app.runs.insert(
        sd_a.clone(),
        ActiveRun {
            rx,
            steer_tx: stx,
            cancel: Arc::new(AtomicBool::new(false)),
            started: Instant::now(),
            partial: String::new(),
            reasoning: String::new(),
            live_tool_cmd: None,
            live_tool_out: String::new(),
            live_status: None,
            live_subagents: Vec::new(),
            active_delegate_header: None,
            turn_count: 1,
            tok_chars: 0,
            first_tok_at: None,
            last_tok_s: None,
            ctx_tokens: 0,
            ctx_measured: false,
            ctx_breakdown: agent::ContextBreakdown::default(),
            last_timings: agent::TurnTimings::default(),
            lines_cache: app.lines.clone(),
            queued: Vec::new(),
            last_prompt: "Run background task".into(),
            pending_question: None,
            pending_oracle: None,
            pending_bash: None,
        },
    );

    tx.send(GuiEvent::Agent(agent::AgentEvent::Turn {
        n: 1,
        context_tokens: 33_400,
        prompt_tokens: 33_000,
        completion_tokens: 120,
        elapsed_secs: 2,
        timings: agent::TurnTimings {
            cache_n: 30_000,
            prompt_n: 3_000,
            predicted_n: 120,
            prompt_per_second: 350.0,
            predicted_per_second: 71.5,
        },
    }))
    .unwrap();
    app.drain_events();

    // Switch away to sd_b, then back to sd_a while sd_a is STILL running: live timings & tokens survive.
    app.open_session(&sd_b);
    let b_tokens = app.rp.ctx_tokens;
    app.open_session(&sd_a);
    assert_eq!(app.rp.ctx_tokens, 33_400);
    assert!(app.rp.ctx_measured);
    assert!((app.last_timings.predicted_per_second - 71.5).abs() < 0.01);

    // Switch back to sd_b while sd_a finishes in the background.
    app.open_session(&sd_b);
    tx.send(GuiEvent::Agent(agent::AgentEvent::Turn {
        n: 2,
        context_tokens: 39_100,
        prompt_tokens: 72_000,
        completion_tokens: 240,
        elapsed_secs: 4,
        timings: agent::TurnTimings {
            cache_n: 36_000,
            prompt_n: 3_100,
            predicted_n: 120,
            prompt_per_second: 380.0,
            predicted_per_second: 69.0,
        },
    }))
    .unwrap();
    tx.send(GuiEvent::Done).unwrap();
    app.drain_events();

    // Active thread sd_b must remain untouched.
    assert_eq!(app.rp.ctx_tokens, b_tokens);
    assert!(!app.rp.ctx_measured);

    // Clicking back to finished sd_a must show the final persisted 39,100 measured context & timings.
    app.open_session(&sd_a);
    assert_eq!(app.rp.ctx_tokens, 39_100);
    assert!(app.rp.ctx_measured);
    assert_eq!(app.last_timings.cache_n, 36_000);
    assert!((app.last_timings.predicted_per_second - 69.0).abs() < 0.01);

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn subagent_queue_progress_and_cached_server_slots_persist() {
    let _g = TEST_SETTINGS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut list = Vec::new();
    apply_subagent_progress(&mut list, "scout #1", "started [slot 1]: scan parser");
    apply_subagent_progress(&mut list, "worker", "queued [worktree]: refactor io");
    assert_eq!(list.len(), 2);
    assert_eq!(list[0].status, SubagentState::Running);
    assert_eq!(list[0].slot_id, Some(1));
    assert_eq!(list[1].status, SubagentState::Queued);
    assert!(list[1].worktree);

    // Queued worker transitions in place to Running when a slot opens up.
    apply_subagent_progress(&mut list, "worker", "started [slot 2] [worktree]: refactor io");
    assert_eq!(list.len(), 2);
    assert_eq!(list[1].status, SubagentState::Running);
    assert_eq!(list[1].slot_id, Some(2));
    apply_subagent_progress(&mut list, "worker", "bash: cargo test");
    assert_eq!(list[1].steps, 1);
    apply_subagent_progress(&mut list, "worker", "done");
    assert_eq!(list[1].status, SubagentState::Done);

    // Probed slots persist across FolkApp restarts for the same endpoint + model.
    let mut cfg = Config::default();
    cfg.base_url = "http://127.0.0.1:8098/v1".to_string();
    cfg.model = "Qwen4-35B-SlotTest".to_string();
    cfg.workdir = std::env::temp_dir().join("folk-gui-test-workdir");
    let mut app = FolkApp::new(cfg.clone());
    app.apply_probe(ProbeDone {
        base: cfg.base_url.clone(),
        map_model: false,
        previous: cfg.model.clone(),
        label: String::new(),
        health: None,
        result: Ok((
            vec![agent::ModelInfo {
                id: cfg.model.clone(),
                context_length: 262_144,
                slots: 4,
                loaded: true,
                asleep: false,
                reasoning_efforts: Vec::new(),
                default_effort: None,
            }],
            262_144,
        )),
    });
    assert_eq!(app.server.slots, 4);

    let reopened = FolkApp::new(cfg);
    assert_eq!(reopened.server.slots, 4);
    assert_eq!(reopened.server.ctx_window, 262_144);
}

