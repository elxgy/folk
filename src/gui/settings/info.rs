// Settings: Keyboard shortcuts reference and About / Data paths pages (section-separated).
use super::{kbd_pill, open_in_file_manager, section_card, settings_row};
use crate::gui::app::dir_usage;
use crate::gui::persistence::folk_dir;
use crate::gui::root::FolkRoot;
use crate::gui::theme::{
    fmt_k, fmt_size, folk_mark, spx as px, Ico, Theme, T_CAPTION, T_MICRO, T_SMALL, T_TITLE,
};
use crate::gui::ui_kit::{btn, hairline_h};
use gpui::{div, prelude::*, AnyElement, ClipboardItem, Context, FontWeight, SharedString};
use std::env;
use std::path::Path;

impl FolkRoot {
    pub(super) fn render_settings_keyboard(&self, t: Theme) -> AnyElement {
        let rows: [(&str, &str); 14] = [
            ("Send message / Steer while running", "Enter"),
            ("Queue follow-up while running", "Ctrl+Enter"),
            ("New line", "Shift+Enter"),
            ("Paste image from clipboard", "Ctrl+V"),
            ("Copy selected text or file lines", "Ctrl+C"),
            ("Command palette", "Ctrl+K"),
            ("Open settings", "Ctrl+,"),
            ("Find in thread, file, or settings", "Ctrl+F"),
            ("Next / previous match in find", "Enter / ↑↓"),
            ("Select line range (file viewer)", "Shift+Click"),
            ("New thread", "Ctrl+N"),
            ("Toggle sidebar", "Ctrl+B"),
            ("Toggle right panel", "Ctrl+Shift+B"),
            ("Stop generation / Close", "Esc"),
        ];

        let mut shortcuts_card = div();
        for (i, (title, keys)) in rows.iter().enumerate() {
            if i > 0 {
                shortcuts_card = shortcuts_card.child(hairline_h(t));
            }
            shortcuts_card = shortcuts_card.child(settings_row(
                *title,
                "",
                kbd_pill(*keys, t).into_any_element(),
                t,
            ));
        }
        shortcuts_card = shortcuts_card.child(hairline_h(t)).child(settings_row(
            "Zoom UI (in / out / reset)",
            "",
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .child(kbd_pill("Ctrl+=", t))
                .child(kbd_pill("Ctrl+-", t))
                .child(kbd_pill("Ctrl+0", t))
                .into_any_element(),
            t,
        ));

        let cmds: [(&str, &str); 12] = [
            ("Run autonomous verified goal", "/goal <objective>"),
            ("Summarize older turns", "/compact [focus]"),
            ("Set reasoning effort", "/effort low|high|…"),
            ("Set iterative loop mode", "/loop [off|auto|deep|race]"),
            ("Auto-verify or custom check", "/verify [cmd]"),
            ("Consult bigger model", "/oracle <question>"),
            ("Branch thread copy", "/branch"),
            ("Stash / view drafts", "/stash"),
            ("Save git checkpoint", "/checkpoint [label]"),
            ("Restore latest checkpoint", "/undo"),
            ("Open fresh draft thread", "/clear"),
            ("Show command help", "/help"),
        ];

        let mut slash_card = div();
        for (i, (title, cmd)) in cmds.iter().enumerate() {
            if i > 0 {
                slash_card = slash_card.child(hairline_h(t));
            }
            slash_card = slash_card.child(settings_row(
                *title,
                "",
                kbd_pill(*cmd, t).into_any_element(),
                t,
            ));
        }

        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(22.0))
            .child(section_card("Shortcuts", "", shortcuts_card, t))
            .child(section_card("Slash commands", "", slash_card, t))
            .into_any_element()
    }

    pub(super) fn render_settings_about(&self, t: Theme, cx: &mut Context<Self>) -> AnyElement {
        let home = env::var("HOME").unwrap_or_default();
        let display_root = |p: &Path| -> String {
            let s = p.display().to_string();
            if !home.is_empty() {
                if let Some(rest) = s.strip_prefix(&home) {
                    return format!("~{rest}");
                }
            }
            s
        };

        let h_opt = self.app.server.health.as_ref();
        let b_loading = h_opt.is_some_and(|h| h.loading || h.starting);
        let b_asleep = h_opt.is_some_and(|h| h.asleep);
        let b_unloaded = h_opt
            .is_some_and(|h| h.is_basalt && !h.loaded && !h.loading && !h.starting && !h.asleep);
        let active_model_val = if b_loading {
            match h_opt.and_then(|h| h.percent) {
                Some(p) => format!("{} · loading {p}%…", self.app.server.model),
                None => format!("{} · starting…", self.app.server.model),
            }
        } else if b_asleep {
            format!("{} · asleep", self.app.server.model)
        } else if b_unloaded {
            format!("{} · unloaded", self.app.server.model)
        } else if self.app.server.probe_pending && !self.app.server.ok {
            format!("{} · probing…", self.app.server.model)
        } else if self.app.server.ok {
            let mut parts = vec![self.app.server.model.clone()];
            if self.app.server.ctx_window > 0 {
                parts.push(format!("{} tok", fmt_k(self.app.server.ctx_window)));
            }
            let (busy, total) = self.app.live_slot_usage();
            if total > 0 {
                if busy > 0 {
                    parts.push(format!("{}/{total} slots free", total.saturating_sub(busy)));
                } else {
                    parts.push(format!("{total} slot{}", if total == 1 { "" } else { "s" }));
                }
            }
            parts.join(" · ")
        } else {
            format!("{} · offline", self.app.server.model)
        };

        let about_card = div()
            .child(
                div()
                    .w_full()
                    .py(px(14.0))
                    .flex()
                    .items_center()
                    .gap(px(12.0))
                    .child(folk_mark(t, 36.0))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .text_size(px(T_TITLE))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(t.ink)
                                    .child("folk"),
                            )
                            .child(
                                div()
                                    .text_size(px(T_CAPTION))
                                    .text_color(t.muted)
                                    .child("Local-first AI coding workspace · Native GPUI"),
                            ),
                    ),
            )
            .child(hairline_h(t))
            .child(settings_row(
                "Version",
                "",
                div()
                    .text_size(px(T_MICRO))
                    .text_color(t.muted)
                    .child(concat!("v", env!("CARGO_PKG_VERSION")))
                    .into_any_element(),
                t,
            ))
            .child(hairline_h(t))
            .child(settings_row(
                "Active model",
                "",
                div()
                    .text_size(px(T_SMALL))
                    .text_color(t.soft)
                    .child(SharedString::from(active_model_val))
                    .into_any_element(),
                t,
            ));

        let folk_root = folk_dir();
        let sessions_dir = folk_root.join("sessions");
        let (_, sess_bytes) = {
            use std::cell::RefCell;
            use std::time::{Duration, Instant};
            thread_local! {
                static USAGE_CACHE: RefCell<Option<(Instant, std::path::PathBuf, (usize, u64))>> =
                    RefCell::new(None);
            }
            USAGE_CACHE.with(|c| {
                let mut g = c.borrow_mut();
                if let Some((at, path, val)) = g.as_ref() {
                    if *path == sessions_dir && at.elapsed() < Duration::from_secs(5) {
                        return *val;
                    }
                }
                let fresh = dir_usage(&sessions_dir);
                *g = Some((Instant::now(), sessions_dir.clone(), fresh));
                fresh
            })
        };
        let threads = self.app.sessions.len();
        let themes_path = folk_root.join("themes");
        let settings_path = folk_root.join("settings.json");
        let widgets_path = folk_root.join("widgets.json");
        let searxng_path = folk_root.join("searxng");
        let files: [(&str, String, String, bool); 6] = [
            (
                "Settings",
                display_root(&settings_path),
                settings_path.display().to_string(),
                false,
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
                true,
            ),
            (
                "Managed SearXNG",
                display_root(&searxng_path),
                searxng_path.display().to_string(),
                false,
            ),
            (
                "Widgets",
                display_root(&widgets_path),
                widgets_path.display().to_string(),
                false,
            ),
            (
                "Themes",
                display_root(&themes_path),
                themes_path.display().to_string(),
                false,
            ),
            (
                "Uninstall all Folk data",
                "Run `folk uninstall` in a terminal to remove settings, sessions, caches & SearXNG"
                    .to_string(),
                "folk uninstall".to_string(),
                false,
            ),
        ];

        let mut data_card = div();
        for (i, (title, short, full, is_sessions)) in files.into_iter().enumerate() {
            if i > 0 {
                data_card = data_card.child(hairline_h(t));
            }
            let copy_val = full.clone();
            let open_dir = sessions_dir.clone();
            let mut ctrl = div().flex().items_center().gap(px(8.0)).child(
                btn(
                    SharedString::from(format!("set-copy-{i}")),
                    "Copy",
                    Some(Ico::Copy),
                    false,
                    true,
                    t,
                )
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(copy_val.clone()));
                        this.app.toast("Copied", false);
                        cx.notify();
                    }),
                ),
            );
            if is_sessions {
                ctrl = ctrl.child(
                    btn(
                        "set-open-sessions",
                        "Open folder",
                        Some(Ico::FolderOpen),
                        false,
                        true,
                        t,
                    )
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            if let Err(e) = open_in_file_manager(&open_dir) {
                                this.app.toast(&e, true);
                            }
                            cx.notify();
                        }),
                    ),
                );
            }
            data_card = data_card.child(settings_row(
                title,
                short,
                ctrl.into_any_element(),
                t,
            ));
        }

        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(22.0))
            .child(section_card("", "", about_card, t))
            .child(section_card("Data", "", data_card, t))
            .into_any_element()
    }
}
