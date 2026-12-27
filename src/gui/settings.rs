// Settings modal: Model & server (with /v1/models picker, editable presets, Pi import, API key, compaction), Projects, Appearance, Keyboard, About.
use super::persistence::{load_pi_presets, pi_models_file, project_name, session_cwd, PresetEntry};
use super::theme::*;
use super::{dir_usage, AddProjectOrigin, FolkApp};
use folk::agent::{self, LoopMode};
use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, Frame, Layout, Margin, RichText, Sense, Stroke,
    Vec2,
};
use std::env;
use std::fs;

impl FolkApp {
    pub(crate) fn settings_pages() -> [(&'static str, &'static str, Ico); 5] {
        [
            ("Model & server", "Agent", Ico::Server),
            ("Projects", "Code", Ico::Folder),
            ("Appearance", "Interface", Ico::Sliders),
            ("Keyboard", "More", Ico::Keyboard),
            ("About", "More", Ico::Info),
        ]
    }

    pub(crate) fn settings_index() -> Vec<(u8, &'static str, &'static str, &'static str)> {
        vec![
            (0, "Server", "Base URL", "server endpoint url local model http connection"),
            (0, "Server", "Model", "model id loaded detect picker"),
            (0, "Server", "API key", "api key bearer token auth authorization"),
            (0, "Server", "Reasoning effort", "reasoning effort thinking qwen effort"),
            (0, "Server", "Presets", "preset qwen muse local server pi import save remove"),
            (0, "Server", "Connection", "connection status reachable unreachable server detect probe"),
            (0, "Generation", "Max tokens", "max tokens output length generation"),
            (0, "Generation", "Max turns", "max turns loop limit generation"),
            (0, "Generation", "Temperature", "temperature sampling generation"),
            (0, "Context", "Auto-compact", "auto compact compaction summary context"),
            (0, "Context", "Compact threshold", "compact threshold trigger tokens context"),
            (0, "Multi-pass", "Pass mode", "multi pass loop mode single off auto critique deep parallel race background"),
            (0, "Multi-pass", "Max passes", "multi pass loop max passes 2 3 4 background iterations"),
            (0, "Oracle", "Oracle mode", "oracle opencode bigger model advisor confirm auto off"),
            (0, "Oracle", "OpenCode", "oracle opencode cli status version detect refresh probe"),
            (0, "Oracle", "Oracle model", "oracle model opencode provider variant picker"),
            (0, "Oracle", "Oracle reasoning", "oracle reasoning variant effort low medium high max xhigh"),
            (0, "Oracle", "Read-only agent", "oracle opencode agent plan readonly"),
            (0, "Oracle", "Max calls / run", "oracle budget limit max calls"),
            (1, "Default project", "Project folder", "default project workspace folder path workdir root"),
            (1, "Default project", "Actions", "open folder copy path file manager"),
            (1, "Your projects", "Add project", "add project folder new local path"),
            (1, "Your projects", "Projects", "projects list default new thread remove switch configure"),
            (1, "Defaults", "Static check", "project static check verify command auto custom off clippy typecheck vet"),
            (1, "Defaults", "Pass mode", "project multi pass loop mode override inherit single off auto critique deep parallel race"),
            (1, "Defaults", "Reasoning effort", "project reasoning effort override inherit default low high"),
            (1, "Project files", "AGENTS.md", "agents md project instructions conventions prompt"),
            (1, "Project files", "folk.json", "folk json project config verify_cmd loop_mode reasoning_effort"),
            (2, "Theme", "Appearance", "appearance dark light mode theme"),
            (2, "Theme", "Color theme", "theme storm slate cloudbreak elbe nocturne dresden lantern obsidian paper custom json"),
            (2, "Theme", "Custom themes", "custom theme json folder reload ~/.folk/themes"),
            (2, "Interface", "UI scale", "appearance interface scale zoom font size ui size"),
            (2, "Interface", "Chat width", "chat lane width column 760 880 1000"),
            (2, "Interface", "Density", "density comfortable compact spacing"),
            (3, "Keyboard", "Send message / Steer while running", "keyboard shortcut enter send steer composer"),
            (3, "Keyboard", "Queue follow-up while running", "keyboard shortcut ctrl enter queue follow up"),
            (3, "Keyboard", "New line", "keyboard shortcut shift enter newline"),
            (3, "Keyboard", "Paste image from clipboard", "keyboard shortcut ctrl v paste image screenshot"),
            (3, "Keyboard", "Command palette", "keyboard shortcut ctrl k palette commands"),
            (3, "Keyboard", "Open settings", "keyboard shortcut ctrl comma settings preferences"),
            (3, "Keyboard", "Find in thread / file", "keyboard shortcut ctrl f find search thread file viewer"),
            (3, "Keyboard", "New thread", "keyboard shortcut ctrl n new thread conversation"),
            (3, "Keyboard", "Toggle sidebar", "keyboard shortcut ctrl b sidebar"),
            (3, "Keyboard", "Toggle right panel", "keyboard shortcut ctrl shift b workspace panel files changes widgets"),
            (3, "Keyboard", "Zoom UI", "keyboard shortcut ctrl plus minus 0 zoom scale"),
            (3, "Keyboard", "Stop generation / Close", "keyboard shortcut esc escape stop cancel close"),
            (4, "About", "Version", "about version app folk"),
            (4, "About", "Active model", "about model context window server"),
            (4, "Data", "Settings", "data settings file location path"),
            (4, "Data", "Sessions", "data sessions folder transcripts path"),
            (4, "Data", "Widgets", "data widgets file custom path"),
        ]
    }

    pub(crate) fn text_w(ui: &egui::Ui, text: &str, font: egui::FontId) -> f32 {
        ui.ctx().fonts_mut(|fv| {
            fv.layout(text.to_string(), font, Color32::WHITE, f32::INFINITY)
                .size()
                .x
        })
    }

    fn s_row<R>(
        ui: &mut egui::Ui,
        title: &str,
        desc: &str,
        control_w: f32,
        control: impl FnOnce(&mut egui::Ui) -> R,
    ) -> R {
        let w = ui.available_width();
        let mut jump_alpha = 0.0f32;
        let jump_hit = ui.data(|d| {
            d.get_temp::<(String, f64)>(egui::Id::unique("settings-jump"))
                .and_then(|(t, elapsed)| {
                    if t == title {
                        Some(elapsed)
                    } else {
                        None
                    }
                })
        });
        if let Some(elapsed) = jump_hit {
            jump_alpha = ((1.0 - elapsed / 1.6).clamp(0.0, 1.0)) as f32;
        }
        let has_desc = !desc.is_empty();
        let label_w = (w - control_w - 44.0).max(80.0);
        let top_left = ui.cursor().min;
        let inner = Frame::new()
            .inner_margin(Margin::symmetric(0, 12))
            .show(ui, |ui| {
                ui.set_width(w);
                ui.horizontal(|ui| {
                    ui.set_width(w);
                    if has_desc {
                        ui.allocate_ui_with_layout(
                            Vec2::new(label_w, 42.0),
                            Layout::top_down(Align::LEFT),
                            |ui| {
                                ui.spacing_mut().item_spacing = Vec2::new(0.0, 2.0);
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(title).font(fm(T_UI)).color(theme().ink),
                                    )
                                    .wrap(),
                                );
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(desc).font(f(T_MICRO)).color(theme().muted),
                                    )
                                    .wrap(),
                                );
                            },
                        );
                    } else {
                        ui.allocate_ui_with_layout(
                            Vec2::new(label_w, 34.0),
                            Layout::left_to_right(Align::Center),
                            |ui| {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(title).font(fm(T_UI)).color(theme().ink),
                                    )
                                    .wrap(),
                                );
                            },
                        );
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.set_min_height(if has_desc { 42.0 } else { 34.0 });
                        ui.add_space(20.0);
                        control(ui)
                    })
                    .inner
                })
                .inner
            });
        if jump_alpha > 0.01 {
            let rect = egui::Rect::from_min_max(top_left, inner.response.rect.max);
            ui.painter().rect_filled(
                rect,
                CornerRadius::ZERO,
                with_alpha(theme().link, (jump_alpha * 34.0) as u8),
            );
            if jump_alpha > 0.9 {
                ui.scroll_to_rect(rect, Some(Align::Center));
            }
        }
        inner.inner
    }

    fn s_divider(ui: &mut egui::Ui) {
        let w = ui.available_width();
        let (r, _) = ui.allocate_exact_size(Vec2::new(w, 1.0), Sense::hover());
        ui.painter().line_segment(
            [egui::pos2(r.min.x, r.center().y), egui::pos2(r.max.x - 20.0, r.center().y)],
            Stroke::new(1.0, theme().hair),
        );
    }

    fn s_advanced_fold(
        ui: &mut egui::Ui,
        salt: &str,
        label: &str,
        open: &mut bool,
        body: impl FnOnce(&mut egui::Ui),
    ) {
        Self::s_divider(ui);
        let w = ui.available_width();
        let (r, resp) = ui.allocate_exact_size(Vec2::new(w, 38.0), Sense::click());
        let active = resp.hovered() || resp.has_focus();
        if active {
            ui.painter().rect_filled(
                egui::Rect::from_min_max(r.min, egui::pos2(r.max.x - 20.0, r.max.y)),
                CornerRadius::same(theme().r_chip),
                theme().hover_side,
            );
        }
        let col = if active || *open { theme().ink } else { theme().muted };
        stroke_icon(
            ui.painter(),
            egui::pos2(r.min.x + 8.0, r.center().y),
            15.0,
            if *open { Ico::ChevDown } else { Ico::ChevRight },
            col,
        );
        ui.painter().text(
            egui::pos2(r.min.x + 22.0, r.center().y),
            Align2::LEFT_CENTER,
            label,
            fm(T_MICRO),
            col,
        );
        if resp.has_focus() {
            focus_ring(ui, r, theme().r_chip);
        }
        let _ = salt;
        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            *open = !*open;
        }
        if *open {
            Self::s_divider(ui);
            body(ui);
        }
    }

    fn s_section(ui: &mut egui::Ui, heading: &str, sub: &str, body: impl FnOnce(&mut egui::Ui)) {
        if !heading.is_empty() {
            ui.label(RichText::new(heading).font(fm(T_SMALL)).color(theme().muted));
            if !sub.is_empty() {
                ui.add_space(2.0);
                ui.label(RichText::new(sub).font(f(T_MICRO)).color(theme().faint));
            }
            ui.add_space(8.0);
        }
        Frame::new()
            .fill(theme().raised)
            .stroke(Stroke::new(1.0, theme().hair))
            .corner_radius(CornerRadius::same(theme().r_card))
            .inner_margin(Margin::symmetric(0, 2))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                ui.horizontal(|ui| {
                    ui.add_space(20.0);
                    ui.vertical(|ui| {
                        ui.set_width((ui.available_width() - 2.0).max(100.0));
                        body(ui);
                    });
                });
            });
        ui.add_space(24.0);
    }

    fn s_text_inner(
        ui: &mut egui::Ui,
        salt: &str,
        w: f32,
        buf: &mut String,
        hint: &str,
        password: bool,
    ) -> egui::Response {
        let id = ui.make_persistent_id(("s-text", salt));
        let mut te = egui::TextEdit::singleline(buf)
            .id(id)
            .hint_text(RichText::new(hint).font(f(T_SMALL)).color(theme().faint))
            .font(f(T_SMALL))
            .text_color(theme().ink)
            .align(Align2::LEFT_CENTER)
            .desired_width(w.max(80.0))
            .password(password)
            .frame(
                Frame::new()
                    .fill(theme().bg)
                    .stroke(Stroke::new(1.0, theme().input_border))
                    .corner_radius(CornerRadius::same(theme().r_ctrl))
                    .inner_margin(Margin::symmetric(10, 7)),
            );
        if password {
            te = te.font(mono(T_MONO_MICRO));
        }
        ui.add(te)
    }

    fn s_text(
        ui: &mut egui::Ui,
        salt: &str,
        w: f32,
        buf: &mut String,
        hint: &str,
    ) -> egui::Response {
        Self::s_text_inner(ui, salt, w, buf, hint, false)
    }

    pub(crate) fn s_button(
        ui: &mut egui::Ui,
        salt: &str,
        label: &str,
        icon: Option<Ico>,
        primary: bool,
    ) -> bool {
        let font = fm(T_SMALL);
        let tw = Self::text_w(ui, label, font.clone());
        let icon_w = if icon.is_some() { 22.0 } else { 0.0 };
        let bw = (tw + icon_w + 28.0).max(64.0);
        let enabled = ui.is_enabled();
        let sense = if enabled { Sense::click() } else { Sense::hover() };
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(bw, 34.0), sense);
        let active = enabled && (resp.hovered() || resp.has_focus());
        let (fill, stroke, fg) = if !enabled {
            (theme().track, Stroke::NONE, theme().faint)
        } else if primary {
            (
                if active { theme().send_hover } else { theme().link },
                Stroke::new(1.0, if active { theme().send_hover } else { theme().link }),
                theme().primary_fg,
            )
        } else {
            (
                if active {
                    theme().hover_side
                } else {
                    theme().surface_ctrl
                },
                Stroke::new(1.0, if active { theme().hover_strong } else { theme().input_border }),
                if active { theme().ink } else { theme().soft },
            )
        };
        ui.painter().rect(
            rect,
            CornerRadius::same(theme().r_ctrl),
            fill,
            stroke,
            egui::StrokeKind::Inside,
        );
        let x0 = rect.center().x - (tw + icon_w) / 2.0;
        if let Some(ico) = icon {
            stroke_icon(ui.painter(), egui::pos2(x0 + 7.0, rect.center().y), 16.0, ico, fg);
        }
        ui.painter().text(
            egui::pos2(x0 + icon_w, rect.center().y),
            Align2::LEFT_CENTER,
            label,
            font,
            fg,
        );
        if enabled && resp.has_focus() {
            if primary {
                focus_ring_color(ui, rect, theme().r_ctrl, theme().primary_fg);
            } else {
                focus_ring(ui, rect, theme().r_ctrl);
            }
        }
        let _ = salt;
        if !enabled {
            false
        } else {
            resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
        }
    }

    pub(crate) fn s_button_destructive(ui: &mut egui::Ui, salt: &str, label: &str) -> bool {
        let font = fm(T_SMALL);
        let tw = Self::text_w(ui, label, font.clone());
        let bw = (tw + 28.0).max(64.0);
        let enabled = ui.is_enabled();
        let (rect, resp) = ui.allocate_exact_size(
            Vec2::new(bw, 34.0),
            if enabled { Sense::click() } else { Sense::hover() },
        );
        let active = enabled && (resp.hovered() || resp.has_focus());
        let (fill, stroke, fg) = if !enabled {
            (theme().track, Stroke::NONE, theme().faint)
        } else {
            let f = if active {
                theme().destructive_hover
            } else {
                theme().destructive
            };
            (f, Stroke::new(1.0, f), theme().destructive_fg)
        };
        ui.painter().rect(
            rect,
            CornerRadius::same(theme().r_ctrl),
            fill,
            stroke,
            egui::StrokeKind::Inside,
        );
        ui.painter()
            .text(rect.center(), Align2::CENTER_CENTER, label, font, fg);
        if enabled && resp.has_focus() {
            focus_ring_color(ui, rect, theme().r_ctrl, theme().destructive_fg);
        }
        let _ = salt;
        if !enabled {
            false
        } else {
            resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
        }
    }

    fn s_icon_button(ui: &mut egui::Ui, salt: &str, icon: Ico, danger: bool, tip: &str) -> bool {
        let (rect, resp) = ui.allocate_exact_size(Vec2::splat(32.0), Sense::click());
        let active = resp.hovered() || resp.has_focus();
        if active {
            ui.painter().rect(
                rect,
                CornerRadius::same(theme().r_ctrl),
                theme().hover_side,
                Stroke::NONE,
                egui::StrokeKind::Inside,
            );
        }
        stroke_icon(
            ui.painter(),
            rect.center(),
            17.0,
            icon,
            if danger && resp.hovered() {
                theme().red
            } else if active {
                theme().ink
            } else {
                theme().muted
            },
        );
        if resp.has_focus() {
            focus_ring(ui, rect, theme().r_ctrl);
        }
        let _ = salt;
        resp.on_hover_text(tip)
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .clicked()
    }

    fn s_kbd(ui: &mut egui::Ui, label: &str) {
        let font = mono(T_MONO_MICRO);
        if label.starts_with('/') || !label.contains('+') {
            let tw = Self::text_w(ui, label, font.clone());
            let (r, _) = ui.allocate_exact_size(Vec2::new(tw + 16.0, 28.0), Sense::hover());
            ui.painter().rect(
                r,
                CornerRadius::same(theme().r_ctrl),
                theme().bg,
                Stroke::new(1.0, theme().hair),
                egui::StrokeKind::Inside,
            );
            ui.painter()
                .text(r.center(), Align2::CENTER_CENTER, label, font, theme().soft);
            return;
        }
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(4.0, 0.0);
            for (i, part) in label.split('+').rev().enumerate() {
                if i > 0 {
                    ui.label(RichText::new("+").font(f(T_CAPTION)).color(theme().faint));
                }
                let p = part.trim();
                let tw = Self::text_w(ui, p, font.clone());
                let (r, _) = ui.allocate_exact_size(Vec2::new((tw + 14.0).max(26.0), 26.0), Sense::hover());
                ui.painter().rect(
                    r,
                    CornerRadius::same(theme().r_ctrl),
                    theme().bg,
                    Stroke::new(1.0, theme().hair),
                    egui::StrokeKind::Inside,
                );
                ui.painter()
                    .text(r.center(), Align2::CENTER_CENTER, p, font.clone(), theme().soft);
            }
        });
    }

    fn s_current_chip(ui: &mut egui::Ui, label: &str) {
        let font = fm(T_CAPTION);
        let tw = Self::text_w(ui, label, font.clone());
        let (r, _) = ui.allocate_exact_size(Vec2::new(tw + 14.0, 24.0), Sense::hover());
        ui.painter().rect_filled(
            r,
            CornerRadius::same(theme().r_chip),
            theme().chip_subtle,
        );
        ui.painter()
            .text(r.center(), Align2::CENTER_CENTER, label, font, theme().soft);
    }

    pub(crate) fn s_chip_flow<T: PartialEq + Copy>(
        ui: &mut egui::Ui,
        salt: &str,
        items: &[(&str, T)],
        current: Option<T>,
        max_w: f32,
    ) -> Option<T> {
        Self::s_chip_flow_aligned(ui, salt, items, current, max_w, false)
    }

    pub(crate) fn s_chip_flow_right<T: PartialEq + Copy>(
        ui: &mut egui::Ui,
        salt: &str,
        items: &[(&str, T)],
        current: Option<T>,
        max_w: f32,
    ) -> Option<T> {
        Self::s_chip_flow_aligned(ui, salt, items, current, max_w, true)
    }

    fn s_chip_flow_aligned<T: PartialEq + Copy>(
        ui: &mut egui::Ui,
        salt: &str,
        items: &[(&str, T)],
        current: Option<T>,
        max_w: f32,
        right: bool,
    ) -> Option<T> {
        let mut picked = None;
        let font = f(T_MICRO);
        let pad = 2.0f32;
        let seg_widths: Vec<f32> = items
            .iter()
            .map(|(label, _)| Self::text_w(ui, label, fm(T_MICRO)) + 20.0)
            .collect();
        let total_seg_w: f32 = seg_widths.iter().sum::<f32>() + pad * 2.0;
        // Render mutually-exclusive option rows as a seamless T3 segmented control when they fit on one line.
        if items.len() >= 2 && total_seg_w <= max_w.max(80.0) {
            let row_w = max_w.max(total_seg_w);
            let (outer, _) = ui.allocate_exact_size(Vec2::new(row_w, 32.0), Sense::hover());
            let track_x = if right {
                outer.max.x - total_seg_w
            } else {
                outer.min.x
            };
            let track_r = egui::Rect::from_min_size(
                egui::pos2(track_x, outer.min.y),
                Vec2::new(total_seg_w, 32.0),
            );
            paint_segmented_track(ui.painter(), track_r);
            let mut x = track_r.min.x + pad;
            for (idx, ((label, val), seg_w)) in items.iter().zip(seg_widths.iter()).enumerate() {
                let seg_r = egui::Rect::from_min_size(
                    egui::pos2(x, track_r.min.y + pad),
                    Vec2::new(*seg_w, track_r.height() - pad * 2.0),
                );
                x += *seg_w;
                let selected = current == Some(*val);
                let resp = ui
                    .interact(
                        seg_r,
                        ui.make_persistent_id(("s-seg", salt, idx)),
                        Sense::click(),
                    )
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                let active = resp.hovered() || resp.has_focus();
                paint_segmented_pill(ui.painter(), seg_r, selected, active);
                ui.painter().text(
                    seg_r.center(),
                    Align2::CENTER_CENTER,
                    *label,
                    if selected { fm(T_MICRO) } else { font.clone() },
                    if selected || active {
                        theme().ink
                    } else {
                        theme().muted
                    },
                );
                if resp.has_focus() {
                    focus_ring(ui, seg_r, theme().r_chip);
                }
                if resp.clicked() {
                    picked = Some(*val);
                }
            }
            return picked;
        }
        let layout = if right {
            Layout::right_to_left(Align::Center).with_main_wrap(true)
        } else {
            Layout::left_to_right(Align::Center).with_main_wrap(true)
        };
        let draw_chip = |ui: &mut egui::Ui, idx: usize, label: &str, val: T| -> bool {
            let selected = current == Some(val);
            let tw = Self::text_w(ui, label, font.clone());
            let (r, resp) = ui.allocate_exact_size(Vec2::new(tw + 20.0, 30.0), Sense::click());
            let active = resp.hovered() || resp.has_focus();
            let (fill, fg) = if selected {
                (theme().sel_side, theme().ink)
            } else if active {
                (theme().hover_side, theme().ink)
            } else {
                (theme().pill_fill(10), theme().muted)
            };
            let chip_font = if selected { fm(T_MICRO) } else { font.clone() };
            ui.painter()
                .rect_filled(r, CornerRadius::same(theme().r_ctrl), fill);
            ui.painter()
                .text(r.center(), Align2::CENTER_CENTER, label, chip_font, fg);
            if resp.has_focus() {
                focus_ring(ui, r, theme().r_ctrl);
            }
            let _ = (salt, idx);
            resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
        };
        ui.allocate_ui_with_layout(Vec2::new(max_w.max(80.0), 0.0), layout, |ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
            if right {
                for (idx, (label, val)) in items.iter().enumerate().rev() {
                    if draw_chip(ui, idx, label, *val) {
                        picked = Some(*val);
                    }
                }
            } else {
                for (idx, (label, val)) in items.iter().enumerate() {
                    if draw_chip(ui, idx, label, *val) {
                        picked = Some(*val);
                    }
                }
            }
        });
        picked
    }

    pub(crate) fn settings_modal(&mut self, ctx: &egui::Context) {
        if !self.show_settings {
            return;
        }
        let screen = ctx.viewport_rect();
        let mw = (screen.width() - 64.0).clamp(540.0, 1180.0);
        let mh = (screen.height() - 64.0).clamp(420.0, 820.0);
        let narrow = mw < 720.0;
        let nav_w = if narrow { 64.0 } else { 248.0 };
        let nav_r = theme().r_modal.saturating_sub(1);
        let win = egui::Window::new("settings-modal")
            .title_bar(false)
            .resizable(false)
            .collapsible(false)
            .order(egui::Order::Foreground)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .fixed_size(Vec2::new(mw, mh))
            .frame(
                Frame::new()
                    .fill(theme().bg)
                    .stroke(Stroke::new(1.0, theme().hair))
                    .corner_radius(CornerRadius::same(theme().r_modal))
                    .inner_margin(Margin::ZERO)
                    .shadow(egui::epaint::Shadow {
                        offset: [0, 18],
                        blur: 42,
                        spread: 0,
                        color: theme().shadow,
                    }),
            )
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                ui.horizontal(|ui| {
                    Frame::new()
                        .fill(theme().side)
                        .corner_radius(CornerRadius {
                            nw: nav_r,
                            sw: nav_r,
                            ne: 0,
                            se: 0,
                        })
                        .inner_margin(Margin::symmetric(if narrow { 8 } else { 14 }, 16))
                        .show(ui, |ui| {
                            ui.vertical(|ui| {
                                ui.set_width(nav_w - if narrow { 16.0 } else { 28.0 });
                                ui.set_height(mh - 32.0);
                                self.settings_nav(ui, narrow);
                            });
                        });
                    let (div, _) = ui.allocate_exact_size(Vec2::new(1.0, mh), Sense::hover());
                    ui.painter().rect_filled(div, CornerRadius::ZERO, theme().hair);
                    ui.vertical(|ui| {
                        ui.set_width((mw - nav_w - 1.0).max(200.0));
                        ui.set_height(mh);
                        self.settings_content(ui);
                    });
                });
            });
        let _ = win;
    }

    fn settings_nav(&mut self, ui: &mut egui::Ui, narrow: bool) {
        let w = ui.available_width();
        if !narrow {
            let search_id = ui.make_persistent_id("settings-search");
            if ui.input(|i| i.key_pressed(egui::Key::Slash)) && !ui.ctx().text_edit_focused() {
                self.settings_focus_search = true;
            }
            let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 42.0), Sense::hover());
            let focused = ui.memory(|m| m.has_focus(search_id));
            ui.painter().rect(
                rect,
                CornerRadius::same(theme().r_ctrl),
                if focused { theme().hover_side } else { theme().raised },
                Stroke::new(1.0, if focused { theme().hover_strong } else { theme().hair }),
                egui::StrokeKind::Inside,
            );
            stroke_icon(
                ui.painter(),
                egui::pos2(rect.min.x + 18.0, rect.center().y),
                17.0,
                Ico::Search,
                theme().muted,
            );
            let te_rect = egui::Rect::from_min_max(
                egui::pos2(rect.min.x + 36.0, rect.min.y),
                egui::pos2(rect.max.x - 36.0, rect.max.y),
            );
            let sresp = ui
                .scope_builder(
                    egui::UiBuilder::new()
                        .max_rect(te_rect)
                        .layout(Layout::left_to_right(Align::Center)),
                    |ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut self.settings_search)
                                .id(search_id)
                                .hint_text(
                                    RichText::new("Search settings")
                                        .font(f(T_SMALL))
                                        .color(theme().muted),
                                )
                                .font(f(T_SMALL))
                                .text_color(theme().ink)
                                .align(Align2::LEFT_CENTER)
                                .align(Align2::LEFT_CENTER)
                                .min_size(Vec2::new(te_rect.width(), rect.height()))
                                .frame(Frame::NONE)
                                .desired_width(te_rect.width()),
                        )
                    },
                )
                .inner;
            if self.settings_focus_search {
                sresp.request_focus();
                self.settings_focus_search = false;
            }
            if !self.settings_search.is_empty() {
                let cr = egui::Rect::from_center_size(
                    egui::pos2(rect.max.x - 20.0, rect.center().y),
                    Vec2::splat(26.0),
                );
                let cresp = ui
                    .interact(cr, ui.make_persistent_id("set-s-clear"), Sense::click())
                    .on_hover_text("Clear")
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                if cresp.hovered() || cresp.has_focus() {
                    ui.painter().rect_filled(
                        cr,
                        CornerRadius::same(theme().r_chip),
                        theme().press_side,
                    );
                }
                stroke_icon(
                    ui.painter(),
                    cr.center(),
                    15.0,
                    Ico::X,
                    if cresp.hovered() || cresp.has_focus() { theme().ink } else { theme().muted },
                );
                if cresp.has_focus() {
                    focus_ring(ui, cr, theme().r_chip);
                }
                if cresp.clicked() {
                    self.settings_search.clear();
                    ui.memory_mut(|m| m.request_focus(search_id));
                }
            } else {
                let kr = egui::Rect::from_center_size(
                    egui::pos2(rect.max.x - 20.0, rect.center().y),
                    Vec2::new(26.0, 26.0),
                );
                ui.painter().rect(
                    kr,
                    CornerRadius::same(theme().r_chip),
                    theme().bg,
                    Stroke::new(1.0, theme().hair),
                    egui::StrokeKind::Inside,
                );
                ui.painter()
                    .text(kr.center(), Align2::CENTER_CENTER, "/", mono(14.0), theme().muted);
            }
            ui.add_space(10.0);
        }
        let query = self.settings_search.trim().to_lowercase();
        if !query.is_empty() && !narrow {
            let pages = Self::settings_pages();
            let results: Vec<(u8, &'static str, &'static str)> = Self::settings_index()
                .into_iter()
                .filter(|(page, section, title, keys)| {
                    let hay =
                        format!("{} {} {} {}", pages[*page as usize].0, section, title, keys)
                            .to_lowercase();
                    query.split_whitespace().all(|term| hay.contains(term))
                })
                .map(|(page, section, title, _)| (page, section, title))
                .collect();
            if results.is_empty() {
                ui.add_space(24.0);
                ui.vertical_centered(|ui| {
                    ui.label(
                        RichText::new("No settings found")
                            .font(f(T_SMALL))
                            .color(theme().muted),
                    );
                });
                return;
            }
            let max_h = ui.available_height().max(80.0);
            egui::ScrollArea::vertical()
                .id_salt("settings-search-scroll")
                .max_height(max_h)
                .scroll_bar_visibility(
                    egui::containers::scroll_area::ScrollBarVisibility::VisibleWhenNeeded,
                )
                .show(ui, |ui| {
                    for (page, section, title) in results {
                        let (rect, resp) =
                            ui.allocate_exact_size(Vec2::new(w, 64.0), Sense::click());
                        let hovered = resp.hovered() || resp.has_focus();
                        if hovered {
                            ui.painter().rect(
                                rect,
                                CornerRadius::same(theme().r_ctrl),
                                theme().hover_side,
                                Stroke::NONE,
                                egui::StrokeKind::Inside,
                            );
                        }
                        ui.painter().text(
                            egui::pos2(rect.min.x + 12.0, rect.min.y + 22.0),
                            Align2::LEFT_CENTER,
                            ellipsize(ui.ctx(), title, fm(T_UI), (w - 24.0).max(40.0)),
                            fm(T_UI),
                            if hovered { theme().ink } else { theme().soft },
                        );
                        ui.painter().text(
                            egui::pos2(rect.min.x + 12.0, rect.min.y + 46.0),
                            Align2::LEFT_CENTER,
                            ellipsize(
                                ui.ctx(),
                                &format!("{} / {}", pages[page as usize].0, section),
                                f(T_MICRO),
                                (w - 20.0).max(40.0),
                            ),
                            f(T_MICRO),
                            theme().muted,
                        );
                        if resp.has_focus() {
                            focus_ring(ui, rect, theme().r_ctrl);
                        }
                        if resp
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            self.commit_settings_fields();
                            self.settings_tab = page;
                            self.settings_search.clear();
                            if matches!(
                                title,
                                "API key"
                                    | "Max tokens"
                                    | "Max turns"
                                    | "Temperature"
                                    | "Auto-compact"
                                    | "Compact threshold"
                            ) {
                                self.settings_advanced_open.insert("server-adv".to_string());
                            }
                            if page == 1
                                && matches!(
                                    title,
                                    "Static check"
                                        | "Pass mode"
                                        | "Reasoning effort"
                                        | "AGENTS.md"
                                        | "folk.json"
                                )
                                && self.settings_project.is_none()
                            {
                                let active_key = Self::canonical_project_key(&self.cfg.workdir);
                                self.select_settings_project(Some(active_key));
                            }
                            self.settings_jump =
                                Some((title.to_string(), std::time::Instant::now()));
                            self.settings_scroll_gen = self.settings_scroll_gen.wrapping_add(1);
                        }
                    }
                });
            return;
        }
        let pages = Self::settings_pages();
        let mut last_group = "";
        for (i, (label, group, icon)) in pages.iter().enumerate() {
            if *group != last_group {
                if !last_group.is_empty() {
                    ui.add_space(16.0);
                }
                last_group = group;
                if !narrow {
                    let (hr, _) = ui.allocate_exact_size(Vec2::new(w, 32.0), Sense::hover());
                    ui.painter().text(
                        egui::pos2(hr.min.x + 10.0, hr.center().y),
                        Align2::LEFT_CENTER,
                        *group,
                        fm(T_MICRO),
                        theme().muted,
                    );
                }
            }
            let active = self.settings_tab == i as u8;
            let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 44.0), Sense::click());
            let hovered = resp.hovered() || resp.has_focus();
            if active || hovered {
                ui.painter().rect(
                    rect,
                    CornerRadius::same(theme().r_ctrl),
                    if active { theme().sel_side } else { theme().hover_side },
                    Stroke::NONE,
                    egui::StrokeKind::Inside,
                );
            }
            let icon_x = if narrow {
                rect.center().x
            } else {
                rect.min.x + 22.0
            };
            stroke_icon(
                ui.painter(),
                egui::pos2(icon_x, rect.center().y),
                20.0,
                *icon,
                if active || hovered { theme().ink } else { theme().muted },
            );
            if !narrow {
                ui.painter().text(
                    egui::pos2(rect.min.x + 44.0, rect.center().y),
                    Align2::LEFT_CENTER,
                    *label,
                    fm(T_UI),
                    if active { theme().ink } else { theme().soft },
                );
            }
            let mut resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
            if narrow {
                resp = resp.on_hover_text(*label);
            }
            if resp.has_focus() {
                focus_ring(ui, rect, theme().r_ctrl);
            }
            if resp.clicked() {
                if self.settings_tab != i as u8 {
                    self.commit_settings_fields();
                    self.oracle_model_picker_open = false;
                    self.oracle_model_filter.clear();
                    self.settings_tab = i as u8;
                    self.settings_scroll_gen = self.settings_scroll_gen.wrapping_add(1);
                }
                self.settings_jump = None;
                self.settings_search.clear();
            }
        }
    }

    fn settings_content(&mut self, ui: &mut egui::Ui) {
        let w = ui.available_width();
        ui.set_width(w);
        let (hrect, _) = ui.allocate_exact_size(Vec2::new(w, 60.0), Sense::hover());
        let hy = hrect.center().y;
        let pages = Self::settings_pages();
        let page_label = pages[self.settings_tab.min((pages.len() - 1) as u8) as usize].0;
        let crumb_x = hrect.min.x + 24.0;
        let set_w = Self::text_w(ui, "Settings", f(T_UI));
        ui.painter().text(
            egui::pos2(crumb_x, hy),
            Align2::LEFT_CENTER,
            "Settings",
            f(T_UI),
            theme().muted,
        );
        let chev_cx = crumb_x + set_w + 15.0;
        stroke_icon(
            ui.painter(),
            egui::pos2(chev_cx, hy),
            15.0,
            Ico::ChevRight,
            theme().faint,
        );
        let selected_proj = if self.settings_tab == 1 {
            self.settings_project.clone()
        } else {
            None
        };
        if let Some(ref proj_path) = selected_proj {
            let page_w = Self::text_w(ui, page_label, f(T_UI));
            let page_rect = egui::Rect::from_min_max(
                egui::pos2(chev_cx + 11.0, hy - 14.0),
                egui::pos2(chev_cx + 19.0 + page_w, hy + 14.0),
            );
            let presp = ui
                .interact(
                    page_rect,
                    ui.make_persistent_id("settings-crumb-projects"),
                    Sense::click(),
                )
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            ui.painter().text(
                egui::pos2(chev_cx + 15.0, hy),
                Align2::LEFT_CENTER,
                page_label,
                f(T_UI),
                if presp.hovered() || presp.has_focus() {
                    theme().ink
                } else {
                    theme().muted
                },
            );
            if presp.clicked() {
                self.select_settings_project(None);
            }
            let chev2_cx = page_rect.max.x + 11.0;
            stroke_icon(
                ui.painter(),
                egui::pos2(chev2_cx, hy),
                15.0,
                Ico::ChevRight,
                theme().faint,
            );
            let pname = project_name(Some(proj_path));
            ui.painter().text(
                egui::pos2(chev2_cx + 15.0, hy),
                Align2::LEFT_CENTER,
                ellipsize(ui.ctx(), &pname, fm(T_UI), (w - (chev2_cx + 80.0)).max(60.0)),
                fm(T_UI),
                theme().ink,
            );
        } else {
            ui.painter().text(
                egui::pos2(chev_cx + 15.0, hy),
                Align2::LEFT_CENTER,
                page_label,
                fm(T_UI),
                theme().ink,
            );
        }
        ui.painter().line_segment(
            [
                egui::pos2(hrect.min.x, hrect.max.y - 0.5),
                egui::pos2(hrect.max.x, hrect.max.y - 0.5),
            ],
            Stroke::new(1.0, theme().hair),
        );
        let close_zone =
            egui::Rect::from_center_size(egui::pos2(hrect.max.x - 30.0, hy), Vec2::splat(36.0));
        let cresp = ui
            .interact(
                close_zone,
                ui.make_persistent_id("settings-close"),
                Sense::click(),
            )
            .on_hover_text("Close (Esc)")
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        if cresp.hovered() || cresp.has_focus() {
            ui.painter().rect(
                close_zone,
                CornerRadius::same(theme().r_ctrl),
                theme().hover_side,
                Stroke::NONE,
                egui::StrokeKind::Inside,
            );
        }
        stroke_icon(
            ui.painter(),
            close_zone.center(),
            20.0,
            Ico::X,
            if cresp.hovered() || cresp.has_focus() {
                theme().ink
            } else {
                theme().muted
            },
        );
        if cresp.has_focus() {
            focus_ring(ui, close_zone, theme().r_ctrl);
        }
        if cresp.clicked() {
            self.close_settings();
            return;
        }
        let body_h = ui.available_height().max(100.0);
        if let Some((title, at)) = self.settings_jump.clone() {
            if at.elapsed() < std::time::Duration::from_millis(1600) {
                ui.data_mut(|d| {
                    d.insert_temp(
                        egui::Id::unique("settings-jump"),
                        (title, at.elapsed().as_secs_f64()),
                    )
                });
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(100));
            } else {
                self.settings_jump = None;
                ui.data_mut(|d| {
                    d.remove_temp::<(String, f64)>(egui::Id::unique("settings-jump"))
                });
            }
        } else {
            ui.data_mut(|d| d.remove_temp::<(String, f64)>(egui::Id::unique("settings-jump")));
        }
        egui::ScrollArea::vertical()
            .id_salt(("settings-scroll", self.settings_scroll_gen))
            .scroll_bar_visibility(
                egui::containers::scroll_area::ScrollBarVisibility::VisibleWhenNeeded,
            )
            .max_height(body_h)
            .show(ui, |ui| {
                let avail = ui.available_width();
                let col = (avail - 64.0).clamp(260.0, 960.0);
                let off = ((avail - col) / 2.0).max(0.0);
                ui.horizontal(|ui| {
                    ui.add_space(off);
                    ui.vertical(|ui| {
                        ui.set_width(col);
                        ui.add_space(28.0);
                        match self.settings_tab {
                            0 => self.settings_page_model(ui, col),
                            1 => self.settings_page_projects(ui, col),
                            2 => self.settings_page_appearance(ui),
                            3 => self.settings_page_keyboard(ui),
                            _ => self.settings_page_about(ui),
                        }
                        ui.add_space(36.0);
                    });
                });
            });
    }

    fn settings_page_model(&mut self, ui: &mut egui::Ui, col: f32) {
        let text_cw = 360.0_f32.min((col * 0.45).max(160.0));
        let chip_cw = 420.0_f32.min((col * 0.52).max(170.0));
        let probing = self.probe_pending;
        let mut detect = false;
        let mut apply_preset: Option<PresetEntry> = None;
        let mut remove_preset: Option<usize> = None;
        let mut save_current_preset = false;
        let mut import_pi = false;
        let mut pick_model: Option<String> = None;
        let mut adv_open = self.settings_advanced_open.contains("server-adv");
        let jump_oracle_detail = self
            .settings_jump
            .as_ref()
            .map(|(t, _)| {
                matches!(
                    t.as_str(),
                    "OpenCode"
                        | "Oracle model"
                        | "Oracle reasoning"
                        | "Read-only agent"
                        | "Max calls / run"
                )
            })
            .unwrap_or(false);

        Self::s_section(ui, "Server", "", |ui| {
            let lost = Self::s_row(ui, "Base URL", "", text_cw, |ui| {
                Self::s_text(
                    ui,
                    "base-url",
                    text_cw,
                    &mut self.base_url_field,
                    "http://127.0.0.1:8082/v1",
                )
                .lost_focus()
            });
            if lost {
                self.commit_settings_fields();
            }
            Self::s_divider(ui);

            let lost = Self::s_row(ui, "Model", "", text_cw, |ui| {
                Self::s_text(ui, "model", text_cw, &mut self.model_field, "Qwen4-35B-A3B")
                    .lost_focus()
            });
            if lost {
                self.commit_settings_fields();
            }
            if self.probed_models.len() > 1 {
                ui.add_space(4.0);
                let items: Vec<(&str, &str)> = self
                    .probed_models
                    .iter()
                    .map(|m| (m.id.as_str(), m.id.as_str()))
                    .collect();
                ui.horizontal(|ui| {
                    ui.add_space(4.0);
                    if let Some(m) = Self::s_chip_flow(
                        ui,
                        "model-picker",
                        &items,
                        Some(self.cfg.model.as_str()),
                        col - 48.0,
                    ) {
                        pick_model = Some(m.to_string());
                    }
                });
                ui.add_space(6.0);
            }
            Self::s_divider(ui);

            let current_effort = self.reasoning_effort_field.trim().to_string();
            let effort_items: Vec<(&str, &str)> = if self.probed_efforts.is_empty() {
                vec![
                    ("Default", ""),
                    ("low", "low"),
                    ("high", "high"),
                    ("xhigh", "xhigh"),
                ]
            } else {
                let mut v: Vec<(&str, &str)> = vec![("Default", "")];
                for e in ["low", "high", "xhigh"] {
                    if self.probed_efforts.iter().any(|x| x.eq_ignore_ascii_case(e)) {
                        v.push((e, e));
                    }
                }
                v
            };
            let picked = Self::s_row(
                ui,
                "Reasoning effort",
                "Default for new threads. Projects can override it.",
                chip_cw,
                |ui| {
                    Self::s_chip_flow_right(
                        ui,
                        "effort",
                        &effort_items,
                        Some(current_effort.as_str()),
                        chip_cw,
                    )
                },
            );
            if let Some(v) = picked {
                if self.reasoning_effort_field != v {
                    self.reasoning_effort_field = v.to_string();
                    self.commit_settings_fields();
                }
            }
            Self::s_divider(ui);

            let h_opt = self.server_health.clone();
            let b_loading = h_opt.as_ref().map(|h| h.loading || h.starting).unwrap_or(false);
            let b_asleep = h_opt.as_ref().map(|h| h.asleep).unwrap_or(false);
            let b_is_basalt = h_opt.as_ref().map(|h| h.is_basalt).unwrap_or(false);
            let b_loaded = h_opt.as_ref().map(|h| h.loaded).unwrap_or(false);
            let b_unloaded = b_is_basalt && !b_loaded && !b_loading && !b_asleep;
            let is_local = folk::agent::is_local_url(&self.cfg.base_url);
            let desc = if b_loading {
                match h_opt.as_ref().and_then(|h| h.percent) {
                    Some(p) => format!("Basalt loading model ({p}%)…"),
                    None => "Basalt starting…".to_string(),
                }
            } else if b_asleep {
                format!("{} · asleep (VRAM freed)", self.server_model)
            } else if b_unloaded {
                format!("{} · unloaded (VRAM free)", self.server_model)
            } else if self.server_ok {
                format!("{} · {} tok", self.server_model, fmt_k(self.ctx_window))
            } else {
                String::new()
            };
            let (dot_col, state_txt, state_col) = if b_loading {
                (theme().warn, "Loading…".to_string(), theme().warn)
            } else if b_asleep {
                (theme().warn, "Asleep".to_string(), theme().warn)
            } else if b_unloaded {
                (theme().warn, "Unloaded".to_string(), theme().warn)
            } else if self.probe_pending {
                (theme().faint, "Probing…".to_string(), theme().muted)
            } else if self.server_ok {
                (theme().ok, "Connected".to_string(), theme().soft)
            } else {
                (theme().red, "Offline".to_string(), theme().red)
            };
            let mut basalt_settings_act: Option<&'static str> = None;
            let b_pending = self.basalt_action_pending;
            let b_has_bin = self.basalt_bin_present;
            let clicked = Self::s_row(ui, "Connection", &desc, 340.0, |ui| {
                if is_local && (b_has_bin || b_is_basalt) {
                    ui.add_enabled_ui(!b_pending, |ui| {
                        if !self.server_ok && !b_loading && b_has_bin {
                            if Self::s_button(ui, "st-b-start", "Start", None, false) {
                                basalt_settings_act = Some("start");
                            }
                            ui.add_space(6.0);
                        } else if b_asleep {
                            if Self::s_button(ui, "st-b-wake", "Wake", None, false) {
                                basalt_settings_act = Some("wake");
                            }
                            ui.add_space(6.0);
                        } else if b_unloaded {
                            if Self::s_button(ui, "st-b-load", "Load", None, false) {
                                basalt_settings_act = Some("load");
                            }
                            ui.add_space(6.0);
                        } else if self.server_ok && b_is_basalt {
                            if Self::s_button(ui, "st-b-sleep", "Sleep", None, false) {
                                basalt_settings_act = Some("sleep");
                            }
                            ui.add_space(6.0);
                        }
                    });
                }
                let d_click = Self::s_button(ui, "detect", "Detect", Some(Ico::Refresh), false);
                ui.add_space(12.0);
                let label_w = Self::text_w(ui, &state_txt, f(T_SMALL));
                let (rect, _) = ui.allocate_exact_size(
                    Vec2::new(12.0 + 8.0 + label_w, 24.0),
                    Sense::hover(),
                );
                ui.painter()
                    .circle_filled(egui::pos2(rect.min.x + 5.0, rect.center().y), 3.5, dot_col);
                ui.painter().text(
                    egui::pos2(rect.min.x + 18.0, rect.center().y),
                    Align2::LEFT_CENTER,
                    &state_txt,
                    f(T_SMALL),
                    state_col,
                );
                d_click
            });
            if let Some(act) = basalt_settings_act {
                self.trigger_basalt_action(act);
            }
            if clicked && !probing {
                detect = true;
            }
            Self::s_divider(ui);

            let pi_exists = pi_models_file().exists();
            let presets = self.presets.clone();
            let cur_base = self.cfg.base_url.clone();
            let cur_model = self.cfg.model.clone();
            Self::s_row(ui, "Presets", "", chip_cw, |ui| {
                ui.allocate_ui_with_layout(
                    Vec2::new(chip_cw, 0.0),
                    Layout::left_to_right(Align::Center).with_main_wrap(true),
                    |ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                        for (idx, p) in presets.iter().enumerate() {
                            let is_cur = p.base_url == cur_base && p.model == cur_model;
                            let tw = Self::text_w(ui, &p.label, f(T_MICRO));
                            let (r, _) =
                                ui.allocate_exact_size(Vec2::new(tw + 38.0, 32.0), Sense::hover());
                            ui.painter().rect_filled(
                                r,
                                CornerRadius::same(theme().r_ctrl),
                                if is_cur { theme().sel_side } else { theme().surface_ctrl },
                            );
                            let apply_zone = egui::Rect::from_min_max(
                                r.min,
                                egui::pos2(r.max.x - 24.0, r.max.y),
                            );
                            let aresp = ui
                                .interact(
                                    apply_zone,
                                    ui.make_persistent_id(("preset-apply", idx)),
                                    Sense::click(),
                                )
                                .on_hover_text(format!("{} @ {}", p.model, p.base_url))
                                .on_hover_cursor(egui::CursorIcon::PointingHand);
                            ui.painter().text(
                                egui::pos2(r.min.x + 10.0, r.center().y),
                                Align2::LEFT_CENTER,
                                &p.label,
                                if is_cur { fm(T_MICRO) } else { f(T_MICRO) },
                                if is_cur || aresp.hovered() { theme().ink } else { theme().soft },
                            );
                            if aresp.clicked() && !probing {
                                apply_preset = Some(p.clone());
                            }
                            let rm_zone = egui::Rect::from_center_size(
                                egui::pos2(r.max.x - 13.0, r.center().y),
                                Vec2::splat(20.0),
                            );
                            let rresp = ui
                                .interact(
                                    rm_zone,
                                    ui.make_persistent_id(("preset-rm", idx)),
                                    Sense::click(),
                                )
                                .on_hover_text("Remove preset")
                                .on_hover_cursor(egui::CursorIcon::PointingHand);
                            stroke_icon(
                                ui.painter(),
                                rm_zone.center(),
                                15.0,
                                Ico::X,
                                if rresp.hovered() { theme().red } else { theme().muted },
                            );
                            if rresp.clicked() {
                                remove_preset = Some(idx);
                            }
                        }
                        if Self::s_button(ui, "preset-save", "Save current", Some(Ico::Plus), false) {
                            save_current_preset = true;
                        }
                        if pi_exists
                            && Self::s_button(ui, "preset-pi", "Import from Pi", None, false)
                        {
                            import_pi = true;
                        }
                    },
                );
            });

            Self::s_advanced_fold(ui, "server-adv", "Advanced", &mut adv_open, |ui| {
                let lost = Self::s_row(ui, "API key", "Optional Bearer token", text_cw, |ui| {
                    Self::s_text_inner(
                        ui,
                        "api-key",
                        text_cw,
                        &mut self.api_key_field,
                        "optional",
                        true,
                    )
                    .lost_focus()
                });
                if lost {
                    self.commit_settings_fields();
                }
                Self::s_divider(ui);

                let lost = Self::s_row(ui, "Max tokens", "", text_cw, |ui| {
                    Self::s_text(ui, "max-tokens", text_cw, &mut self.max_tokens_field, "16384")
                        .lost_focus()
                });
                if lost {
                    self.commit_settings_fields();
                }
                Self::s_divider(ui);

                let lost = Self::s_row(ui, "Max turns", "", text_cw, |ui| {
                    Self::s_text(ui, "max-turns", text_cw, &mut self.max_turns_field, "50")
                        .lost_focus()
                });
                if lost {
                    self.commit_settings_fields();
                }
                Self::s_divider(ui);

                let lost = Self::s_row(ui, "Temperature", "", text_cw, |ui| {
                    Self::s_text(ui, "temperature", text_cw, &mut self.temperature_field, "0.2")
                        .lost_focus()
                });
                if lost {
                    self.commit_settings_fields();
                }
                Self::s_divider(ui);

                let toggle = Self::s_row(ui, "Auto-compact", "Summarize older turns near limit", 180.0, |ui| {
                    Self::s_chip_flow_right(
                        ui,
                        "auto-compact",
                        &[("On", true), ("Off", false)],
                        Some(self.cfg.compact),
                        180.0,
                    )
                });
                if let Some(b) = toggle {
                    if b != self.cfg.compact {
                        self.cfg.compact = b;
                        self.save_settings_live();
                    }
                }
                Self::s_divider(ui);

                let lost = Self::s_row(
                    ui,
                    "Compact threshold",
                    "0 = auto (window - 16,384)",
                    text_cw,
                    |ui| {
                        Self::s_text(
                            ui,
                            "compact-threshold",
                            text_cw,
                            &mut self.compact_threshold_field,
                            "0",
                        )
                        .lost_focus()
                    },
                );
                if lost {
                    self.commit_settings_fields();
                }
            });
        });
        if adv_open {
            self.settings_advanced_open.insert("server-adv".to_string());
        } else {
            self.settings_advanced_open.remove("server-adv");
        }

        Self::s_section(
            ui,
            "Multi-pass",
            "Background harness passes that re-approach the task from different angles, plus static checks on edits",
            |ui| {
                let modes: [(&str, LoopMode); 4] = [
                    ("Single", LoopMode::Off),
                    ("Auto", LoopMode::Auto),
                    ("Critique", LoopMode::Deep),
                    ("Parallel", LoopMode::Race),
                ];
                let picked_mode = Self::s_row(
                    ui,
                    "Pass mode",
                    "Auto statically checks touched files and opens a fresh-context second look on substantial work. Projects can override it.",
                    chip_cw,
                    |ui| {
                        Self::s_chip_flow_right(
                            ui,
                            "loop-mode",
                            &modes,
                            Some(self.cfg.loop_cfg.mode),
                            chip_cw,
                        )
                    },
                );
                if let Some(m) = picked_mode {
                    if m != self.cfg.loop_cfg.mode {
                        self.cfg.loop_cfg.mode = m;
                        self.save_settings_live();
                    }
                }
                Self::s_divider(ui);
                let passes: [(&str, usize); 3] = [("2×", 2), ("3×", 3), ("4×", 4)];
                let picked_passes = Self::s_row(
                    ui,
                    "Max passes",
                    "Upper bound on background retry or parallel worktree passes",
                    chip_cw,
                    |ui| {
                        Self::s_chip_flow_right(
                            ui,
                            "loop-passes",
                            &passes,
                            Some(self.cfg.loop_cfg.max_passes.clamp(2, 4)),
                            chip_cw,
                        )
                    },
                );
                if let Some(p) = picked_passes {
                    if p != self.cfg.loop_cfg.max_passes {
                        self.cfg.loop_cfg.max_passes = p;
                        self.save_settings_live();
                    }
                }
            },
        );

        let mut oracle_refresh = false;
        let mut oracle_auto_probe = false;
        let mut oracle_toggle_picker = false;
        let mut oracle_variant_pick: Option<String> = None;
        let mut oracle_agent_pick: Option<String> = None;

        let oracle_pending = self.oracle_probe_pending;
        let oracle_probed_once = self.oracle_probed_once;
        let oracle_cat = self.oracle_catalog.clone();
        let oracle_err = self.oracle_probe_error.clone();
        let oracle_model_val = self.cfg.oracle.model.clone();
        let (oracle_base, oracle_variant) = agent::split_oracle_model_variant(&oracle_model_val);
        let oracle_base_owned = oracle_base.to_string();
        let oracle_variant_owned = oracle_variant.map(str::to_string);
        let oracle_default_slug = oracle_cat
            .as_ref()
            .and_then(|c| c.default_model.clone());
        let oracle_matched = oracle_cat.as_ref().and_then(|c| {
            let target = if !oracle_base_owned.is_empty() {
                oracle_base_owned.as_str()
            } else {
                c.default_model.as_deref()?
            };
            c.models.iter().find(|m| m.slug == target).cloned()
        });
        let oracle_variants: Vec<String> = oracle_matched
            .as_ref()
            .map(|m| m.variants.clone())
            .unwrap_or_default();
        let oracle_agent_val = self.cfg.oracle.agent.clone();
        let oracle_agents: Vec<agent::OpenCodeAgentInfo> = oracle_cat
            .as_ref()
            .map(|c| c.agents.clone())
            .unwrap_or_default();

        Self::s_section(
            ui,
            "Oracle (bigger model)",
            "Optional read-only advisor via OpenCode CLI",
            |ui| {
                let prev_mode = self.cfg.oracle.mode.clone();
                let mode_val = Self::s_row(
                    ui,
                    "Oracle mode",
                    "Confirm shows an inline approval card before spending tokens",
                    chip_cw,
                    |ui| {
                        Self::s_chip_flow_right(
                            ui,
                            "oracle-mode",
                            &[("Off", "off"), ("Confirm", "confirm"), ("Auto", "auto")],
                            Some(prev_mode.as_str()),
                            chip_cw,
                        )
                    },
                );
                if let Some(m) = mode_val {
                    if m != prev_mode {
                        self.cfg.oracle.mode = m.to_string();
                        self.save_settings_live();
                        if prev_mode == "off" && m != "off" && !oracle_probed_once && !oracle_pending {
                            oracle_auto_probe = true;
                        }
                    }
                }
                if self.cfg.oracle.mode != "off" || jump_oracle_detail {
                    Self::s_divider(ui);
                    let status_desc = if oracle_pending {
                        "Probing OpenCode CLI…".to_string()
                    } else if let Some(ref cat) = oracle_cat {
                        let n = cat.models.len();
                        if cat.version.is_empty() {
                            format!("{} model{}", n, if n == 1 { "" } else { "s" })
                        } else {
                            format!("v{} · {} model{}", cat.version, n, if n == 1 { "" } else { "s" })
                        }
                    } else if let Some(ref err) = oracle_err {
                        let first = err.lines().next().unwrap_or(err.as_str()).trim();
                        if first.chars().count() > 90 {
                            format!("{}…", first.chars().take(89).collect::<String>())
                        } else {
                            first.to_string()
                        }
                    } else {
                        "Not checked yet".to_string()
                    };
                    let (dot_col, state_txt, state_col) = if oracle_pending {
                        (theme().faint, "Probing…", theme().muted)
                    } else if oracle_cat.is_some() {
                        (theme().ok, "Ready", theme().soft)
                    } else if oracle_err.is_some() {
                        (theme().red, "Unavailable", theme().red)
                    } else {
                        (theme().faint, "Idle", theme().muted)
                    };
                    let refresh_clicked = Self::s_row(ui, "OpenCode", &status_desc, 250.0, |ui| {
                        let r_click = ui
                            .add_enabled_ui(!oracle_pending, |ui| {
                                Self::s_button(ui, "oracle-refresh", "Refresh", Some(Ico::Refresh), false)
                            })
                            .inner;
                        ui.add_space(12.0);
                        let label_w = Self::text_w(ui, state_txt, f(T_SMALL));
                        let (rect, _) = ui.allocate_exact_size(
                            Vec2::new(12.0 + 8.0 + label_w, 24.0),
                            Sense::hover(),
                        );
                        ui.painter().circle_filled(
                            egui::pos2(rect.min.x + 5.0, rect.center().y),
                            3.5,
                            dot_col,
                        );
                        ui.painter().text(
                            egui::pos2(rect.min.x + 18.0, rect.center().y),
                            Align2::LEFT_CENTER,
                            state_txt,
                            f(T_SMALL),
                            state_col,
                        );
                        r_click
                    });
                    if refresh_clicked && !oracle_pending {
                        oracle_refresh = true;
                    }

                    Self::s_divider(ui);
                    let model_desc = if oracle_base_owned.is_empty() {
                        if let Some(ref def_slug) = oracle_default_slug {
                            format!("Using OpenCode default ({def_slug})")
                        } else {
                            "Using OpenCode's default model".to_string()
                        }
                    } else if let Some(ref m) = oracle_matched {
                        format!("{} · {}", m.provider, m.slug)
                    } else if oracle_cat
                        .as_ref()
                        .map(|c| !c.models.is_empty())
                        .unwrap_or(false)
                    {
                        "Not in OpenCode's current model list — click to pick".to_string()
                    } else {
                        "Configured OpenCode model slug".to_string()
                    };
                    let model_label = if oracle_base_owned.is_empty() {
                        if let Some(ref dm) = oracle_matched {
                            if let Some(ref var) = oracle_variant_owned {
                                format!("Default ({}) · {}", dm.name, Self::oracle_variant_label(var))
                            } else {
                                format!("Default ({})", dm.name)
                            }
                        } else {
                            "OpenCode default".to_string()
                        }
                    } else if let Some(ref m) = oracle_matched {
                        if let Some(ref var) = oracle_variant_owned {
                            format!("{} · {}", m.name, Self::oracle_variant_label(var))
                        } else {
                            m.name.clone()
                        }
                    } else {
                        oracle_model_val.clone()
                    };
                    let picker_open = self.oracle_model_picker_open;
                    let mut picker_rect = None;
                    let picker_clicked =
                        Self::s_row(ui, "Oracle model", &model_desc, text_cw, |ui| {
                            let (rect, resp) =
                                ui.allocate_exact_size(Vec2::new(text_cw, 34.0), Sense::click());
                            picker_rect = Some(rect);
                            let active = picker_open || resp.hovered() || resp.has_focus();
                            ui.painter().rect(
                                rect,
                                CornerRadius::same(theme().r_ctrl),
                                if picker_open {
                                    theme().hover_side
                                } else {
                                    theme().bg
                                },
                                Stroke::new(
                                    1.0,
                                    if active {
                                        theme().hover_strong
                                    } else {
                                        theme().input_border
                                    },
                                ),
                                egui::StrokeKind::Inside,
                            );
                            let text_max = (rect.width() - 40.0).max(40.0);
                            let disp = ellipsize(ui.ctx(), &model_label, f(T_SMALL), text_max);
                            ui.painter().text(
                                egui::pos2(rect.min.x + 12.0, rect.center().y),
                                Align2::LEFT_CENTER,
                                disp,
                                f(T_SMALL),
                                theme().ink,
                            );
                            stroke_icon(
                                ui.painter(),
                                egui::pos2(rect.max.x - 16.0, rect.center().y),
                                16.0,
                                if picker_open {
                                    Ico::ChevUp
                                } else {
                                    Ico::ChevDown
                                },
                                if active { theme().ink } else { theme().muted },
                            );
                            if resp.has_focus() {
                                focus_ring(ui, rect, theme().r_ctrl);
                            }
                            resp.on_hover_cursor(egui::CursorIcon::PointingHand)
                                .clicked()
                        });
                    if let Some(r) = picker_rect {
                        self.oracle_model_picker_anchor = Some(r);
                    }
                    if picker_clicked {
                        oracle_toggle_picker = true;
                    }

                    if !oracle_variants.is_empty() {
                        Self::s_divider(ui);
                        let var_labels: Vec<(String, String)> = std::iter::once((
                            "Default".to_string(),
                            String::new(),
                        ))
                        .chain(
                            oracle_variants
                                .iter()
                                .map(|v| (Self::oracle_variant_label(v), v.clone())),
                        )
                        .collect();
                        let var_refs: Vec<(&str, &str)> = var_labels
                            .iter()
                            .map(|(lbl, id)| (lbl.as_str(), id.as_str()))
                            .collect();
                        let cur_var = oracle_variant_owned.as_deref().unwrap_or("");
                        let picked_var = Self::s_row(
                            ui,
                            "Oracle reasoning",
                            "Variant sent as provider/model#variant",
                            chip_cw,
                            |ui| {
                                Self::s_chip_flow_right(
                                    ui,
                                    "oracle-variant",
                                    &var_refs,
                                    Some(cur_var),
                                    chip_cw,
                                )
                            },
                        );
                        if let Some(v) = picked_var {
                            if v != cur_var {
                                oracle_variant_pick = Some(v.to_string());
                            }
                        }
                    }

                    Self::s_divider(ui);
                    let ro_agents: Vec<&agent::OpenCodeAgentInfo> =
                        oracle_agents.iter().filter(|a| a.read_only).collect();
                    let active_is_non_ro = !oracle_agent_val.is_empty()
                        && !oracle_agents.is_empty()
                        && !ro_agents.iter().any(|a| a.id == oracle_agent_val);
                    if !ro_agents.is_empty() || !oracle_agents.is_empty() && !oracle_agent_val.is_empty() {
                        let mut agent_items: Vec<(String, String)> = vec![(
                            "Default".to_string(),
                            String::new(),
                        )];
                        for a in &ro_agents {
                            let lbl = if a.name.chars().all(|c| !c.is_uppercase()) {
                                let mut chs = a.name.chars();
                                match chs.next() {
                                    Some(first) => {
                                        first.to_uppercase().collect::<String>() + chs.as_str()
                                    }
                                    None => a.name.clone(),
                                }
                            } else {
                                a.name.clone()
                            };
                            agent_items.push((lbl, a.id.clone()));
                        }
                        if !oracle_agent_val.is_empty()
                            && !ro_agents.iter().any(|a| a.id == oracle_agent_val)
                        {
                            agent_items.push((oracle_agent_val.clone(), oracle_agent_val.clone()));
                        }
                        let agent_refs: Vec<(&str, &str)> = agent_items
                            .iter()
                            .map(|(lbl, id)| (lbl.as_str(), id.as_str()))
                            .collect();
                        let agent_desc = if active_is_non_ro {
                            "Selected agent may edit files — prefer Plan"
                        } else {
                            "Primary read-only OpenCode agent for consultations"
                        };
                        let picked_agent = Self::s_row(
                            ui,
                            "Read-only agent",
                            agent_desc,
                            chip_cw,
                            |ui| {
                                Self::s_chip_flow_right(
                                    ui,
                                    "oracle-agent-chips",
                                    &agent_refs,
                                    Some(oracle_agent_val.as_str()),
                                    chip_cw,
                                )
                            },
                        );
                        if let Some(a) = picked_agent {
                            if a != oracle_agent_val {
                                oracle_agent_pick = Some(a.to_string());
                            }
                        }
                    } else {
                        let lost = Self::s_row(
                            ui,
                            "Read-only agent",
                            "Optional OpenCode agent name (e.g. plan)",
                            text_cw,
                            |ui| {
                                Self::s_text(
                                    ui,
                                    "oracle-agent",
                                    text_cw,
                                    &mut self.oracle_agent_field,
                                    "default (e.g. plan)",
                                )
                                .lost_focus()
                            },
                        );
                        if lost {
                            self.commit_settings_fields();
                        }
                    }

                    Self::s_divider(ui);
                    let lost = Self::s_row(ui, "Max calls / run", "Per-task consultation budget", text_cw, |ui| {
                        Self::s_text(
                            ui,
                            "oracle-max-calls",
                            text_cw,
                            &mut self.oracle_max_calls_field,
                            "3",
                        )
                        .lost_focus()
                    });
                    if lost {
                        self.commit_settings_fields();
                    }
                }
            },
        );

        if oracle_refresh {
            self.start_oracle_probe(true);
        } else if oracle_auto_probe {
            self.start_oracle_probe(false);
        }
        if oracle_toggle_picker {
            let next_open = !self.oracle_model_picker_open;
            self.oracle_model_picker_open = next_open;
            if next_open {
                self.oracle_model_filter.clear();
                self.oracle_model_focus_search = true;
                if !self.oracle_probed_once && !self.oracle_probe_pending {
                    self.start_oracle_probe(false);
                }
            }
        }
        if let Some(var) = oracle_variant_pick {
            let target_base = if !oracle_base_owned.is_empty() {
                oracle_base_owned.as_str()
            } else {
                oracle_default_slug.as_deref().unwrap_or("")
            };
            self.cfg.oracle.model = if var.is_empty() {
                if oracle_base_owned.is_empty() {
                    String::new()
                } else {
                    oracle_base_owned.clone()
                }
            } else if !target_base.is_empty() {
                agent::format_oracle_model_variant(target_base, Some(&var))
            } else {
                String::new()
            };
            self.oracle_model_field = self.cfg.oracle.model.clone();
            self.save_settings_live();
        }
        if let Some(a) = oracle_agent_pick {
            self.cfg.oracle.agent = a.clone();
            self.oracle_agent_field = a;
            self.save_settings_live();
        }

        if let Some(m) = pick_model {
            self.cfg.model = m.clone();
            self.model_field = m;
            self.server_model = self.cfg.model.clone();
            self.save_settings_live();
            self.toast("Model switched", false);
        }
        if detect {
            self.start_probe(&self.base_url_field.clone(), true, "Detect");
        }
        if let Some(p) = apply_preset {
            self.apply_preset_entry(&p);
        }
        if let Some(idx) = remove_preset {
            if idx < self.presets.len() {
                self.presets.remove(idx);
                self.save_settings_live();
            }
        }
        if save_current_preset {
            let port_tag = self
                .cfg
                .base_url
                .rsplit(':')
                .next()
                .and_then(|r| r.split('/').next())
                .unwrap_or("");
            let label = if !port_tag.is_empty() && port_tag.chars().all(|c| c.is_ascii_digit()) {
                format!("{} · {}", self.cfg.model, port_tag)
            } else {
                self.cfg.model.clone()
            };
            if !self
                .presets
                .iter()
                .any(|p| p.base_url == self.cfg.base_url && p.model == self.cfg.model)
            {
                self.presets.push(PresetEntry {
                    label,
                    base_url: self.cfg.base_url.clone(),
                    model: self.cfg.model.clone(),
                });
                self.save_settings_live();
                self.toast("Preset saved", false);
            } else {
                self.toast("Preset already exists", false);
            }
        }
        if import_pi {
            let imported = load_pi_presets();
            let mut added = 0usize;
            for p in imported {
                if !self
                    .presets
                    .iter()
                    .any(|e| e.base_url == p.base_url && e.model == p.model)
                {
                    self.presets.push(p);
                    added += 1;
                }
            }
            if added > 0 {
                self.save_settings_live();
                self.toast(&format!("Imported {added} preset(s) from Pi"), false);
            } else {
                self.toast("No new HTTP presets found in ~/.pi/agent/models.json", false);
            }
        }
    }

    fn settings_page_projects(&mut self, ui: &mut egui::Ui, col: f32) {
        if let Some(proj) = self.settings_project.clone() {
            self.settings_page_project_detail(ui, col, &proj);
            return;
        }
        let text_cw = 360.0_f32.min((col * 0.45).max(160.0));
        let mut open_folder = false;
        let mut copy_path = false;
        let mut add_project = false;
        let default = self.default_project.clone();
        let mut new_thread_path: Option<String> = None;
        let mut configure_path: Option<String> = None;
        let projects = self.projects.clone();
        let proj_checks: Vec<(String, Option<String>, &'static str)> = projects
            .iter()
            .map(|p| {
                let (lbl, src) = self.effective_verify_for(std::path::Path::new(p));
                (p.clone(), lbl, src)
            })
            .collect();

        Self::s_section(
            ui,
            "Your projects",
            "Select a project to configure static checks, defaults, and repo files",
            |ui| {
                let clicked = Self::s_row(ui, "Add project", "", 150.0, |ui| {
                    Self::s_button(ui, "add-project", "Add", Some(Ico::FolderPlus), false)
                });
                if clicked {
                    add_project = true;
                }
                for (p, check_lbl, check_src) in &proj_checks {
                    Self::s_divider(ui);
                    let name = project_name(Some(p));
                    let is_default = p == &default;
                    let count = self
                        .sessions
                        .iter()
                        .filter(|(d, _, _)| session_cwd(d).as_deref() == Some(p.as_str()))
                        .count();
                    let threads_part = if count == 1 {
                        "1 thread".to_string()
                    } else {
                        format!("{count} threads")
                    };
                    let check_part = if *check_src == "off" {
                        " · checks off".to_string()
                    } else if let Some(lbl) = check_lbl {
                        format!(" · {lbl}")
                    } else {
                        String::new()
                    };
                    let desc = format!("{p} · {threads_part}{check_part}");
                    let mut p_new = false;
                    let mut p_cfg = false;
                    let ctrl_w = if is_default { 300.0 } else { 230.0 };
                    let w = ui.available_width();
                    let label_w = (w - ctrl_w - 44.0).max(100.0);
                    Frame::new()
                        .inner_margin(Margin::symmetric(0, 12))
                        .show(ui, |ui| {
                            ui.set_width(w);
                            ui.horizontal(|ui| {
                                ui.set_width(w);
                                ui.allocate_ui_with_layout(
                                    Vec2::new(label_w, 42.0),
                                    Layout::left_to_right(Align::Center),
                                    |ui| {
                                        let (tile, _) = ui.allocate_exact_size(
                                            Vec2::splat(28.0),
                                            Sense::hover(),
                                        );
                                        paint_monogram_tile(
                                            ui.painter(),
                                            tile,
                                            &name,
                                            T_CAPTION,
                                            theme().r_chip,
                                        );
                                        ui.add_space(10.0);
                                        ui.vertical(|ui| {
                                            ui.spacing_mut().item_spacing = Vec2::new(0.0, 2.0);
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(&name)
                                                        .font(fm(T_UI))
                                                        .color(theme().ink),
                                                )
                                                .truncate(),
                                            );
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(&desc)
                                                        .font(f(T_MICRO))
                                                        .color(theme().muted),
                                                )
                                                .truncate(),
                                            );
                                        });
                                    },
                                );
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.set_min_height(42.0);
                                    ui.add_space(20.0);
                                    if Self::s_button(
                                        ui,
                                        &format!("cfg-{p}"),
                                        "Configure",
                                        None,
                                        false,
                                    ) {
                                        p_cfg = true;
                                    }
                                    ui.add_space(6.0);
                                    if Self::s_button(
                                        ui,
                                        &format!("new-{p}"),
                                        "New thread",
                                        None,
                                        false,
                                    ) {
                                        p_new = true;
                                    }
                                    if is_default {
                                        ui.add_space(6.0);
                                        Self::s_current_chip(ui, "Default");
                                    }
                                });
                            });
                        });
                    if p_cfg {
                        configure_path = Some(p.clone());
                    }
                    if p_new {
                        new_thread_path = Some(p.clone());
                    }
                }
            },
        );

        Self::s_section(ui, "Default project", "", |ui| {
            let lost = Self::s_row(ui, "Project folder", "", text_cw, |ui| {
                Self::s_text(
                    ui,
                    "workdir",
                    text_cw,
                    &mut self.workdir_field,
                    "/path/to/project",
                )
                .lost_focus()
            });
            if lost {
                self.commit_settings_fields();
            }
            Self::s_divider(ui);
            Self::s_row(ui, "Actions", "", 264.0, |ui| {
                if Self::s_button(ui, "open-folder", "Open folder", Some(Ico::FolderOpen), false) {
                    open_folder = true;
                }
                ui.add_space(8.0);
                if Self::s_button(ui, "copy-path", "Copy path", Some(Ico::Copy), false) {
                    copy_path = true;
                }
            });
        });

        if open_folder {
            if let Err(e) = std::process::Command::new("xdg-open")
                .arg(&default)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
            {
                self.toast(&format!("Cannot open folder: {e}"), true);
            }
        }
        if copy_path {
            ui.ctx().copy_text(default);
            self.toast("Copied", false);
        }
        if add_project {
            self.commit_settings_fields();
            self.open_add_project(AddProjectOrigin::Settings);
        }
        if let Some(p) = configure_path {
            self.commit_settings_fields();
            self.select_settings_project(Some(p));
        }
        if let Some(p) = new_thread_path {
            self.commit_settings_fields();
            let _ = self.open_new_thread(&p);
        }
    }

    fn settings_page_project_detail(&mut self, ui: &mut egui::Ui, col: f32, proj: &str) {
        let text_cw = 360.0_f32.min((col * 0.45).max(160.0));
        let chip_cw = 420.0_f32.min((col * 0.52).max(170.0));
        let proj_path = std::path::PathBuf::from(proj);
        let name = project_name(Some(proj));
        let is_default = proj == self.default_project;
        let is_active = proj == Self::canonical_project_key(&self.cfg.workdir);

        let pf = self.cached_project_file(&proj_path);
        let auto_lbl = self.cached_auto_check_label(&proj_path);
        let local_cfg = self.project_settings.get(proj).cloned().unwrap_or_default();
        let (eff_lbl, eff_src) = agent::effective_verify_summary(
            &proj_path,
            local_cfg.verify_cmd.as_deref(),
            pf.as_ref(),
            auto_lbl.as_deref(),
        );

        let mut go_back = false;
        let mut new_thread = false;
        let mut open_folder = false;
        let mut copy_path = false;
        let mut set_default = false;
        let mut do_remove = false;
        let mut reset_verify = false;
        let mut open_file_req: Option<(std::path::PathBuf, &'static str, bool)> = None;

        // Back link row
        ui.horizontal(|ui| {
            let txt = "All projects";
            let tw = Self::text_w(ui, txt, fm(T_SMALL));
            let (r, resp) = ui.allocate_exact_size(Vec2::new(tw + 26.0, 28.0), Sense::click());
            let active = resp.hovered() || resp.has_focus();
            if active {
                ui.painter().rect_filled(r, CornerRadius::same(theme().r_chip), theme().hover_side);
            }
            let fg = if active { theme().ink } else { theme().muted };
            stroke_icon(ui.painter(), egui::pos2(r.min.x + 11.0, r.center().y), 16.0, Ico::ChevLeft, fg);
            ui.painter().text(
                egui::pos2(r.min.x + 22.0, r.center().y),
                Align2::LEFT_CENTER,
                txt,
                fm(T_SMALL),
                fg,
            );
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                go_back = true;
            }
        });
        ui.add_space(16.0);

        // Overview card
        Self::s_section(ui, "Project", "", |ui| {
            let w = ui.available_width();
            let ctrl_w = 310.0_f32.min((col * 0.45).max(200.0));
            let label_w = (w - ctrl_w - 44.0).max(100.0);
            Frame::new()
                .inner_margin(Margin::symmetric(0, 12))
                .show(ui, |ui| {
                    ui.set_width(w);
                    ui.horizontal(|ui| {
                        ui.set_width(w);
                        ui.allocate_ui_with_layout(
                            Vec2::new(label_w, 44.0),
                            Layout::left_to_right(Align::Center),
                            |ui| {
                                let (tile, _) =
                                    ui.allocate_exact_size(Vec2::splat(30.0), Sense::hover());
                                paint_monogram_tile(
                                    ui.painter(),
                                    tile,
                                    &name,
                                    T_SMALL,
                                    theme().r_ctrl,
                                );
                                ui.add_space(10.0);
                                ui.vertical(|ui| {
                                    ui.spacing_mut().item_spacing = Vec2::new(0.0, 2.0);
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&name)
                                                .font(fm(T_UI))
                                                .color(theme().ink),
                                        )
                                        .truncate(),
                                    );
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(proj)
                                                .font(mono(T_MONO_CAPTION))
                                                .color(theme().muted),
                                        )
                                        .truncate(),
                                    );
                                });
                            },
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.set_min_height(44.0);
                            ui.add_space(20.0);
                            if Self::s_button(ui, "pd-new", "New thread", None, false) {
                                new_thread = true;
                            }
                            ui.add_space(6.0);
                            if Self::s_button(ui, "pd-open", "Open", Some(Ico::FolderOpen), false) {
                                open_folder = true;
                            }
                            ui.add_space(6.0);
                            if Self::s_button(ui, "pd-copy", "Copy", Some(Ico::Copy), false) {
                                copy_path = true;
                            }
                        });
                    });
                });
            Self::s_divider(ui);
            Self::s_row(
                ui,
                "Default project",
                "Used when opening Folk without a specific thread",
                180.0,
                |ui| {
                    if is_default {
                        Self::s_current_chip(ui, "Default");
                    } else if Self::s_button(ui, "pd-default", "Set as default", None, false) {
                        set_default = true;
                    }
                },
            );
        });

        // Defaults card (Static check, Loop mode, Reasoning effort)
        let mut updated_cfg = local_cfg.clone();
        let mut cfg_changed = false;

        Self::s_section(
            ui,
            "Defaults",
            "Inherits global settings unless overridden here or in folk.json",
            |ui| {
                let verify_desc = match eff_src {
                    "off" => {
                        if local_cfg.verify_cmd.as_deref() == Some("off") {
                            "Disabled for this project (local override)".to_string()
                        } else {
                            "Disabled by folk.json".to_string()
                        }
                    }
                    "override" => format!(
                        "Custom override: {}",
                        local_cfg.verify_cmd.as_deref().unwrap_or("")
                    ),
                    "folk.json" => format!(
                        "From folk.json: {}",
                        pf.as_ref()
                            .and_then(|p| p.verify_cmd.as_deref())
                            .unwrap_or("")
                    ),
                    "auto" => format!(
                        "Auto-detected static check: {}",
                        eff_lbl.as_deref().unwrap_or("none")
                    ),
                    _ => "Auto-detects static checks on edited files".to_string(),
                };
                let auto_chip_lbl = match auto_lbl.as_deref() {
                    Some(l) if l.chars().count() <= 14 => format!("Auto ({l})"),
                    _ => "Auto".to_string(),
                };
                let selected_vmode: u8 = if self.settings_project_custom_verify {
                    1
                } else {
                    match local_cfg.verify_cmd.as_deref() {
                        Some("off") => 2,
                        Some("auto") => 0,
                        Some(_) => 1,
                        None => match eff_src {
                            "off" => 2,
                            "folk.json" => 1,
                            _ => 0,
                        },
                    }
                };
                let v_items: [(&str, u8); 3] = [
                    (auto_chip_lbl.as_str(), 0),
                    ("Custom", 1),
                    ("Off", 2),
                ];
                let picked_vmode = Self::s_row(ui, "Static check", &verify_desc, chip_cw, |ui| {
                    let chosen = Self::s_chip_flow_right(
                        ui,
                        "pd-verify-mode",
                        &v_items,
                        Some(selected_vmode),
                        if local_cfg.verify_cmd.is_some() {
                            (chip_cw - 40.0).max(120.0)
                        } else {
                            chip_cw
                        },
                    );
                    if local_cfg.verify_cmd.is_some() {
                        ui.add_space(6.0);
                        if Self::s_icon_button(
                            ui,
                            "pd-verify-reset",
                            Ico::Refresh,
                            false,
                            "Reset to inherited default",
                        ) {
                            reset_verify = true;
                        }
                    }
                    chosen
                });
                if let Some(vm) = picked_vmode {
                    match vm {
                        0 => {
                            let pf_has_verify = pf
                                .as_ref()
                                .and_then(|p| p.verify_cmd.as_ref())
                                .is_some();
                            updated_cfg.verify_cmd = if pf_has_verify {
                                Some("auto".to_string())
                            } else {
                                None
                            };
                            self.settings_project_custom_verify = false;
                            self.settings_project_verify_field.clear();
                            cfg_changed = true;
                        }
                        1 => {
                            self.settings_project_custom_verify = true;
                            if self.settings_project_verify_field.trim().is_empty() {
                                let seed = local_cfg
                                    .verify_cmd
                                    .as_deref()
                                    .filter(|s| *s != "auto" && *s != "off")
                                    .or_else(|| {
                                        pf.as_ref()
                                            .and_then(|p| p.verify_cmd.as_deref())
                                            .filter(|s| *s != "auto" && *s != "off")
                                    })
                                    .unwrap_or("");
                                self.settings_project_verify_field = seed.to_string();
                            }
                        }
                        _ => {
                            updated_cfg.verify_cmd = Some("off".to_string());
                            self.settings_project_custom_verify = false;
                            self.settings_project_verify_field.clear();
                            cfg_changed = true;
                        }
                    }
                }
                let show_custom_cmd = self.settings_project_custom_verify
                    || matches!(
                        local_cfg.verify_cmd.as_deref(),
                        Some(s) if s != "auto" && s != "off"
                    );
                if show_custom_cmd {
                    Self::s_divider(ui);
                    let lost = Self::s_row(
                        ui,
                        "Command",
                        "Static check run after edits (compile, typecheck, vet, or lint)",
                        text_cw,
                        |ui| {
                            Self::s_text(
                                ui,
                                "pd-verify-cmd",
                                text_cw,
                                &mut self.settings_project_verify_field,
                                "cargo clippy --tests",
                            )
                            .lost_focus()
                        },
                    );
                    if lost {
                        let parsed =
                            agent::parse_verify_cmd_value(&self.settings_project_verify_field);
                        if parsed != updated_cfg.verify_cmd {
                            updated_cfg.verify_cmd = parsed;
                            cfg_changed = true;
                        }
                        if matches!(
                            updated_cfg.verify_cmd.as_deref(),
                            None | Some("auto") | Some("off")
                        ) {
                            self.settings_project_custom_verify = false;
                        }
                    }
                }
                if reset_verify {
                    updated_cfg.verify_cmd = None;
                    self.settings_project_custom_verify = false;
                    self.settings_project_verify_field.clear();
                    cfg_changed = true;
                }

                Self::s_divider(ui);
                let pf_loop = pf.as_ref().and_then(|p| p.loop_mode);
                let loop_desc = if local_cfg.loop_mode.is_some() {
                    "Overridden for this project".to_string()
                } else if let Some(m) = pf_loop {
                    format!("From folk.json ({})", m.label())
                } else {
                    format!("Inheriting global ({})", self.cfg.loop_cfg.mode.label())
                };
                let cur_loop_opt = local_cfg.loop_mode;
                let loop_items: [(&str, Option<LoopMode>); 5] = [
                    ("Inherit", None),
                    ("Single", Some(LoopMode::Off)),
                    ("Auto", Some(LoopMode::Auto)),
                    ("Critique", Some(LoopMode::Deep)),
                    ("Parallel", Some(LoopMode::Race)),
                ];
                let picked_loop =
                    Self::s_row(ui, "Pass mode", &loop_desc, chip_cw, |ui| {
                        Self::s_chip_flow_right(
                            ui,
                            "pd-loop",
                            &loop_items,
                            Some(cur_loop_opt),
                            chip_cw,
                        )
                    });
                if let Some(lm) = picked_loop {
                    if lm != updated_cfg.loop_mode {
                        updated_cfg.loop_mode = lm;
                        cfg_changed = true;
                    }
                }

                Self::s_divider(ui);
                fn eff_display(s: &str) -> &str {
                    if s.trim().is_empty() {
                        "Default"
                    } else {
                        s.trim()
                    }
                }
                let pf_eff = pf.as_ref().and_then(|p| p.reasoning_effort.as_deref());
                let eff_desc = if local_cfg.reasoning_effort.is_some() {
                    "Overridden for this project".to_string()
                } else if let Some(e) = pf_eff {
                    format!("From folk.json ({})", eff_display(e))
                } else {
                    format!(
                        "Inheriting global ({})",
                        eff_display(&self.cfg.reasoning_effort)
                    )
                };
                let cur_eff_key = local_cfg
                    .reasoning_effort
                    .as_deref()
                    .unwrap_or("__inherit__");
                let eff_items: [(&str, &str); 5] = [
                    ("Inherit", "__inherit__"),
                    ("Default", ""),
                    ("low", "low"),
                    ("high", "high"),
                    ("xhigh", "xhigh"),
                ];
                let picked_eff = Self::s_row(
                    ui,
                    "Reasoning effort",
                    &eff_desc,
                    chip_cw,
                    |ui| {
                        Self::s_chip_flow_right(
                            ui,
                            "pd-effort",
                            &eff_items,
                            Some(cur_eff_key),
                            chip_cw,
                        )
                    },
                );
                if let Some(ev) = picked_eff {
                    let next = if ev == "__inherit__" {
                        None
                    } else {
                        Some(ev.to_string())
                    };
                    if next != updated_cfg.reasoning_effort {
                        updated_cfg.reasoning_effort = next;
                        cfg_changed = true;
                    }
                }
            },
        );

        if cfg_changed {
            if updated_cfg.is_empty() {
                self.project_settings.remove(proj);
            } else {
                self.project_settings.insert(proj.to_string(), updated_cfg.clone());
            }
            self.invalidate_project_caches();
            self.save_settings_live();
        }

        // Project files card (AGENTS.md & folk.json)
        let agents_path = proj_path.join("AGENTS.md");
        let agents_exists = agents_path.is_file();
        let folk_json_path = proj_path.join(agent::PROJECT_CONFIG_FILE);
        let folk_json_exists = folk_json_path.is_file();
        Self::s_section(
            ui,
            "Project files",
            "Optional checked-in files the agent reads and can update for you",
            |ui| {
                if Self::s_row(
                    ui,
                    "AGENTS.md",
                    "Repository conventions loaded into the system prompt",
                    140.0,
                    |ui| {
                        Self::s_button(
                            ui,
                            "pd-agents",
                            if agents_exists { "Open" } else { "Create" },
                            Some(Ico::FileText),
                            false,
                        )
                    },
                ) {
                    open_file_req = Some((agents_path.clone(), "AGENTS.md", !agents_exists));
                }
                Self::s_divider(ui);
                if Self::s_row(
                    ui,
                    "folk.json",
                    "Checked-in config for verify_cmd, loop_mode, reasoning_effort",
                    140.0,
                    |ui| {
                        Self::s_button(
                            ui,
                            "pd-folk-json",
                            if folk_json_exists { "Open" } else { "Create" },
                            Some(Ico::FileText),
                            false,
                        )
                    },
                ) {
                    open_file_req = Some((
                        folk_json_path.clone(),
                        agent::PROJECT_CONFIG_FILE,
                        !folk_json_exists,
                    ));
                }
            },
        );

        if !is_default && !is_active {
            Self::s_section(ui, "Remove project", "", |ui| {
                if Self::s_row(
                    ui,
                    "Remove project",
                    "Removes from Folk's list; files on disk are untouched",
                    140.0,
                    |ui| Self::s_button_destructive(ui, "rm-proj-detail", "Remove"),
                ) {
                    do_remove = true;
                }
            });
        }

        if go_back {
            self.select_settings_project(None);
        } else if new_thread {
            self.commit_settings_fields();
            let _ = self.open_new_thread(proj);
        } else if open_folder {
            if let Err(e) = std::process::Command::new("xdg-open")
                .arg(proj)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
            {
                self.toast(&format!("Cannot open folder: {e}"), true);
            }
        } else if copy_path {
            ui.ctx().copy_text(proj.to_string());
            self.toast("Copied", false);
        } else if set_default {
            match self.set_default_project(proj) {
                Ok(_) => self.toast("Default project updated", false),
                Err(e) => self.toast(&format!("Cannot set default project: {e}"), true),
            }
        } else if do_remove {
            self.remove_project(proj);
        } else if let Some((path, rel, create)) = open_file_req {
            if create {
                let starter = if rel == "AGENTS.md" {
                    "# Project instructions\n\n".to_string()
                } else if !updated_cfg.is_empty() {
                    format!("{}\n", updated_cfg.to_value().to_json())
                } else {
                    "{\n}\n".to_string()
                };
                if let Err(e) = fs::write(&path, starter) {
                    self.toast(&format!("Could not create {rel}: {e}"), true);
                    return;
                }
                self.invalidate_project_caches();
            }
            self.open_file_view(&path, rel);
        }
    }

    fn settings_page_appearance(&mut self, ui: &mut egui::Ui) {
        const MODES: [(&str, Appearance); 2] = [
            ("Dark", Appearance::Dark),
            ("Light", Appearance::Light),
        ];
        const SCALES: [(&str, f32); 5] = [
            ("90%", 0.9),
            ("100%", 1.0),
            ("110%", 1.1),
            ("120%", 1.2),
            ("125%", 1.25),
        ];
        const WIDTHS: [(&str, f32); 3] = [("760px", 760.0), ("880px", 880.0), ("1000px", 1000.0)];
        const DENSITY: [(&str, bool); 2] = [("Comfortable", false), ("Compact", true)];
        let cur_scale = SCALES
            .iter()
            .find(|(_, v)| (self.ui_scale - *v).abs() < 0.02)
            .map(|(_, v)| *v);
        let cur_w = WIDTHS
            .iter()
            .find(|(_, v)| (self.chat_max_w - *v).abs() < 10.0)
            .map(|(_, v)| *v);
        let mut picked_mode: Option<Appearance> = None;
        let mut picked_theme_id: Option<String> = None;
        let mut open_themes_dir = false;
        let mut reload_themes = false;
        let mut picked_scale = None;
        let mut picked_w = None;
        let mut picked_density = None;

        let cur_appearance = self.appearance;
        let cur_theme_id = self.theme_id.clone();
        let themes_snapshot = self.themes.clone();
        let active_t = theme();

        Self::s_section(ui, "Theme", "", |ui| {
            picked_mode = Self::s_row(
                ui,
                "Appearance",
                "Switch between dark and light palettes",
                148.0,
                |ui| {
                    Self::s_chip_flow_right(
                        ui,
                        "appearance-mode",
                        &MODES,
                        Some(cur_appearance),
                        148.0,
                    )
                },
            );
            Self::s_divider(ui);
            ui.add_space(12.0);
            ui.label(
                RichText::new("Color theme")
                    .font(fm(T_UI))
                    .color(active_t.ink),
            );
            ui.add_space(2.0);
            ui.label(
                RichText::new("Built-in dual-mode themes derived from your workspace palette")
                    .font(f(T_SMALL))
                    .color(active_t.muted),
            );
            ui.add_space(10.0);
            let grid_w = (ui.available_width() - 20.0).max(260.0);
            let gap = 10.0;
            let cols = if grid_w >= 460.0 { 2usize } else { 1usize };
            let card_w = (grid_w - gap * (cols.saturating_sub(1) as f32)) / (cols as f32);
            let card_h = 86.0;
            for chunk in themes_snapshot.chunks(cols) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(gap, 0.0);
                    for ti in chunk {
                        let preview = ti.for_appearance(cur_appearance);
                        let is_selected = ti.id == cur_theme_id;
                        let (rect, resp) =
                            ui.allocate_exact_size(Vec2::new(card_w, card_h), Sense::click());
                        let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                        let hovered = resp.hovered() || resp.has_focus();
                        let border_c = if is_selected {
                            active_t.hover_strong
                        } else if hovered {
                            active_t.input_border
                        } else {
                            active_t.hair
                        };
                        let border_w = if is_selected { 1.5 } else { 1.0 };
                        ui.painter().rect(
                            rect,
                            CornerRadius::same(active_t.r_card),
                            if hovered && !is_selected {
                                active_t.hover_side
                            } else {
                                active_t.bg
                            },
                            Stroke::new(border_w, border_c),
                            egui::StrokeKind::Inside,
                        );
                        if resp.has_focus() {
                            focus_ring(ui, rect, active_t.r_card);
                        }
                        // 3-band miniature swatch preview
                        let sw = egui::Rect::from_min_size(
                            egui::pos2(rect.min.x + 12.0, rect.min.y + 12.0),
                            Vec2::new((rect.width() - 24.0).max(80.0), 28.0),
                        );
                        let sw_r = CornerRadius::same(active_t.r_chip);
                        ui.painter().rect_filled(sw, sw_r, preview.bg);
                        let side_band = egui::Rect::from_min_max(
                            sw.min,
                            egui::pos2(sw.min.x + sw.width() * 0.24, sw.max.y),
                        );
                        ui.painter().rect_filled(
                            side_band,
                            CornerRadius {
                                nw: active_t.r_chip,
                                sw: active_t.r_chip,
                                ne: 0,
                                se: 0,
                            },
                            preview.side,
                        );
                        let card_band = egui::Rect::from_min_max(
                            egui::pos2(sw.min.x + sw.width() * 0.31, sw.min.y + 6.0),
                            egui::pos2(sw.max.x - 36.0, sw.max.y - 6.0),
                        );
                        ui.painter().rect(
                            card_band,
                            CornerRadius::same(4),
                            preview.raised,
                            Stroke::new(1.0, preview.hair),
                            egui::StrokeKind::Inside,
                        );
                        ui.painter().circle_filled(
                            egui::pos2(sw.max.x - 22.0, sw.center().y),
                            5.5,
                            preview.link,
                        );
                        ui.painter().circle_filled(
                            egui::pos2(sw.max.x - 10.0, sw.center().y),
                            4.0,
                            preview.badge_accent,
                        );
                        ui.painter().rect_stroke(
                            sw,
                            sw_r,
                            Stroke::new(1.0, preview.hair),
                            egui::StrokeKind::Inside,
                        );
                        // Title + subtitle
                        let title = if ti.is_custom {
                            format!("{} · Custom", ti.display_name(cur_appearance))
                        } else {
                            ti.display_name(cur_appearance).to_string()
                        };
                        ui.painter().text(
                            egui::pos2(rect.min.x + 12.0, rect.min.y + 54.0),
                            Align2::LEFT_CENTER,
                            ellipsize(ui.ctx(), &title, fm(T_SMALL), (rect.width() - 44.0).max(60.0)),
                            fm(T_SMALL),
                            active_t.ink,
                        );
                        ui.painter().text(
                            egui::pos2(rect.min.x + 12.0, rect.min.y + 72.0),
                            Align2::LEFT_CENTER,
                            ellipsize(ui.ctx(), &ti.subtitle, f(13.0), (rect.width() - 28.0).max(60.0)),
                            f(13.0),
                            active_t.muted,
                        );
                        if is_selected {
                            stroke_icon(
                                ui.painter(),
                                egui::pos2(rect.max.x - 18.0, rect.min.y + 54.0),
                                16.0,
                                Ico::Check,
                                active_t.link_prose,
                            );
                        }
                        if resp.clicked() {
                            picked_theme_id = Some(ti.id.clone());
                        }
                    }
                });
                ui.add_space(gap);
            }
            Self::s_divider(ui);
            Self::s_row(
                ui,
                "Custom themes",
                "Drop JSON files in ~/.folk/themes",
                220.0,
                |ui| {
                    if Self::s_button(ui, "reload-themes", "Reload", Some(Ico::Refresh), false) {
                        reload_themes = true;
                    }
                    ui.add_space(6.0);
                    if Self::s_button(
                        ui,
                        "open-themes-dir",
                        "Open folder",
                        Some(Ico::FolderOpen),
                        false,
                    ) {
                        open_themes_dir = true;
                    }
                },
            );
        });

        Self::s_section(ui, "Interface", "", |ui| {
            picked_scale = Self::s_row(ui, "UI scale", "", 400.0, |ui| {
                Self::s_chip_flow_right(ui, "ui-scale", &SCALES, cur_scale, 400.0)
            });
            Self::s_divider(ui);
            picked_w = Self::s_row(ui, "Chat width", "Max transcript lane width", 300.0, |ui| {
                Self::s_chip_flow_right(ui, "chat-w", &WIDTHS, cur_w, 300.0)
            });
            Self::s_divider(ui);
            picked_density = Self::s_row(ui, "Density", "Vertical spacing in chat", 260.0, |ui| {
                Self::s_chip_flow_right(ui, "density", &DENSITY, Some(self.density_compact), 260.0)
            });
        });

        if let Some(m) = picked_mode {
            if m != self.appearance {
                let id = self.theme_id.clone();
                self.apply_theme(ui.ctx(), &id, m, true);
            }
        }
        if let Some(id) = picked_theme_id {
            if id != self.theme_id {
                let app = self.appearance;
                self.apply_theme(ui.ctx(), &id, app, true);
            }
        }
        if reload_themes {
            self.themes = all_themes();
            let id = self.theme_id.clone();
            let app = self.appearance;
            self.apply_theme(ui.ctx(), &id, app, false);
            let custom_n = self.themes.iter().filter(|t| t.is_custom).count();
            self.toast(&format!("Themes reloaded ({custom_n} custom)"), false);
        }
        if open_themes_dir {
            let dir = themes_dir();
            let _ = fs::create_dir_all(&dir);
            if let Err(e) = std::process::Command::new("xdg-open")
                .arg(&dir)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
            {
                self.toast(&format!("Cannot open themes folder: {e}"), true);
            }
        }
        if let Some(v) = picked_scale {
            if (v - self.ui_scale).abs() > 0.001 {
                self.ui_scale = v;
                ui.ctx().set_zoom_factor(v);
                self.save_settings_live();
            }
        }
        if let Some(w) = picked_w {
            if (w - self.chat_max_w).abs() > 1.0 {
                self.chat_max_w = w;
                self.save_settings_live();
            }
        }
        if let Some(d) = picked_density {
            if d != self.density_compact {
                self.density_compact = d;
                self.save_settings_live();
            }
        }
    }

    fn settings_page_keyboard(&mut self, ui: &mut egui::Ui) {
        Self::s_section(ui, "", "", |ui| {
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
                    Self::s_divider(ui);
                }
                Self::s_row(ui, title, "", 210.0, |ui| Self::s_kbd(ui, keys));
            }
            Self::s_divider(ui);
            Self::s_row(ui, "Zoom UI (in / out / reset)", "", 280.0, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(10.0, 0.0);
                    Self::s_kbd(ui, "Ctrl+0");
                    Self::s_kbd(ui, "Ctrl+-");
                    Self::s_kbd(ui, "Ctrl+=");
                });
            });
        });
        Self::s_section(ui, "Slash commands", "", |ui| {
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
                    Self::s_divider(ui);
                }
                Self::s_row(ui, title, "", 220.0, |ui| Self::s_kbd(ui, cmd));
            }
        });
    }

    fn settings_page_about(&mut self, ui: &mut egui::Ui) {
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
        let model_desc = if self.ctx_window > 0 {
            format!("{} · {} tok", self.server_model, fmt_k(self.ctx_window))
        } else {
            self.server_model.clone()
        };
        let mut copy: Option<String> = None;
        Self::s_section(ui, "", "", |ui| {
            ui.add_space(6.0);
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
            ui.add_space(10.0);
            Self::s_divider(ui);
            Self::s_row(ui, "Version", "", text_cw, |ui| {
                let ver = concat!("v", env!("CARGO_PKG_VERSION"));
                let (rect, _) = ui.allocate_exact_size(Vec2::new(80.0, 24.0), Sense::hover());
                ui.painter().text(
                    egui::pos2(rect.max.x, rect.center().y),
                    Align2::RIGHT_CENTER,
                    ver,
                    mono(T_MONO_MICRO),
                    theme().muted,
                );
            });
            Self::s_divider(ui);
            Self::s_row(ui, "Active model", "", text_cw, |ui| {
                let value = if self.probe_pending {
                    format!("{model_desc} · probing…")
                } else if self.server_ok {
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
        let folk_root = super::persistence::folk_dir();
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
        Self::s_section(ui, "Data", "", |ui| {
            for (i, (title, short, full)) in files.iter().enumerate() {
                if i > 0 {
                    Self::s_divider(ui);
                }
                let is_sessions = *title == "Sessions";
                let clicked = Self::s_row(
                    ui,
                    title,
                    short,
                    if is_sessions { 236.0 } else { 140.0 },
                    |ui| {
                        let copy_clicked = Self::s_button(
                            ui,
                            &format!("copy-{title}"),
                            "Copy",
                            Some(Ico::Copy),
                            false,
                        );
                        if is_sessions {
                            ui.add_space(8.0);
                            if Self::s_button(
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

    pub(crate) fn oracle_variant_label(raw: &str) -> String {
        let t = raw.trim();
        if t.eq_ignore_ascii_case("xhigh") {
            return "Extra High".to_string();
        }
        t.split(['-', '_', '/'])
            .filter(|seg| !seg.is_empty())
            .map(|seg| {
                let mut chs = seg.chars();
                match chs.next() {
                    Some(first) => first.to_uppercase().collect::<String>() + chs.as_str(),
                    None => String::new(),
                }
            })
            .collect::<Vec<_>>()
            .join(" ")
    }

    pub(crate) fn oracle_model_picker_popup(&mut self, ctx: &egui::Context) {
        if !self.oracle_model_picker_open || !self.show_settings {
            return;
        }
        let screen = ctx.viewport_rect();
        let w = 380.0_f32.min((screen.width() - 32.0).max(240.0));
        let anchor = self.oracle_model_picker_anchor;
        let (pos, pivot) = if let Some(a) = anchor {
            let x = (a.max.x - w).clamp(
                screen.min.x + 16.0,
                (screen.max.x - w - 16.0).max(screen.min.x + 16.0),
            );
            let space_below = (screen.max.y - 16.0) - (a.max.y + 6.0);
            let space_above = (a.min.y - 6.0) - (screen.min.y + 16.0);
            if space_below >= 380.0 || space_below >= space_above {
                (egui::pos2(x, a.max.y + 6.0), Align2::LEFT_TOP)
            } else {
                (egui::pos2(x, a.min.y - 6.0), Align2::LEFT_BOTTOM)
            }
        } else {
            (
                egui::pos2(
                    (screen.center().x - w * 0.5).max(screen.min.x + 16.0),
                    (screen.center().y - 190.0).max(screen.min.y + 24.0),
                ),
                Align2::LEFT_TOP,
            )
        };

        let pending = self.oracle_probe_pending;
        let probe_err = self.oracle_probe_error.clone();
        let default_slug = self
            .oracle_catalog
            .as_ref()
            .and_then(|c| c.default_model.clone());
        let all_models: Vec<agent::OpenCodeModelInfo> = self
            .oracle_catalog
            .as_ref()
            .map(|c| c.models.clone())
            .unwrap_or_default();
        let current_full = self.cfg.oracle.model.clone();
        let (cur_base, cur_variant) = agent::split_oracle_model_variant(&current_full);
        let cur_base_owned = cur_base.to_string();
        let cur_var_owned = cur_variant.map(str::to_string);

        let mut pick_model: Option<Option<agent::OpenCodeModelInfo>> = None;
        let mut pick_custom: Option<String> = None;
        let mut retry_probe = false;

        let area = egui::Area::new(egui::Id::unique("oracle-model-picker"))
            .order(egui::Order::Tooltip)
            .pivot(pivot)
            .fixed_pos(pos)
            .show(ctx, |ui| {
                let _card = Frame::new()
                    .fill(theme().raised)
                    .stroke(Stroke::new(1.0, theme().hair))
                    .corner_radius(CornerRadius::same(theme().r_card))
                    .inner_margin(Margin::same(6))
                    .shadow(egui::epaint::Shadow {
                        offset: [0, 16],
                        blur: 36,
                        spread: 0,
                        color: theme().shadow,
                    })
                    .show(ui, |ui| {
                        let inner_w = w - 12.0;
                        ui.set_width(inner_w);
                        ui.spacing_mut().item_spacing = Vec2::ZERO;

                        // Search bar
                        let search_id = ui.make_persistent_id("oracle-model-search");
                        let (srect, _) =
                            ui.allocate_exact_size(Vec2::new(inner_w, 34.0), Sense::hover());
                        let sfocused = ui.memory(|m| m.has_focus(search_id));
                        ui.painter().rect(
                            srect,
                            CornerRadius::same(theme().r_ctrl),
                            theme().bg,
                            Stroke::new(
                                1.0,
                                if sfocused {
                                    theme().hover_strong
                                } else {
                                    theme().hair
                                },
                            ),
                            egui::StrokeKind::Inside,
                        );
                        stroke_icon(
                            ui.painter(),
                            egui::pos2(srect.min.x + 15.0, srect.center().y),
                            16.0,
                            Ico::Search,
                            theme().muted,
                        );
                        let clear_pad = if self.oracle_model_filter.is_empty() {
                            8.0
                        } else {
                            28.0
                        };
                        let te_rect = egui::Rect::from_min_max(
                            egui::pos2(srect.min.x + 30.0, srect.min.y),
                            egui::pos2(srect.max.x - clear_pad, srect.max.y),
                        );
                        let te_resp = ui
                            .scope_builder(
                                egui::UiBuilder::new()
                                    .max_rect(te_rect)
                                    .layout(Layout::left_to_right(Align::Center)),
                                |ui| {
                                    ui.add(
                                        egui::TextEdit::singleline(&mut self.oracle_model_filter)
                                            .id(search_id)
                                            .hint_text(
                                                RichText::new(
                                                    "Search models or type provider/model…",
                                                )
                                                .font(f(T_SMALL))
                                                .color(theme().faint),
                                            )
                                            .font(f(T_SMALL))
                                            .text_color(theme().ink)
                                            .align(Align2::LEFT_CENTER)
                                            .min_size(Vec2::new(te_rect.width(), srect.height()))
                                            .frame(Frame::NONE)
                                            .desired_width(te_rect.width()),
                                    )
                                },
                            )
                            .inner;
                        if self.oracle_model_focus_search {
                            te_resp.request_focus();
                            self.oracle_model_focus_search = false;
                        }
                        if !self.oracle_model_filter.is_empty() {
                            let cr = egui::Rect::from_center_size(
                                egui::pos2(srect.max.x - 15.0, srect.center().y),
                                Vec2::splat(20.0),
                            );
                            let cresp = ui
                                .interact(
                                    cr,
                                    ui.make_persistent_id("oracle-model-search-clear"),
                                    Sense::click(),
                                )
                                .on_hover_cursor(egui::CursorIcon::PointingHand);
                            stroke_icon(
                                ui.painter(),
                                cr.center(),
                                14.0,
                                Ico::X,
                                if cresp.hovered() {
                                    theme().ink
                                } else {
                                    theme().muted
                                },
                            );
                            if cresp.clicked() {
                                self.oracle_model_filter.clear();
                                ui.memory_mut(|m| m.request_focus(search_id));
                            }
                        }

                        ui.add_space(6.0);
                        let (div, _) =
                            ui.allocate_exact_size(Vec2::new(inner_w, 1.0), Sense::hover());
                        ui.painter().rect_filled(div, CornerRadius::ZERO, theme().hair);
                        ui.add_space(4.0);

                        let query_raw = self.oracle_model_filter.trim().to_string();
                        let query_low = query_raw.to_lowercase();
                        let terms: Vec<&str> = query_low.split_whitespace().collect();

                        let default_info = default_slug
                            .as_deref()
                            .and_then(|ds| all_models.iter().find(|m| m.slug == ds));
                        let show_default = terms.is_empty() || {
                            let hay = format!(
                                "opencode default {} {}",
                                default_slug.as_deref().unwrap_or(""),
                                default_info.map(|m| m.name.as_str()).unwrap_or("")
                            )
                            .to_lowercase();
                            terms.iter().all(|t| hay.contains(t))
                        };

                        let filtered: Vec<&agent::OpenCodeModelInfo> = all_models
                            .iter()
                            .filter(|m| {
                                if terms.is_empty() {
                                    return true;
                                }
                                let hay = format!("{} {} {}", m.name, m.slug, m.provider)
                                    .to_lowercase();
                                terms.iter().all(|t| hay.contains(t))
                            })
                            .collect();

                        let mut groups: Vec<(String, Vec<&agent::OpenCodeModelInfo>)> = Vec::new();
                        let mut group_idx: std::collections::HashMap<&str, usize> =
                            std::collections::HashMap::new();
                        for m in filtered {
                            if let Some(&idx) = group_idx.get(m.provider.as_str()) {
                                groups[idx].1.push(m);
                            } else {
                                let idx = groups.len();
                                group_idx.insert(m.provider.as_str(), idx);
                                groups.push((m.provider.clone(), vec![m]));
                            }
                        }
                        groups.sort_by(|a, b| a.0.to_lowercase().cmp(&b.0.to_lowercase()));
                        for (_, list) in &mut groups {
                            list.sort_by(|a, b| {
                                a.deprecated
                                    .cmp(&b.deprecated)
                                    .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
                            });
                        }

                        let show_custom = !query_raw.is_empty()
                            && query_raw.contains('/')
                            && !query_raw.chars().any(char::is_whitespace)
                            && !all_models.iter().any(|m| m.slug == query_raw);
                        let mut est_content_h = 0.0f32;
                        if pending && all_models.is_empty() {
                            est_content_h += 42.0;
                        } else if probe_err.is_some() && all_models.is_empty() {
                            est_content_h += 56.0;
                        }
                        if show_default {
                            est_content_h += 44.0;
                        }
                        for (gi, (_, list)) in groups.iter().enumerate() {
                            if gi > 0 || show_default {
                                est_content_h += 6.0;
                            }
                            est_content_h += 22.0 + (list.len() as f32) * 44.0;
                        }
                        if !show_default && groups.is_empty() && !show_custom && !pending {
                            est_content_h += 42.0;
                        }
                        if show_custom {
                            est_content_h += 53.0;
                        }
                        let list_h = est_content_h.clamp(42.0, 290.0);

                        egui::ScrollArea::vertical()
                            .id_salt("oracle-model-picker-scroll")
                            .min_scrolled_height(list_h)
                            .max_height(list_h)
                            .auto_shrink([false, false])
                            .scroll_bar_visibility(
                                egui::containers::scroll_area::ScrollBarVisibility::VisibleWhenNeeded,
                            )
                            .show(ui, |ui| {
                                ui.set_width(inner_w);
                                ui.spacing_mut().item_spacing = Vec2::new(0.0, 2.0);

                                if pending && all_models.is_empty() {
                                    let (rr, _) = ui.allocate_exact_size(
                                        Vec2::new(inner_w, 40.0),
                                        Sense::hover(),
                                    );
                                    ui.painter().text(
                                        egui::pos2(rr.min.x + 10.0, rr.center().y),
                                        Align2::LEFT_CENTER,
                                        "Probing OpenCode models…",
                                        f(T_SMALL),
                                        theme().muted,
                                    );
                                } else if let Some(ref err) = probe_err {
                                    if all_models.is_empty() {
                                        let first = err
                                            .lines()
                                            .next()
                                            .unwrap_or("Failed to probe OpenCode");
                                        Frame::new()
                                            .inner_margin(Margin::symmetric(8, 6))
                                            .show(ui, |ui| {
                                                ui.horizontal(|ui| {
                                                    ui.vertical(|ui| {
                                                        ui.set_width((inner_w - 92.0).max(80.0));
                                                        ui.add(
                                                            egui::Label::new(
                                                                RichText::new(first)
                                                                    .font(f(T_MICRO))
                                                                    .color(theme().red),
                                                            )
                                                            .wrap(),
                                                        );
                                                    });
                                                    ui.with_layout(
                                                        Layout::right_to_left(Align::Center),
                                                        |ui| {
                                                            if Self::s_button(
                                                                ui,
                                                                "oracle-picker-retry",
                                                                "Retry",
                                                                None,
                                                                false,
                                                            ) {
                                                                retry_probe = true;
                                                            }
                                                        },
                                                    );
                                                });
                                            });
                                    }
                                }

                                if show_default {
                                    let selected = cur_base_owned.is_empty();
                                    let (r, resp) = ui.allocate_exact_size(
                                        Vec2::new(inner_w, 42.0),
                                        Sense::click(),
                                    );
                                    let hovered = resp.hovered() || resp.has_focus();
                                    if selected || hovered {
                                        ui.painter().rect_filled(
                                            r,
                                            CornerRadius::same(theme().r_ctrl),
                                            if selected {
                                                theme().sel_side
                                            } else {
                                                theme().hover_side
                                            },
                                        );
                                    }
                                    ui.painter().text(
                                        egui::pos2(r.min.x + 10.0, r.min.y + 14.0),
                                        Align2::LEFT_CENTER,
                                        "OpenCode default",
                                        fm(T_SMALL),
                                        if selected || hovered {
                                            theme().ink
                                        } else {
                                            theme().soft
                                        },
                                    );
                                    let sub = default_slug
                                        .as_deref()
                                        .unwrap_or("Let OpenCode pick its default model");
                                    ui.painter().text(
                                        egui::pos2(r.min.x + 10.0, r.min.y + 30.0),
                                        Align2::LEFT_CENTER,
                                        ellipsize(
                                            ui.ctx(),
                                            sub,
                                            mono(T_MONO_MICRO),
                                            (inner_w - 40.0).max(60.0),
                                        ),
                                        mono(T_MONO_MICRO),
                                        theme().faint,
                                    );
                                    if selected {
                                        stroke_icon(
                                            ui.painter(),
                                            egui::pos2(r.max.x - 16.0, r.center().y),
                                            15.0,
                                            Ico::Check,
                                            theme().ink,
                                        );
                                    }
                                    if resp
                                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                                        .clicked()
                                    {
                                        pick_model = Some(None);
                                    }
                                }

                                let has_groups = !groups.is_empty();
                                for (gi, (prov, list)) in groups.into_iter().enumerate() {
                                    if gi > 0 || show_default {
                                        ui.add_space(6.0);
                                    }
                                    let (hr, _) = ui.allocate_exact_size(
                                        Vec2::new(inner_w, 20.0),
                                        Sense::hover(),
                                    );
                                    ui.painter().text(
                                        egui::pos2(hr.min.x + 10.0, hr.center().y),
                                        Align2::LEFT_CENTER,
                                        &prov,
                                        fm(T_CAPTION),
                                        theme().faint,
                                    );
                                    for m in list {
                                        let selected = cur_base_owned == m.slug;
                                        let (r, resp) = ui.allocate_exact_size(
                                            Vec2::new(inner_w, 42.0),
                                            Sense::click(),
                                        );
                                        let hovered = resp.hovered() || resp.has_focus();
                                        if selected || hovered {
                                            ui.painter().rect_filled(
                                                r,
                                                CornerRadius::same(theme().r_ctrl),
                                                if selected {
                                                    theme().sel_side
                                                } else {
                                                    theme().hover_side
                                                },
                                            );
                                        }
                                        let tag = if m.deprecated {
                                            Some("deprecated")
                                        } else if m.is_default {
                                            Some("default")
                                        } else {
                                            None
                                        };
                                        let tag_reserve = if let Some(t) = tag {
                                            Self::text_w(ui, t, f(T_CAPTION)) + 16.0
                                        } else {
                                            0.0
                                        };
                                        let name_max = (inner_w - 42.0 - tag_reserve).max(40.0);
                                        let name_disp =
                                            ellipsize(ui.ctx(), &m.name, fm(T_SMALL), name_max);
                                        let name_w =
                                            Self::text_w(ui, &name_disp, fm(T_SMALL));
                                        ui.painter().text(
                                            egui::pos2(r.min.x + 10.0, r.min.y + 14.0),
                                            Align2::LEFT_CENTER,
                                            &name_disp,
                                            fm(T_SMALL),
                                            if m.deprecated && !selected && !hovered {
                                                theme().muted
                                            } else if selected || hovered {
                                                theme().ink
                                            } else {
                                                theme().soft
                                            },
                                        );
                                        if let Some(t) = tag {
                                            ui.painter().text(
                                                egui::pos2(
                                                    r.min.x + 10.0 + name_w + 8.0,
                                                    r.min.y + 14.0,
                                                ),
                                                Align2::LEFT_CENTER,
                                                t,
                                                f(T_CAPTION),
                                                if m.deprecated {
                                                    theme().red
                                                } else {
                                                    theme().faint
                                                },
                                            );
                                        }
                                        ui.painter().text(
                                            egui::pos2(r.min.x + 10.0, r.min.y + 30.0),
                                            Align2::LEFT_CENTER,
                                            ellipsize(
                                                ui.ctx(),
                                                &m.slug,
                                                mono(T_MONO_MICRO),
                                                (inner_w - 40.0).max(60.0),
                                            ),
                                            mono(T_MONO_MICRO),
                                            theme().faint,
                                        );
                                        if selected {
                                            stroke_icon(
                                                ui.painter(),
                                                egui::pos2(r.max.x - 16.0, r.center().y),
                                                13.0,
                                                Ico::Check,
                                                theme().ink,
                                            );
                                        }
                                        if resp
                                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                                            .clicked()
                                        {
                                            pick_model = Some(Some(m.clone()));
                                        }
                                    }
                                }

                                if !show_default && !has_groups && !show_custom && !pending {
                                    let (rr, _) = ui.allocate_exact_size(
                                        Vec2::new(inner_w, 40.0),
                                        Sense::hover(),
                                    );
                                    ui.painter().text(
                                        egui::pos2(rr.min.x + 10.0, rr.center().y),
                                        Align2::LEFT_CENTER,
                                        "No matching models",
                                        f(T_SMALL),
                                        theme().muted,
                                    );
                                }

                                if show_custom {
                                    ui.add_space(4.0);
                                    let (div, _) = ui.allocate_exact_size(
                                        Vec2::new(inner_w, 1.0),
                                        Sense::hover(),
                                    );
                                    ui.painter()
                                        .rect_filled(div, CornerRadius::ZERO, theme().hair);
                                    ui.add_space(4.0);
                                    let (r, resp) = ui.allocate_exact_size(
                                        Vec2::new(inner_w, 42.0),
                                        Sense::click(),
                                    );
                                    let hovered = resp.hovered() || resp.has_focus();
                                    if hovered {
                                        ui.painter().rect_filled(
                                            r,
                                            CornerRadius::same(theme().r_ctrl),
                                            theme().hover_side,
                                        );
                                    }
                                    let lbl = format!("Use \"{query_raw}\"");
                                    ui.painter().text(
                                        egui::pos2(r.min.x + 10.0, r.min.y + 14.0),
                                        Align2::LEFT_CENTER,
                                        ellipsize(
                                            ui.ctx(),
                                            &lbl,
                                            fm(T_SMALL),
                                            (inner_w - 24.0).max(60.0),
                                        ),
                                        fm(T_SMALL),
                                        if hovered { theme().ink } else { theme().soft },
                                    );
                                    ui.painter().text(
                                        egui::pos2(r.min.x + 10.0, r.min.y + 30.0),
                                        Align2::LEFT_CENTER,
                                        "Custom OpenCode model slug",
                                        f(T_MICRO),
                                        theme().faint,
                                    );
                                    if resp
                                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                                        .clicked()
                                    {
                                        pick_custom = Some(query_raw.clone());
                                    }
                                }
                            });
                    });
            });

        if retry_probe {
            self.start_oracle_probe(true);
        }
        if let Some(choice) = pick_model {
            self.cfg.oracle.model = match choice {
                None => String::new(),
                Some(m) => {
                    let keep_var = cur_var_owned
                        .as_deref()
                        .filter(|v| m.variants.iter().any(|x| x == v));
                    agent::format_oracle_model_variant(&m.slug, keep_var)
                }
            };
            self.oracle_model_field = self.cfg.oracle.model.clone();
            self.save_settings_live();
            self.oracle_model_picker_open = false;
            self.oracle_model_filter.clear();
        } else if let Some(slug) = pick_custom {
            self.cfg.oracle.model = slug.clone();
            self.oracle_model_field = slug;
            self.save_settings_live();
            self.oracle_model_picker_open = false;
            self.oracle_model_filter.clear();
        } else if ctx.input(|i| i.pointer.any_pressed()) {
            let ppos = ctx.input(|i| i.pointer.interact_pos().or_else(|| i.pointer.press_origin()));
            let inside_popup = ppos.map(|p| area.response.rect.contains(p)).unwrap_or(false);
            let inside_anchor = ppos
                .and_then(|p| anchor.map(|a| a.contains(p)))
                .unwrap_or(false);
            if !inside_popup && !inside_anchor {
                self.oracle_model_picker_open = false;
                self.oracle_model_filter.clear();
            }
        }
    }
}
