// Headless GPUI 0.3.0 WGPU visual audit suite: renders real 2x Retina screenshots of every
// major Folk view (dark & light themes, streaming + subagents + /goal, GPU native widgets,
// Changes + worktrees, File/Diff viewer, Command Palette, Goal modal, Widget Editor,
// Model/Basalt popover, Settings Appearance, and responsive narrow window).
use crate::gui::app::{ActiveRun, FolkApp, LiveSubagent, RpTab, SubagentState};
use crate::gui::modals::new_widget::{GPU_VRAM_LAYOUT, SYSTEM_LAYOUT};
use crate::gui::right_panel::{ChangedFile, GitStatusSnapshot, WorktreeItem};
use crate::gui::root::{register_folk_keybindings, FolkRoot};
use crate::gui::theme::{Appearance, FolkAssets};
use folk::agent::{
    self, Config, ContextBreakdown, CriterionStatus, GoalCriterion, GoalState, GoalStatus,
    LoopMode, ModelInfo, OpenCodeAgentInfo, OpenCodeCatalog, OpenCodeModelInfo, ServerHealth,
    TurnTimings, GOAL_WORKTREE_NAME,
};
use folk::json;
use gpui::{px, size, AppContext};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Instant;

fn audit_dir() -> PathBuf {
    std::env::var_os("FOLK_AUDIT_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("folk-visual-audit"))
}

fn render_audit_png(
    filename: &str,
    w: f32,
    h: f32,
    configure: impl FnOnce(&mut FolkApp) + 'static,
) {
    render_audit_png_with_root(filename, w, h, configure, |_| {});
}

fn render_audit_png_with_root(
    filename: &str,
    w: f32,
    h: f32,
    configure: impl FnOnce(&mut FolkApp) + 'static,
    after_warmup: impl FnOnce(&mut FolkRoot) + 'static,
) {
    let dir = audit_dir();
    let _ = fs::create_dir_all(&dir);
    let text_system = Arc::new(gpui_renderer_wgpu::CosmicTextSystem::new("Noto Sans"));
    let mut cx = gpui::HeadlessAppContext::with_platform(
        text_system,
        Arc::new(FolkAssets),
        || gpui_platform::current_headless_renderer(),
    );
    cx.update(|cx| register_folk_keybindings(cx));
    let win = cx
        .open_window(size(px(w), px(h)), |_, cx| {
            cx.new(|cx| {
                let mut cfg = Config::default();
                cfg.base_url = "http://127.0.0.1:1/v1".to_string();
                cfg.model = "Qwen4-35B-A3B".to_string();
                cfg.workdir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
                let mut app = FolkApp::new(cfg);
                let (ptx, prx) = std::sync::mpsc::channel();
                app.server.probe_tx = ptx;
                app.server.probe_rx = prx;
                app.server.probe_pending = false;
                app.demo.mode = true;
                app.server.ok = true;
                app.server.probed_once = true;
                app.server.next_auto_probe = Instant::now() + std::time::Duration::from_secs(60);
                app.server.ctx_window = 262_144;
                app.server.slots = 4;
                app.server.health = Some(ServerHealth {
                    is_basalt: true,
                    loaded: true,
                    loading: false,
                    starting: false,
                    asleep: false,
                    percent: None,
                    model: Some("Qwen4-35B-A3B".into()),
                    max_context: 262_144,
                    slots_total: Some(4),
                    slots_busy: None,
                });
                app.server.probed_models = vec![
                    ModelInfo {
                        id: "Qwen4-35B-A3B".into(),
                        context_length: 262_144,
                        slots: 4,
                        loaded: true,
                        asleep: false,
                        reasoning_efforts: vec!["low".into(), "high".into(), "xhigh".into()],
                        default_effort: Some("high".into()),
                    },
                    ModelInfo {
                        id: "Qwen3-Coder-30B-A3B".into(),
                        context_length: 131_072,
                        slots: 4,
                        loaded: false,
                        asleep: false,
                        reasoning_efforts: vec![],
                        default_effort: None,
                    },
                ];
                app.rp.open = true;
                app.rp.ctx_expanded = true;
                app.rp.ctx_tokens = 44_800;
                app.rp.ctx_measured = true;
                app.rp.ctx_breakdown = ContextBreakdown {
                    system_tokens: 2_600,
                    chat_tokens: 12_800,
                    tool_tokens: 25_800,
                    reasoning_tokens: 3_600,
                    prunable_count: 2,
                    prunable_tokens: 14_200,
                };
                app.last_timings = TurnTimings {
                    cache_n: 42_000,
                    prompt_n: 2_800,
                    predicted_n: 312,
                    prompt_per_second: 418.0,
                    predicted_per_second: 58.4,
                };
                app.git.status = Some(GitStatusSnapshot {
                    workdir: app.cfg.workdir.clone(),
                    branch: "gpui-rewrite".to_string(),
                    changed: vec![
                        ChangedFile {
                            rel: "src/gui/root.rs".into(),
                            status: "A".into(),
                            added: 512,
                            removed: 0,
                        },
                        ChangedFile {
                            rel: "src/gui/ui_kit/text_input.rs".into(),
                            status: "A".into(),
                            added: 1327,
                            removed: 0,
                        },
                        ChangedFile {
                            rel: "src/gui/right_panel/widget_ui/charts.rs".into(),
                            status: "M".into(),
                            added: 284,
                            removed: 42,
                        },
                        ChangedFile {
                            rel: "Cargo.toml".into(),
                            status: "M".into(),
                            added: 11,
                            removed: 6,
                        },
                    ],
                });
                configure(&mut app);
                FolkRoot::from_app(app, cx)
            })
        })
        .expect("open headless visual audit window");
    // Warmup frame populates prepaint bounds probes (anchored popovers) & scroll metrics.
    let _ = cx.capture_screenshot(win.into());
    cx.update(|cx| {
        let _ = win.update(cx, |root, _, cx| {
            after_warmup(root);
            cx.notify();
        });
    });
    let _ = cx.capture_screenshot(win.into());
    cx.update(|cx| {
        let _ = win.update(cx, |_, _, cx| cx.notify());
    });
    let img = cx
        .capture_screenshot(win.into())
        .expect("capture WGPU screenshot");
    assert!(img.width() >= w as u32 && img.height() >= h as u32);
    let out = dir.join(filename);
    img.save(&out).expect("save audit png");
}

fn seed_sidebar_threads(app: &mut FolkApp, active_first: bool) {
    let base = std::env::temp_dir().join("folk-audit-sessions");
    let s1 = base.join("s-gpui-port");
    let s2 = base.join("s-goal-worktree");
    let s3 = base.join("s-basalt-slots");
    app.default_project = FolkApp::canonical_project_key(&app.cfg.workdir);
    app.sessions = vec![
        (
            s1.clone(),
            "Port folk-gui to Zed's standalone GPUI 0.3.0".into(),
            "2m".into(),
        ),
        (
            s2,
            "Ship /goal autonomous worktree loop".into(),
            "1h".into(),
        ),
        (
            s3,
            "Add Basalt slot probing & subagents overview".into(),
            "3h".into(),
        ),
    ];
    if active_first {
        app.cfg.session_dir = Some(s1);
        app.side.active_draft = None;
    }
}

fn seed_rich_conversation(app: &mut FolkApp) {
    seed_sidebar_threads(app, true);
    app.theme_ui.chat_max_w = 736.0;
    app.lines = vec![
        "You: Check how T3 Code structures its composer, minimap, and floating scrollbars.".into(),
        "--- final ---\nT3 uses a 736px (`46rem`) centered reading lane, a 103px raised composer card with a 36px circular Send button, a left-edge fisheye prompt minimap, and slim 6px floating scrollbars.".into(),
        "@turn Done · 1 tool · 0.9s · 64.0 tok/s".into(),
        "You: Audit the existing egui layout jitter and idle repaint CPU usage before migrating.".into(),
        "--- final ---\nAudited `src/gui/`: immediate-mode `ScrollArea` height feedback causes 1-frame `Shift+Enter` jumps, and timer repaints burn 2–5% CPU while idle. Moving to GPUI `0.3.0` eliminates both.".into(),
        "@turn Done · 3 tools · 1.4s · 61.2 tok/s".into(),
        "You: Port folk-gui to Zed's standalone GPUI 0.3.0 with hardware-accelerated charts and zero idle CPU.".into(),
        "$ rg -n \"PathBuilder\" src/gui/".into(),
        "> src/gui/right_panel/widget_ui/charts.rs:198\nsrc/gui/ui_kit/controls.rs:285".into(),
        "thinking: Checking WGPU headless rendering and CosmicText shaping for multiline Shift+Enter without frame flicker.".into(),
        "@subagent 2 workers\n=== [s1] theme-porter ===\nPorted all 4 dual-mode palettes and custom theme JSON loader to gpui::Hsla.\n=== [s2] widget-charts ===\nBuilt GPU canvas gauges, area/bar charts, and theme-aware SVG renderer.".into(),
        "--- final ---\nMigrated `folk-gui` onto **GPUI 0.3.0** (`WGPU` + `CosmicText`) while keeping the `folk` CLI binary 100% std-only.\n\n### What improved\n- **Zero idle CPU** — `RepaintWake` bridges worker threads directly into GPUI's async executor.\n- **Zero `Shift+Enter` flicker** — two-pass `request_measured_layout` sizes the multiline composer synchronously.\n- **GPU native widgets** — 240° arc gauges, area/bar charts, and theme-aware SVGs paint directly via `PathBuilder`.\n\n```rust\nlet mut pb = PathBuilder::stroke(px(2.0));\npb.move_to(p0);\npb.line_to(p1);\nwindow.paint_path(pb.build()?, t.link);\n```\n\n| Subsystem | Previous | GPUI 0.3.0 |\n| --- | --- | --- |\n| Idle CPU | 2–5% repaint loop | **0.0%** event-driven |\n| Shift+Enter | 1-frame height jump | **Single-pass exact** |\n| Charts & Gauges | CPU tessellation | **GPU PathBuilder** |".into(),
        "@turn Done · 2 tools · 2.1s · 58.4 tok/s".into(),
    ];
}

#[test]
fn audit_01_workspace_dark_and_light() {
    render_audit_png("01_workspace_dark.png", 1440.0, 900.0, |app| {
        app.apply_theme("storm-slate", Appearance::Dark, false);
        seed_rich_conversation(app);
        app.toast("Connected to Basalt · 4 slots", false);
    });
    render_audit_png("02_workspace_light.png", 1440.0, 900.0, |app| {
        app.apply_theme("storm-slate", Appearance::Light, false);
        seed_rich_conversation(app);
    });
}

#[test]
fn audit_02_streaming_goal_and_subagents() {
    let sd = std::env::temp_dir().join(format!("folk-audit-goal-{}", std::process::id()));
    let _ = fs::create_dir_all(&sd);
    let mut goal = GoalState::new(
        "Migrate folk-gui to GPUI 0.3.0 and verify all views visually".into(),
        "cargo test".into(),
        true,
    );
    goal.status = GoalStatus::Running;
    goal.phase = "implement".into();
    goal.iteration = 2;
    goal.worktree_path = Some(sd.join(GOAL_WORKTREE_NAME).display().to_string());
    goal.isolated = true;
    goal.criteria = vec![
        GoalCriterion {
            id: "c1".into(),
            text: "Zero-flicker multiline composer with Shift+Enter & image paste".into(),
            status: CriterionStatus::Pass,
            evidence: "src/gui/ui_kit/text_input.rs:410".into(),
        },
        GoalCriterion {
            id: "c2".into(),
            text: "GPU PathBuilder gauges, charts, and SVG widget rendering".into(),
            status: CriterionStatus::Pass,
            evidence: "src/gui/right_panel/widget_ui/charts.rs:165".into(),
        },
        GoalCriterion {
            id: "c3".into(),
            text: "Visual audit passes across dark/light themes & modals".into(),
            status: CriterionStatus::Pending,
            evidence: String::new(),
        },
    ];
    let _ = agent::save_goal_state(&sd, &goal);
    let _ = fs::write(
        sd.join("plan.json"),
        r#"[
            {"goal":"Port theme palettes & SVG icon assets","status":"done"},
            {"goal":"Build GPUI sidebar, header, markdown & composer","status":"done"},
            {"goal":"Inspect 2x Retina WGPU visual audit screenshots","status":"in_progress"}
        ]"#,
    );

    let sd_clone = sd.clone();
    for (fname, appearance) in [
        ("03_live_goal_subagents.png", Appearance::Dark),
        ("03b_live_working_steer_light.png", Appearance::Light),
    ] {
        let sd_run = sd_clone.clone();
        render_audit_png(fname, 1440.0, 900.0, move |app| {
            app.apply_theme("storm-slate", appearance, false);
            app.cfg.session_dir = Some(sd_run.clone());
            app.lines = vec![
                "You: /goal Migrate folk-gui to GPUI 0.3.0 and verify all views visually".into(),
                "@steer Focus on light-mode contrast and spacing in the right panel first".into(),
                "@subagent parallel (1): worker\n=== [1] worker ===\nVerified 4-slot KV affinity and clean worktree diff.\n[worktree kept: /tmp/wt-sub]".into(),
            ];
            app.rp.ctx_expanded = false;
            app.rp
                .expanded_subagent_rows
                .insert("hist:2:0:worker".into());
            let (_tx, rx) = std::sync::mpsc::channel();
            let (stx, _srx) = std::sync::mpsc::channel();
            app.runs.insert(
                sd_run,
                ActiveRun {
                    rx,
                    steer_tx: stx,
                    pending_steers: vec!["Also double-check header chip truncation at 1024px".into()],
                    is_goal: false,
                    cancel: Arc::new(AtomicBool::new(false)),
                    started: Instant::now() - std::time::Duration::from_secs(14),
                    partial: "Running final visual verification pass across dark and light palettes, GPU native widgets, and modal overlays...".into(),
                    reasoning: "Comparing Storm Slate Dark contrast ratios and inspecting widget chart bounds at narrow and wide widths.".into(),
                    live_tool_cmd: Some("cargo test --bin folk-gui visual_audit".into()),
                    live_tool_out: "running 5 tests\ntest audit_01_workspace_dark_and_light ... ok".into(),
                    live_status: Some("Pass 2 · verifying visual audit".into()),
                    live_subagents: vec![
                        LiveSubagent {
                            role: "ui-auditor".into(),
                            task: "Inspect dark & light contrast".into(),
                            worktree: true,
                            slot_id: Some(1),
                            status: SubagentState::Running,
                            detail: "Checking right-panel widget margins and header truncation".into(),
                            steps: 4,
                            started: Instant::now(),
                            finished_secs: None,
                        },
                        LiveSubagent {
                            role: "chart-verifier".into(),
                            task: "Verify arc gauge & area chart bounds".into(),
                            worktree: false,
                            slot_id: Some(2),
                            status: SubagentState::Done,
                            detail: "All 3 chart types render cleanly at 2x HiDPI".into(),
                            steps: 3,
                            started: Instant::now(),
                            finished_secs: Some(6),
                        },
                    ],
                    active_delegate_header: None,
                    turn_count: 2,
                    tok_chars: 240,
                    first_tok_at: Some(Instant::now()),
                    last_tok_s: Some(61.2),
                    ctx_tokens: 44_800,
                    ctx_measured: true,
                    last_prompt_tokens: None,
                    ctx_breakdown: app.rp.ctx_breakdown,
                    last_timings: app.last_timings.clone(),
                    lines_cache: vec![],
                    queued: vec![("Polish any spacing issues found in audit".into(), vec![])],
                    last_prompt: "/goal".into(),
                    pending_question: None,
                    pending_oracle: None,
                    pending_bash: None,
                },
            );
            app.live_thinking_open = true;
        });
    }
    let _ = fs::remove_dir_all(&sd);
}

#[test]
fn audit_03_gpu_native_widgets() {
    render_audit_png("04_gpu_widgets_dark.png", 1440.0, 900.0, |app| {
        app.apply_theme("storm-slate", Appearance::Dark, false);
        seed_sidebar_threads(app, false);
        app.rp.ctx_expanded = false;
        let gpu_widget = json::parse(
            r#"{
                "id":"local-inference",
                "name":"Local inference",
                "kind":"ui",
                "project":"",
                "view":{
                    "version":1,"type":"column","gap":8,
                    "children":[
                        {"type":"row","gap":12,"align":"center","children":[
                            {"type":"gauge","value":18.4,"max":24,"style":"arc","size":104,"thickness":8,"label":"VRAM","value_text":"18.4 GB","sublabel":"77% of 24","warn_at":75,"danger_at":90,"ticks":true},
                            {"type":"column","gap":4,"children":[
                                {"type":"badge","text":"RTX 4090","tone":"accent"},
                                {"type":"kv","label":"GPU load","value":"84%"},
                                {"type":"kv","label":"Temp","value":"68°C","dot":"ok"},
                                {"type":"kv","label":"Speed","value":"58 tok/s"}
                            ]}
                        ]},
                        {"type":"chart","style":"area","label":"Tokens / sec","height":58,"values":[42,48,51,49,55,58,61,57,59,62,58,60]},
                        {"type":"progress","label":"Memory split","segments":[
                            {"label":"Weights","value":14.2,"tone":"accent"},
                            {"label":"KV cache","value":4.2,"tone":"ok"},
                            {"label":"Free","value":5.6,"tone":"muted"}
                        ]}
                    ]
                }
            }"#,
        )
        .unwrap();
        let commits_widget = json::parse(
            r#"{
                "id":"recent-commits",
                "name":"Recent commits",
                "kind":"list",
                "project":"",
                "cmd":"echo ok"
            }"#,
        )
        .unwrap();
        app.rp.custom = vec![gpu_widget, commits_widget];
        app.rp.list_cache.insert(
            "recent-commits".into(),
            (
                Instant::now(),
                true,
                "a91f4c2 (HEAD -> gpui-rewrite) Port right panel & GPU charts\n07593f4 Ship /goal autonomous worktree loop\nc412be0 Add Basalt slot probing & subagents overview".into(),
            ),
        );
        app.rp.tab = RpTab::Overview;
        // Show Empty State in center simultaneously so we inspect both Empty State + GPU Widgets!
        app.lines.clear();
    });
}

#[test]
fn audit_04_changes_file_viewer_and_popovers() {
    render_audit_png("05_changes_and_diff_viewer.png", 1440.0, 900.0, |app| {
        app.apply_theme("storm-slate", Appearance::Dark, false);
        app.rp.tab = RpTab::Changes;
        let sd = PathBuf::from("/tmp/audit-wt-session");
        app.cfg.session_dir = Some(sd.clone());
        app.git.session_artifacts_cache = Some((
            sd,
            Instant::now(),
            vec![WorktreeItem {
                name: GOAL_WORKTREE_NAME.into(),
                path: PathBuf::from("/tmp/wt-goal"),
                changed_files: 4,
            }],
            vec![],
        ));
        app.open_patch_view(
            "src/gui/right_panel/widget_ui/charts.rs",
            "@@ -188,6 +188,9 @@\n let (start_a, total_sweep) = if is_ring {\n     (-FRAC_PI_2, TAU)\n } else {\n-    (PI * 0.75, TAU * 0.75)\n+    // 240-deg crisp open-bottom arc\n+    (PI * 5.0 / 6.0, TAU * (240.0 / 360.0))\n };\n paint_arc(window, start_a, total_sweep, thickness, track_col);\n".into(),
        );
    });

    render_audit_png("06_model_popover_dark.png", 1440.0, 900.0, |app| {
        app.apply_theme("storm-slate", Appearance::Dark, false);
        seed_rich_conversation(app);
        app.composer.model_menu_open = true;
    });

    render_audit_png("17_files_tree_and_find.png", 1440.0, 900.0, |app| {
        app.apply_theme("storm-slate", Appearance::Dark, false);
        seed_rich_conversation(app);
        app.rp.tab = RpTab::Files;
        app.side.expanded.insert("src".into());
        app.side.expanded.insert("src/gui".into());
        app.thread_find.open = true;
        app.thread_find.query = "GPUI".into();
        app.thread_find.idx = 0;
        app.thread_find.scroll_to = true;
    });

    render_audit_png("15_empty_state_loop_popover.png", 1440.0, 900.0, |app| {
        app.apply_theme("storm-slate", Appearance::Dark, false);
        seed_sidebar_threads(app, false);
        app.lines.clear();
        app.rp.ctx_tokens = 0;
        app.rp.ctx_measured = false;
        app.rp.ctx_breakdown = ContextBreakdown::default();
        app.last_timings = TurnTimings::default();
        app.cfg.loop_cfg.mode = LoopMode::Deep;
        app.composer.loop_menu_open = true;
    });

    render_audit_png("18_project_picker_no_project.png", 1440.0, 900.0, |app| {
        app.apply_theme("storm-slate", Appearance::Dark, false);
        seed_sidebar_threads(app, false);
        app.projects = vec![
            "/home/pengusz".into(),
            app.cfg.workdir.display().to_string(),
            "/home/pengusz/Projects/F-15C".into(),
        ];
        app.lines.clear();
        app.rp.ctx_tokens = 0;
        app.rp.ctx_measured = false;
        app.rp.ctx_breakdown = ContextBreakdown::default();
        app.last_timings = TurnTimings::default();
        app.picker.open = true;
        app.picker.sel = None;
    });

    render_audit_png("19_no_project_empty_and_sidebar.png", 1440.0, 900.0, |app| {
        app.apply_theme("storm-slate", Appearance::Dark, false);
        seed_sidebar_threads(app, false);
        app.projects = vec![
            "/home/pengusz".into(),
            app.cfg.workdir.display().to_string(),
            "/home/pengusz/Projects/F-15C".into(),
        ];
        let np_dir = std::env::temp_dir().join("folk-audit-no-proj-thread");
        let _ = std::fs::create_dir_all(&np_dir);
        crate::gui::persistence::write_session_meta_no_project(&np_dir, "Quick Rust lifetime notes");
        app.sessions
            .insert(0, (np_dir, "Quick Rust lifetime notes".into(), "4m".into()));
        let _ = app.open_new_no_project_thread();
        app.side
            .expanded_projects
            .insert(crate::gui::persistence::NO_PROJECT_KEY.to_string());
        app.rp.tab = RpTab::Files;
    });
}

#[test]
fn audit_05_modals_and_settings() {
    render_audit_png("07_settings_appearance.png", 1440.0, 900.0, |app| {
        app.apply_theme("storm-slate", Appearance::Dark, false);
        seed_rich_conversation(app);
        app.open_settings();
        app.settings.tab = 2;
    });

    render_audit_png("13_settings_appearance_light.png", 1440.0, 900.0, |app| {
        app.apply_theme("storm-slate", Appearance::Light, false);
        seed_rich_conversation(app);
        app.open_settings();
        app.settings.tab = 2;
    });

    render_audit_png("11_settings_model_dark.png", 1440.0, 900.0, |app| {
        app.apply_theme("storm-slate", Appearance::Dark, false);
        seed_rich_conversation(app);
        app.open_settings();
        app.settings.tab = 0;
    });

    render_audit_png_with_root(
        "16_settings_oracle_picker.png",
        1440.0,
        900.0,
        |app| {
            app.apply_theme("storm-slate", Appearance::Dark, false);
            seed_rich_conversation(app);
            app.cfg.oracle.mode = "confirm".into();
            app.cfg.oracle.model = "opencode-go/deepseek-v4.1-flash#high".into();
            app.cfg.oracle.agent = "plan".into();
            app.oracle.probed_once = true;
            app.oracle.catalog = Some(OpenCodeCatalog {
                version: "1.3.4".into(),
                default_model: Some("anthropic/claude-sonnet-4-6".into()),
                models: vec![
                    OpenCodeModelInfo {
                        slug: "anthropic/claude-opus-4-6".into(),
                        name: "Claude Opus 4.6".into(),
                        provider: "Anthropic".into(),
                        variants: vec!["low".into(), "medium".into(), "high".into(), "xhigh".into()],
                        is_default: false,
                        deprecated: false,
                    },
                    OpenCodeModelInfo {
                        slug: "anthropic/claude-sonnet-4-6".into(),
                        name: "Claude Sonnet 4.6".into(),
                        provider: "Anthropic".into(),
                        variants: vec!["low".into(), "high".into()],
                        is_default: true,
                        deprecated: false,
                    },
                    OpenCodeModelInfo {
                        slug: "opencode-go/deepseek-v4.1-flash".into(),
                        name: "DeepSeek V4.1 Flash".into(),
                        provider: "OpenCode Go".into(),
                        variants: vec!["low".into(), "high".into()],
                        is_default: false,
                        deprecated: false,
                    },
                    OpenCodeModelInfo {
                        slug: "openai/gpt-5.4".into(),
                        name: "GPT-5.4".into(),
                        provider: "OpenAI".into(),
                        variants: vec!["low".into(), "medium".into(), "high".into()],
                        is_default: false,
                        deprecated: false,
                    },
                ],
                agents: vec![
                    OpenCodeAgentInfo {
                        id: "plan".into(),
                        name: "plan".into(),
                        mode: "primary".into(),
                        read_only: true,
                    },
                    OpenCodeAgentInfo {
                        id: "explore".into(),
                        name: "explore".into(),
                        mode: "subagent".into(),
                        read_only: true,
                    },
                ],
            });
            app.open_settings();
            app.settings.tab = 0;
        },
        |root| {
            root.scroll_settings
                .set_offset(gpui::point(px(0.0), px(-560.0)));
            root.app.oracle.picker_open = true;
            root.app.oracle.picker_sel = root.initial_oracle_picker_sel();
        },
    );

    render_audit_png_with_root(
        "20_settings_web_searxng.png",
        1440.0,
        900.0,
        |app| {
            app.apply_theme("storm-slate", Appearance::Dark, false);
            seed_rich_conversation(app);
            app.cfg.search_provider = "searxng".into();
            app.cfg.search_url = folk::agent::DEFAULT_SEARXNG_URL.into();
            app.searxng.probed_once = true;
            app.searxng.status = Some(folk::agent::SearxngStatus {
                installed: true,
                running: true,
                managed_pid: Some(42108),
                url: folk::agent::DEFAULT_SEARXNG_URL.into(),
            });
            app.open_settings();
            app.settings.tab = 0;
        },
        |root| {
            root.scroll_settings
                .set_offset(gpui::point(px(0.0), px(-900.0)));
        },
    );

    render_audit_png("14_settings_projects_dark.png", 1440.0, 900.0, |app| {
        app.apply_theme("storm-slate", Appearance::Dark, false);
        seed_rich_conversation(app);
        let wd = app.cfg.workdir.display().to_string();
        app.projects = vec![
            "/home/pengusz".into(),
            wd.clone(),
            "/home/pengusz/Projects/F-15C".into(),
        ];
        app.default_project = wd;
        app.open_settings();
        app.settings.tab = 1;
    });

    render_audit_png("12_workspace_scaled_125.png", 1440.0, 900.0, |app| {
        app.apply_theme("storm-slate", Appearance::Dark, false);
        app.theme_ui.ui_scale = 1.25;
        seed_rich_conversation(app);
    });

    render_audit_png("08_palette_and_goal_modal.png", 1440.0, 900.0, |app| {
        app.apply_theme("storm-slate", Appearance::Dark, false);
        seed_rich_conversation(app);
        app.open_goal_modal(Some(
            "Add live GPU VRAM sparkline widget with 5s polling and verify in light/dark themes".into(),
        ));
    });

    render_audit_png("09_widget_editor_preview.png", 1440.0, 900.0, |app| {
        app.apply_theme("storm-slate", Appearance::Dark, false);
        app.open_new_widget_modal();
        app.widget_editor.name = "GPU & VRAM".into();
        app.widget_editor.spec = GPU_VRAM_LAYOUT.into();
        app.widget_editor.test_output = Some((
            true,
            r#"{"name":"RTX 4090","used_gb":16.2,"total_gb":24,"pct":68,"util":72,"temp":64,"temp_tone":"ok","power":285}"#.into(),
        ));
        let _ = SYSTEM_LAYOUT;
    });

    render_audit_png("10_narrow_responsive_light.png", 960.0, 720.0, |app| {
        app.apply_theme("dresden-lantern", Appearance::Light, false);
        seed_rich_conversation(app);
        app.composer.input = "/".into();
    });
}

#[test]
fn audit_narrow_goal_steps() {
    let sd = std::env::temp_dir().join(format!("folk-audit-narrow-goal-{}", std::process::id()));
    let mut goal = GoalState::new(
        "Review the search service and check that it restarts after a network interruption.".into(),
        String::new(),
        false,
    );
    goal.status = GoalStatus::Paused;
    goal.criteria = vec![
        GoalCriterion {
            id: "C1".into(),
            text: "Keep long paths readable when the workspace panel is narrow.".into(),
            status: CriterionStatus::Pass,
            evidence: "src/agent/tools/web/fixtures/a_very_long_directory_name_without_any_spaces/lookup.rs:128".into(),
        },
        GoalCriterion {
            id: "C2".into(),
            text: "Restart the managed search service and verify the first result.".into(),
            status: CriterionStatus::Fail,
            evidence: "The local endpoint did not respond before the timeout.".into(),
        },
    ];
    agent::save_goal_state(&sd, &goal).unwrap();
    fs::write(sd.join("plan.json"), r#"[{"goal":"Recheck the new install using an isolated profile and a long search query.","status":"pending"}]"#).unwrap();
    let session = sd.clone();
    render_audit_png("goal_narrow.png", 650.0, 800.0, move |app| {
        app.side.open = false;
        app.cfg.session_dir = Some(session);
        app.rp.ctx_expanded = false;
        app.rp.tasks_collapsed = false;
        app.rp.width = Some(270.0);
    });
    fs::remove_dir_all(sd).unwrap();
}

#[test]
fn audit_20_context_sidebar_high_pressure_and_estimated() {
    render_audit_png("20_context_sidebar_high_dark.png", 1440.0, 900.0, |app| {
        app.apply_theme("storm-slate", Appearance::Dark, false);
        seed_rich_conversation(app);
        app.rp.ctx_expanded = true;
        app.rp.ctx_tokens = 204_500;
        app.rp.ctx_measured = true;
        app.rp.ctx_breakdown = ContextBreakdown {
            system_tokens: 4_200,
            chat_tokens: 52_800,
            tool_tokens: 113_100,
            reasoning_tokens: 34_400,
            prunable_count: 6,
            prunable_tokens: 68_200,
        };
    });
    render_audit_png("21_context_sidebar_est_light.png", 1440.0, 900.0, |app| {
        app.apply_theme("storm-slate", Appearance::Light, false);
        seed_rich_conversation(app);
        app.rp.ctx_expanded = true;
        app.rp.ctx_tokens = 136_300;
        app.rp.ctx_measured = false;
        app.rp.ctx_breakdown = ContextBreakdown {
            system_tokens: 4_200,
            chat_tokens: 52_800,
            tool_tokens: 44_900,
            reasoning_tokens: 34_400,
            prunable_count: 0,
            prunable_tokens: 0,
        };
        app.last_timings = TurnTimings::default();
    });
}

#[test]
fn audit_22_floating_detached_widgets() {
    let seed_floating = |app: &mut FolkApp| {
        seed_rich_conversation(app);
        let gpu_widget = json::parse(
            r#"{
                "id":"float-gpu",
                "name":"GPU & VRAM",
                "kind":"ui",
                "project":"",
                "view":{
                    "version":1,"type":"column","gap":8,
                    "children":[
                        {"type":"row","gap":12,"align":"center","children":[
                            {"type":"gauge","value":16.2,"max":24,"style":"arc","size":96,"thickness":7.5,"label":"VRAM","value_text":"16.2 GB","sublabel":"68% of 24","warn_at":75,"danger_at":90,"ticks":true},
                            {"type":"column","gap":4,"children":[
                                {"type":"badge","text":"RTX 4090","tone":"accent"},
                                {"type":"kv","label":"GPU load","value":"72%"},
                                {"type":"kv","label":"Temp","value":"64°C","dot":"ok"},
                                {"type":"kv","label":"Power","value":"285 W"}
                            ]}
                        ]},
                        {"type":"chart","style":"area","label":"Decode tok/s","height":54,"values":[48,52,55,54,59,61,60,61.4,63,62]}
                    ]
                }
            }"#,
        )
        .unwrap();
        let notes_widget = json::parse(
            r#"{
                "id":"float-notes",
                "name":"Scratch checklist",
                "kind":"text",
                "project":"",
                "content":"- Detach from right panel\n- Drag title bar anywhere\n- Resize from edges or corner grip\n- Double-click corner to auto-fit\n- Dock back with one click"
            }"#,
        )
        .unwrap();
        app.rp.custom = vec![gpu_widget, notes_widget];
        app.rp.floating_widgets.clear();
        app.rp.floating_widgets.insert(
            "float-gpu".into(),
            crate::gui::persistence::FloatingWidgetLayout {
                x: 684.0,
                y: 66.0,
                w: 344.0,
                h: 0.0,
                z: 2,
            },
        );
        app.rp.floating_widgets.insert(
            "float-notes".into(),
            crate::gui::persistence::FloatingWidgetLayout {
                x: 348.0,
                y: 472.0,
                w: 310.0,
                h: 196.0,
                z: 1,
            },
        );
        app.rp.next_widget_z = 3;
    };

    render_audit_png("22_floating_widgets_dark.png", 1440.0, 900.0, move |app| {
        app.apply_theme("storm-slate", Appearance::Dark, false);
        seed_floating(app);
    });
    render_audit_png("23_floating_widgets_light.png", 1440.0, 900.0, move |app| {
        app.apply_theme("storm-slate", Appearance::Light, false);
        seed_floating(app);
        // Also verify floating widget stays visible when right panel is closed!
        app.rp.open = false;
    });
}

#[test]
fn audit_12_t3_question_and_approval_banners() {
    use folk::agent::{DestructiveCommand, UserQuestionOption, UserQuestionRequest};

    // 1. Dark single-select question matching the exact long prompt that previously overflowed.
    render_audit_png("24_ask_user_t3_dark.png", 1440.0, 900.0, |app| {
        app.apply_theme("storm-slate", Appearance::Dark, false);
        seed_rich_conversation(app);
        app.demo.question = Some((
            UserQuestionRequest {
                header: "Question".into(),
                question: "How should I proceed? (The advisor confirmed steps 6-7 are premature — the uncertainty evidence doesn't cover the PTBI panels, so we should sequence the `13b-2X` second reader and decision memo before chartering EGC-4.)".into(),
                options: vec![
                    UserQuestionOption {
                        label: "Follow the recommended sequence".into(),
                        description: "Start the 13b-2X second reader now (autonomous), prepare the decision memo, then charter EGC-4 as evidence hardening (not steps 6-7).".into(),
                    },
                    UserQuestionOption {
                        label: "Just do the 13b-2X second reader".into(),
                        description: "Close the one closable residual now; hold everything else until you decide.".into(),
                    },
                    UserQuestionOption {
                        label: "Answer the 4 decisions first".into(),
                        description: "You'll answer the decision-memo questions now, then I sequence from there.".into(),
                    },
                    UserQuestionOption {
                        label: "Something else".into(),
                        description: "Tell me the direction you want.".into(),
                    },
                ],
                multi_select: false,
            },
            vec![true, false, false, false],
            String::new(),
        ));
    });

    // 2. Light multi-select question with checked boxes and custom composer note.
    render_audit_png("25_ask_user_multi_light.png", 1440.0, 900.0, |app| {
        app.apply_theme("storm-slate", Appearance::Light, false);
        seed_rich_conversation(app);
        app.demo.question = Some((
            UserQuestionRequest {
                header: "Validation scope".into(),
                question: "Which verification checks should run before we package `folk-0.2.0-47`?".into(),
                options: vec![
                    UserQuestionOption {
                        label: "Rust compiler strict checks".into(),
                        description: "Run cargo check --all-targets with -D warnings and verify std-only folk CLI.".into(),
                    },
                    UserQuestionOption {
                        label: "Headless 2x GPU visual audit".into(),
                        description: "Render dark and light screenshots for banners, widgets, and sidebar.".into(),
                    },
                    UserQuestionOption {
                        label: "Clean Arch package build".into(),
                        description: "Build folk-0.2.0-47-x86_64.pkg.tar.zst with makepkg.".into(),
                    },
                ],
                multi_select: true,
            },
            vec![true, true, false],
            String::new(),
        ));
    });

    // 3. Destructive Bash confirmation banner + long toast wrapping (zero left slop border, zero overflow).
    render_audit_png("26_approval_banners_dark.png", 1440.0, 900.0, |app| {
        app.apply_theme("storm-slate", Appearance::Dark, false);
        seed_rich_conversation(app);
        app.demo.bash_confirm = Some(DestructiveCommand {
            command: "git reset --hard origin/main && rm -rf target/tmp-artifacts/stale-cache-directory-with-a-very-long-name".into(),
            reason: "Destructive history reset and recursive directory removal in the active checkout that cannot be undone automatically.".into(),
        });
        app.toast(
            "Saved workspace layout and verified long toast wrapping across narrow bounds without clipping",
            false,
        );
    });
}

#[test]
fn audit_27_terminal_drawer_and_attach_picker() {
    let sample_term_bytes = concat!(
        "\x1b[1;36mpengusz@folk\x1b[0m:\x1b[1;34m~/ssd2/test/folk\x1b[0m (\x1b[32mmain\x1b[0m) $ cargo test --lib\r\n",
        "   \x1b[1;32mCompiling\x1b[0m folk v0.2.0 (/home/pengusz/ssd2/test/folk)\r\n",
        "    \x1b[1;32mFinished\x1b[0m `test` profile [unoptimized + debuginfo] target(s) in 4.12s\r\n",
        "     \x1b[1;32mRunning\x1b[0m unittests src/lib.rs\r\n",
        "\r\n",
        "test agent::budget::tests::overflow_recovery_fits_output_tokens ... \x1b[32mok\x1b[0m\r\n",
        "test agent::tools::tests::smart_prune_archives_bulky_outputs ... \x1b[32mok\x1b[0m\r\n",
        "test agent::leases::tests::sessions_and_inference_have_independent_lifetimes ... \x1b[32mok\x1b[0m\r\n",
        "\r\n",
        "test result: \x1b[1;32mok\x1b[0m. 218 passed; 0 failed; 1 ignored; finished in 6.84s\r\n",
        "\x1b[1;36mpengusz@folk\x1b[0m:\x1b[1;34m~/ssd2/test/folk\x1b[0m (\x1b[32mmain\x1b[0m) $ git status -sb\r\n",
        "\x1b[32m##\x1b[0m main...origin/main [ahead 13]\r\n",
        "\x1b[1;36mpengusz@folk\x1b[0m:\x1b[1;34m~/ssd2/test/folk\x1b[0m (\x1b[32mmain\x1b[0m) $ "
    );

    // 1. Dark workspace with T3-style integrated bottom terminal drawer open.
    render_audit_png("27_terminal_drawer_dark.png", 1440.0, 900.0, move |app| {
        app.apply_theme("storm-slate", Appearance::Dark, false);
        seed_rich_conversation(app);
        let key = app.active_terminal_key();
        let cwd = app.cfg.workdir.clone();
        app.terminal.height = 264.0;
        app.terminal
            .insert_synthetic(&key, cwd, "zsh", 13, 96, sample_term_bytes.as_bytes());
    });

    // 2. Light workspace with right panel hidden (top-header terminal toggle active) & scrollback jump pill.
    render_audit_png("28_terminal_drawer_light.png", 1440.0, 900.0, move |app| {
        app.apply_theme("storm-slate", Appearance::Light, false);
        seed_rich_conversation(app);
        app.rp.open = false;
        let key = app.active_terminal_key();
        let cwd = app.cfg.workdir.clone();
        let mut long_buf = String::new();
        for i in 1..=36 {
            long_buf.push_str(&format!("\x1b[2m[{i:02}]\x1b[0m building step {i} ... \x1b[32mok\x1b[0m\r\n"));
        }
        long_buf.push_str(sample_term_bytes);
        app.terminal.height = 250.0;
        app.terminal
            .insert_synthetic(&key, cwd, "zsh", 14, 112, long_buf.as_bytes());
        if let Some(s) = app.terminal.entry(&key).and_then(|e| e.session.as_ref()) {
            s.scroll_by(12);
        }
    });

    // 3. In-app multi-select Attachment Picker (Dark, Workspace search mode).
    render_audit_png("29_attach_picker_dark.png", 1440.0, 900.0, |app| {
        app.apply_theme("storm-slate", Appearance::Dark, false);
        seed_rich_conversation(app);
        app.open_attach_picker();
        app.rp.file_index = vec![
            "src/gui/terminal/pty.rs".into(),
            "src/gui/terminal/view.rs".into(),
            "src/gui/terminal/keymap.rs".into(),
            "src/gui/modals/attach_picker.rs".into(),
            "src/gui/right_panel/overview.rs".into(),
            "src/gui/root.rs".into(),
            "README.md".into(),
            "Cargo.toml".into(),
        ];
        app.rp.file_index_root = Some(app.cfg.workdir.clone());
        app.rp.file_index_at = Some(Instant::now());
        app.attach_picker.browse_mode = false;
        app.attach_picker.query = "src/gui".into();
        app.attach_picker.sel = 1;
        app.attach_picker
            .selected
            .push(app.cfg.workdir.join("src/gui/terminal/pty.rs"));
        app.attach_picker
            .selected
            .push(app.cfg.workdir.join("src/gui/modals/attach_picker.rs"));
    });

    // 4. In-app Attachment Picker (Light, Folders browse mode with quick-jump places).
    render_audit_png("30_attach_picker_folders_light.png", 1440.0, 900.0, |app| {
        app.apply_theme("storm-slate", Appearance::Light, false);
        seed_rich_conversation(app);
        app.open_attach_picker();
        app.attach_picker.browse_mode = true;
        app.attach_picker.sel = 2;
    });
}

/// Regenerates crisp 2x Retina showcase frames for `README.md` (`assets/`).
/// Run with:
/// `FOLK_AUDIT_DIR=/tmp/folk-showcase VK_DRIVER_FILES=/usr/share/vulkan/icd.d/lvp_icd.json cargo test --offline --bin folk-gui render_readme_showcase_assets -- --ignored --nocapture`
#[test]
#[ignore]
fn render_readme_showcase_assets() {
    use crate::gui::persistence::write_session_meta_title;

    let root = std::env::temp_dir().join(format!("folk-readme-showcase-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let p_kestrel = root.join("kestrel");
    let p_harbor = root.join("harbor");
    let p_forge = root.join("forge");
    let sessions_root = root.join(".sessions");
    for d in [&p_kestrel, &p_harbor, &p_forge, &sessions_root] {
        fs::create_dir_all(d).unwrap();
    }

    let make_session = |slug: &str, cwd: &std::path::Path, title: &str| -> PathBuf {
        let d = sessions_root.join(slug);
        fs::create_dir_all(&d).unwrap();
        write_session_meta_title(&d, cwd, title);
        d
    };

    let s_k1 = make_session("k1", &p_kestrel, "Fix streaming body backpressure");
    let s_k2 = make_session("k2", &p_kestrel, "Add zstd response decoding");
    let s_k3 = make_session("k3", &p_kestrel, "Bench HTTP/2 connection pool");
    let s_h1 = make_session("h1", &p_harbor, "Sync offline edits on reconnect");
    let s_h2 = make_session("h2", &p_harbor, "Throttle background index sync");
    let s_h3 = make_session("h3", &p_harbor, "Drop stale lockfiles on startup");
    let s_f1 = make_session("f1", &p_forge, "Build local inference monitor widget");
    let s_f2 = make_session("f2", &p_forge, "Switch parser arena to bump alloc");

    let all_sessions = vec![
        (s_k1.clone(), "Fix streaming body backpressure".into(), "now".into()),
        (s_k2.clone(), "Add zstd response decoding".into(), "42m".into()),
        (s_k3.clone(), "Bench HTTP/2 connection pool".into(), "4h".into()),
        (s_h1.clone(), "Sync offline edits on reconnect".into(), "now".into()),
        (s_h2.clone(), "Throttle background index sync".into(), "34m".into()),
        (s_h3.clone(), "Drop stale lockfiles on startup".into(), "3h".into()),
        (s_f1.clone(), "Build local inference monitor widget".into(), "now".into()),
        (s_f2.clone(), "Switch parser arena to bump alloc".into(), "1h".into()),
    ];

    fn seed_showcase_projects(
        app: &mut FolkApp,
        sessions: Vec<(PathBuf, String, String)>,
        active_proj: &PathBuf,
        active_sess: Option<&PathBuf>,
        branch: &str,
        changed: Vec<ChangedFile>,
        order: &[&PathBuf],
    ) {
        app.cfg.workdir = active_proj.clone();
        app.projects = order
            .iter()
            .map(|p| FolkApp::canonical_project_key(p))
            .collect();
        app.default_project = FolkApp::canonical_project_key(active_proj);
        app.side.expanded_projects.clear();
        app.side
            .expanded_projects
            .insert(FolkApp::canonical_project_key(active_proj));
        app.sessions = sessions;
        app.cfg.session_dir = active_sess.cloned();
        app.side.active_draft = None;
        app.git.status = Some(GitStatusSnapshot {
            workdir: active_proj.clone(),
            branch: branch.into(),
            changed,
        });
        app.rp.custom.clear();
        app.rp.floating_widgets.clear();
        app.theme_ui.chat_max_w = 736.0;
    }

    // -------------------------------------------------------------------------
    // 1. workspace-light.png — Cloudbreak Light + redesigned Context sidebar
    // -------------------------------------------------------------------------
    let _ = fs::write(
        s_h1.join("plan.json"),
        r#"[
            {"goal":"Persist unsent edits in IndexedDB queue","status":"done"},
            {"goal":"Replay queued mutations in order on reconnect","status":"done"},
            {"goal":"Resolve concurrent writes by server timestamp","status":"done"}
        ]"#,
    );
    {
        let p_harbor_c = p_harbor.clone();
        let p_kestrel_c = p_kestrel.clone();
        let p_forge_c = p_forge.clone();
        let s_h1_c = s_h1.clone();
        let sess = all_sessions.clone();
        render_audit_png("readme_workspace_light.png", 1440.0, 900.0, move |app| {
            app.apply_theme("storm-slate", Appearance::Light, false);
            seed_showcase_projects(
                app,
                sess,
                &p_harbor_c,
                Some(&s_h1_c),
                "feat/offline-sync",
                vec![
                    ChangedFile { rel: "src/sync/queue.ts".into(), status: "M".into(), added: 84, removed: 4 },
                    ChangedFile { rel: "src/sync/replay.ts".into(), status: "A".into(), added: 49, removed: 2 },
                ],
                &[&p_harbor_c, &p_kestrel_c, &p_forge_c],
            );
            app.rp.open = true;
            app.rp.ctx_expanded = true;
            app.rp.ctx_tokens = 44_800;
            app.rp.ctx_measured = true;
            app.rp.ctx_breakdown = ContextBreakdown {
                system_tokens: 2_600,
                chat_tokens: 12_800,
                tool_tokens: 25_800,
                reasoning_tokens: 3_600,
                prunable_count: 3,
                prunable_tokens: 14_200,
            };
            app.lines = vec![
                "You: Notes typed offline disappear on reload. Queue edits locally and replay them in order on reconnect.".into(),
                "@subagent parallel (2): explorer, reviewer\n=== [1] explorer ===\nMapped note mutation hooks in src/store/notes.ts:44-89 and reconnect listener in src/net/socket.ts:112.\n=== [2] reviewer ===\nChecked replay idempotency and verified stale timestamps cannot overwrite newer server revisions.".into(),
                "$ edit src/sync/queue.ts · src/sync/replay.ts · pnpm run typecheck".into(),
                "> src/sync/queue.ts updated (+84 -4)\nsrc/sync/replay.ts created (+49)\npnpm typecheck: 0 errors".into(),
                "--- final ---\nOffline edits now survive a reload and sync automatically when the socket reconnects:\n\n- **Queue first.** Every edit writes to IndexedDB before dispatch in `src/sync/queue.ts`.\n- **Ordered replay.** `replayPending()` flushes oldest-first and stops on the first transport error.\n- **Deterministic conflicts.** Server revision timestamps break ties cleanly per note.\n\n| Check | Result |\n| --- | --- |\n| `pnpm typecheck` | Clean (0 errors) |\n| Offline queue tests | 14 passed |\n| Bundle delta | +1.1 KB gzip |\n\nVerified end-to-end by editing offline, reloading the app, and reconnecting — all queued notes synced in order.".into(),
                "@turn Done · 3 tools · 2.4s · 62.4 tok/s".into(),
            ];
        });
    }

    // -------------------------------------------------------------------------
    // 2. floating-widgets.png — Storm Slate Dark + GPU native & floating widget
    // -------------------------------------------------------------------------
    let _ = fs::write(
        s_f1.join("plan.json"),
        r#"[
            {"goal":"Poll Basalt /props and /slots telemetry","status":"done"},
            {"goal":"Render KV arc gauge, slot badge, and tok/s chart","status":"done"}
        ]"#,
    );
    {
        let p_forge_c = p_forge.clone();
        let p_harbor_c = p_harbor.clone();
        let p_kestrel_c = p_kestrel.clone();
        let s_f1_c = s_f1.clone();
        let sess = all_sessions.clone();
        render_audit_png("readme_floating_widgets.png", 1440.0, 900.0, move |app| {
            app.apply_theme("storm-slate", Appearance::Dark, false);
            seed_showcase_projects(
                app,
                sess,
                &p_forge_c,
                Some(&s_f1_c),
                "main",
                vec![ChangedFile { rel: "widgets/local-inference.json".into(), status: "A".into(), added: 56, removed: 0 }],
                &[&p_forge_c, &p_harbor_c, &p_kestrel_c],
            );
            app.rp.open = true;
            app.rp.ctx_expanded = false;
            app.rp.ctx_tokens = 26_400;
            app.rp.ctx_measured = true;
            app.lines = vec![
                "You: /widget new Local inference telemetry card showing KV memory, Basalt slots, and generation speed".into(),
                "$ curl -s http://127.0.0.1:8082/slots | jq '{busy,kv_gb,tok_s}'".into(),
                "> {\"busy\":1,\"kv_gb\":2.1,\"tok_s\":66.4}".into(),
                "--- final ---\nAdded the **Local inference** native widget to **Overview › Widgets**.\nIt polls your local Basalt endpoint every 5s and renders a 240° VRAM arc gauge, active slot status, memory breakdown bar, and rolling `tok/s` sparkline using your active theme.\n\n```json\n{\n  \"type\": \"gauge\",\n  \"style\": \"arc\",\n  \"label\": \"VRAM\",\n  \"value\": \"{{used_gb}}\",\n  \"max\": 16,\n  \"warn_at\": 80,\n  \"danger_at\": 92\n}\n```\n\nDetach any widget to float & resize it.".into(),
                "@turn Done · 2 tools · 1.8s · 66.4 tok/s".into(),
            ];
            let local_inf = json::parse(
                r#"{
                    "id":"local-inference",
                    "name":"Local inference",
                    "kind":"ui",
                    "project":"",
                    "view":{
                        "version":1,"type":"column","gap":8,
                        "children":[
                            {"type":"row","gap":12,"align":"center","weights":[1.0,1.35],"children":[
                                {"type":"gauge","value":11.2,"max":16,"style":"arc","size":112,"thickness":8,"label":"VRAM","value_text":"11.2 GB","sublabel":"70% of 16","warn_at":80,"danger_at":92,"ticks":true},
                                {"type":"column","gap":5,"children":[
                                    {"type":"badge","text":"Basalt · 4 slots","tone":"accent"},
                                    {"type":"kv","label":"Throughput","value":"66.4 tok/s"},
                                    {"type":"kv","label":"KV hit rate","value":"97.8%","dot":"ok"},
                                    {"type":"kv","label":"Active slot","value":"slot 0 (warm)"}
                                ]}
                            ]},
                            {"type":"progress","label":"Memory split","value_text":"11.2 / 16 GB","segments":[
                                {"label":"Model","value":8.6,"tone":"accent"},
                                {"label":"KV","value":2.1,"tone":"ok"},
                                {"label":"Scratch","value":0.5,"tone":"warn"},
                                {"label":"Free","value":4.8,"tone":"muted"}
                            ]},
                            {"type":"chart","style":"area","label":"Generation speed","value_text":"66.4 tok/s","height":54,"min":40,"max":75,"values":[54,58,61,59,63,65,64,67,66,68,65,66.4]}
                        ]
                    }
                }"#,
            )
            .unwrap();
            let checks_widget = json::parse(
                r#"{
                    "id":"workspace-checks",
                    "name":"Workspace checks",
                    "kind":"ui",
                    "project":"",
                    "view":{
                        "version":1,"type":"column","gap":8,
                        "children":[
                            {"type":"grid","columns":2,"gap":8,"children":[
                                {"type":"metric","label":"Static check","value":"1.1s","sublabel":"cargo check · 0 warn","tone":"ok"},
                                {"type":"metric","label":"Unit suite","value":"222","sublabel":"0 failed · offline","tone":"accent"}
                            ]},
                            {"type":"kv","label":"Core crate (std-only)","value":"clean","dot":"ok"},
                            {"type":"kv","label":"Secret denylist","value":"active","dot":"ok"},
                            {"type":"kv","label":"Worktree isolation","value":"wt-goal ready","dot":"accent"}
                        ]
                    }
                }"#,
            )
            .unwrap();
            app.rp.custom = vec![local_inf, checks_widget];
            app.rp.floating_widgets.clear();
            app.rp.floating_widgets.insert(
                "local-inference".into(),
                crate::gui::persistence::FloatingWidgetLayout {
                    x: 686.0,
                    y: 320.0,
                    w: 346.0,
                    h: 0.0,
                    z: 2,
                },
            );
            app.rp.next_widget_z = 3;
        });
    }

    // -------------------------------------------------------------------------
    // 3. terminal-drawer.png — Storm Slate Dark + integrated PTY bottom drawer
    // -------------------------------------------------------------------------
    let _ = fs::write(
        s_k1.join("plan.json"),
        r#"[
            {"goal":"Add bounded backpressure buffer in stream.rs","status":"done"},
            {"goal":"Cancel stalled downstream writers cleanly","status":"done"},
            {"goal":"Add EOF tail-chunk regression test","status":"done"}
        ]"#,
    );
    {
        let p_kestrel_c = p_kestrel.clone();
        let p_harbor_c = p_harbor.clone();
        let p_forge_c = p_forge.clone();
        let s_k1_c = s_k1.clone();
        let sess = all_sessions.clone();
        let term_bytes = concat!(
            "\x1b[1;36mdev@kestrel\x1b[0m (\x1b[32mfix/backpressure\x1b[0m) $ cargo test --offline --lib\r\n",
            "    \x1b[1;32mFinished\x1b[0m `test` profile [unoptimized + debuginfo] target(s) in 1.84s\r\n",
            "     \x1b[1;32mRunning\x1b[0m unittests src/lib.rs\r\n",
            "test proxy::backpressure::tests::pauses_upstream_at_256k_high_water ... \x1b[32mok\x1b[0m\r\n",
            "test proxy::stream::tests::cancels_stalled_downstream_without_leaks ... \x1b[32mok\x1b[0m\r\n",
            "test proxy::stream::tests::flushes_final_chunk_on_eof_after_resume ... \x1b[32mok\x1b[0m\r\n",
            "test result: \x1b[1;32mok\x1b[0m. 48 passed; 0 failed; 0 ignored; finished in 0.41s\r\n",
            "\x1b[1;36mdev@kestrel\x1b[0m (\x1b[32mfix/backpressure\x1b[0m) $ git status -sb\r\n",
            "\x1b[32m##\x1b[0m fix/backpressure...origin/main [ahead 1]\r\n",
            " \x1b[33mM\x1b[0m src/proxy/backpressure.rs\r\n",
            " \x1b[33mM\x1b[0m src/proxy/stream.rs\r\n",
            " \x1b[32mA\x1b[0m tests/stream_eof.rs\r\n",
            "\x1b[1;36mdev@kestrel\x1b[0m (\x1b[32mfix/backpressure\x1b[0m) $ "
        );
        render_audit_png("readme_terminal_drawer.png", 1440.0, 900.0, move |app| {
            app.apply_theme("storm-slate", Appearance::Dark, false);
            seed_showcase_projects(
                app,
                sess,
                &p_kestrel_c,
                Some(&s_k1_c),
                "fix/stream-backpressure",
                vec![
                    ChangedFile { rel: "src/proxy/backpressure.rs".into(), status: "M".into(), added: 74, removed: 6 },
                    ChangedFile { rel: "src/proxy/stream.rs".into(), status: "M".into(), added: 48, removed: 8 },
                    ChangedFile { rel: "tests/stream_eof.rs".into(), status: "A".into(), added: 39, removed: 0 },
                ],
                &[&p_kestrel_c, &p_harbor_c, &p_forge_c],
            );
            app.rp.open = true;
            app.rp.ctx_expanded = true;
            app.rp.ctx_tokens = 22_800;
            app.rp.ctx_measured = true;
            app.rp.ctx_breakdown = ContextBreakdown {
                system_tokens: 2_400,
                chat_tokens: 6_900,
                tool_tokens: 11_100,
                reasoning_tokens: 2_400,
                prunable_count: 1,
                prunable_tokens: 4_800,
            };
            app.lines = vec![
                "You: /goal Fix streaming body backpressure when downstream stalls".into(),
                "--- final ---\n**Goal Verified & Achieved**\n\nVerified in **2 fresh-context passes** inside isolated worktree `wt-goal`:\n\n- **C1** `src/proxy/backpressure.rs:18` — bounded channel pauses upstream reads at 256 KB high-water mark\n- **C2** `src/proxy/stream.rs:94` — cancels stalled downstream writes cleanly without leaking tasks\n- **C3** `tests/stream_eof.rs:38` — Pass 2 fixed final-chunk drain on EOF when downstream resumes\n\n```rust\nwhile let Some(chunk) = upstream.next().await {\n    permit.send(chunk?).await.map_err(|_| ProxyError::DownstreamClosed)?;\n}\nstream.flush_tail().await?;\n```".into(),
                "@turn Done · 4 tools · 3.1s · 64.2 tok/s".into(),
            ];
            let key = app.active_terminal_key();
            app.terminal.height = 258.0;
            app.terminal.insert_synthetic(
                &key,
                PathBuf::from("/home/dev/projects/kestrel"),
                "zsh",
                14,
                104,
                term_bytes.as_bytes(),
            );
        });
    }

    // -------------------------------------------------------------------------
    // 4. demo.webp keyframes — current-UI /goal walkthrough (7 crisp scenes)
    // -------------------------------------------------------------------------
    let demo_changes = vec![
        ChangedFile { rel: "src/proxy/backpressure.rs".into(), status: "M".into(), added: 74, removed: 6 },
        ChangedFile { rel: "src/proxy/stream.rs".into(), status: "M".into(), added: 48, removed: 8 },
        ChangedFile { rel: "tests/stream_eof.rs".into(), status: "A".into(), added: 39, removed: 0 },
    ];

    // Frame 0: Empty workspace + `/goal` slash command menu
    {
        let p_k = p_kestrel.clone();
        let p_h = p_harbor.clone();
        let p_f = p_forge.clone();
        let s_k = s_k1.clone();
        let dc = demo_changes.clone();
        let sess = all_sessions.clone();
        let _ = fs::remove_file(s_k.join("goal.json"));
        let _ = fs::remove_file(s_k.join("plan.json"));
        render_audit_png("readme_demo_00.png", 1440.0, 900.0, move |app| {
            app.apply_theme("storm-slate", Appearance::Dark, false);
            seed_showcase_projects(app, sess, &p_k, Some(&s_k), "main", dc, &[&p_k, &p_h, &p_f]);
            app.lines.clear();
            app.rp.ctx_expanded = false;
            app.rp.ctx_tokens = 2_400;
            app.rp.ctx_measured = false;
            app.composer.input = "/goal".into();
        });
    }

    // Frame 1: Full `/goal` prompt ready to send
    {
        let p_k = p_kestrel.clone();
        let p_h = p_harbor.clone();
        let p_f = p_forge.clone();
        let s_k = s_k1.clone();
        let dc = demo_changes.clone();
        let sess = all_sessions.clone();
        render_audit_png("readme_demo_01.png", 1440.0, 900.0, move |app| {
            app.apply_theme("storm-slate", Appearance::Dark, false);
            seed_showcase_projects(app, sess, &p_k, Some(&s_k), "main", dc, &[&p_k, &p_h, &p_f]);
            app.lines.clear();
            app.rp.ctx_expanded = false;
            app.rp.ctx_tokens = 2_400;
            app.rp.ctx_measured = false;
            app.composer.input = "/goal Fix streaming body backpressure when downstream stalls".into();
        });
    }

    // Frame 2: Pass 1 · Implementing inside isolated wt-goal
    {
        let mut goal = GoalState::new(
            "Fix streaming body backpressure when downstream stalls".into(),
            "cargo test --offline".into(),
            true,
        );
        goal.status = GoalStatus::Running;
        goal.phase = "implement".into();
        goal.iteration = 1;
        goal.isolated = true;
        goal.worktree_path = Some(s_k1.join(GOAL_WORKTREE_NAME).display().to_string());
        goal.criteria = vec![
            GoalCriterion {
                id: "C1".into(),
                text: "Upstream pauses cleanly at 256 KB high-water mark".into(),
                status: CriterionStatus::Pass,
                evidence: "src/proxy/backpressure.rs:18".into(),
            },
            GoalCriterion {
                id: "C2".into(),
                text: "Stalled downstream cancels without leaking tasks".into(),
                status: CriterionStatus::Pending,
                evidence: String::new(),
            },
            GoalCriterion {
                id: "C3".into(),
                text: "Tail chunk flushes cleanly on EOF after resume".into(),
                status: CriterionStatus::Pending,
                evidence: String::new(),
            },
        ];
        let _ = agent::save_goal_state(&s_k1, &goal);
        let _ = fs::write(
            s_k1.join("plan.json"),
            r#"[
                {"goal":"Add bounded backpressure buffer in stream.rs","status":"done"},
                {"goal":"Cancel stalled downstream writers cleanly","status":"in_progress"},
                {"goal":"Add EOF tail-chunk regression test","status":"pending"}
            ]"#,
        );
        let p_k = p_kestrel.clone();
        let p_h = p_harbor.clone();
        let p_f = p_forge.clone();
        let s_k = s_k1.clone();
        let dc = demo_changes.clone();
        let sess = all_sessions.clone();
        render_audit_png("readme_demo_02.png", 1440.0, 900.0, move |app| {
            app.apply_theme("storm-slate", Appearance::Dark, false);
            seed_showcase_projects(app, sess, &p_k, Some(&s_k), "main", dc, &[&p_k, &p_h, &p_f]);
            app.rp.ctx_expanded = false;
            app.rp.ctx_tokens = 31_600;
            app.rp.ctx_measured = true;
            app.lines = vec![
                "You: /goal Fix streaming body backpressure when downstream stalls".into(),
                "$ repo_map read src/proxy/stream.rs (L1-120)".into(),
                "> L1: pub struct ProxyStream { ... }".into(),
                "$ edit_file src/proxy/backpressure.rs".into(),
                "> updated src/proxy/backpressure.rs (+74 -6)".into(),
            ];
            let (_tx, rx) = std::sync::mpsc::channel();
            let (stx, _srx) = std::sync::mpsc::channel();
            app.runs.insert(
                s_k.clone(),
                ActiveRun {
                    rx,
                    steer_tx: stx,
                    pending_steers: Vec::new(),
                    is_goal: false,
                    cancel: Arc::new(AtomicBool::new(false)),
                    started: Instant::now() - std::time::Duration::from_secs(14),
                    partial: "Wiring cancellation guard on stalled downstream permits in `src/proxy/stream.rs`...".into(),
                    reasoning: "Replacing unbounded mpsc with bounded channel (256 KB) and propagating DownstreamClosed on drop.".into(),
                    live_tool_cmd: Some("edit_file src/proxy/stream.rs".into()),
                    live_tool_out: "applying edit to src/proxy/stream.rs:82-104".into(),
                    live_status: Some("Goal pass 1 · implementing in wt-goal".into()),
                    live_subagents: vec![],
                    active_delegate_header: None,
                    turn_count: 3,
                    tok_chars: 180,
                    first_tok_at: Some(Instant::now()),
                    last_tok_s: Some(64.8),
                    ctx_tokens: 31_600,
                    ctx_measured: true,
                    last_prompt_tokens: None,
                    ctx_breakdown: app.rp.ctx_breakdown,
                    last_timings: app.last_timings.clone(),
                    lines_cache: vec![],
                    queued: vec![],
                    last_prompt: "/goal".into(),
                    pending_question: None,
                    pending_oracle: None,
                    pending_bash: None,
                },
            );
        });
    }

    // Frame 3: Pass 1 · Implementation Analyst + Scout inspecting real callers
    {
        let mut goal = GoalState::new(
            "Fix streaming body backpressure when downstream stalls".into(),
            "cargo test --offline".into(),
            true,
        );
        goal.status = GoalStatus::Running;
        goal.phase = "analyze".into();
        goal.iteration = 1;
        goal.isolated = true;
        goal.worktree_path = Some(s_k1.join(GOAL_WORKTREE_NAME).display().to_string());
        goal.criteria = vec![
            GoalCriterion {
                id: "C1".into(),
                text: "Upstream pauses cleanly at 256 KB high-water mark".into(),
                status: CriterionStatus::Pass,
                evidence: "src/proxy/backpressure.rs:18".into(),
            },
            GoalCriterion {
                id: "C2".into(),
                text: "Stalled downstream cancels without leaking tasks".into(),
                status: CriterionStatus::Pass,
                evidence: "src/proxy/stream.rs:94".into(),
            },
            GoalCriterion {
                id: "C3".into(),
                text: "Tail chunk flushes cleanly on EOF after resume".into(),
                status: CriterionStatus::Pending,
                evidence: String::new(),
            },
        ];
        let _ = agent::save_goal_state(&s_k1, &goal);
        let _ = fs::write(
            s_k1.join("plan.json"),
            r#"[
                {"goal":"Add bounded backpressure buffer in stream.rs","status":"done"},
                {"goal":"Cancel stalled downstream writers cleanly","status":"done"},
                {"goal":"Add EOF tail-chunk regression test","status":"in_progress"}
            ]"#,
        );
        let p_k = p_kestrel.clone();
        let p_h = p_harbor.clone();
        let p_f = p_forge.clone();
        let s_k = s_k1.clone();
        let dc = demo_changes.clone();
        let sess = all_sessions.clone();
        render_audit_png("readme_demo_03.png", 1440.0, 900.0, move |app| {
            app.apply_theme("storm-slate", Appearance::Dark, false);
            seed_showcase_projects(app, sess, &p_k, Some(&s_k), "main", dc, &[&p_k, &p_h, &p_f]);
            app.rp.ctx_expanded = false;
            app.rp.ctx_tokens = 54_800;
            app.rp.ctx_measured = true;
            app.lines = vec![
                "You: /goal Fix streaming body backpressure when downstream stalls".into(),
                "$ cargo check --tests".into(),
                "> Finished `dev` profile in 0.9s (0 warnings)".into(),
            ];
            let (_tx, rx) = std::sync::mpsc::channel();
            let (stx, _srx) = std::sync::mpsc::channel();
            app.runs.insert(
                s_k.clone(),
                ActiveRun {
                    rx,
                    steer_tx: stx,
                    pending_steers: Vec::new(),
                    is_goal: false,
                    cancel: Arc::new(AtomicBool::new(false)),
                    started: Instant::now() - std::time::Duration::from_secs(28),
                    partial: String::new(),
                    reasoning: "Static check passed. Implementation Analyst inspecting real callers and EOF drain path.".into(),
                    live_tool_cmd: None,
                    live_tool_out: String::new(),
                    live_status: Some("Goal pass 1 · Implementation Analyst verifying C1–C3...".into()),
                    live_subagents: vec![
                        LiveSubagent {
                            role: "scout".into(),
                            task: "Trace all body readers calling proxy::stream".into(),
                            worktree: false,
                            slot_id: Some(1),
                            status: SubagentState::Done,
                            detail: "done".into(),
                            steps: 3,
                            started: Instant::now() - std::time::Duration::from_secs(9),
                            finished_secs: Some(3),
                        },
                        LiveSubagent {
                            role: "analyst".into(),
                            task: "Inspect implementation against frozen criteria".into(),
                            worktree: false,
                            slot_id: Some(2),
                            status: SubagentState::Running,
                            detail: "bash: rg -n \"flush_tail\" src/proxy/".into(),
                            steps: 3,
                            started: Instant::now() - std::time::Duration::from_secs(4),
                            finished_secs: None,
                        },
                    ],
                    active_delegate_header: None,
                    turn_count: 5,
                    tok_chars: 0,
                    first_tok_at: Some(Instant::now()),
                    last_tok_s: Some(61.5),
                    ctx_tokens: 54_800,
                    ctx_measured: true,
                    last_prompt_tokens: None,
                    ctx_breakdown: app.rp.ctx_breakdown,
                    last_timings: app.last_timings.clone(),
                    lines_cache: vec![],
                    queued: vec![],
                    last_prompt: "/goal".into(),
                    pending_question: None,
                    pending_oracle: None,
                    pending_bash: None,
                },
            );
            app.live_thinking_open = true;
        });
    }

    // Frame 4: Pass 2 fresh context — Analyst caught C3 EOF bug, fixing & running tests
    {
        let mut goal = GoalState::new(
            "Fix streaming body backpressure when downstream stalls".into(),
            "cargo test --offline".into(),
            true,
        );
        goal.status = GoalStatus::Running;
        goal.phase = "implement".into();
        goal.iteration = 2;
        goal.isolated = true;
        goal.worktree_path = Some(s_k1.join(GOAL_WORKTREE_NAME).display().to_string());
        goal.criteria = vec![
            GoalCriterion {
                id: "C1".into(),
                text: "Upstream pauses cleanly at 256 KB high-water mark".into(),
                status: CriterionStatus::Pass,
                evidence: "src/proxy/backpressure.rs:18".into(),
            },
            GoalCriterion {
                id: "C2".into(),
                text: "Stalled downstream cancels without leaking tasks".into(),
                status: CriterionStatus::Pass,
                evidence: "src/proxy/stream.rs:94".into(),
            },
            GoalCriterion {
                id: "C3".into(),
                text: "Tail chunk flushes cleanly on EOF after resume".into(),
                status: CriterionStatus::Fail,
                evidence: "src/proxy/stream.rs:112 missing flush_tail() on EOF".into(),
            },
        ];
        let _ = agent::save_goal_state(&s_k1, &goal);
        let p_k = p_kestrel.clone();
        let p_h = p_harbor.clone();
        let p_f = p_forge.clone();
        let s_k = s_k1.clone();
        let dc = demo_changes.clone();
        let sess = all_sessions.clone();
        render_audit_png("readme_demo_04.png", 1440.0, 900.0, move |app| {
            app.apply_theme("storm-slate", Appearance::Dark, false);
            seed_showcase_projects(app, sess, &p_k, Some(&s_k), "main", dc, &[&p_k, &p_h, &p_f]);
            app.rp.ctx_expanded = false;
            app.rp.ctx_tokens = 19_400;
            app.rp.ctx_measured = true;
            app.lines = vec![
                "You: /goal Fix streaming body backpressure when downstream stalls".into(),
                "--- final ---\n**Pass 1 Analyst Finding (`C3`):** `src/proxy/stream.rs:112` exits the pump loop on upstream EOF without draining the buffered tail chunk after a backpressure pause. Rolling fresh Pass 2 context to fix and add regression coverage.".into(),
                "$ edit_file src/proxy/stream.rs · tests/stream_eof.rs".into(),
                "> updated src/proxy/stream.rs (+9 -1), created tests/stream_eof.rs (+39)".into(),
            ];
            let (_tx, rx) = std::sync::mpsc::channel();
            let (stx, _srx) = std::sync::mpsc::channel();
            app.runs.insert(
                s_k.clone(),
                ActiveRun {
                    rx,
                    steer_tx: stx,
                    pending_steers: Vec::new(),
                    is_goal: false,
                    cancel: Arc::new(AtomicBool::new(false)),
                    started: Instant::now() - std::time::Duration::from_secs(41),
                    partial: "Added `stream.flush_tail().await?` after EOF and regression test `tests/stream_eof.rs:38`. Re-running full verification...".into(),
                    reasoning: String::new(),
                    live_tool_cmd: Some("cargo test --offline".into()),
                    live_tool_out: "test proxy::stream::tests::flushes_final_chunk_on_eof_after_resume ... ok\ntest result: ok. 48 passed; 0 failed".into(),
                    live_status: Some("Goal pass 2 · fresh context · verifying C3".into()),
                    live_subagents: vec![],
                    active_delegate_header: None,
                    turn_count: 2,
                    tok_chars: 140,
                    first_tok_at: Some(Instant::now()),
                    last_tok_s: Some(66.1),
                    ctx_tokens: 19_400,
                    ctx_measured: true,
                    last_prompt_tokens: None,
                    ctx_breakdown: app.rp.ctx_breakdown,
                    last_timings: app.last_timings.clone(),
                    lines_cache: vec![],
                    queued: vec![],
                    last_prompt: "/goal".into(),
                    pending_question: None,
                    pending_oracle: None,
                    pending_bash: None,
                },
            );
        });
    }

    // Frame 5: Goal Achieved — completed goal auto-clears from Overview, report stays in chat,
    // redesigned Context breakdown expanded showing clean post-pass footprint!
    {
        let _ = fs::remove_file(s_k1.join("goal.json"));
        let _ = fs::write(
            s_k1.join("plan.json"),
            r#"[
                {"goal":"Add bounded backpressure buffer in stream.rs","status":"done"},
                {"goal":"Cancel stalled downstream writers cleanly","status":"done"},
                {"goal":"Add EOF tail-chunk regression test","status":"done"}
            ]"#,
        );
        let p_k = p_kestrel.clone();
        let p_h = p_harbor.clone();
        let p_f = p_forge.clone();
        let s_k = s_k1.clone();
        let dc = demo_changes.clone();
        let sess = all_sessions.clone();
        render_audit_png("readme_demo_05.png", 1440.0, 900.0, move |app| {
            app.apply_theme("storm-slate", Appearance::Dark, false);
            seed_showcase_projects(app, sess, &p_k, Some(&s_k), "main", dc, &[&p_k, &p_h, &p_f]);
            app.rp.open = true;
            app.rp.ctx_expanded = true;
            app.rp.ctx_tokens = 22_800;
            app.rp.ctx_measured = true;
            app.rp.ctx_breakdown = ContextBreakdown {
                system_tokens: 2_400,
                chat_tokens: 6_900,
                tool_tokens: 11_100,
                reasoning_tokens: 2_400,
                prunable_count: 1,
                prunable_tokens: 4_800,
            };
            app.lines = vec![
                "You: /goal Fix streaming body backpressure when downstream stalls".into(),
                "$ cargo test --offline".into(),
                "> test result: ok. 48 passed; 0 failed; 0 ignored".into(),
                "--- final ---\n**Goal Verified & Achieved**\n\nVerified in **2 fresh-context passes** inside isolated worktree `wt-goal` (review and apply anytime from **Changes › Worktrees**).\n\n- **C1** `src/proxy/backpressure.rs:18` — bounded channel pauses upstream reads at 256 KB high-water mark\n- **C2** `src/proxy/stream.rs:94` — cancels stalled downstream writes cleanly without leaking tasks\n- **C3** `tests/stream_eof.rs:38` — Pass 2 fixed final-chunk drain on EOF when downstream resumes\n\n```rust\nwhile let Some(chunk) = upstream.next().await {\n    permit.send(chunk?).await.map_err(|_| ProxyError::DownstreamClosed)?;\n}\nstream.flush_tail().await?;\n```".into(),
                "@turn Done · 2 passes · 66.1 tok/s".into(),
            ];
        });
    }

    let _ = fs::remove_dir_all(&root);
}

/// Renders a fluid ~100-frame live animated `/goal` walkthrough in a single headless
/// GPUI window (real typing, rotating GPU spinners, live token streaming, subagents,
/// fresh-context Pass 2 roll, and redesigned Context panel) plus `manifest.txt` with
/// per-frame delays in centiseconds for `assets/demo.webp`.
/// Run with:
/// `FOLK_AUDIT_DIR=/tmp/folk-demo-anim VK_DRIVER_FILES=/usr/share/vulkan/icd.d/lvp_icd.json cargo test --offline --bin folk-gui render_readme_demo_frames -- --ignored --nocapture`
#[test]
#[ignore]
fn render_readme_demo_frames() {
    use crate::gui::persistence::write_session_meta_title;
    use std::io::Write;
    use std::time::Duration;

    let out_dir = audit_dir();
    let _ = fs::create_dir_all(&out_dir);
    let root = std::env::temp_dir().join(format!("folk-demo-anim-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let p_kestrel = root.join("kestrel");
    let p_harbor = root.join("harbor");
    let p_forge = root.join("forge");
    let sessions_root = root.join(".sessions");
    for d in [&p_kestrel, &p_harbor, &p_forge, &sessions_root] {
        fs::create_dir_all(d).unwrap();
    }

    let make_session = |slug: &str, cwd: &std::path::Path, title: &str| -> PathBuf {
        let d = sessions_root.join(slug);
        fs::create_dir_all(&d).unwrap();
        write_session_meta_title(&d, cwd, title);
        d
    };

    let s_k1 = make_session("k1", &p_kestrel, "Fix streaming body backpressure");
    let s_k2 = make_session("k2", &p_kestrel, "Add zstd response decoding");
    let s_k3 = make_session("k3", &p_kestrel, "Bench HTTP/2 connection pool");
    let s_h1 = make_session("h1", &p_harbor, "Sync offline edits on reconnect");
    let s_h2 = make_session("h2", &p_harbor, "Throttle background index sync");
    let s_f1 = make_session("f1", &p_forge, "Build local inference monitor widget");

    let all_sessions = vec![
        (s_k1.clone(), "Fix streaming body backpressure".into(), "now".into()),
        (s_k2, "Add zstd response decoding".into(), "42m".into()),
        (s_k3, "Bench HTTP/2 connection pool".into(), "4h".into()),
        (s_h1, "Sync offline edits on reconnect".into(), "34m".into()),
        (s_h2, "Throttle background index sync".into(), "3h".into()),
        (s_f1, "Build local inference monitor widget".into(), "1h".into()),
    ];

    let demo_changes = vec![
        ChangedFile { rel: "src/proxy/backpressure.rs".into(), status: "M".into(), added: 74, removed: 6 },
        ChangedFile { rel: "src/proxy/stream.rs".into(), status: "M".into(), added: 48, removed: 8 },
        ChangedFile { rel: "tests/stream_eof.rs".into(), status: "A".into(), added: 39, removed: 0 },
    ];

    let text_system = Arc::new(gpui_renderer_wgpu::CosmicTextSystem::new("Noto Sans"));
    let mut cx = gpui::HeadlessAppContext::with_platform(
        text_system,
        Arc::new(FolkAssets),
        || gpui_platform::current_headless_renderer(),
    );
    cx.update(|cx| register_folk_keybindings(cx));

    let p_k_init = p_kestrel.clone();
    let p_h_init = p_harbor.clone();
    let p_f_init = p_forge.clone();
    let s_k1_init = s_k1.clone();
    let win = cx
        .open_window(size(px(1440.0), px(900.0)), move |_, cx| {
            cx.new(move |cx| {
                let mut cfg = Config::default();
                cfg.base_url = "http://127.0.0.1:1/v1".to_string();
                cfg.model = "Qwen4-35B-A3B".to_string();
                cfg.workdir = p_k_init.clone();
                let mut app = FolkApp::new(cfg);
                let (ptx, prx) = std::sync::mpsc::channel();
                app.server.probe_tx = ptx;
                app.server.probe_rx = prx;
                app.server.probe_pending = false;
                app.demo.mode = true;
                app.server.ok = true;
                app.server.probed_once = true;
                app.server.next_auto_probe = Instant::now() + Duration::from_secs(600);
                app.server.ctx_window = 262_144;
                app.server.slots = 4;
                app.server.health = Some(ServerHealth {
                    is_basalt: true,
                    loaded: true,
                    loading: false,
                    starting: false,
                    asleep: false,
                    percent: None,
                    model: Some("Qwen4-35B-A3B".into()),
                    max_context: 262_144,
                    slots_total: Some(4),
                    slots_busy: None,
                });
                app.last_timings = TurnTimings {
                    cache_n: 42_000,
                    prompt_n: 2_800,
                    predicted_n: 312,
                    prompt_per_second: 418.0,
                    predicted_per_second: 66.1,
                };
                app.apply_theme("storm-slate", Appearance::Dark, false);
                app.projects = vec![
                    FolkApp::canonical_project_key(&p_k_init),
                    FolkApp::canonical_project_key(&p_h_init),
                    FolkApp::canonical_project_key(&p_f_init),
                ];
                app.default_project = FolkApp::canonical_project_key(&p_k_init);
                app.side.expanded_projects.clear();
                app.side
                    .expanded_projects
                    .insert(FolkApp::canonical_project_key(&p_k_init));
                app.sessions = all_sessions;
                app.cfg.session_dir = Some(s_k1_init);
                app.side.active_draft = None;
                app.git.status = Some(GitStatusSnapshot {
                    workdir: p_k_init,
                    branch: "main".into(),
                    changed: vec![],
                });
                app.rp.open = true;
                app.rp.ctx_expanded = false;
                app.rp.ctx_tokens = 2_400;
                app.rp.ctx_measured = false;
                app.rp.custom.clear();
                app.rp.floating_widgets.clear();
                app.theme_ui.chat_max_w = 736.0;
                app.lines.clear();
                FolkRoot::from_app(app, cx)
            })
        })
        .expect("open headless demo window");

    // Warmup bounds probes once.
    let _ = cx.capture_screenshot(win.into());

    let mut manifest = fs::File::create(out_dir.join("manifest.txt")).unwrap();
    let mut frame_idx = 0usize;

    macro_rules! snap {
        ($delay_cs:expr, $sleep_ms:expr, |$app:ident| $body:block) => {{
            let sleep_ms: u64 = $sleep_ms;
            if sleep_ms > 0 {
                std::thread::sleep(Duration::from_millis(sleep_ms));
            }
            cx.update(|cx| {
                let _ = win.update(cx, |root, _, cx| {
                    let $app = &mut root.app;
                    $body
                    cx.notify();
                });
            });
            let _ = cx.capture_screenshot(win.into());
            cx.update(|cx| {
                let _ = win.update(cx, |_, _, cx| cx.notify());
            });
            let img = cx
                .capture_screenshot(win.into())
                .expect("capture animated demo frame");
            let name = format!("f_{frame_idx:03}.png");
            img.save(out_dir.join(&name)).expect("save demo frame");
            writeln!(manifest, "{} {}", $delay_cs, name).unwrap();
            frame_idx += 1;
        }};
    }

    let write_goal = |phase: &str, iter: usize, c1: CriterionStatus, c2: CriterionStatus, c3: CriterionStatus, c3_ev: &str| {
        let mut goal = GoalState::new(
            "Fix streaming body backpressure when downstream stalls".into(),
            "cargo test --offline".into(),
            true,
        );
        goal.status = GoalStatus::Running;
        goal.phase = phase.into();
        goal.iteration = iter;
        goal.isolated = true;
        goal.worktree_path = Some(s_k1.join(GOAL_WORKTREE_NAME).display().to_string());
        goal.criteria = vec![
            GoalCriterion {
                id: "C1".into(),
                text: "Upstream pauses cleanly at 256 KB high-water mark".into(),
                status: c1.clone(),
                evidence: if c1 == CriterionStatus::Pass {
                    "src/proxy/backpressure.rs:18".into()
                } else {
                    String::new()
                },
            },
            GoalCriterion {
                id: "C2".into(),
                text: "Stalled downstream cancels without leaking tasks".into(),
                status: c2.clone(),
                evidence: if c2 == CriterionStatus::Pass {
                    "src/proxy/stream.rs:94".into()
                } else {
                    String::new()
                },
            },
            GoalCriterion {
                id: "C3".into(),
                text: "Tail chunk flushes cleanly on EOF after resume".into(),
                status: c3,
                evidence: c3_ev.into(),
            },
        ];
        let _ = agent::save_goal_state(&s_k1, &goal);
    };

    let write_plan = |s1: &str, s2: &str, s3: &str| {
        let _ = fs::write(
            s_k1.join("plan.json"),
            format!(
                r#"[
                    {{"goal":"Add bounded backpressure buffer in stream.rs","status":"{s1}"}},
                    {{"goal":"Cancel stalled downstream writers cleanly","status":"{s2}"}},
                    {{"goal":"Add EOF tail-chunk regression test","status":"{s3}"}}
                ]"#
            ),
        );
    };

    let make_run = |elapsed_s: u64,
                    status: &str,
                    partial: &str,
                    reasoning: &str,
                    tool_cmd: Option<&str>,
                    tool_out: &str,
                    subagents: Vec<LiveSubagent>,
                    ctx_tokens: usize,
                    tok_s: f64|
     -> ActiveRun {
        let (_tx, rx) = std::sync::mpsc::channel();
        let (stx, _srx) = std::sync::mpsc::channel();
        ActiveRun {
            rx,
            steer_tx: stx,
            pending_steers: Vec::new(),
            is_goal: false,
            cancel: Arc::new(AtomicBool::new(false)),
            started: Instant::now() - Duration::from_secs(elapsed_s),
            partial: partial.into(),
            reasoning: reasoning.into(),
            live_tool_cmd: tool_cmd.map(|s| s.into()),
            live_tool_out: tool_out.into(),
            live_status: Some(status.into()),
            live_subagents: subagents,
            active_delegate_header: None,
            turn_count: 2,
            tok_chars: partial.len(),
            first_tok_at: Some(Instant::now() - Duration::from_secs(elapsed_s.min(2))),
            last_tok_s: Some(tok_s as f32),
            ctx_tokens,
            ctx_measured: true,
            last_prompt_tokens: None,
            ctx_breakdown: ContextBreakdown {
                system_tokens: 2_400,
                chat_tokens: 6_900,
                tool_tokens: ctx_tokens.saturating_sub(11_700),
                reasoning_tokens: 2_400,
                prunable_count: 1,
                prunable_tokens: 4_800,
            },
            last_timings: TurnTimings {
                cache_n: ctx_tokens.saturating_sub(2_400),
                prompt_n: 2_400,
                predicted_n: 240,
                prompt_per_second: 420.0,
                predicted_per_second: tok_s,
            },
            lines_cache: vec![],
            queued: vec![],
            last_prompt: "/goal".into(),
            pending_question: None,
            pending_oracle: None,
            pending_bash: None,
        }
    };

    // =========================================================================
    // ACT 1: Smooth typing `/goal Fix streaming body backpressure when downstream stalls`
    // =========================================================================
    snap!(65, 0, |app| {
        app.composer.input.clear();
    });
    for (prefix, delay) in [
        ("/", 9),
        ("/g", 7),
        ("/go", 7),
        ("/goa", 7),
        ("/goal", 55),
        ("/goal ", 6),
    ] {
        snap!(delay, 0, |app| {
            app.composer.input = prefix.to_string();
        });
    }
    let rest = "Fix streaming body backpressure when downstream stalls";
    let chars: Vec<char> = rest.chars().collect();
    let mut pos = 0usize;
    while pos < chars.len() {
        pos = (pos + 2).min(chars.len());
        let typed = format!("/goal {}", chars[..pos].iter().collect::<String>());
        let delay = if pos == chars.len() { 40 } else { 4 };
        snap!(delay, 0, |app| {
            app.composer.input = typed;
        });
    }

    // =========================================================================
    // ACT 2: Pass 1 · Freezing criteria & implementing in isolated `wt-goal`
    // =========================================================================
    write_goal(
        "plan",
        1,
        CriterionStatus::Pending,
        CriterionStatus::Pending,
        CriterionStatus::Pending,
        "",
    );
    write_plan("in_progress", "pending", "pending");
    for (step, (ctx_t, el, cmd, out)) in [
        (8_600usize, 2u64, "repo_map read src/proxy/stream.rs", "L1-120 · ProxyStream::poll_next"),
        (14_200, 4, "repo_map read src/proxy/stream.rs", "L1-120 · ProxyStream::poll_next"),
        (19_800, 6, "edit_file src/proxy/backpressure.rs", "applying bounded 256 KB permit channel..."),
        (24_600, 8, "edit_file src/proxy/backpressure.rs", "updated src/proxy/backpressure.rs (+74 -6)"),
    ]
    .into_iter()
    .enumerate()
    {
        let lines = if step < 2 {
            vec!["You: /goal Fix streaming body backpressure when downstream stalls".into()]
        } else {
            vec![
                "You: /goal Fix streaming body backpressure when downstream stalls".into(),
                "$ repo_map read src/proxy/stream.rs (L1-120)".into(),
                "> L1: pub struct ProxyStream { ... }".into(),
            ]
        };
        let run = make_run(
            el,
            "Goal pass 1 · implementing in wt-goal",
            "",
            "",
            Some(cmd),
            out,
            vec![],
            ctx_t,
            64.2,
        );
        let sk = s_k1.clone();
        snap!(10, 75, |app| {
            app.composer.input.clear();
            app.lines = lines;
            app.rp.ctx_tokens = ctx_t;
            app.rp.ctx_measured = true;
            app.rp.goal_cache = None;
            app.rp.plan_cache = None;
            app.runs.insert(sk, run);
        });
    }

    // C1 verified -> smooth streaming Pass 1 implementation progress
    write_goal(
        "implement",
        1,
        CriterionStatus::Pass,
        CriterionStatus::Pending,
        CriterionStatus::Pending,
        "",
    );
    write_plan("done", "in_progress", "pending");
    let p1_stream = [
        "Wiring",
        "Wiring bounded backpressure",
        "Wiring bounded backpressure channel (256 KB)",
        "Wiring bounded backpressure channel (256 KB) and cancellation",
        "Wiring bounded backpressure channel (256 KB) and cancellation guard on stalled",
        "Wiring bounded backpressure channel (256 KB) and cancellation guard on stalled downstream permits",
        "Wiring bounded backpressure channel (256 KB) and cancellation guard on stalled downstream permits in `src/proxy/stream.rs`...",
    ];
    for (i, partial) in p1_stream.iter().enumerate() {
        let ctx_t = 28_400 + i * 2_000;
        let run = make_run(
            11 + i as u64,
            "Goal pass 1 · implementing in wt-goal",
            partial,
            "",
            Some("edit_file src/proxy/stream.rs"),
            "applying edit to src/proxy/stream.rs:82-104",
            vec![],
            ctx_t,
            64.8,
        );
        let sk = s_k1.clone();
        snap!(7, 65, |app| {
            app.lines = vec![
                "You: /goal Fix streaming body backpressure when downstream stalls".into(),
                "$ repo_map read src/proxy/stream.rs (L1-120)".into(),
                "> L1: pub struct ProxyStream { ... }".into(),
                "$ edit_file src/proxy/backpressure.rs".into(),
                "> updated src/proxy/backpressure.rs (+74 -6)".into(),
            ];
            app.rp.ctx_tokens = ctx_t;
            app.rp.goal_cache = None;
            app.rp.plan_cache = None;
            app.runs.insert(sk, run);
        });
    }

    // Static check running & passing -> C2 verified
    write_goal(
        "verify",
        1,
        CriterionStatus::Pass,
        CriterionStatus::Pass,
        CriterionStatus::Pending,
        "",
    );
    write_plan("done", "done", "in_progress");
    for (i, (cmd_out, ctx_t)) in [
        ("Checking kestrel v0.4.2...", 43_200usize),
        ("Checking kestrel v0.4.2 (tests)...", 45_400),
        ("Finished `dev` profile in 0.9s (0 warnings)", 47_600),
    ]
    .into_iter()
    .enumerate()
    {
        let run = make_run(
            20 + i as u64,
            "Goal pass 1 · static check passed",
            "",
            "",
            Some("cargo check --tests"),
            cmd_out,
            vec![],
            ctx_t,
            63.0,
        );
        let sk = s_k1.clone();
        snap!(10, 75, |app| {
            app.rp.ctx_tokens = ctx_t;
            app.rp.goal_cache = None;
            app.rp.plan_cache = None;
            app.runs.insert(sk, run);
        });
    }

    // =========================================================================
    // ACT 3: Implementation Analyst + Parallel Subagents catch EOF bug (`C3`)
    // =========================================================================
    let analyst_frames: &[(&str, SubagentState, &str, usize, u64, usize)] = &[
        (
            "Static check passed. Launching Implementation Analyst...",
            SubagentState::Running,
            "repo_map search flush_tail",
            1,
            24,
            50_200,
        ),
        (
            "Static check passed. Implementation Analyst inspecting real callers...",
            SubagentState::Running,
            "bash: rg -n \"flush_tail\" src/proxy/",
            2,
            25,
            51_800,
        ),
        (
            "Static check passed. Implementation Analyst inspecting real callers and EOF drain path.",
            SubagentState::Running,
            "bash: rg -n \"flush_tail\" src/proxy/",
            2,
            27,
            53_100,
        ),
        (
            "Static check passed. Implementation Analyst inspecting real callers and EOF drain path.",
            SubagentState::Done,
            "bash: rg -n \"flush_tail\" src/proxy/",
            3,
            28,
            54_200,
        ),
        (
            "Static check passed. Implementation Analyst inspecting real callers and EOF drain path.",
            SubagentState::Done,
            "repo_map read src/proxy/stream.rs:95-125",
            4,
            30,
            54_800,
        ),
        (
            "Static check passed. Implementation Analyst inspecting real callers and EOF drain path.",
            SubagentState::Done,
            "Found missing flush_tail() on EOF at stream.rs:112",
            4,
            31,
            54_800,
        ),
        (
            "Static check passed. Implementation Analyst inspecting real callers and EOF drain path.",
            SubagentState::Done,
            "Found missing flush_tail() on EOF at stream.rs:112",
            4,
            32,
            54_800,
        ),
    ];
    for (idx, (reason, scout_st, analyst_det, steps, el, ctx_t)) in
        analyst_frames.iter().enumerate()
    {
        let subs = vec![
            LiveSubagent {
                role: "scout".into(),
                task: "Trace all body readers calling proxy::stream".into(),
                worktree: false,
                slot_id: Some(1),
                status: scout_st.clone(),
                detail: if *scout_st == SubagentState::Done {
                    "done".into()
                } else {
                    "repo_map search ProxyStream".into()
                },
                steps: 3,
                started: Instant::now() - Duration::from_secs(2 + idx as u64),
                finished_secs: (*scout_st == SubagentState::Done).then_some(3),
            },
            LiveSubagent {
                role: "analyst".into(),
                task: "Inspect implementation against frozen criteria".into(),
                worktree: false,
                slot_id: Some(2),
                status: SubagentState::Running,
                detail: (*analyst_det).into(),
                steps: *steps,
                started: Instant::now() - Duration::from_secs(1 + idx as u64),
                finished_secs: None,
            },
        ];
        let run = make_run(
            *el,
            "Goal pass 1 · Implementation Analyst verifying C1–C3...",
            "",
            reason,
            None,
            "",
            subs,
            *ctx_t,
            61.5,
        );
        let sk = s_k1.clone();
        snap!(11, 80, |app| {
            app.lines = vec![
                "You: /goal Fix streaming body backpressure when downstream stalls".into(),
                "$ cargo check --tests".into(),
                "> Finished `dev` profile in 0.9s (0 warnings)".into(),
            ];
            app.live_thinking_open = true;
            app.rp.ctx_tokens = *ctx_t;
            app.runs.insert(sk, run);
        });
    }

    // =========================================================================
    // ACT 4: C3 FAIL caught -> Fresh Pass 2 Context Roll -> Fix & Tests
    // =========================================================================
    write_goal(
        "implement",
        2,
        CriterionStatus::Pass,
        CriterionStatus::Pass,
        CriterionStatus::Fail,
        "src/proxy/stream.rs:112 missing flush_tail() on EOF",
    );
    let pass2_finding = "--- final ---\n**Pass 1 Analyst Finding (`C3`):** `src/proxy/stream.rs:112` exits the pump loop on upstream EOF without draining the buffered tail chunk after a backpressure pause. Rolling fresh Pass 2 context to fix and add regression coverage.";
    let pass2_steps: &[(&str, &str, &str, usize, u64, u32)] = &[
        (
            "edit_file src/proxy/stream.rs · tests/stream_eof.rs",
            "adding stream.flush_tail().await? after EOF loop...",
            "Rolling fresh Pass 2 context to fix `C3`...",
            14_600,
            34,
            18,
        ),
        (
            "edit_file src/proxy/stream.rs · tests/stream_eof.rs",
            "adding stream.flush_tail().await? after EOF loop...",
            "Rolling fresh Pass 2 context to fix `C3`...",
            15_800,
            35,
            11,
        ),
        (
            "edit_file src/proxy/stream.rs · tests/stream_eof.rs",
            "updated src/proxy/stream.rs (+9 -1), created tests/stream_eof.rs (+39)",
            "Added `stream.flush_tail().await?` after EOF and regression test `tests/stream_eof.rs:38`.",
            17_400,
            37,
            12,
        ),
        (
            "cargo test --offline",
            "running 48 tests\ntest proxy::backpressure::tests::pauses_upstream_at_256k_high_water ... ok",
            "Added `stream.flush_tail().await?` after EOF and regression test `tests/stream_eof.rs:38`. Running verification...",
            18_600,
            39,
            11,
        ),
        (
            "cargo test --offline",
            "test proxy::backpressure::tests::pauses_upstream_at_256k_high_water ... ok\ntest proxy::stream::tests::cancels_stalled_downstream_without_leaks ... ok",
            "Added `stream.flush_tail().await?` after EOF and regression test `tests/stream_eof.rs:38`. Running verification...",
            19_400,
            40,
            11,
        ),
        (
            "cargo test --offline",
            "test proxy::stream::tests::cancels_stalled_downstream_without_leaks ... ok\ntest proxy::stream::tests::flushes_final_chunk_on_eof_after_resume ... ok\ntest result: ok. 48 passed; 0 failed",
            "Added `stream.flush_tail().await?` after EOF and regression test `tests/stream_eof.rs:38`. All 48 tests passed.",
            21_200,
            42,
            16,
        ),
    ];
    for (cmd, out, partial, ctx_t, el, delay) in pass2_steps {
        let run = make_run(
            *el,
            "Goal pass 2 · fresh context · verifying C3",
            partial,
            "",
            Some(cmd),
            out,
            vec![],
            *ctx_t,
            66.1,
        );
        let sk = s_k1.clone();
        snap!(*delay, 80, |app| {
            app.live_thinking_open = false;
            app.lines = vec![
                "You: /goal Fix streaming body backpressure when downstream stalls".into(),
                pass2_finding.into(),
            ];
            app.rp.ctx_tokens = *ctx_t;
            app.rp.goal_cache = None;
            app.runs.insert(sk, run);
        });
    }

    // Brief beat showing all 3 criteria green (3/3) right before Goal completes!
    write_goal(
        "verify",
        2,
        CriterionStatus::Pass,
        CriterionStatus::Pass,
        CriterionStatus::Pass,
        "tests/stream_eof.rs:38",
    );
    write_plan("done", "done", "done");
    for el in [43u64, 44u64] {
        let run = make_run(
            el,
            "Goal pass 2 · all 3 criteria verified",
            "",
            "",
            None,
            "",
            vec![],
            22_400,
            66.1,
        );
        let sk = s_k1.clone();
        snap!(16, 80, |app| {
            app.rp.ctx_tokens = 22_400;
            app.rp.goal_cache = None;
            app.rp.plan_cache = None;
            app.runs.insert(sk, run);
        });
    }

    // =========================================================================
    // ACT 5: Fluid streaming final report + auto-cleared Overview + Context
    // =========================================================================
    let _ = fs::remove_file(s_k1.join("goal.json"));
    let final_chunks = [
        "**Goal Verified",
        "**Goal Verified & Achieved**",
        "**Goal Verified & Achieved**\n\nVerified in **2 fresh-context passes**",
        "**Goal Verified & Achieved**\n\nVerified in **2 fresh-context passes** inside isolated worktree `wt-goal` (review and apply anytime from **Changes › Worktrees**).",
        "**Goal Verified & Achieved**\n\nVerified in **2 fresh-context passes** inside isolated worktree `wt-goal` (review and apply anytime from **Changes › Worktrees**).\n\n- **C1** `src/proxy/backpressure.rs:18`",
        "**Goal Verified & Achieved**\n\nVerified in **2 fresh-context passes** inside isolated worktree `wt-goal` (review and apply anytime from **Changes › Worktrees**).\n\n- **C1** `src/proxy/backpressure.rs:18` — bounded channel pauses upstream reads at 256 KB high-water mark",
        "**Goal Verified & Achieved**\n\nVerified in **2 fresh-context passes** inside isolated worktree `wt-goal` (review and apply anytime from **Changes › Worktrees**).\n\n- **C1** `src/proxy/backpressure.rs:18` — bounded channel pauses upstream reads at 256 KB high-water mark\n- **C2** `src/proxy/stream.rs:94`",
        "**Goal Verified & Achieved**\n\nVerified in **2 fresh-context passes** inside isolated worktree `wt-goal` (review and apply anytime from **Changes › Worktrees**).\n\n- **C1** `src/proxy/backpressure.rs:18` — bounded channel pauses upstream reads at 256 KB high-water mark\n- **C2** `src/proxy/stream.rs:94` — cancels stalled downstream writes cleanly without leaking tasks",
        "**Goal Verified & Achieved**\n\nVerified in **2 fresh-context passes** inside isolated worktree `wt-goal` (review and apply anytime from **Changes › Worktrees**).\n\n- **C1** `src/proxy/backpressure.rs:18` — bounded channel pauses upstream reads at 256 KB high-water mark\n- **C2** `src/proxy/stream.rs:94` — cancels stalled downstream writes cleanly without leaking tasks\n- **C3** `tests/stream_eof.rs:38`",
        "**Goal Verified & Achieved**\n\nVerified in **2 fresh-context passes** inside isolated worktree `wt-goal` (review and apply anytime from **Changes › Worktrees**).\n\n- **C1** `src/proxy/backpressure.rs:18` — bounded channel pauses upstream reads at 256 KB high-water mark\n- **C2** `src/proxy/stream.rs:94` — cancels stalled downstream writes cleanly without leaking tasks\n- **C3** `tests/stream_eof.rs:38` — Pass 2 fixed final-chunk drain on EOF when downstream resumes",
        "**Goal Verified & Achieved**\n\nVerified in **2 fresh-context passes** inside isolated worktree `wt-goal` (review and apply anytime from **Changes › Worktrees**).\n\n- **C1** `src/proxy/backpressure.rs:18` — bounded channel pauses upstream reads at 256 KB high-water mark\n- **C2** `src/proxy/stream.rs:94` — cancels stalled downstream writes cleanly without leaking tasks\n- **C3** `tests/stream_eof.rs:38` — Pass 2 fixed final-chunk drain on EOF when downstream resumes\n\n```rust\nwhile let Some(chunk) = upstream.next().await {\n```",
        "**Goal Verified & Achieved**\n\nVerified in **2 fresh-context passes** inside isolated worktree `wt-goal` (review and apply anytime from **Changes › Worktrees**).\n\n- **C1** `src/proxy/backpressure.rs:18` — bounded channel pauses upstream reads at 256 KB high-water mark\n- **C2** `src/proxy/stream.rs:94` — cancels stalled downstream writes cleanly without leaking tasks\n- **C3** `tests/stream_eof.rs:38` — Pass 2 fixed final-chunk drain on EOF when downstream resumes\n\n```rust\nwhile let Some(chunk) = upstream.next().await {\n    permit.send(chunk?).await\n```",
        "**Goal Verified & Achieved**\n\nVerified in **2 fresh-context passes** inside isolated worktree `wt-goal` (review and apply anytime from **Changes › Worktrees**).\n\n- **C1** `src/proxy/backpressure.rs:18` — bounded channel pauses upstream reads at 256 KB high-water mark\n- **C2** `src/proxy/stream.rs:94` — cancels stalled downstream writes cleanly without leaking tasks\n- **C3** `tests/stream_eof.rs:38` — Pass 2 fixed final-chunk drain on EOF when downstream resumes\n\n```rust\nwhile let Some(chunk) = upstream.next().await {\n    permit.send(chunk?).await.map_err(|_| ProxyError::DownstreamClosed)?;\n}\n```",
        "**Goal Verified & Achieved**\n\nVerified in **2 fresh-context passes** inside isolated worktree `wt-goal` (review and apply anytime from **Changes › Worktrees**).\n\n- **C1** `src/proxy/backpressure.rs:18` — bounded channel pauses upstream reads at 256 KB high-water mark\n- **C2** `src/proxy/stream.rs:94` — cancels stalled downstream writes cleanly without leaking tasks\n- **C3** `tests/stream_eof.rs:38` — Pass 2 fixed final-chunk drain on EOF when downstream resumes\n\n```rust\nwhile let Some(chunk) = upstream.next().await {\n    permit.send(chunk?).await.map_err(|_| ProxyError::DownstreamClosed)?;\n}\nstream.flush_tail().await?;\n```",
    ];
    for (i, chunk) in final_chunks.iter().enumerate() {
        let run = make_run(
            45,
            "Goal pass 2 · summarizing verified criteria",
            chunk,
            "",
            None,
            "",
            vec![],
            22_600 + i * 16,
            66.1,
        );
        let sk = s_k1.clone();
        snap!(6, 50, |app| {
            app.lines = vec![
                "You: /goal Fix streaming body backpressure when downstream stalls".into(),
                "$ cargo test --offline".into(),
                "> test result: ok. 48 passed; 0 failed; 0 ignored".into(),
            ];
            app.rp.goal_cache = None;
            app.runs.insert(sk, run);
        });
    }

    // Completed state: run finishes, Changes badge updates, then Context expands cleanly!
    let final_report = format!("--- final ---\n{}", final_chunks.last().unwrap());
    let dc = demo_changes;
    let p_k_end = p_kestrel.clone();
    snap!(30, 0, |app| {
        app.runs.clear();
        app.lines = vec![
            "You: /goal Fix streaming body backpressure when downstream stalls".into(),
            "$ cargo test --offline".into(),
            "> test result: ok. 48 passed; 0 failed; 0 ignored".into(),
            final_report,
            "@turn Done · 2 passes · 66.1 tok/s".into(),
        ];
        app.git.status = Some(GitStatusSnapshot {
            workdir: p_k_end,
            branch: "main".into(),
            changed: dc,
        });
        app.rp.ctx_tokens = 22_800;
        app.rp.ctx_measured = true;
        app.rp.ctx_expanded = false;
        app.rp.goal_cache = None;
    });

    // Final hold with redesigned Context panel expanded!
    snap!(300, 0, |app| {
        app.rp.ctx_expanded = true;
        app.rp.ctx_breakdown = ContextBreakdown {
            system_tokens: 2_400,
            chat_tokens: 6_900,
            tool_tokens: 11_100,
            reasoning_tokens: 2_400,
            prunable_count: 1,
            prunable_tokens: 4_800,
        };
    });

    assert!(frame_idx >= 70, "expected fluid multi-frame demo, got {frame_idx}");
    let _ = fs::remove_dir_all(&root);
}
