// GPUI 0.3.0 native desktop frontend for folk.
pub(crate) mod app;
pub(crate) mod chat;
pub(crate) mod file_viewer;
pub(crate) mod modals;
pub(crate) mod persistence;
pub(crate) mod render;
pub(crate) mod right_panel;
pub(crate) mod root;
pub(crate) mod settings;
pub(crate) mod sidebar;
pub(crate) mod terminal;
pub(crate) mod theme;
pub(crate) mod ui_kit;

#[cfg(test)]
mod tests;

#[allow(unused_imports)]
pub(crate) use app::*;
pub(crate) use root::{register_folk_keybindings, FolkRoot};

use folk::agent::Config;
use gpui::{size, App, AppContext, Bounds, WindowBounds, WindowOptions};
use std::sync::Arc;
use theme::FolkAssets;

const APP_ICON_PNG: &[u8] = include_bytes!("../../assets/folk-icon-128.png");

fn load_app_icon() -> Option<Arc<image::RgbaImage>> {
    let img = image::load_from_memory(APP_ICON_PNG).ok()?;
    Some(Arc::new(img.to_rgba8()))
}

pub(crate) fn run_desktop(cfg: Config, demo: Option<String>, script: Vec<String>) {
    let icon = load_app_icon();
    gpui_platform::application()
        .with_assets(FolkAssets)
        .with_quit_mode(gpui::QuitMode::LastWindowClosed)
        .run(move |cx: &mut App| {
            register_folk_keybindings(cx);
            let bounds = Bounds::centered(None, size(gpui::px(1400.0), gpui::px(900.0)), cx);
            let cfg_open = cfg.clone();
            let demo_open = demo.clone();
            let script_open = script.clone();
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    app_id: Some("folk".to_string()),
                    window_min_size: Some(size(gpui::px(900.0), gpui::px(640.0))),
                    icon: icon.clone(),
                    ..Default::default()
                },
                |_, cx| {
                    cx.new(|cx| {
                        let mut app = FolkApp::new(cfg_open);
                        app.demo.task = demo_open;
                        app.demo.script = script_open;
                        FolkRoot::from_app(app, cx)
                    })
                },
            )
            .detach();
            cx.activate(true);
        });
    folk::agent::stop_searxng_if_owned();
}
