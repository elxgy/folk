// folk-gui: thin native egui/eframe entrypoint over the modular `src/gui/` shell.
use eframe::egui;
use folk::agent::{self, AgentEvent, Config};
use std::env;
use std::path::PathBuf;
use std::sync::Arc;

mod gui;
use gui::persistence::{ensure_project, load_sessions, load_settings, save_settings, session_cwd, GuiSettings};
use gui::theme::truncate;
use gui::{resolve_gui_config, FolkApp};

const APP_ICON_PNG: &[u8] = include_bytes!("../assets/folk-icon-128.png");

fn load_app_icon() -> Option<Arc<egui::IconData>> {
    let img = image::load_from_memory(APP_ICON_PNG).ok()?;
    let rgba = img.to_rgba8();
    let (width, height) = rgba.dimensions();
    Some(Arc::new(egui::IconData {
        rgba: rgba.into_raw(),
        width,
        height,
    }))
}

fn parse_gui_args(persist: bool) -> Config {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.iter().any(|a| a == "--selftest") {
        let mut cfg = Config::from_env();
        cfg.workdir = env::var("HOME").unwrap_or_else(|_| ".".to_string()).into();
        let mut consumed = vec![false; args.len()];
        let mut i = 0;
        while i < args.len() {
            match args[i].as_str() {
                "--workdir" => {
                    if let Some(v) = args.get(i + 1) {
                        cfg.workdir = PathBuf::from(v);
                        consumed[i] = true;
                        consumed[i + 1] = true;
                    }
                    i += 2;
                }
                "--session" => {
                    if let Some(v) = args.get(i + 1) {
                        cfg.session_dir = Some(PathBuf::from(v));
                        consumed[i] = true;
                        consumed[i + 1] = true;
                    }
                    i += 2;
                }
                _ => i += 1,
            }
        }
        let task = args
            .iter()
            .enumerate()
            .find(|(idx, a)| !consumed[*idx] && !a.starts_with('-'))
            .map(|(_, a)| a.clone())
            .unwrap_or_else(|| {
                "What is the largest Markdown file under f15c-docs/evidence? Use bash.".to_string()
            });
        let transcript_path = cfg
            .session_dir
            .as_ref()
            .map(|d| d.join("transcript.json"))
            .unwrap_or_else(|| PathBuf::from("transcript.json"));
        let initial =
            agent::load_or_init_messages_for_config(&transcript_path, &cfg, task, false, false);
        let _ = agent::run_agent_with_loop(
            &cfg,
            initial,
            &|e: &AgentEvent| match e {
                AgentEvent::Turn {
                    n, context_tokens, ..
                } => println!("turn {n} ctx~{context_tokens}"),
                AgentEvent::ToolCall { command, .. } => println!("$ {command}"),
                AgentEvent::ToolResult { output, .. } => println!("{}", truncate(output, 2000)),
                AgentEvent::Final { text } => println!("--- final ---\n{text}"),
                AgentEvent::Error { message } => eprintln!("ERROR: {message}"),
                _ => {}
            },
            agent::AgentHooks::default(),
        );
        std::process::exit(0);
    }

    // Precedence: defaults → settings.json → FOLK_* env vars → CLI flags.
    let settings = load_settings();
    let cwd = env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let cfg = resolve_gui_config(&args, &settings, &cwd, |k| env::var(k).ok());
    let mut projects = if settings.projects_known {
        settings.projects.clone()
    } else {
        let mut seeded = Vec::new();
        ensure_project(&mut seeded, &cfg.workdir.display().to_string());
        for (d, _, _) in load_sessions(None) {
            if let Some(c) = session_cwd(&d) {
                ensure_project(&mut seeded, &c);
            }
        }
        seeded
    };
    ensure_project(&mut projects, &cfg.workdir.display().to_string());
    // Preserve loaded UI, theme, preset, API key, and compaction preferences when saving.
    if persist {
        let _ = save_settings(&GuiSettings {
            base_url: cfg.base_url.clone(),
            model: cfg.model.clone(),
            api_key: cfg.api_key.clone(),
            max_turns: cfg.max_turns,
            temperature: cfg.temperature,
            reasoning_effort: cfg.reasoning_effort.clone(),
            max_tokens: cfg.max_tokens,
            compact: cfg.compact,
            compact_threshold: cfg.compact_threshold,
            workdir: cfg.workdir.display().to_string(),
            projects,
            projects_known: true,
            presets: settings.presets,
            presets_known: settings.presets_known,
            ui_scale: settings.ui_scale,
            chat_max_w: settings.chat_max_w,
            density_compact: settings.density_compact,
            theme_id: settings.theme_id,
            appearance: settings.appearance,
            sidebar_open: settings.sidebar_open,
            sidebar_w: settings.sidebar_w,
            right_panel_open: settings.right_panel_open,
            right_panel_w: settings.right_panel_w,
            oracle_mode: cfg.oracle.mode.clone(),
            oracle_model: cfg.oracle.model.clone(),
            oracle_agent: cfg.oracle.agent.clone(),
            oracle_max_calls: cfg.oracle.max_calls,
            loop_mode: cfg.loop_cfg.mode.as_str().to_string(),
            loop_max_passes: cfg.loop_cfg.max_passes,
            loop_verify_cmd: cfg.loop_cfg.verify_cmd.clone(),
            search_provider: cfg.search_provider.clone(),
            search_url: cfg.search_url.clone(),
            search_api_key: cfg.search_api_key.clone(),
            project_settings: settings.project_settings,
            stashed_prompts: settings.stashed_prompts,
            last_ctx_window: settings.last_ctx_window,
            last_ctx_slots: settings.last_ctx_slots,
            last_ctx_base_url: settings.last_ctx_base_url,
            last_ctx_model: settings.last_ctx_model,
        });
    }
    cfg
}

fn main() {
    if env::args().any(|a| a == "--print-config") {
        let cfg = parse_gui_args(false);
        println!(
            "base_url={} model={} max_turns={} temperature={} reasoning_effort={} max_tokens={} compact={} compact_threshold={} oracle_mode={}",
            cfg.base_url,
            cfg.model,
            cfg.max_turns,
            cfg.temperature,
            cfg.reasoning_effort,
            cfg.max_tokens,
            cfg.compact,
            cfg.compact_threshold,
            cfg.oracle.mode
        );
        std::process::exit(0);
    }

    let cfg = parse_gui_args(false);
    let raw_args: Vec<String> = env::args().collect();
    let demo = raw_args
        .iter()
        .position(|a| a == "--demo")
        .and_then(|i| raw_args.get(i + 1))
        .filter(|v| !v.starts_with("--"))
        .cloned();
    let script = env::args()
        .position(|a| a == "--script")
        .and_then(|i| env::args().nth(i + 1))
        .map(|s| s.split('|').map(str::to_string).collect::<Vec<String>>())
        .unwrap_or_default();
    let mut viewport = egui::ViewportBuilder::default()
        .with_app_id("folk")
        .with_inner_size([1360.0, 880.0])
        .with_min_inner_size([900.0, 640.0])
        .with_title("folk");
    if let Some(icon) = load_app_icon() {
        viewport = viewport.with_icon(icon);
    }
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    eframe::run_native(
        "folk",
        options,
        Box::new(move |cc| {
            let mut app = FolkApp::new(cfg.clone());
            app.demo.task = demo.clone();
            app.demo.script = script.clone();
            app.init_ctx(&cc.egui_ctx);
            Ok(Box::new(app))
        }),
    )
    .expect("failed to start egui runtime");
}
