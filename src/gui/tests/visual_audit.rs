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
    ModelInfo, ServerHealth, TurnTimings, GOAL_WORKTREE_NAME,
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
                app.demo.mode = true;
                app.server.ok = true;
                app.server.probed_once = true;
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
                    chat_tokens: 16_400,
                    tool_tokens: 25_800,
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
    app.lines = vec![
        "You: Port folk-gui to Zed's standalone GPUI 0.3.0 with hardware-accelerated charts and zero idle CPU.".into(),
        "@tool rg -n \"PathBuilder\" src/gui/\nsrc/gui/right_panel/widget_ui/charts.rs:198\nsrc/gui/ui_kit/controls.rs:285".into(),
        "@thought Checking WGPU headless rendering and CosmicText shaping for multiline Shift+Enter without frame flicker.".into(),
        "@subagent 2 workers\n=== [s1] theme-porter ===\nPorted all 4 dual-mode palettes and custom theme JSON loader to gpui::Hsla.\n=== [s2] widget-charts ===\nBuilt GPU canvas gauges, area/bar charts, and theme-aware SVG renderer.".into(),
        "Final: Migrated `folk-gui` onto **GPUI 0.3.0** (`WGPU` + `CosmicText`) while keeping the `folk` CLI binary 100% std-only.\n\n### What improved\n- **Zero idle CPU** — `RepaintWake` bridges worker threads directly into GPUI's async executor.\n- **Zero `Shift+Enter` flicker** — two-pass `request_measured_layout` sizes the multiline composer synchronously.\n- **GPU native widgets** — 240° arc gauges, area/bar charts, and theme-aware SVGs paint directly via `PathBuilder`.\n\n```rust\nlet mut pb = PathBuilder::stroke(px(2.0));\npb.move_to(p0);\npb.line_to(p1);\nwindow.paint_path(pb.build()?, t.link);\n```\n\n| Subsystem | Previous | GPUI 0.3.0 |\n| --- | --- | --- |\n| Idle CPU | 2–5% repaint loop | **0.0%** event-driven |\n| Shift+Enter | 1-frame height jump | **Single-pass exact** |\n| Charts & Gauges | CPU tessellation | **GPU PathBuilder** |".into(),
        "@summary 2.1s · 58.4 tok/s · 94% KV cache hit".into(),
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
        ];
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
}

#[test]
fn audit_05_modals_and_settings() {
    render_audit_png("07_settings_appearance.png", 1440.0, 900.0, |app| {
        app.apply_theme("storm-slate", Appearance::Dark, false);
        seed_rich_conversation(app);
        app.open_settings();
        app.settings.tab = 2;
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
