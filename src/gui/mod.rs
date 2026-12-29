// folk-gui module root.
pub(crate) mod app;
pub(crate) mod chat;
pub(crate) mod file_viewer;
pub(crate) mod modals;
pub(crate) mod persistence;
pub(crate) mod render;
pub(crate) mod right_panel;
pub(crate) mod settings;
pub(crate) mod sidebar;
pub(crate) mod theme;
pub(crate) mod ui_kit;

pub(crate) use app::*;

#[cfg(test)]
mod tests;
