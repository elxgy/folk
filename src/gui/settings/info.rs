// Settings: Keyboard shortcuts reference and About / Data paths pages.
use crate::gui::persistence::folk_dir;
use crate::gui::theme::*;
use crate::gui::ui_kit;
use crate::gui::{dir_usage, FolkApp};
use eframe::egui::{self, Align2, RichText, Sense, Vec2};
use std::env;

impl FolkApp {
    pub(super) fn settings_page_keyboard(&mut self, ui: &mut egui::Ui) {
        ui_kit::section_card(ui, "", "", |ui| {
            let rows: [(&str, &str); 14] = [
                ("Send message / Steer while running", "Enter"),
                ("Queue follow-up while running", "Ctrl+Enter"),
                ("New line", "Shift+Enter"),
                ("Paste image from clipboard", "Ctrl+V"),
                ("Command palette", "Ctrl+K"),
                ("Open settings", "Ctrl+,"),
                ("Focus search (settings)", "/"),
                ("Find in thread / file", "Ctrl+F"),
                ("Next / previous match", "Enter"),
                ("Select line range (file viewer)", "Shift+Click"),
                ("New thread", "Ctrl+N"),
                ("Toggle sidebar", "Ctrl+B"),
                ("Toggle right panel", "Ctrl+Shift+B"),
                ("Stop generation / Close", "Esc"),
            ];
            for (i, (title, keys)) in rows.iter().enumerate() {
                if i > 0 {
                    ui_kit::hairline(ui, 0.0);
                }
                Self::s_row(ui, title, "", 210.0, |ui| ui_kit::kbd_badge(ui, keys));
            }
            ui_kit::hairline(ui, 0.0);
            Self::s_row(ui, "Zoom UI (in / out / reset)", "", 280.0, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(10.0, 0.0);
                    ui_kit::kbd_badge(ui, "Ctrl+0");
                    ui_kit::kbd_badge(ui, "Ctrl+-");
                    ui_kit::kbd_badge(ui, "Ctrl+=");
                });
            });
        });
        ui_kit::section_card(ui, "Slash commands", "", |ui| {
            let cmds: [(&str, &str); 12] = [
                ("Summarize older turns", "/compact [focus]"),
                ("Set reasoning effort", "/effort low|high|…"),
                ("Set iterative loop mode", "/loop [off|auto|deep|race]"),
                ("Switch to Auto loop", "/refine"),
                ("Auto-verify or one-off cmd", "/verify [cmd]"),
                ("Consult bigger model", "/oracle <question>"),
                ("Branch thread copy", "/branch"),
                ("Stash / view drafts", "/stash"),
                ("Save git checkpoint", "/checkpoint [label]"),
                ("Restore latest checkpoint", "/undo"),
                ("Open fresh draft thread", "/clear"),
                ("Show command help", "/help"),
            ];
            for (i, (title, cmd)) in cmds.iter().enumerate() {
                if i > 0 {
                    ui_kit::hairline(ui, 0.0);
                }
                Self::s_row(ui, title, "", 220.0, |ui| ui_kit::kbd_badge(ui, cmd));
            }
        });
    }

    pub(super) fn settings_page_about(&mut self, ui: &mut egui::Ui) {
        let text_cw = 360.0_f32.min((ui.available_width() * 0.45).max(160.0));
        let home = env::var("HOME").unwrap_or_default();
        let display_root = |p: &std::path::Path| -> String {
            let s = p.display().to_string();
            if !home.is_empty() {
                if let Some(rest) = s.strip_prefix(&home) {
                    return format!("~{rest}");
                }
            }
            s
        };
        let model_desc = if self.server.ctx_window > 0 {
            if self.server.slots > 0 {
                format!(
                    "{} · {} tok · {} slot{}",
                    self.server.model,
                    fmt_k(self.server.ctx_window),
                    self.server.slots,
                    if self.server.slots == 1 { "" } else { "s" }
                )
            } else {
                format!("{} · {} tok", self.server.model, fmt_k(self.server.ctx_window))
            }
        } else {
            self.server.model.clone()
        };
        let mut copy: Option<String> = None;
        ui_kit::section_card(ui, "", "", |ui| {
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(12.0, 0.0);
                let (mrect, _) = ui.allocate_exact_size(Vec2::splat(32.0), Sense::hover());
                paint_folk_mark(ui.painter(), mrect, theme());
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(0.0, 1.0);
                    ui.label(RichText::new("folk").font(fb(T_TITLE)).color(theme().ink));
                    ui.label(
                        RichText::new("Local-model coding agent harness")
                            .font(f(T_SMALL))
                            .color(theme().muted),
                    );
                });
            });
            ui.add_space(12.0);
            ui_kit::hairline(ui, 0.0);
            Self::s_row(ui, "Version", "", text_cw, |ui| {
                let ver = concat!("v", env!("CARGO_PKG_VERSION"));
                let (rect, _) = ui.allocate_exact_size(Vec2::new(80.0, 24.0), Sense::hover());
                ui.painter().text(
                    egui::pos2(rect.max.x, rect.center().y),
                    Align2::RIGHT_CENTER,
                    ver,
                    f(T_MICRO),
                    theme().muted,
                );
            });
            ui_kit::hairline(ui, 0.0);
            Self::s_row(ui, "Active model", "", text_cw, |ui| {
                let value = if self.server.probe_pending {
                    format!("{model_desc} · probing…")
                } else if self.server.ok {
                    model_desc.clone()
                } else {
                    format!("{model_desc} · offline")
                };
                let (rect, _) = ui.allocate_exact_size(Vec2::new(text_cw, 24.0), Sense::hover());
                ui.painter().text(
                    egui::pos2(rect.max.x, rect.center().y),
                    Align2::RIGHT_CENTER,
                    ellipsize(ui.ctx(), &value, f(T_SMALL), (text_cw - 4.0).max(40.0)),
                    f(T_SMALL),
                    theme().soft,
                );
            });
        });
        let folk_root = folk_dir();
        let sessions_dir = folk_root.join("sessions");
        let (_, sess_bytes) = dir_usage(&sessions_dir);
        let threads = self.sessions.len();
        let themes_path = folk_root.join("themes");
        let settings_path = folk_root.join("settings.json");
        let widgets_path = folk_root.join("widgets.json");
        let files: [(&str, String, String); 4] = [
            (
                "Settings",
                display_root(&settings_path),
                settings_path.display().to_string(),
            ),
            (
                "Sessions",
                format!(
                    "{} · {} thread{} · {}",
                    display_root(&sessions_dir),
                    threads,
                    if threads == 1 { "" } else { "s" },
                    fmt_size(sess_bytes as usize)
                ),
                sessions_dir.display().to_string(),
            ),
            (
                "Widgets",
                display_root(&widgets_path),
                widgets_path.display().to_string(),
            ),
            (
                "Themes",
                display_root(&themes_path),
                themes_path.display().to_string(),
            ),
        ];
        let mut open_sessions = false;
        ui_kit::section_card(ui, "Data", "", |ui| {
            for (i, (title, short, full)) in files.iter().enumerate() {
                if i > 0 {
                    ui_kit::hairline(ui, 0.0);
                }
                let is_sessions = *title == "Sessions";
                let clicked = Self::s_row(
                    ui,
                    title,
                    short,
                    if is_sessions { 236.0 } else { 140.0 },
                    |ui| {
                        let copy_clicked = ui_kit::button(
                            ui,
                            &format!("copy-{title}"),
                            "Copy",
                            Some(Ico::Copy),
                            false,
                        );
                        if is_sessions {
                            ui.add_space(8.0);
                            if ui_kit::button(
                                ui,
                                "open-sessions",
                                "Open folder",
                                Some(Ico::FolderOpen),
                                false,
                            ) {
                                open_sessions = true;
                            }
                        }
                        copy_clicked
                    },
                );
                if clicked {
                    copy = Some(full.clone());
                }
            }
        });
        if let Some(p) = copy {
            ui.ctx().copy_text(p);
            self.toast("Copied", false);
        }
        if open_sessions {
            if let Err(e) = std::process::Command::new("xdg-open")
                .arg(&sessions_dir)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
            {
                self.toast(&format!("Cannot open folder: {e}"), true);
            }
        }
    }
}
