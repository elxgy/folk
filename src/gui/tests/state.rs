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
fn transcript_mouse_wheel_animates_without_panicking() {
    use crate::gui::theme::FolkAssets;
    use gpui::{point, px, ScrollDelta, ScrollEvent, TestApp};

    let _g = TEST_SETTINGS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let text_system = Arc::new(gpui_renderer_wgpu::CosmicTextSystem::new("Noto Sans"));
    let mut cx = TestApp::with_text_system_and_assets(text_system, Arc::new(FolkAssets));
    cx.update(register_folk_keybindings);
    let mut window = cx.open_window(|_, cx| {
        let cfg = Config {
            base_url: "http://127.0.0.1:1/v1".into(),
            ..Config::default()
        };
        let mut app = FolkApp::new(cfg);
        app.demo.mode = true;
        app.lines = (0..160)
            .map(|index| format!("You: Message {index}"))
            .collect();
        app.scroll_to_bottom_now = false;
        FolkRoot::from_app(app, cx)
    });
    window.draw();
    let max_y = window.update(|root, _, cx| {
        cx.notify();
        root.scroll_transcript.max_offset().y
    });
    window.draw();
    let (position, before) = window.update(|root, _, _| {
        assert!(root.transcript_spacers > 64);
        assert_eq!(root.scroll_transcript.max_offset().y, max_y);
        let scroll = &root.scroll_transcript;
        assert!(scroll.max_offset().y > px(200.0));
        let bounds = scroll.bounds();
        (bounds.center(), scroll.offset().y)
    });
    window.simulate_event(ScrollEvent {
        position,
        delta: ScrollDelta::Lines(point(0.0, -3.0)),
        ..Default::default()
    });
    window.draw();
    let first_step = window.update(|root, window, cx| {
        let offset = root.scroll_transcript.offset().y;
        assert!(offset < before);
        assert!(window.simulate_next_frame(cx) > 0);
        offset
    });
    window.draw();
    window.update(|root, _, _| assert!(root.scroll_transcript.offset().y < first_step));
}

#[test]
fn expanding_terminal_output_keeps_transcript_scroll_separate() {
    use crate::gui::theme::FolkAssets;
    use gpui::{point, px, MouseButton, ScrollDelta, ScrollEvent, TestApp};

    let _g = TEST_SETTINGS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let text_system = Arc::new(gpui_renderer_wgpu::CosmicTextSystem::new("Noto Sans"));
    let mut cx = TestApp::with_text_system_and_assets(text_system, Arc::new(FolkAssets));
    cx.update(register_folk_keybindings);
    let mut window = cx.open_window(|_, cx| {
        let mut app = FolkApp::new(Config {
            base_url: "http://127.0.0.1:1/v1".into(),
            ..Config::default()
        });
        app.demo.mode = true;
        app.side.open = false;
        app.rp.open = false;
        app.follow = true;
        app.scroll_to_bottom_now = false;
        app.lines = vec![
            "You: Run the tests".into(),
            "$ cargo test".into(),
            format!("> {}", "Terminal output line\n".repeat(85)),
        ];
        app.lines.extend((0..45).map(|i| format!("You: Follow-up {i}")));
        FolkRoot::from_app(app, cx)
    });
    window.draw();
    let group = window.update(|root, _, _| root.scroll_transcript.bounds_for_item(1).unwrap());
    window.simulate_click(point(group.center().x, group.top() + px(14.0)), MouseButton::Left);
    window.draw();
    window.update(|root, _, _| {
        assert!(root.app.expanded_tools.contains(&1));
        assert!(!root.app.follow);
    });

    window.simulate_click(point(group.center().x, group.top() + px(45.0)), MouseButton::Left);
    window.draw();
    let (position, before) = window.update(|root, _, _| {
        let regions = root.inline_scroll_regions.borrow();
        assert_eq!(regions.len(), 1);
        assert!(regions[0].size.height <= px(240.0));
        (regions[0].center(), root.scroll_transcript.offset().y)
    });
    window.simulate_event(ScrollEvent {
        position,
        delta: ScrollDelta::Lines(point(0.0, -3.0)),
        ..Default::default()
    });
    window.draw();
    window.update(|root, _, _| {
        assert!(root.smooth_scrolls.is_empty());
        assert_eq!(root.scroll_transcript.offset().y, before);
    });
}

#[test]
fn shift_enter_resizes_composer_in_one_frame_without_sending() {
    use crate::gui::theme::FolkAssets;
    use gpui::{Focusable, TestApp};

    let _g = TEST_SETTINGS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let text_system = Arc::new(gpui_renderer_wgpu::CosmicTextSystem::new("Noto Sans"));
    let mut cx = TestApp::with_text_system_and_assets(text_system, Arc::new(FolkAssets));
    cx.update(register_folk_keybindings);
    let mut window = cx.open_window(|_, cx| {
        let mut app = FolkApp::new(Config {
            base_url: "http://127.0.0.1:1/v1".into(),
            ..Config::default()
        });
        app.demo.mode = true;
        app.lines = vec!["You: Earlier message".into()];
        app.composer.input = "First line".into();
        app.composer.cursor_end = true;
        FolkRoot::from_app(app, cx)
    });
    window.draw();
    let before = window.update(|root, window, cx| {
        window.focus(&root.composer_input.read(cx).focus_handle(cx), cx);
        root.scroll_transcript.bounds().size.height
    });
    window.draw();
    window.simulate_keystroke("shift-enter");
    window.draw();
    let after = window.update(|root, _, _| {
        assert_eq!(root.app.composer.input, "First line\n");
        assert!(root.app.runs.is_empty());
        let height = root.scroll_transcript.bounds().size.height;
        assert!(height < before);
        height
    });
    window.draw();
    window.update(|root, _, _| assert_eq!(root.scroll_transcript.bounds().size.height, after));
}

#[test]
fn palette_shortcut_keeps_an_open_dialog_in_focus() {
    use crate::gui::theme::FolkAssets;
    use gpui::{Focusable, TestApp};

    let _g = TEST_SETTINGS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let text_system = Arc::new(gpui_renderer_wgpu::CosmicTextSystem::new("Noto Sans"));
    let mut cx = TestApp::with_text_system_and_assets(text_system, Arc::new(FolkAssets));
    cx.update(register_folk_keybindings);
    let mut window = cx.open_window(|_, cx| {
        let mut app = FolkApp::new(Config {
            base_url: "http://127.0.0.1:1/v1".into(),
            ..Config::default()
        });
        app.demo.mode = true;
        app.open_add_project(AddProjectOrigin::Sidebar);
        FolkRoot::from_app(app, cx)
    });
    window.draw();
    window.simulate_keystroke("ctrl-k");
    window.draw();
    window.update(|root, window, cx| {
        assert!(root.app.add_project.open);
        assert!(!root.app.palette.open);
        assert!(root.add_project_input.read(cx).focus_handle(cx).is_focused(window));
    });
}

#[test]
fn zoomed_short_scroll_area_keeps_thumb_inside_track() {
    use crate::gui::{theme, ui_kit::scroll_metrics};
    use gpui::{div, prelude::*, px, Render, ScrollHandle, TestApp};

    struct ShortScroller(ScrollHandle);

    impl Render for ShortScroller {
        fn render(&mut self, _: &mut gpui::Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
            div()
                .h(px(36.0))
                .w(px(100.0))
                .flex()
                .flex_col()
                .id("short-scroller")
                .overflow_y_scroll()
                .track_scroll(&self.0)
                .child(div().flex_shrink_0().h(px(200.0)))
        }
    }

    let mut cx = TestApp::new();
    let mut window = cx.open_window(|_, _| ShortScroller(ScrollHandle::new()));
    window.draw();
    window.update(|view, _, _| {
        let original = theme::ui_scale();
        theme::set_ui_scale(1.5);
        let metrics = scroll_metrics(&view.0).unwrap();
        theme::set_ui_scale(original);
        assert!(metrics.max_y > 100.0);
        assert_eq!(metrics.thumb_h, 24.0);
        assert_eq!(metrics.travel, 0.0);
    });
}

#[test]
fn file_viewer_clears_find_highlights_and_resets_scroll_for_the_next_file() {
    use crate::gui::theme::FolkAssets;
    use gpui::{px, ScrollStrategy, TestApp};

    let _g = TEST_SETTINGS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = std::env::temp_dir().join(format!("folk-file-view-scroll-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let first = dir.join("first.txt");
    let next = dir.join("next.txt");
    let content = "a searchable document\n".repeat(100);
    fs::write(&first, &content).unwrap();
    fs::write(&next, &content).unwrap();
    let text_system = Arc::new(gpui_renderer_wgpu::CosmicTextSystem::new("Noto Sans"));
    let mut cx = TestApp::with_text_system_and_assets(text_system, Arc::new(FolkAssets));
    cx.update(register_folk_keybindings);
    let mut window = cx.open_window(|_, cx| {
        let cfg = Config {
            base_url: "http://127.0.0.1:1/v1".into(),
            workdir: dir.clone(),
            ..Config::default()
        };
        let mut app = FolkApp::new(cfg);
        app.demo.mode = true;
        app.open_file_view(&first, "first.txt");
        let file = app.open_file.as_mut().unwrap();
        file.search_open = true;
        file.search_query = "searchable".into();
        FolkRoot::from_app(app, cx)
    });
    window.draw();
    window.update(|root, _, _| {
        assert!(root.app.open_file.as_ref().unwrap().search_cache.is_some());
        assert!(root.app.handle_escape());
        root.scroll_file.scroll_to_item(65, ScrollStrategy::Top);
    });
    window.draw();
    window.update(|root, _, _| {
        assert!(root.app.open_file.as_ref().unwrap().search_cache.is_none());
        assert!(root.scroll_file.0.borrow().base_handle.offset().y < px(-100.0));
        root.app.open_file_view(&next, "next.txt");
    });
    window.draw();
    window.update(|root, _, _| {
        assert_eq!(root.scroll_file.0.borrow().base_handle.offset().y, px(0.0));
    });
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn closing_a_window_flushes_a_draft_before_the_debounce() {
    use crate::gui::persistence::read_session_draft;
    use crate::gui::theme::FolkAssets;
    use gpui::TestApp;

    let _g = TEST_SETTINGS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let session = std::env::temp_dir().join(format!("folk-close-draft-{}", std::process::id()));
    fs::create_dir(&session).unwrap();
    let text_system = Arc::new(gpui_renderer_wgpu::CosmicTextSystem::new("Noto Sans"));
    let mut cx = TestApp::with_text_system_and_assets(text_system, Arc::new(FolkAssets));
    let mut window = cx.open_window(|_, cx| {
        let cfg = Config {
            base_url: "http://127.0.0.1:1/v1".into(),
            session_dir: Some(session.clone()),
            workdir: session.clone(),
            ..Config::default()
        };
        FolkRoot::from_app(FolkApp::new(cfg), cx)
    });
    window.update(|root, window, _| {
        root.app.composer.input = "unsent note from this thread".into();
        root.app.sync_active_draft_text();
        assert!(read_session_draft(&session).is_empty());
        window.remove_window();
    });
    assert_eq!(read_session_draft(&session), "unsent note from this thread");
    fs::remove_dir_all(session).unwrap();
}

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
        slot_status: None,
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
        slot_status: None,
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
    assert_eq!(app.sidebar_width(938.0), 0.0);
    assert!(app.rp_layout(938.0).0);
    assert!(app.rp_layout(800.0).0);
    assert_eq!(app.sidebar_width(1400.0), 320.0);
    app.toggle_project_sidebar(938.0);
    assert_eq!(app.sidebar_width(938.0), 320.0);
    assert!(!app.rp_layout(938.0).0);
    app.toggle_workspace_panel(938.0);
    assert_eq!(app.sidebar_width(938.0), 0.0);
    assert!(!app.rp_layout(600.0).0);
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
        terminal_height: 260.0,
        oracle_mode: "off".into(),
        oracle_model: String::new(),
        oracle_agent: String::new(),
        oracle_max_calls: 3,
        loop_mode: "auto".into(),
        loop_max_passes: 5,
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
        floating_widgets: HashMap::new(),
    };
    let env_map = |k: &str| match k {
        "FOLK_BASE_URL" => Some("http://folk-env:8084/v1".to_string()),
        "FOLK_API_KEY" => Some("sk-env".to_string()),
        "FOLK_MAX_TURNS" => Some("75".to_string()),
        "FOLK_COMPACT" => Some("off".to_string()),
        _ => None,
    };
    assert_eq!(resolve_gui_config(&[], &s, Path::new("."), |_| None).max_turns, 40);
    assert_eq!(resolve_gui_config(&[], &s, Path::new("."), env_map).max_turns, 75);
    let args = vec![
        "--max-turns".to_string(),
        "100".to_string(),
        "--model".to_string(),
        "cli-model".to_string(),
        "--max-tokens".to_string(),
        "4096".to_string(),
    ];
    let cfg = resolve_gui_config(&args, &s, Path::new("."), env_map);
    assert_eq!(cfg.base_url, "http://folk-env:8084/v1");
    assert_eq!(cfg.model, "cli-model");
    assert_eq!(cfg.api_key, "sk-env");
    assert_eq!(cfg.max_turns, 100);
    assert!(!cfg.compact);
    assert_eq!(cfg.max_tokens, 4096);
    assert_eq!(cfg.loop_cfg.max_passes, 4);
    let cfg = resolve_gui_config(&[], &s, Path::new("."), |name| {
        (name == "FOLK_LOOP_PASSES").then(|| "99".into())
    });
    assert_eq!(cfg.loop_cfg.max_passes, 4);
}

#[test]
fn active_run_queues_followups_and_allows_switching() {
    let _g = TEST_SETTINGS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut cfg = Config::default();
    cfg.base_url = "http://127.0.0.1:1/v1".to_string();
    cfg.workdir = std::env::temp_dir().join("folk-gui-test-workdir");
    let mut app = FolkApp::new(cfg);
    let sd = std::env::temp_dir().join("folk-fake-run-session");
    let (tx, rx) = std::sync::mpsc::channel();
    let (stx, _srx) = std::sync::mpsc::channel();
    app.runs.insert(
        sd.clone(),
        ActiveRun {
            rx,
            steer_tx: stx,
            pending_steers: Vec::new(),
            is_goal: false,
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
            last_prompt_tokens: None,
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
    app.demo.mode = true;
    let run = app.runs.get_mut(&sd).unwrap();
    run.pending_steers.push("late instruction".into());
    run.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
    tx.send(GuiEvent::Done).unwrap();
    assert!(app.drain_events());
    assert!(!app.runs.contains_key(&sd));
    assert_eq!(app.composer.stashed_prompts[0], "late instruction");
    assert!(app.composer.stashed_prompts[1].contains("shot.png"));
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
fn prose_type_ramp_is_crisp_desktop_scale() {
    assert!(theme::T_PROSE >= 14.0 && theme::T_PROSE <= 16.0);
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
        slot_status: None,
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
            pending_steers: Vec::new(),
            is_goal: false,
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
            last_prompt_tokens: None,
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
        context_measured: true,
        last_prompt_tokens: Some(47_500),
        breakdown: FolkApp::read_session_wire_breakdown(&sd_a, false),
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
    assert_eq!(app.rp.last_prompt_tokens, Some(47_500));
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
            pending_steers: Vec::new(),
            is_goal: false,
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
            last_prompt_tokens: None,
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
        context_measured: true,
        last_prompt_tokens: None,
        breakdown: FolkApp::read_session_wire_breakdown(&sd_a, false),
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
        context_measured: true,
        last_prompt_tokens: None,
        breakdown: FolkApp::read_session_wire_breakdown(&sd_a, false),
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
        slot_status: None,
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

#[test]
fn ui_scale_helper_clamps_and_scales_pixels_cleanly() {
    theme::set_ui_scale(1.25);
    assert!((theme::ui_scale() - 1.25).abs() < 0.001);
    let scaled: f32 = theme::spx(16.0).into();
    assert!((scaled - 20.0).abs() < 0.01);
    theme::set_ui_scale(3.0);
    assert!((theme::ui_scale() - 1.5).abs() < 0.001);
    theme::set_ui_scale(0.2);
    assert!((theme::ui_scale() - 0.85).abs() < 0.001);
    theme::set_ui_scale(1.0);
    assert!((theme::ui_scale() - 1.0).abs() < 0.001);
}

#[test]
fn transcript_wire_prefixes_and_rename_meta_title_work() {
    assert_eq!(
        render::messages::strip_final_prefix("--- final ---\nHello **world**"),
        Some("Hello **world**")
    );
    assert_eq!(
        render::messages::strip_final_prefix("Final: Legacy reply"),
        Some("Legacy reply")
    );
    assert_eq!(render::messages::strip_final_prefix("You: Hi"), None);

    let dir = std::env::temp_dir().join(format!("folk-rename-meta-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    persistence::write_session_meta_title(&dir, Path::new("/tmp"), "Initial title");
    assert_eq!(persistence::session_title(&dir).as_deref(), Some("Initial title"));
    persistence::write_session_meta_title(&dir, Path::new("/tmp"), "Renamed cleanly");
    assert_eq!(persistence::session_title(&dir).as_deref(), Some("Renamed cleanly"));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn timeline_minimap_derives_turns_and_fisheye_math() {
    let lines = vec![
        "You: [IMG shot.png]\nCheck the **layout**".to_string(),
        "$ cargo check".to_string(),
        "--- final ---\n### Fixed\n- Updated [composer](src/gui/chat/composer.rs) cleanly".to_string(),
        "You: Add scrollbars".to_string(),
        "Final: Added floating `6px` pill scrollbars.".to_string(),
    ];
    let turns = chat::derive_minimap_turns(&lines);
    assert_eq!(turns.len(), 2);
    assert_eq!(turns[0].line_idx, 0);
    assert_eq!(turns[0].user_text, "Check the **layout**");
    assert_eq!(
        turns[0].assistant_text.as_deref(),
        Some("Fixed Updated composer cleanly")
    );
    assert_eq!(turns[1].line_idx, 3);
    assert_eq!(turns[1].user_text, "Add scrollbars");
    assert_eq!(
        turns[1].assistant_text.as_deref(),
        Some("Added floating 6px pill scrollbars.")
    );
    assert_eq!(chat::minimap_fisheye_width(Some(0)), 24.0);
    assert_eq!(chat::minimap_fisheye_width(Some(1)), 16.0);
    assert_eq!(chat::minimap_fisheye_width(Some(2)), 10.0);
    assert_eq!(chat::minimap_fisheye_width(Some(3)), 8.0);
    assert_eq!(chat::minimap_fisheye_width(None), 8.0);
    assert_eq!(chat::minimap_mark_count(10, 200.0), 10);
    assert_eq!(chat::minimap_mark_index(0, 100, 21), 0);
    assert_eq!(chat::minimap_mark_index(99, 100, 21), 20);
    assert_eq!(chat::minimap_turn_for_mark(0, 100, 21), 0);
    assert_eq!(chat::minimap_turn_for_mark(20, 100, 21), 99);
}

#[test]
fn oracle_picker_groups_filters_and_selects_active_model() {
    use crate::gui::settings::{
        build_oracle_picker_entries, oracle_picker_index_for, oracle_variant_label, OraclePickEntry,
    };

    assert_eq!(oracle_variant_label("xhigh"), "Max");
    assert_eq!(oracle_variant_label("high"), "High");
    assert_eq!(oracle_variant_label("extra_low"), "Extra Low");

    let cat = agent::OpenCodeCatalog {
        version: "1.3.4".into(),
        default_model: Some("anthropic/claude-sonnet-4-6".into()),
        models: vec![
            agent::OpenCodeModelInfo {
                slug: "opencode-go/deepseek-v4.1-flash".into(),
                name: "DeepSeek V4.1 Flash".into(),
                provider: "OpenCode Go".into(),
                variants: vec!["low".into(), "high".into()],
                is_default: false,
                deprecated: false,
            },
            agent::OpenCodeModelInfo {
                slug: "anthropic/claude-legacy".into(),
                name: "Claude Legacy".into(),
                provider: "Anthropic".into(),
                variants: vec![],
                is_default: false,
                deprecated: true,
            },
            agent::OpenCodeModelInfo {
                slug: "anthropic/claude-sonnet-4-6".into(),
                name: "Claude Sonnet 4.6".into(),
                provider: "Anthropic".into(),
                variants: vec!["low".into(), "high".into()],
                is_default: true,
                deprecated: false,
            },
        ],
        agents: vec![],
    };

    let (flat, groups, default_idx, custom_idx) = build_oracle_picker_entries(Some(&cat), "");
    assert_eq!(default_idx, Some(0));
    assert_eq!(custom_idx, None);
    assert_eq!(groups.len(), 2);
    assert_eq!(groups[0].0, "Anthropic");
    assert_eq!(groups[0].1[0].1.name, "Claude Sonnet 4.6");
    assert_eq!(groups[0].1[1].1.name, "Claude Legacy"); // deprecated sorted after active
    assert_eq!(groups[1].0, "OpenCode Go");

    // Active model with `#variant` suffix resolves directly to its base row index.
    assert_eq!(oracle_picker_index_for(&flat, ""), 0);
    let ds_idx = oracle_picker_index_for(&flat, "opencode-go/deepseek-v4.1-flash#high");
    assert!(matches!(
        &flat[ds_idx],
        OraclePickEntry::Model(m) if m.slug == "opencode-go/deepseek-v4.1-flash"
    ));

    // Multi-term filter matches provider + model name; custom `provider/model` offers custom entry.
    let (filtered_flat, filtered_groups, filtered_def, _) =
        build_oracle_picker_entries(Some(&cat), "go flash");
    assert_eq!(filtered_def, None);
    assert_eq!(filtered_groups.len(), 1);
    assert_eq!(filtered_flat.len(), 1);

    let (custom_flat, _, _, custom_idx) =
        build_oracle_picker_entries(Some(&cat), "custom-provider/my-model");
    let cidx = custom_idx.expect("custom slug entry expected");
    assert!(matches!(
        &custom_flat[cidx],
        OraclePickEntry::Custom(s) if s == "custom-provider/my-model"
    ));
}

#[test]
fn markdown_links_file_tree_thread_find_and_local_prune_work() {
    use crate::gui::chat::transcript::thread_find_matches;
    use crate::gui::render::markdown::{parse_link_target, MarkdownLinkTarget};
    use crate::gui::right_panel::files::flatten_file_tree;

    let wd = Path::new("/repo");
    assert_eq!(
        parse_link_target("https://example.com/docs", wd),
        Some(MarkdownLinkTarget::Web("https://example.com/docs".into()))
    );
    assert_eq!(
        parse_link_target("src/gui/root.rs:42", wd),
        Some(MarkdownLinkTarget::File {
            full: std::path::PathBuf::from("/repo/src/gui/root.rs"),
            rel: "src/gui/root.rs".into(),
            line: Some(42),
        })
    );
    assert_eq!(
        parse_link_target("file:///repo/src/main.rs#L12-L20", wd),
        Some(MarkdownLinkTarget::File {
            full: std::path::PathBuf::from("/repo/src/main.rs"),
            rel: "src/main.rs".into(),
            line: Some(12),
        })
    );

    // Collapsible Files tree
    let index = vec![
        "README.md".into(),
        "src/main.rs".into(),
        "src/gui/root.rs".into(),
        "Cargo.toml".into(),
    ];
    let mut expanded = HashSet::new();
    let collapsed_rows = flatten_file_tree(&index, &expanded);
    assert_eq!(collapsed_rows.len(), 3); // src/ (collapsed), Cargo.toml, README.md
    assert!(collapsed_rows[0].is_dir && collapsed_rows[0].name == "src");
    assert!(!collapsed_rows[1].is_dir && collapsed_rows[1].name == "Cargo.toml");
    assert!(!collapsed_rows[2].is_dir && collapsed_rows[2].name == "README.md");

    expanded.insert("src".into());
    let open_src = flatten_file_tree(&index, &expanded);
    assert_eq!(open_src.len(), 5); // src/, src/gui/, src/main.rs, Cargo.toml, README.md
    assert!(open_src[1].is_dir && open_src[1].rel == "src/gui" && open_src[1].depth == 1);
    assert!(!open_src[2].is_dir && open_src[2].rel == "src/main.rs" && open_src[2].depth == 1);

    // Find in Thread matches
    let lines = vec![
        "You: Check GPUI layout".into(),
        "--- final ---\nUpdated gpui scrollbar".into(),
        "You: Thanks".into(),
    ];
    assert_eq!(thread_find_matches(&lines, "gpui"), vec![0, 1]);
    assert!(thread_find_matches(&lines, "   ").is_empty());

    // Local zero-token tool output pruning
    let _g = TEST_SETTINGS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let base = std::env::temp_dir().join(format!("folk-local-prune-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    let sd = base.join("sess");
    let repo = base.join("repo");
    fs::create_dir_all(&sd).unwrap();
    fs::create_dir_all(&repo).unwrap();
    let bulky = format!("HEADER {}\n[full output saved to /tmp/spill.log]", "A".repeat(3000));
    let tx = [
        Value::obj(vec![
            ("role".into(), Value::str("user")),
            ("content".into(), Value::str("Run build")),
        ]),
        Value::obj(vec![
            ("role".into(), Value::str("tool")),
            ("content".into(), Value::str(bulky)),
        ]),
        Value::obj(vec![
            ("role".into(), Value::str("user")),
            ("content".into(), Value::str("Next turn")),
        ]),
        Value::obj(vec![
            ("role".into(), Value::str("assistant")),
            ("content".into(), Value::str("Done.")),
        ]),
    ]
    .iter()
    .map(Value::to_json)
    .collect::<Vec<_>>()
    .join("\n");
    fs::write(sd.join("transcript.json"), &tx).unwrap();

    let mut cfg = Config::default();
    cfg.base_url = "http://127.0.0.1:1/v1".into();
    cfg.workdir = repo;
    let mut app = FolkApp::new(cfg);
    app.open_session(&sd);
    let before_tokens = app.rp.ctx_tokens;
    app.prune_session_tool_outputs();
    let deadline = Instant::now() + Duration::from_secs(4);
    while app.active_is_running() {
        app.drain_events();
        assert!(Instant::now() < deadline, "local pruning timed out");
        std::thread::yield_now();
    }
    assert!(app.rp.ctx_tokens < before_tokens);
    let after_raw = fs::read_to_string(sd.join("transcript.json")).unwrap();
    assert!(after_raw.contains("[Pruned earlier tool output]"));
    assert_eq!(app.lines, crate::gui::persistence::session_lines(&sd));
    assert!(!app.lines.iter().any(|line| line.starts_with("[compacted:")));
    assert!(after_raw.contains("(full output saved to /tmp/spill.log)"));
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn multi_block_text_selection_drags_across_blocks_and_copies() {
    use crate::gui::theme::FolkAssets;
    use gpui::{point, px, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, TestApp};

    let _g = TEST_SETTINGS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let text_system = Arc::new(gpui_renderer_wgpu::CosmicTextSystem::new("Noto Sans"));
    let mut cx = TestApp::with_text_system_and_assets(text_system, Arc::new(FolkAssets));
    cx.update(register_folk_keybindings);
    let mut window = cx.open_window(|_, cx| {
        let mut app = FolkApp::new(Config {
            base_url: "http://127.0.0.1:1/v1".into(),
            ..Config::default()
        });
        app.demo.mode = true;
        app.side.open = false;
        app.rp.open = false;
        app.lines = vec![
            "You: Explain how selection works.".into(),
            "--- final ---\nFirst paragraph alpha beta gamma.\n\nSecond paragraph delta epsilon zeta.".into(),
        ];
        FolkRoot::from_app(app, cx)
    });
    window.draw();
    let (p1_pos, p2_mid, p2_below) = window.update(|root, _, _| {
        let sel = root.text_selection.borrow();
        let b1 = sel
            .blocks
            .iter()
            .find(|b| b.raw_text.contains("First paragraph"))
            .expect("first paragraph block");
        let b2 = sel
            .blocks
            .iter()
            .find(|b| b.raw_text.contains("Second paragraph"))
            .expect("second paragraph block");
        (
            point(b1.bounds.left() + px(8.0), b1.bounds.center().y),
            point(b2.bounds.center().x, b2.bounds.center().y),
            point(b2.bounds.right() + px(20.0), b2.bounds.bottom() + px(18.0)),
        )
    });

    // Press in paragraph 1, drag into paragraph 2, then past paragraph 2's bottom edge
    window.simulate_event(MouseDownEvent {
        button: MouseButton::Left,
        position: p1_pos,
        modifiers: Modifiers::none(),
        click_count: 1,
        first_mouse: false,
    });
    window.draw();
    window.simulate_event(MouseMoveEvent {
        position: p2_mid,
        pressed_button: Some(MouseButton::Left),
        modifiers: Modifiers::none(),
    });
    window.draw();
    window.update(|root, _, _| {
        let txt = root.text_selection.borrow().selected_text.clone();
        assert!(txt.contains("paragraph alpha"), "expected para 1 in `{txt}`");
        assert!(txt.contains('\n'), "expected newline join across blocks in `{txt}`");
        assert!(txt.contains("Second"), "expected para 2 in `{txt}`");
    });

    // Dragging below the bottom of paragraph 2 must select to end of paragraph 2 (never snap to 0)
    window.simulate_event(MouseMoveEvent {
        position: p2_below,
        pressed_button: Some(MouseButton::Left),
        modifiers: Modifiers::none(),
    });
    window.draw();
    window.simulate_event(MouseUpEvent {
        button: MouseButton::Left,
        position: p2_below,
        modifiers: Modifiers::none(),
        click_count: 1,
    });
    window.draw();
    window.update(|root, _, _| {
        let st = root.text_selection.borrow();
        assert!(!st.dragging);
        assert!(
            st.selected_text.ends_with("zeta."),
            "dragging past bottom should reach end of block, got `{}`",
            st.selected_text
        );
    });

    // Ctrl+C copies the cross-block selected text to clipboard
    window.simulate_keystroke("ctrl-c");
    window.draw();
    let clip = cx
        .read_from_clipboard()
        .and_then(|item| item.text())
        .unwrap_or_default();
    assert!(clip.contains("paragraph alpha") && clip.ends_with("zeta."));
}

#[test]
fn loop_popover_stays_open_when_switching_modes() {
    use crate::gui::theme::FolkAssets;
    use folk::agent::LoopMode;
    use gpui::{point, px, MouseButton, TestApp};

    let _g = TEST_SETTINGS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let text_system = Arc::new(gpui_renderer_wgpu::CosmicTextSystem::new("Noto Sans"));
    let mut cx = TestApp::with_text_system_and_assets(text_system, Arc::new(FolkAssets));
    cx.update(register_folk_keybindings);
    let mut window = cx.open_window(|_, cx| {
        let mut app = FolkApp::new(Config {
            base_url: "http://127.0.0.1:1/v1".into(),
            ..Config::default()
        });
        app.demo.mode = true;
        app.cfg.loop_cfg.mode = LoopMode::Off;
        app.composer.loop_menu_open = true;
        FolkRoot::from_app(app, cx)
    });
    window.draw();
    window.draw();
    // Click "Critique" segment inside the anchored loop popover (3rd of 4 segments above the loop button)
    let click_pt = window.update(|root, _, _| {
        let btn = root.loop_btn_bounds.get().expect("loop trigger bounds");
        // Popover card (324px wide) sits above loop trigger with 6px offset; segment bar sits ~38px below card top
        point(btn.left() + px(195.0), btn.top() - px(80.0))
    });
    window.simulate_click(click_pt, MouseButton::Left);
    window.draw();
    window.update(|root, _, _| {
        assert!(
            root.app.composer.loop_menu_open,
            "loop popover must remain open while inspecting modes"
        );
    });
}

#[test]
fn live_slot_usage_and_compaction_context_reflect_reality() {
    let _g = TEST_SETTINGS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let base = std::env::temp_dir().join(format!("folk-live-slots-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    let sd1 = base.join("s1");
    let sd2 = base.join("s2");
    fs::create_dir_all(&sd1).unwrap();
    fs::create_dir_all(&sd2).unwrap();

    let mut cfg = Config::default();
    cfg.base_url = "http://127.0.0.1:8082/v1".into();
    cfg.model = "Qwen4-35B-A3B".into();
    cfg.workdir = base.clone();
    let mut app = FolkApp::new(cfg.clone());
    app.demo.mode = true;

    // 1. Online probe with live server slot telemetry (2 busy out of 4)
    app.apply_probe(ProbeDone {
        base: cfg.base_url.clone(),
        map_model: false,
        previous: cfg.model.clone(),
        label: String::new(),
        health: None,
        slot_status: Some(agent::SlotStatus {
            total: 4,
            busy: Some(2),
        }),
        result: Ok((
            vec![agent::ModelInfo {
                id: cfg.model.clone(),
                context_length: 262_144,
                slots: 4,
                loaded: true,
                asleep: false,
                reasoning_efforts: vec![],
                default_effort: None,
            }],
            262_144,
        )),
    });
    assert_eq!(app.live_slot_usage(), (2, 4));

    // 2. Local active run + 2 running subagents on second run => 3 busy (beats stale server 2)
    let (tx1, rx1) = std::sync::mpsc::channel();
    let (stx1, _srx1) = std::sync::mpsc::channel();
    app.cfg.session_dir = Some(sd1.clone());
    app.runs.insert(
        sd1.clone(),
        ActiveRun {
            rx: rx1,
            steer_tx: stx1,
            pending_steers: Vec::new(),
            is_goal: false,
            cancel: Arc::new(AtomicBool::new(false)),
            started: Instant::now(),
            partial: String::new(),
            reasoning: String::new(),
            live_tool_cmd: None,
            live_tool_out: String::new(),
            live_status: None,
            live_subagents: vec![],
            active_delegate_header: None,
            turn_count: 0,
            tok_chars: 0,
            first_tok_at: None,
            last_tok_s: None,
            ctx_tokens: 50_000,
            ctx_measured: true,
            last_prompt_tokens: None,
            ctx_breakdown: agent::ContextBreakdown::default(),
            last_timings: agent::TurnTimings::default(),
            lines_cache: vec![],
            queued: vec![],
            last_prompt: "test".into(),
            pending_question: None,
            pending_oracle: None,
            pending_bash: None,
        },
    );
    let (_tx2, rx2) = std::sync::mpsc::channel();
    let (stx2, _srx2) = std::sync::mpsc::channel();
    app.runs.insert(
        sd2.clone(),
        ActiveRun {
            rx: rx2,
            steer_tx: stx2,
            pending_steers: Vec::new(),
            is_goal: false,
            cancel: Arc::new(AtomicBool::new(false)),
            started: Instant::now(),
            partial: String::new(),
            reasoning: String::new(),
            live_tool_cmd: None,
            live_tool_out: String::new(),
            live_status: None,
            live_subagents: vec![
                LiveSubagent {
                    role: "a".into(),
                    task: "t1".into(),
                    worktree: false,
                    slot_id: Some(1),
                    status: SubagentState::Running,
                    detail: String::new(),
                    steps: 1,
                    started: Instant::now(),
                    finished_secs: None,
                },
                LiveSubagent {
                    role: "b".into(),
                    task: "t2".into(),
                    worktree: false,
                    slot_id: Some(2),
                    status: SubagentState::Running,
                    detail: String::new(),
                    steps: 1,
                    started: Instant::now(),
                    finished_secs: None,
                },
            ],
            active_delegate_header: None,
            turn_count: 0,
            tok_chars: 0,
            first_tok_at: None,
            last_tok_s: None,
            ctx_tokens: 0,
            ctx_measured: false,
            last_prompt_tokens: None,
            ctx_breakdown: agent::ContextBreakdown::default(),
            last_timings: agent::TurnTimings::default(),
            lines_cache: vec![],
            queued: vec![],
            last_prompt: "test2".into(),
            pending_question: None,
            pending_oracle: None,
            pending_bash: None,
        },
    );
    assert_eq!(app.live_slot_usage(), (3, 4));

    // 3. Compaction event immediately updates active context from compacted transcript.json
    let compact_tx = [
        Value::obj(vec![
            ("role".into(), Value::str("system")),
            ("content".into(), Value::str("sys")),
        ]),
        Value::obj(vec![
            ("role".into(), Value::str("user")),
            ("content".into(), Value::str("<context_summary>short summary</context_summary>")),
        ]),
    ]
    .iter()
    .map(Value::to_json)
    .collect::<Vec<_>>()
    .join("\n");
    fs::write(sd1.join("transcript.json"), &compact_tx).unwrap();
    app.rp.ctx_tokens = 50_000;
    app.rp.ctx_measured = true;
    app.rp.last_prompt_tokens = Some(49_000);
    app.lines = vec!["You: archived".into()];
    tx1.send(GuiEvent::Agent(agent::AgentEvent::Notice {
        detail: "Retry with fewer output tokens".into(),
    })).unwrap();
    assert!(app.drain_events());
    assert_eq!(app.rp.ctx_tokens, 50_000);
    assert_eq!(app.rp.last_prompt_tokens, Some(49_000));
    assert!(!app.lines.iter().any(|line| line.starts_with("[compacted:")));
    tx1.send(GuiEvent::from_agent(&agent::AgentEvent::Compaction {
        ok: true,
        detail: "compacted 20 -> 2 msgs".into(),
    }, &sd1.join("transcript.json"), false)).unwrap();
    assert!(app.drain_events());
    assert!(app.rp.ctx_tokens < 50_000 && app.rp.ctx_tokens > 0);
    assert!(!app.rp.ctx_measured);
    assert_eq!(app.rp.last_prompt_tokens, None);
    assert_eq!(app.lines, ["[compacted: prior context summarized]"]);
    assert_eq!(app.lines, app.runs[&sd1].lines_cache);

    app.cfg.context_window = 96_000;
    // 4. Switching to a remote endpoint clears stale local slots
    app.apply_probe(ProbeDone {
        base: "https://api.example.com/v1".into(),
        map_model: false,
        previous: cfg.model.clone(),
        label: String::new(),
        health: None,
        slot_status: None,
        result: Ok((
            vec![agent::ModelInfo {
                id: "remote-model".into(),
                context_length: 128_000,
                slots: 0,
                loaded: true,
                asleep: false,
                reasoning_efforts: vec![],
                default_effort: None,
            }],
            128_000,
        )),
    });
    assert_eq!(app.server.slots, 0);
    assert_eq!(app.server.slots_busy, None);

    assert_eq!(app.server.ctx_window, 96_000);

    // 5. Offline probe clears server.ok and slots_busy
    app.apply_probe(ProbeDone {
        base: cfg.base_url.clone(),
        map_model: false,
        previous: cfg.model.clone(),
        label: String::new(),
        health: None,
        slot_status: None,
        result: Err("connection refused".into()),
    });
    assert!(!app.server.ok);
    assert_eq!(app.server.slots_busy, None);

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn no_project_threads_persist_group_and_never_pollute_projects() {
    use crate::gui::persistence::{
        branch_session, is_scratch_workdir, load_saved_drafts, save_saved_drafts, session_cwd,
        session_is_no_project, write_session_meta_no_project, NO_PROJECT_KEY,
    };
    let _g = TEST_SETTINGS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let base = std::env::temp_dir().join(format!("folk-no-proj-test-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    let repo = base.join("alpha-repo");
    let np_session = base.join("np-sess");
    fs::create_dir_all(&repo).unwrap();
    fs::create_dir_all(&np_session).unwrap();

    let mut cfg = Config::default();
    cfg.base_url = "http://127.0.0.1:1/v1".into();
    cfg.workdir = repo.clone();
    let mut app = FolkApp::new(cfg);
    app.demo.mode = true;
    let repo_key = FolkApp::canonical_project_key(&repo);
    app.projects = vec![repo_key.clone()];
    app.default_project = repo_key.clone();

    // Open a standalone "No project" thread
    assert!(app.open_new_no_project_thread());
    assert!(app.no_project_active);
    assert!(is_scratch_workdir(&app.cfg.workdir));
    assert!(app.git.status.is_none());
    assert_eq!(app.projects, vec![repo_key.clone()]);
    assert!(
        !app.projects.iter().any(|p| is_scratch_workdir(Path::new(p))),
        "scratch dir must never appear in projects list"
    );

    // Window title must omit `· scratch`
    let title = app.desired_window_title().unwrap_or_default();
    assert!(!title.to_lowercase().contains("scratch"), "title leaked scratch: {title}");

    // Persist a no-project draft and verify serialization roundtrip
    app.composer.input = "Quick standalone question".into();
    app.sync_active_draft_text();
    let saved_pair = vec![(NO_PROJECT_KEY.to_string(), "Quick standalone question".to_string())];
    save_saved_drafts(&saved_pair).unwrap();
    let loaded = load_saved_drafts();
    assert!(
        loaded
            .iter()
            .any(|(p, t)| p.is_empty() && t == "Quick standalone question"),
        "expected no-project draft roundtrip, got {loaded:?}"
    );
    let _ = save_saved_drafts(&[]);

    // Explicit no-project session metadata roundtrip, grouping, reopen & branch preservation
    write_session_meta_no_project(&np_session, "Standalone note");
    assert!(session_is_no_project(&np_session));
    assert_eq!(session_cwd(&np_session), None);
    assert_eq!(
        app.cached_session_project_key(&np_session).as_deref(),
        Some(NO_PROJECT_KEY)
    );

    // Switch back to real project -> no_project_active becomes false
    assert!(app.open_new_thread(&repo_key));
    assert!(!app.no_project_active);
    assert_eq!(FolkApp::canonical_project_key(&app.cfg.workdir), repo_key);

    // Reopen the no-project session -> restores no_project_active without adding scratch
    app.open_session(&np_session);
    assert!(app.no_project_active);
    assert!(is_scratch_workdir(&app.cfg.workdir));
    assert_eq!(app.projects, vec![repo_key.clone()]);

    // Branching preserves no_project metadata
    fs::write(
        np_session.join("transcript.json"),
        format!(
            "{}\n",
            Value::obj(vec![
                ("role".into(), Value::str("user")),
                ("content".into(), Value::str("hi")),
            ])
            .to_json()
        ),
    )
    .unwrap();
    let branched = branch_session(&np_session, None, &app.cfg.workdir).expect("branch no-project session");
    assert!(session_is_no_project(&branched));
    assert_eq!(session_cwd(&branched), None);
    let _ = fs::remove_dir_all(&branched);
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn project_picker_opens_without_false_highlight_and_supports_no_project() {
    use crate::gui::chat::menus::PickerEntry;
    use crate::gui::persistence::is_scratch_workdir;
    use crate::gui::theme::FolkAssets;
    use gpui::{Focusable, TestApp};

    let _g = TEST_SETTINGS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let base = std::env::temp_dir().join(format!("folk-picker-test-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    let p1 = base.join("pengusz");
    let p2 = base.join("F-15C");
    fs::create_dir_all(&p1).unwrap();
    fs::create_dir_all(&p2).unwrap();
    let p1_key = FolkApp::canonical_project_key(&p1);
    let p2_key = FolkApp::canonical_project_key(&p2);

    let text_system = Arc::new(gpui_renderer_wgpu::CosmicTextSystem::new("Noto Sans"));
    let mut cx = TestApp::with_text_system_and_assets(text_system, Arc::new(FolkAssets));
    cx.update(register_folk_keybindings);
    let p1_k = p1_key.clone();
    let p2_k = p2_key.clone();
    let mut window = cx.open_window(|_, cx| {
        let mut app = FolkApp::new(Config {
            base_url: "http://127.0.0.1:1/v1".into(),
            workdir: p2.clone(),
            ..Config::default()
        });
        app.demo.mode = true;
        app.projects = vec![p1_k.clone(), p2_k.clone()];
        app.default_project = p2_k.clone();
        app.no_project_active = false;
        app.picker.open = true;
        app.picker.sel = None;
        FolkRoot::from_app(app, cx)
    });
    window.draw();

    // Opening the picker must NEVER falsely highlight row 0, and NoProject is first
    window.update(|root, window, cx| {
        assert_eq!(root.app.picker.sel, None);
        let entries = root.filtered_picker_entries();
        assert_eq!(
            entries,
            vec![
                PickerEntry::NoProject,
                PickerEntry::Project(p1_key.clone()),
                PickerEntry::Project(p2_key.clone()),
            ]
        );
        // Filtering "f-15" narrows strictly to F-15C
        root.app.picker.query = "f-15".into();
        assert_eq!(
            root.filtered_picker_entries(),
            vec![PickerEntry::Project(p2_key.clone())]
        );
        root.app.picker.query.clear();
        let fh = root.picker_input.read(cx).focus_handle(cx);
        window.focus(&fh, cx);
    });
    window.draw();

    // Pressing Down highlights index 0 (No project), then Enter activates no-project mode
    window.simulate_keystroke("down");
    window.draw();
    window.update(|root, _, _| {
        assert_eq!(root.app.picker.sel, Some(0));
    });
    window.simulate_keystroke("enter");
    window.draw();
    window.update(|root, _, _| {
        assert!(!root.app.picker.open);
        assert!(root.app.no_project_active);
        assert!(is_scratch_workdir(&root.app.cfg.workdir));
        assert_eq!(root.app.projects.len(), 2);
    });

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn overview_subagents_collect_live_and_historical_entries() {
    let _g = TEST_SETTINGS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let base = std::env::temp_dir().join(format!("folk-ov-subagents-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    let sd = base.join("sess");
    fs::create_dir_all(&sd).unwrap();

    let mut cfg = Config::default();
    cfg.base_url = "http://127.0.0.1:1/v1".into();
    cfg.workdir = base.clone();
    let mut app = FolkApp::new(cfg);
    app.demo.mode = true;
    app.cfg.session_dir = Some(sd.clone());

    // 1. Historical completed subagents remain listed in Overview even with no active run
    app.lines = vec![
        "You: Refactor slot pool".into(),
        "@subagent parallel (2): worker, reviewer\n=== [1] worker ===\nUpdated slot scheduler.\n[worktree kept: /tmp/wt-1]\n\n=== [2] reviewer ===\nsubagent failed: test timeout".into(),
    ];
    let hist = app.collect_overview_subagents();
    assert_eq!(hist.len(), 2);
    assert_eq!(hist[0].role, "worker");
    assert_eq!(hist[0].status, SubagentState::Done);
    assert!(hist[0].worktree);
    assert!(hist[0].reply.contains("Updated slot scheduler."));
    assert_eq!(hist[1].role, "reviewer");
    assert_eq!(hist[1].status, SubagentState::Error);

    // 2. Live subagents appear ahead of historical ones, sorted Running -> Queued -> Error -> Done
    let (_tx, rx) = std::sync::mpsc::channel();
    let (stx, _srx) = std::sync::mpsc::channel();
    app.runs.insert(
        sd.clone(),
        ActiveRun {
            rx,
            steer_tx: stx,
            pending_steers: Vec::new(),
            is_goal: false,
            cancel: Arc::new(AtomicBool::new(false)),
            started: Instant::now(),
            partial: String::new(),
            reasoning: String::new(),
            live_tool_cmd: None,
            live_tool_out: String::new(),
            live_status: None,
            live_subagents: vec![
                LiveSubagent {
                    role: "finished-scout".into(),
                    task: "scan".into(),
                    worktree: false,
                    slot_id: Some(1),
                    status: SubagentState::Done,
                    detail: "found 3 files".into(),
                    steps: 2,
                    started: Instant::now(),
                    finished_secs: Some(3),
                },
                LiveSubagent {
                    role: "queued-tester".into(),
                    task: "run cargo test".into(),
                    worktree: true,
                    slot_id: None,
                    status: SubagentState::Queued,
                    detail: "waiting for slot".into(),
                    steps: 0,
                    started: Instant::now(),
                    finished_secs: None,
                },
                LiveSubagent {
                    role: "active-builder".into(),
                    task: "patch parser".into(),
                    worktree: true,
                    slot_id: Some(2),
                    status: SubagentState::Running,
                    detail: "edit_file: src/parser.rs".into(),
                    steps: 4,
                    started: Instant::now(),
                    finished_secs: None,
                },
            ],
            active_delegate_header: None,
            turn_count: 1,
            tok_chars: 0,
            first_tok_at: None,
            last_tok_s: None,
            ctx_tokens: 0,
            ctx_measured: false,
            last_prompt_tokens: None,
            ctx_breakdown: agent::ContextBreakdown::default(),
            last_timings: agent::TurnTimings::default(),
            lines_cache: vec![],
            queued: vec![],
            last_prompt: "test".into(),
            pending_question: None,
            pending_oracle: None,
            pending_bash: None,
        },
    );
    let combined = app.collect_overview_subagents();
    assert_eq!(combined.len(), 5);
    assert_eq!(combined[0].role, "active-builder");
    assert_eq!(combined[0].status, SubagentState::Running);
    assert_eq!(combined[1].role, "queued-tester");
    assert_eq!(combined[1].status, SubagentState::Queued);
    assert_eq!(combined[2].role, "finished-scout");
    assert_eq!(combined[2].status, SubagentState::Done);
    assert_eq!(combined[3].role, "worker");
    assert_eq!(combined[4].role, "reviewer");

    let _ = fs::remove_dir_all(&base);
}


#[test]
fn completed_goals_leave_overview_without_deleting_session_work() {
    let _guard = TEST_SETTINGS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let sd = std::env::temp_dir().join(format!("folk-goal-visibility-{}", std::process::id()));
    let wt = sd.join(agent::GOAL_WORKTREE_NAME);
    fs::create_dir_all(&wt).unwrap();
    fs::write(wt.join("result"), "pending review").unwrap();
    let mut app = FolkApp::new(Config {
        base_url: "http://127.0.0.1:1/v1".into(),
        ..Config::default()
    });
    let mut goal = agent::GoalState::new("Test objective".into(), String::new(), false);
    goal.worktree_path = Some(wt.display().to_string());
    goal.isolated = true;
    for status in [
        agent::GoalStatus::Running,
        agent::GoalStatus::Achieved,
        agent::GoalStatus::Applied,
        agent::GoalStatus::Paused,
        agent::GoalStatus::Blocked,
    ] {
        goal.status = status;
        agent::save_goal_state(&sd, &goal).unwrap();
        app.open_session(&sd);
        let visible = !matches!(status, agent::GoalStatus::Achieved | agent::GoalStatus::Applied);
        assert_eq!(app.current_session_goal().is_some(), visible, "{status:?}");
        assert_eq!(agent::load_goal_state(&sd).unwrap().status, status);
    }
    app.dismiss_active_goal();
    assert!(app.current_session_goal().is_none());
    assert_eq!(fs::read_to_string(wt.join("result")).unwrap(), "pending review");
    fs::remove_dir_all(&sd).unwrap();
}

#[test]
fn floating_widgets_detach_move_resize_zorder_clamp_and_dock() {
    use crate::gui::right_panel::floating::{
        clamp_floating_layout, ResizeEdge, WidgetDrag, FLOAT_DEFAULT_W, FLOAT_MIN_H, FLOAT_MIN_W,
    };
    use crate::gui::theme::FolkAssets;
    use gpui::TestApp;

    let _guard = TEST_SETTINGS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut app = FolkApp::new(Config {
        base_url: "http://127.0.0.1:1/v1".into(),
        ..Config::default()
    });
    app.demo.mode = true;
    app.rp.floating_widgets.clear();
    app.rp.next_widget_z = 1;

    // 1. Detaching two widgets cascades position & increments z-order.
    app.detach_widget("w-one", 1440.0, 900.0);
    app.detach_widget("w-two", 1440.0, 900.0);
    let l1 = app.rp.floating_widgets.get("w-one").unwrap().clone();
    let l2 = app.rp.floating_widgets.get("w-two").unwrap().clone();
    assert_eq!(l1.w, FLOAT_DEFAULT_W);
    assert_eq!(l1.h, 0.0);
    assert!(l2.z > l1.z);
    assert_ne!((l1.x, l1.y), (l2.x, l2.y));

    // 2. Click-to-front raises w-one above w-two.
    app.bring_widget_to_front("w-one");
    assert!(
        app.rp.floating_widgets["w-one"].z > app.rp.floating_widgets["w-two"].z
    );

    // 3. Viewport clamping keeps off-screen floating widgets reachable on small windows.
    let offscreen = crate::gui::persistence::FloatingWidgetLayout {
        x: 2400.0,
        y: 1900.0,
        w: 800.0,
        h: 700.0,
        z: 9,
    };
    let (cx, cy, cw, ch) = clamp_floating_layout(&offscreen, 900.0, 640.0);
    assert!(cx + cw <= 900.0 && cx >= 12.0);
    assert!(cy < 640.0 && cy >= 12.0);
    assert!(cw >= FLOAT_MIN_W && ch >= FLOAT_MIN_H);

    // 4. Live drag move & bottom-right resize inside a real GPUI FolkRoot.
    let text_system = Arc::new(gpui_renderer_wgpu::CosmicTextSystem::new("Noto Sans"));
    let mut cx_app = TestApp::with_text_system_and_assets(text_system, Arc::new(FolkAssets));
    cx_app.update(register_folk_keybindings);
    let mut window = cx_app.open_window(|_, cx| {
        app.rp.custom = vec![folk::json::parse(
            r#"{"id":"w-one","name":"Test Card","kind":"text","project":"","content":"Hello floating"}"#,
        )
        .unwrap()];
        FolkRoot::from_app(app, cx)
    });
    window.draw();
    window.update(|root, _, _| {
        let orig = root.app.rp.floating_widgets["w-one"].clone();
        root.dragging_widget = Some(WidgetDrag::Move {
            wid: "w-one".into(),
            grab_dx: 20.0,
            grab_dy: 10.0,
        });
        assert!(root.apply_widget_drag(320.0, 210.0, 1440.0, 900.0));
        let moved = &root.app.rp.floating_widgets["w-one"];
        assert!((moved.x - 300.0).abs() < 1.0);
        assert!((moved.y - 200.0).abs() < 1.0);
        assert_ne!(moved.x, orig.x);

        // Resize from bottom-right corner
        root.dragging_widget = Some(WidgetDrag::Resize {
            wid: "w-one".into(),
            edge: ResizeEdge::BottomRight,
            start_mx: 640.0,
            start_my: 440.0,
            orig_x: moved.x,
            orig_y: moved.y,
            orig_w: moved.w,
            orig_h: 240.0,
        });
        assert!(root.apply_widget_drag(740.0, 560.0, 1440.0, 900.0));
        let resized = &root.app.rp.floating_widgets["w-one"];
        assert!((resized.w - (FLOAT_DEFAULT_W + 100.0)).abs() < 1.0);
        assert!((resized.h - 360.0).abs() < 1.0);

        // Reset size restores auto-fit
        root.app.reset_floating_widget_size("w-one");
        let reset = &root.app.rp.floating_widgets["w-one"];
        assert_eq!(reset.w, FLOAT_DEFAULT_W);
        assert_eq!(reset.h, 0.0);

        // Dock removes floating layout cleanly and uncollapses the widget
        root.app.rp.widgets_collapsed.insert("w-one".into());
        root.app.dock_widget("w-one");
        assert!(!root.app.rp.floating_widgets.contains_key("w-one"));
        assert!(!root.app.rp.widgets_collapsed.contains("w-one"));
        assert!(root.app.rp.floating_widgets.contains_key("w-two"));
    });
}

#[test]
fn pending_question_select_custom_submit_and_dismiss() {
    use folk::agent::{UserQuestionOption, UserQuestionRequest};
    use std::path::PathBuf;
    use std::sync::atomic::AtomicBool;
    use std::sync::mpsc;

    let _guard = TEST_SETTINGS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut app = FolkApp::new(Config {
        base_url: "http://127.0.0.1:1/v1".into(),
        ..Config::default()
    });
    let sd = PathBuf::from("/tmp/folk-test-pending-q");
    app.cfg.session_dir = Some(sd.clone());
    app.composer.input = "/help".to_string();
    assert!(app.composer_popup_active());

    let make_run = |q: UserQuestionRequest, tx: mpsc::SyncSender<Result<String, String>>| {
        let (_ev_tx, ev_rx) = mpsc::channel();
        let (st_tx, _st_rx) = mpsc::channel();
        let len = q.options.len();
        ActiveRun {
            rx: ev_rx,
            steer_tx: st_tx,
            pending_steers: Vec::new(),
            is_goal: false,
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
            last_prompt_tokens: None,
            ctx_breakdown: agent::ContextBreakdown::default(),
            last_timings: agent::TurnTimings::default(),
            lines_cache: Vec::new(),
            queued: Vec::new(),
            last_prompt: String::new(),
            pending_question: Some((q, tx, vec![false; len], String::new())),
            pending_oracle: None,
            pending_bash: None,
        }
    };

    // 1. Single-select: popup suppressed, empty submit rejected, custom answer overrides radio.
    let (tx1, rx1) = mpsc::sync_channel(1);
    let q1 = UserQuestionRequest {
        header: "Question".into(),
        question: "How should I proceed?".into(),
        options: vec![
            UserQuestionOption {
                label: "Option A".into(),
                description: "First".into(),
            },
            UserQuestionOption {
                label: "Option B".into(),
                description: "Second".into(),
            },
        ],
        multi_select: false,
    };
    app.runs.insert(sd.clone(), make_run(q1, tx1));
    assert!(app.has_pending_question());
    assert!(!app.composer_popup_active());
    assert!(!app.submit_pending_question());

    let seq = app.select_pending_question_option(1);
    assert!(seq.is_some());
    app.set_pending_question_custom_answer("Custom plan".into());
    assert!(app.submit_pending_question());
    assert_eq!(rx1.try_recv().unwrap(), Ok("Custom plan".to_string()));
    assert!(!app.has_pending_question());
    assert_eq!(app.composer.input, "/help");

    // 2. Multi-select: toggles without auto-submit seq, joins picks + custom text.
    let (tx2, rx2) = mpsc::sync_channel(1);
    let q2 = UserQuestionRequest {
        header: "Scope".into(),
        question: "Which parts should we update?".into(),
        options: vec![
            UserQuestionOption {
                label: "Backend".into(),
                description: "".into(),
            },
            UserQuestionOption {
                label: "Frontend".into(),
                description: "".into(),
            },
        ],
        multi_select: true,
    };
    app.runs.insert(sd.clone(), make_run(q2, tx2));
    assert!(app.select_pending_question_option(0).is_none());
    assert!(app.select_pending_question_option(1).is_none());
    app.set_pending_question_custom_answer("Docs".into());
    assert!(app.submit_pending_question());
    assert_eq!(
        rx2.try_recv().unwrap(),
        Ok("Backend, Frontend, Docs".to_string())
    );

    // 3. Dismiss sends Err and resets collapse state.
    let (tx3, rx3) = mpsc::sync_channel(1);
    let q3 = UserQuestionRequest {
        header: "Confirm".into(),
        question: "Continue?".into(),
        options: vec![],
        multi_select: false,
    };
    app.runs.insert(sd.clone(), make_run(q3, tx3));
    app.composer.ask_collapsed = true;
    assert!(app.dismiss_pending_question());
    assert!(!app.composer.ask_collapsed);
    assert!(rx3.try_recv().unwrap().is_err());
}

#[test]
fn failed_run_pauses_queue_and_slot_telemetry_separates_sources() {
    let base = std::env::temp_dir().join(format!("folk-fail-queue-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    let sd = base.join("sess");
    fs::create_dir_all(&sd).unwrap();
    let mut cfg = Config::default();
    cfg.base_url = "http://127.0.0.1:1/v1".into();
    cfg.workdir = base.clone();
    cfg.session_dir = Some(sd.clone());
    let mut app = FolkApp::new(cfg);
    app.demo.mode = true;
    app.server.slots = 4;
    app.server.slots_busy = Some(2);

    let (tx, rx) = std::sync::mpsc::channel();
    let (steer_tx, _steer_rx) = std::sync::mpsc::channel();
    app.runs.insert(
        sd.clone(),
        ActiveRun {
            rx,
            steer_tx,
            pending_steers: Vec::new(),
            is_goal: false,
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
            ctx_tokens: 1000,
            ctx_measured: false,
            last_prompt_tokens: None,
            ctx_breakdown: agent::ContextBreakdown::default(),
            last_timings: agent::TurnTimings::default(),
            lines_cache: Vec::new(),
            queued: vec![("Follow-up after check".to_string(), Vec::new())],
            last_prompt: "initial".to_string(),
            pending_question: None,
            pending_oracle: None,
            pending_bash: None,
        },
    );
    assert_eq!(app.slot_telemetry(), (Some(2), 1, 4));

    assert!(app.steer_active_run("one".into()));
    assert!(app.steer_active_run("two".into()));
    app.runs.get_mut(&sd).unwrap().partial = "discarded draft".into();
    tx.send(GuiEvent::Agent(agent::AgentEvent::Steer { text: "one".into() })).unwrap();
    assert!(app.drain_events());
    assert_eq!(app.runs[&sd].pending_steers, ["two"]);
    assert!(app.runs[&sd].partial.is_empty());
    assert_eq!(app.lines.last().unwrap(), "@steer one");
    tx.send(GuiEvent::Failed("Auto verification failed".into())).unwrap();
    app.drain_events();
    assert!(!app.runs.contains_key(&sd), "failed run must NOT auto-start queued follow-up");
    assert_eq!(
        &app.composer.stashed_prompts[..2],
        ["two", "Follow-up after check"]
    );
    assert!(app.lines.iter().any(|l| l.contains("Auto verification failed")));
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn terminal_keymap_encodes_xterm_and_mouse_sequences() {
    use crate::gui::terminal::keymap::{encode_keystroke, encode_mouse_wheel};
    use gpui::{Keystroke, Modifiers};
    use vt100::{MouseProtocolEncoding, MouseProtocolMode};

    let ks = |key: &str, key_char: Option<&str>, mods: Modifiers| Keystroke {
        modifiers: mods,
        key: key.to_string(),
        key_char: key_char.map(str::to_string),
    };
    let none = Modifiers::default();
    let ctrl = Modifiers {
        control: true,
        ..Default::default()
    };
    let alt = Modifiers {
        alt: true,
        ..Default::default()
    };
    let shift = Modifiers {
        shift: true,
        ..Default::default()
    };

    assert_eq!(encode_keystroke(&ks("enter", None, none), false), Some(vec![b'\r']));
    assert_eq!(encode_keystroke(&ks("backspace", None, none), false), Some(vec![0x7f]));
    assert_eq!(encode_keystroke(&ks("escape", None, none), false), Some(vec![0x1b]));
    assert_eq!(encode_keystroke(&ks("tab", None, shift), false), Some(b"\x1b[Z".to_vec()));
    assert_eq!(encode_keystroke(&ks("c", None, ctrl), false), Some(vec![0x03]));
    assert_eq!(encode_keystroke(&ks("k", None, ctrl), false), Some(vec![0x0b]));
    assert_eq!(encode_keystroke(&ks("up", None, none), false), Some(b"\x1b[A".to_vec()));
    assert_eq!(encode_keystroke(&ks("up", None, none), true), Some(b"\x1bOA".to_vec()));
    assert_eq!(encode_keystroke(&ks("left", None, ctrl), false), Some(b"\x1b[1;5D".to_vec()));
    assert_eq!(encode_keystroke(&ks("b", Some("b"), alt), false), Some(b"\x1bb".to_vec()));
    assert_eq!(encode_keystroke(&ks("a", Some("A"), shift), false), Some(b"A".to_vec()));
    assert_eq!(encode_keystroke(&ks("f5", None, none), false), Some(b"\x1b[15~".to_vec()));
    // Dead keys on ABNT2 / US-International emit `key` with `key_char: None` while composing;
    // must NOT emit prematurely, while composed UTF-8 characters emit cleanly via `key_char`.
    assert_eq!(encode_keystroke(&ks("~", None, none), false), None);
    assert_eq!(encode_keystroke(&ks("`", None, none), false), None);
    assert_eq!(
        encode_keystroke(&ks("ã", Some("ã"), none), false),
        Some("ã".as_bytes().to_vec())
    );
    assert_eq!(
        encode_mouse_wheel(true, 4, 9, MouseProtocolMode::Press, MouseProtocolEncoding::Sgr),
        Some(b"\x1b[<64;10;5M".to_vec())
    );
    assert_eq!(
        encode_mouse_wheel(false, 4, 9, MouseProtocolMode::None, MouseProtocolEncoding::Sgr),
        None
    );
}

#[test]
fn integrated_pty_runs_command_scrolls_resizes_extracts_and_kills_cleanly() {
    use crate::gui::terminal::TerminalSession;

    let dir = std::env::temp_dir().join(format!(
        "folk-pty-test-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    ));
    fs::create_dir_all(&dir).unwrap();
    let wake = RepaintWake::new();
    let mut sess = TerminalSession::spawn_program(
        "/bin/sh",
        &[
            "-c",
            "printf '\\033]2;folk-pty\\007\\033[32mhello\\033[0m folk\\n'; i=1; while [ $i -le 45 ]; do printf 'row-%02d\\n' $i; i=$((i+1)); done; printf 'READY\\n'; sleep 15",
        ],
        &dir,
        12,
        60,
        wake,
    )
    .expect("pty spawn");

    let deadline = Instant::now() + Duration::from_secs(4);
    while Instant::now() < deadline {
        if sess.with_screen(|s| s.contents().contains("READY")) {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(sess.revision() > 1, "pty reader should advance revision");
    assert!(
        sess.with_screen(|s| s.contents().contains("READY")),
        "expected READY in screen output: {:?}",
        sess.with_screen(|s| s.contents())
    );
    assert_eq!(sess.title(), "folk-pty");

    // Scroll back into history and verify scrollback depth + snap back to bottom.
    assert!(sess.scroll_by(15));
    assert!(sess.scrollback_offset() > 0);
    assert!(sess.scroll_to_bottom());
    assert_eq!(sess.scrollback_offset(), 0);

    // Resize updates both parser and PTY winsize.
    assert!(sess.resize(18, 84));
    assert_eq!(sess.size(), (18, 84));

    // Selection extraction on deterministic synthetic buffer.
    let syn = TerminalSession::synthetic(
        dir.clone(),
        "zsh",
        6,
        40,
        b"\x1b[32mhello\x1b[0m folk\r\nline two\r\n",
    );
    assert_eq!(syn.extract_selection((0, 0), (0, 9)), "hello folk");
    assert_eq!(syn.word_bounds_at(0, 2), (0, 4));

    // Non-blocking large paste (32 KiB) must enqueue without stalling the caller thread.
    let start_paste = Instant::now();
    let big_paste = "x".repeat(32 * 1024);
    assert!(sess.paste_text(&big_paste));
    assert!(
        start_paste.elapsed() < Duration::from_millis(200),
        "large PTY paste must not block the UI thread"
    );

    // Clean kill leaves exited status without hanging.
    sess.kill();
    assert!(!sess.is_running());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn terminal_manager_persists_when_hidden_migrates_draft_and_kills_on_close() {
    use crate::gui::terminal::TerminalManager;

    let dir = std::env::temp_dir().join(format!("folk-term-mgr-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let wake = RepaintWake::new();
    let mut mgr = TerminalManager::new(260.0);

    // Open on draft key -> live session created.
    assert!(mgr.open_or_toggle("draft:1", &dir, &wake).unwrap());
    assert!(mgr.is_open("draft:1"));
    assert!(mgr.has_live_session("draft:1"));

    // Toggle hides drawer while keeping shell alive in background.
    assert!(!mgr.open_or_toggle("draft:1", &dir, &wake).unwrap());
    assert!(!mgr.is_open("draft:1"));
    assert!(mgr.has_live_session("draft:1"));

    // Migrate draft to persisted session dir; reopening reuses same live shell.
    mgr.migrate_key("draft:1", "session:/tmp/s1");
    assert!(mgr.has_live_session("session:/tmp/s1"));
    assert!(mgr.open_or_toggle("session:/tmp/s1", &dir, &wake).unwrap());
    assert!(mgr.is_open("session:/tmp/s1"));

    // Explicit close_and_kill stops PTY and removes entry.
    mgr.close_and_kill("session:/tmp/s1");
    assert!(!mgr.is_open("session:/tmp/s1"));
    assert!(!mgr.has_live_session("session:/tmp/s1"));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn attach_picker_filters_workspace_multi_selects_and_browses_folders() {
    let base = std::env::temp_dir().join(format!(
        "folk-att-picker-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    ));
    let sub = base.join("src");
    let sd = base.join("sess");
    fs::create_dir_all(&sub).unwrap();
    fs::create_dir_all(&sd).unwrap();
    let f1 = sub.join("alpha.rs");
    let f2 = sub.join("beta.md");
    let dot = sub.join(".env.local");
    fs::write(&f1, "fn alpha() {}\n").unwrap();
    fs::write(&f2, "# Beta notes\n").unwrap();
    fs::write(&dot, "SECRET=1\n").unwrap();

    let mut cfg = Config::default();
    cfg.base_url = "http://127.0.0.1:1/v1".into();
    cfg.workdir = base.clone();
    cfg.session_dir = Some(sd.clone());
    let mut app = FolkApp::new(cfg);
    app.demo.mode = true;
    app.no_project_active = false;

    app.open_attach_picker();
    assert!(app.attach_picker.open);
    assert!(app.has_any_modal());
    assert!(!app.attach_picker.browse_mode);

    // Filter workspace files with query & verify match ranking.
    app.attach_picker.query = "alpha".into();
    let rows = app.attach_picker_rows();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].name, "alpha.rs");

    // Direct path entry resolves an absolute file cleanly.
    app.attach_picker.query = f2.display().to_string();
    let direct_rows = app.attach_picker_rows();
    assert_eq!(direct_rows.len(), 1);
    assert_eq!(direct_rows[0].path, f2);

    // Folder browse mode navigates subdirectories and parent, hiding dotfiles by default
    // and revealing them on `.` query or explicit `show_hidden` toggle.
    app.attach_picker_navigate(sub.clone());
    assert!(app.attach_picker.browse_mode);
    let dir_rows = app.attach_picker_rows();
    assert!(dir_rows.iter().any(|r| r.is_parent && r.name == ".."));
    assert!(dir_rows.iter().any(|r| r.name == "alpha.rs"));
    assert!(dir_rows.iter().any(|r| r.name == "beta.md"));
    assert!(!dir_rows.iter().any(|r| r.name == ".env.local"));

    app.attach_picker.query = ".env".into();
    assert!(app.attach_picker_rows().iter().any(|r| r.name == ".env.local"));
    app.attach_picker.query.clear();
    app.attach_picker.show_hidden = true;
    assert!(app.attach_picker_rows().iter().any(|r| r.name == ".env.local"));
    app.attach_picker.show_hidden = false;

    // Multi-select toggle + commit attaches both files and records exact canonical source paths.
    app.attach_picker_toggle_path(f1.clone());
    app.attach_picker_toggle_path(f2.clone());
    assert_eq!(app.attach_picker.selected.len(), 2);
    assert_eq!(app.attach_picker_commit_selected(None), 2);
    assert!(!app.attach_picker.open);

    // Wait briefly for background attachment prep threads and verify both land in composer.
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline && app.composer.pending_attachments.len() < 2 {
        app.poll_background();
        std::thread::sleep(Duration::from_millis(15));
    }
    assert_eq!(app.composer.pending_attachments.len(), 2);
    let f1_canon = fs::canonicalize(&f1).unwrap();
    assert!(
        app.composer.pending_attachment_sources.values().any(|p| p == &f1_canon),
        "source path map must track exact attached file"
    );

    // Escape closes picker cleanly in No-project mode (which defaults to Folders mode).
    app.no_project_active = true;
    app.open_attach_picker();
    assert!(app.attach_picker.browse_mode);
    assert!(app.handle_escape());
    assert!(!app.attach_picker.open);

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn popover_triggers_toggle_cleanly_and_scrims_occlude_underlying_controls() {
    use crate::gui::theme::FolkAssets;
    use gpui::{point, px, MouseButton, TestApp};

    let _g = TEST_SETTINGS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let text_system = Arc::new(gpui_renderer_wgpu::CosmicTextSystem::new("Noto Sans"));
    let mut cx = TestApp::with_text_system_and_assets(text_system, Arc::new(FolkAssets));
    cx.update(register_folk_keybindings);

    let mut window = cx.open_window(|_, cx| {
        let mut app = FolkApp::new(Config {
            base_url: "http://127.0.0.1:1/v1".into(),
            model: "Qwen4-35B-A3B".into(),
            ..Config::default()
        });
        app.demo.mode = true;
        app.server.model = "Qwen4-35B-A3B".into();
        app.server.ok = true;
        app.server.basalt_bin_present = true;
        app.lines.clear();
        FolkRoot::from_app(app, cx)
    });
    window.draw();
    window.draw();

    // 1. Top Basalt / Model pill opens on click 1, stays open on card click, closes on click 2
    //    (must NOT double-toggle back open via backdrop -> trigger click-through), and re-opens on click 3.
    let model_pt = window.update(|root, _, _| {
        let b = root.model_btn_bounds.get().expect("model trigger bounds");
        point(b.center().x, b.center().y)
    });
    window.simulate_click(model_pt, MouseButton::Left);
    window.draw();
    window.update(|root, _, _| {
        assert!(
            root.app.composer.model_menu_open,
            "clicking Basalt/Model pill must open the model popover"
        );
    });

    // Clicking inside the open model popover card (below the trigger pill) keeps it open.
    let inside_model_card = window.update(|root, _, _| {
        let b = root.model_btn_bounds.get().unwrap();
        point(b.right() - px(40.0), b.bottom() + px(36.0))
    });
    window.simulate_click(inside_model_card, MouseButton::Left);
    window.draw();
    window.update(|root, _, _| {
        assert!(
            root.app.composer.model_menu_open,
            "clicking inside the model popover must keep it open"
        );
    });

    // Clicking the Basalt/Model pill again closes it cleanly on a single click.
    window.simulate_click(model_pt, MouseButton::Left);
    window.draw();
    window.update(|root, _, _| {
        assert!(
            !root.app.composer.model_menu_open,
            "clicking Basalt/Model pill while open must close it without re-opening"
        );
    });

    // Clicking it a 3rd time opens it again, and clicking over the loop button behind the
    // backdrop must close the model popover WITHOUT also opening the loop popover.
    window.simulate_click(model_pt, MouseButton::Left);
    window.draw();
    let loop_pt = window.update(|root, _, _| {
        assert!(root.app.composer.model_menu_open);
        let b = root.loop_btn_bounds.get().expect("loop trigger bounds");
        point(b.center().x, b.center().y)
    });
    window.simulate_click(loop_pt, MouseButton::Left);
    window.draw();
    window.update(|root, _, _| {
        assert!(!root.app.composer.model_menu_open);
        assert!(
            !root.app.composer.loop_menu_open,
            "dismissing model popover over another trigger must not click through"
        );
    });

    // 2. Loop mode popover opens on click 1 and closes cleanly on click 2.
    window.simulate_click(loop_pt, MouseButton::Left);
    window.draw();
    window.update(|root, _, _| assert!(root.app.composer.loop_menu_open));
    window.simulate_click(loop_pt, MouseButton::Left);
    window.draw();
    window.update(|root, _, _| {
        assert!(
            !root.app.composer.loop_menu_open,
            "clicking loop trigger while open must close it cleanly"
        );
    });

    // 3. Project picker popover opens on click 1 and closes cleanly on click 2.
    let picker_pt = window.update(|root, _, _| {
        let b = root.picker_btn_bounds.get().expect("picker trigger bounds");
        point(b.center().x, b.center().y)
    });
    window.simulate_click(picker_pt, MouseButton::Left);
    window.draw();
    window.update(|root, _, _| assert!(root.app.picker.open));
    window.simulate_click(picker_pt, MouseButton::Left);
    window.draw();
    window.update(|root, _, _| {
        assert!(
            !root.app.picker.open,
            "clicking project picker trigger while open must close it cleanly"
        );
    });

    // 4. Oracle picker inside Settings opens on click 1, closes ONLY the dropdown on click 2
    //    (keeping Settings open), and modal scrim occludes underlying triggers.
    window.update(|root, _, cx| {
        root.app.cfg.oracle.mode = "auto".into();
        root.app.oracle.probed_once = true;
        root.app.open_settings();
        root.app.settings.tab = 0;
        root.app.settings.oracle_revealed = true;
        cx.notify();
    });
    window.draw();
    window.update(|root, _, cx| {
        let max_y = root.scroll_settings.max_offset().y;
        root.scroll_settings.set_offset(point(px(0.0), -max_y));
        cx.notify();
    });
    window.draw();
    window.draw();
    let oracle_pt = window.update(|root, _, _| {
        let b = root.oracle_btn_bounds.get().expect("oracle trigger bounds");
        let sb = root.scroll_settings.bounds();
        assert!(
            sb.contains(&b.center()),
            "oracle trigger {b:?} should be scrolled into settings viewport {sb:?}"
        );
        point(b.center().x, b.center().y)
    });
    window.simulate_click(oracle_pt, MouseButton::Left);
    window.draw();
    window.update(|root, _, _| {
        assert!(root.app.settings.open);
        assert!(root.app.oracle.picker_open);
    });
    window.simulate_click(oracle_pt, MouseButton::Left);
    window.draw();
    window.update(|root, _, _| {
        assert!(
            root.app.settings.open,
            "closing Oracle dropdown must keep Settings modal open"
        );
        assert!(
            !root.app.oracle.picker_open,
            "clicking Oracle trigger while open must close dropdown cleanly"
        );
    });

    // Clicking modal scrim over model pill closes Settings without opening model popover.
    window.update(|root, _, _| assert!(root.app.settings.open));
    window.simulate_click(model_pt, MouseButton::Left);
    window.draw();
    window.update(|root, _, _| {
        assert!(!root.app.settings.open, "clicking modal scrim must dismiss Settings");
        assert!(
            !root.app.composer.model_menu_open,
            "modal scrim must not leak click through to top header buttons"
        );
    });

    // 5. Inline stash popup closes cleanly when clicking outside.
    window.update(|root, _, cx| {
        root.app.composer.stashed_prompts.push("draft note".into());
        root.app.composer.stash_popup_open = true;
        cx.notify();
    });
    window.draw();
    window.simulate_click(point(px(400.0), px(120.0)), MouseButton::Left);
    window.draw();
    window.update(|root, _, _| {
        assert!(
            !root.app.composer.stash_popup_open,
            "clicking outside must close stash tray"
        );
    });
}

#[test]
fn floating_widget_drag_still_tracks_smoothly_with_occlude() {
    use crate::gui::theme::FolkAssets;
    use folk::json;
    use gpui::{point, px, MouseButton, TestApp};

    let _g = TEST_SETTINGS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let text_system = Arc::new(gpui_renderer_wgpu::CosmicTextSystem::new("Noto Sans"));
    let mut cx = TestApp::with_text_system_and_assets(text_system, Arc::new(FolkAssets));
    cx.update(register_folk_keybindings);

    let mut window = cx.open_window(|_, cx| {
        let mut app = FolkApp::new(Config {
            base_url: "http://127.0.0.1:1/v1".into(),
            ..Config::default()
        });
        app.demo.mode = true;
        let w = json::parse(
            r#"{"id":"drag-w","name":"Drag Card","kind":"text","project":"","content":"hello"}"#,
        )
        .unwrap();
        app.rp.custom = vec![w];
        app.rp.floating_widgets.insert(
            "drag-w".into(),
            crate::gui::persistence::FloatingWidgetLayout {
                x: 360.0,
                y: 120.0,
                w: 300.0,
                h: 160.0,
                z: 1,
            },
        );
        FolkRoot::from_app(app, cx)
    });
    window.draw();
    window.draw();

    // Drag the floating widget titlebar via window-level capture-phase drag handling.
    let start = point(px(460.0), px(136.0));
    let dest = point(px(540.0), px(200.0));
    window.simulate_mouse_down(start, MouseButton::Left);
    window.draw();
    window.simulate_mouse_move(dest);
    window.draw();
    window.simulate_mouse_up(dest, MouseButton::Left);
    window.draw();

    window.update(|root, _, _| {
        let lay = root.app.rp.floating_widgets.get("drag-w").unwrap();
        assert!(
            (lay.x - 440.0).abs() < 4.0 && (lay.y - 184.0).abs() < 4.0,
            "floating widget drag must track through .occlude(); got ({}, {})",
            lay.x,
            lay.y
        );
        assert!(root.dragging_widget.is_none());
    });
}

#[test]
fn regenerate_preserves_transcript_and_metadata_when_locked_or_startup_fails() {
    let _g = TEST_SETTINGS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = std::env::temp_dir().join(format!("folk-gui-regenerate-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let tx = dir.join("transcript.json");
    let meta = dir.join("meta.json");
    let original = r#"{"role":"system","content":"system"}
{"role":"user","content":"question"}
{"role":"assistant","content":"original reply"}"#;
    fs::write(&tx, original).unwrap();
    fs::write(&meta, r#"{"turns":[{"tools":3,"secs":15}],"title":"Original"}"#).unwrap();
    let mut app = FolkApp::new(Config {
        workdir: dir.clone(),
        session_dir: Some(dir.clone()),
        base_url: "http://127.0.0.1:1/v1".into(),
        context_window: 32_768,
        ..Config::default()
    });
    app.cfg.base_url = "invalid-url".into();
    let original_meta = fs::read(&meta).unwrap();
    for locked in [true, false] {
        let _lock = locked.then(|| agent::session_writer(&app.cfg).unwrap());
        app.regenerate_last();
        let deadline = Instant::now() + Duration::from_secs(5);
        while app.active_is_running() {
            app.drain_events();
            assert!(Instant::now() < deadline, "regenerate timed out");
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(fs::read_to_string(&tx).unwrap(), original);
        assert_eq!(fs::read(&meta).unwrap(), original_meta);
        assert!(app.lines.iter().any(|line| line.ends_with("original reply")));
        assert!(app.lines.last().unwrap().starts_with("ERROR: "));
        if locked {
            assert!(app.lines.last().unwrap().contains("active run"));
        }
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn unacknowledged_steer_runs_on_completion_preserving_queued_attachments() {
    let _g = TEST_SETTINGS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = std::env::temp_dir().join(format!("folk-gui-steer-done-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let img = dir.join("shot.png");
    fs::write(&img, b"\x89PNG\r\n\x1a\n").unwrap();

    let mut app = FolkApp::new(Config {
        workdir: dir.clone(),
        session_dir: Some(dir.clone()),
        base_url: "invalid-url".into(),
        context_window: 32_768,
        ..Config::default()
    });
    app.demo.mode = true;

    let (tx, rx) = std::sync::mpsc::channel();
    let (steer_tx, _steer_rx) = std::sync::mpsc::channel();
    let att = agent::Attachment {
        name: "shot.png".to_string(),
        saved_path: img.clone(),
        bytes: 8,
        kind: agent::AttachmentKind::Image {
            mime: "image/png".to_string(),
            width: Some(1),
            height: Some(1),
        },
        inline_text: None,
    };
    app.runs.insert(
        dir.clone(),
        ActiveRun {
            rx,
            steer_tx,
            pending_steers: Vec::new(),
            is_goal: false,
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
            last_prompt_tokens: None,
            ctx_breakdown: agent::ContextBreakdown::default(),
            last_timings: agent::TurnTimings::default(),
            lines_cache: vec!["You: initial".into()],
            queued: vec![("after steer".to_string(), vec![att])],
            last_prompt: "initial".to_string(),
            pending_question: None,
            pending_oracle: None,
            pending_bash: None,
        },
    );

    assert!(app.steer_active_run("acked steer".into()));
    assert!(app.steer_active_run("late steer".into()));
    tx.send(GuiEvent::Agent(agent::AgentEvent::Steer {
        text: "acked steer".into(),
    }))
    .unwrap();
    tx.send(GuiEvent::Agent(agent::AgentEvent::Final {
        text: "done".into(),
    }))
    .unwrap();
    tx.send(GuiEvent::Done).unwrap();
    assert!(app.drain_events());

    // Only the unacknowledged steer launches as the next run (zero duplicates);
    // the queued follow-up and its attachment remain intact on the replacement run.
    let next = app
        .runs
        .get(&dir)
        .expect("unacknowledged steer should start follow-up run on normal completion");
    assert_eq!(next.last_prompt, "late steer");
    assert_eq!(next.queued.len(), 1);
    assert_eq!(next.queued[0].0, "after steer");
    assert_eq!(next.queued[0].1.len(), 1);
    assert_eq!(next.queued[0].1[0].name, "shot.png");

    // Let the replacement run settle cleanly before removing the temp directory.
    let deadline = Instant::now() + Duration::from_secs(5);
    while app.active_is_running() {
        app.drain_events();
        assert!(Instant::now() < deadline, "follow-up run timed out");
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(
        app.composer
            .stashed_prompts
            .iter()
            .any(|p| p.contains("after steer") && p.contains("shot.png")),
        "queued attachment should remain recoverable if the follow-up run fails"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn gui_branch_by_stable_reply_id_survives_compaction_and_rejects_removed_reply() {
    let _g = TEST_SETTINGS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let base = std::env::temp_dir().join(format!("folk-gui-branch-id-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    let sd = base.join("sess");
    let wd = base.join("repo");
    fs::create_dir_all(&sd).unwrap();
    fs::create_dir_all(&wd).unwrap();

    let full_tx = [
        Value::obj(vec![
            ("role".into(), Value::str("system")),
            ("content".into(), Value::str("sys")),
        ]),
        Value::obj(vec![
            ("role".into(), Value::str("user")),
            ("content".into(), Value::str("prompt A")),
        ]),
        Value::obj(vec![
            ("role".into(), Value::str("assistant")),
            ("content".into(), Value::str("reply A")),
        ]),
        Value::obj(vec![
            ("role".into(), Value::str("user")),
            ("content".into(), Value::str("prompt B")),
        ]),
        Value::obj(vec![
            ("role".into(), Value::str("assistant")),
            ("content".into(), Value::str("reply B")),
        ]),
        Value::obj(vec![
            ("role".into(), Value::str("user")),
            ("content".into(), Value::str("prompt C")),
        ]),
        Value::obj(vec![
            ("role".into(), Value::str("assistant")),
            ("content".into(), Value::str("reply C")),
        ]),
    ]
    .iter()
    .map(Value::to_json)
    .collect::<Vec<_>>()
    .join("\n");
    fs::write(sd.join("transcript.json"), &full_tx).unwrap();
    persistence::write_session_meta_title(&sd, &wd, "Compaction Branch Test");

    let mut app = FolkApp::new(Config {
        workdir: wd.clone(),
        session_dir: Some(sd.clone()),
        base_url: "http://127.0.0.1:1/v1".into(),
        context_window: 32_768,
        ..Config::default()
    });
    assert_eq!(app.final_reply_ids.len(), 3);
    let id_a = app.final_reply_ids[0].clone();
    let id_b = app.final_reply_ids[1].clone();
    let id_c = app.final_reply_ids[2].clone();

    // Compact reply A out of transcript.json while UI still holds stale [id_a, id_b, id_c].
    let compacted_tx = [
        Value::obj(vec![
            ("role".into(), Value::str("system")),
            ("content".into(), Value::str("sys")),
        ]),
        Value::obj(vec![
            ("role".into(), Value::str("user")),
            ("content".into(), Value::str("<context_summary>summary of A</context_summary>")),
        ]),
        Value::obj(vec![
            ("role".into(), Value::str("assistant")),
            ("content".into(), Value::str(agent::COMPACTION_BRIDGE_ACK)),
        ]),
        Value::obj(vec![
            ("role".into(), Value::str("user")),
            ("content".into(), Value::str("prompt B")),
        ]),
        Value::obj(vec![
            ("role".into(), Value::str("assistant")),
            ("content".into(), Value::str("reply B")),
        ]),
        Value::obj(vec![
            ("role".into(), Value::str("user")),
            ("content".into(), Value::str("prompt C")),
        ]),
        Value::obj(vec![
            ("role".into(), Value::str("assistant")),
            ("content".into(), Value::str("reply C")),
        ]),
    ]
    .iter()
    .map(Value::to_json)
    .collect::<Vec<_>>()
    .join("\n");
    fs::write(sd.join("transcript.json"), &compacted_tx).unwrap();

    // Attempting to branch at compacted-away reply A rejects cleanly without switching sessions.
    app.branch_current_session_at_reply(&id_a);
    assert_eq!(app.cfg.session_dir.as_deref(), Some(sd.as_path()));
    assert!(
        app.toasts
            .back()
            .is_some_and(|t| t.is_error && t.msg.contains("no longer available"))
    );

    // Branching at reply B using its pre-compaction stable reply_id stops cleanly after B (NO C).
    app.branch_current_session_at_reply(&id_b);
    let branched_dir = app.cfg.session_dir.clone().unwrap();
    assert_ne!(branched_dir, sd);
    assert!(app.lines.iter().any(|l| l.contains("reply B")));
    assert!(!app.lines.iter().any(|l| l.contains("reply C")));
    assert_eq!(app.final_reply_ids, vec![id_b.clone()]);

    // Reopening the compacted original session refreshes final_reply_ids to [id_b, id_c].
    app.open_session(&sd);
    assert_eq!(app.final_reply_ids, vec![id_b, id_c]);

    let _ = fs::remove_dir_all(&branched_dir);
    let _ = fs::remove_dir_all(&base);
}
