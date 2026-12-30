// folk-gui: native GPUI 0.3.0 desktop entrypoint over `src/gui/`.
mod gui;

use folk::agent::{self, AgentEvent, Config};
use std::path::PathBuf;

fn run_selftest(args: &[String]) {
    let mut cfg = Config::from_env();
    cfg.workdir = std::env::var("HOME")
        .unwrap_or_else(|_| ".".to_string())
        .into();
    let mut consumed = vec![false; args.len()];
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--selftest" => {
                consumed[i] = true;
                i += 1;
            }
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
        .unwrap_or_else(|| "List the files in this directory using bash.".to_string());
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
            AgentEvent::Delta { text } => print!("{text}"),
            AgentEvent::Final { text } => println!("\n{text}"),
            AgentEvent::Error { message } => eprintln!("error: {message}"),
            _ => {}
        },
        agent::AgentHooks::default(),
    );
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--selftest") {
        run_selftest(&args);
        return;
    }

    let settings = gui::persistence::load_settings();
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let cfg = gui::resolve_gui_config(&args, &settings, &cwd, |k| std::env::var(k).ok());
    if args.iter().any(|a| a == "--print-config") {
        println!(
            "base_url={} model={} max_turns={} temperature={} reasoning_effort={} max_tokens={} compact={} compact_threshold={} oracle_mode={} workdir={}",
            cfg.base_url,
            cfg.model,
            cfg.max_turns,
            cfg.temperature,
            cfg.reasoning_effort,
            cfg.max_tokens,
            cfg.compact,
            cfg.compact_threshold,
            cfg.oracle.mode,
            cfg.workdir.display()
        );
        return;
    }

    let demo = args
        .iter()
        .position(|a| a == "--demo")
        .and_then(|i| args.get(i + 1))
        .filter(|v| !v.starts_with("--"))
        .cloned();
    let script = args
        .iter()
        .position(|a| a == "--script")
        .and_then(|i| args.get(i + 1))
        .map(|s| s.split('|').map(str::to_string).collect::<Vec<String>>())
        .unwrap_or_default();

    gui::run_desktop(cfg, demo, script);
}
