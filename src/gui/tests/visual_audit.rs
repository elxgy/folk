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
    render_audit_png("03_live_goal_subagents.png", 1440.0, 900.0, move |app| {
        app.apply_theme("storm-slate", Appearance::Dark, false);
        app.cfg.session_dir = Some(sd_clone.clone());
        app.lines = vec![
            "You: /goal Migrate folk-gui to GPUI 0.3.0 and verify all views visually".into(),
            "@subagent parallel (1): worker\n=== [1] worker ===\nVerified 4-slot KV affinity and clean worktree diff.\n[worktree kept: /tmp/wt-sub]".into(),
        ];
        app.rp.ctx_expanded = false;
        app.rp
            .expanded_subagent_rows
            .insert("hist:1:0:worker".into());
        let (_tx, rx) = std::sync::mpsc::channel();
        let (stx, _srx) = std::sync::mpsc::channel();
        app.runs.insert(
            sd_clone,
            ActiveRun {
                rx,
                steer_tx: stx,
                cancel: Arc::new(AtomicBool::new(false)),
                started: Instant::now(),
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
