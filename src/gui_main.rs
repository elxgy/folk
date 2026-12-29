// folk-gui: native GPUI 0.3.0 desktop entrypoint over `src/gui/`.
mod gui;

use folk::agent::Config;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let settings = gui::persistence::load_settings();
    let cwd = std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from("."));
    let cfg = gui::resolve_gui_config(&args, &settings, &cwd, |k| std::env::var(k).ok());
    if args.iter().any(|a| a == "--print-config") {
        println!(
            "base_url={}\nmodel={}\nworkdir={}",
            cfg.base_url,
            cfg.model,
            cfg.workdir.display()
        );
        return;
    }
    let _ = Config::default();
    gui::run_desktop(cfg);
}
