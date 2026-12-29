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
pub(crate) mod theme;
pub(crate) mod ui_kit;

#[cfg(test)]
mod tests;

#[allow(unused_imports)]
pub(crate) use app::*;
pub(crate) use root::{register_folk_keybindings, FolkRoot};

use folk::agent::Config;
use gpui::{size, App, AppContext, Bounds, WindowBounds, WindowOptions};
use theme::FolkAssets;

pub(crate) fn run_desktop(cfg: Config) {
    gpui_platform::application()
        .with_assets(FolkAssets)
        .with_quit_mode(gpui::QuitMode::LastWindowClosed)
        .run(move |cx: &mut App| {
            register_folk_keybindings(cx);
            let bounds = Bounds::centered(None, size(gpui::px(1400.0), gpui::px(900.0)), cx);
            let cfg_open = cfg.clone();
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    ..Default::default()
                },
                |_, cx| cx.new(|cx| FolkRoot::new(cfg_open, cx)),
            )
            .detach();
            cx.activate(true);
        });
}
