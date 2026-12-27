// Central chat view: header model switcher popover, scrollable composer with /slash and @file popups, queued follow-ups, live bash/subagent tail, and transcript.
use super::persistence::{ensure_project, project_name, session_title, PresetEntry};
use super::render::{render_error, render_live_markdown, render_message, render_work_group, MessageActions};
use super::theme::*;
use super::{AddProjectOrigin, FolkApp};
use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, Frame, Layout, Margin, RichText, Sense, Stroke,
    Vec2,
};
use std::path::PathBuf;

pub(crate) const SLASH_COMMANDS: [(&str, &str); 13] = [
    ("/passes", "Set background multi-pass mode (/passes single|auto|critique|parallel)"),
    ("/refine", "Switch to Auto (static checks + second look)"),
    ("/verify", "Enable Auto with optional static check (/verify [cmd])"),
    ("/compact", "Summarize older turns (/compact [focus])"),
    ("/effort", "Set reasoning effort (/effort low|high|xhigh|default)"),
    ("/oracle", "Consult bigger read-only model (/oracle <question>)"),
    ("/oracle-plan", "Plan with Oracle, then execute locally (/oracle-plan <task>)"),
    ("/branch", "Fork current thread into a new copy"),
    ("/stash", "Stash current draft or view stashed prompts"),
    ("/checkpoint", "Save git snapshot (/checkpoint [label])"),
    ("/undo", "Restore latest checkpoint (with confirmation)"),
    ("/clear", "Open a fresh draft thread in this project"),
    ("/help", "Show available slash commands"),
];

/// Returns the trailing `@prefix` token if the composer currently ends with one.
pub(crate) fn active_mention_prefix(input: &str) -> Option<&str> {
    let last_tok = input.split_whitespace().next_back()?;
    if input.ends_with(char::is_whitespace) {
        return None;
    }
    let rest = last_tok.strip_prefix('@')?;
    Some(rest)
}

/// Replace the trailing `@<prefix>` token with `@<path> `.
pub(crate) fn replace_mention_token(input: &str, rel_path: &str) -> String {
    if let Some(idx) = input.rfind('@') {
        format!("{}@{} ", &input[..idx], rel_path)
    } else {
        input.to_string()
    }
}

impl FolkApp {
    pub(crate) fn header(&mut self, ui: &mut egui::Ui, rp_shown: bool) {
        egui::Panel::top("head")
            .frame(Frame::new().fill(theme().bg).inner_margin(Margin {
                left: 24,
                right: 24,
                top: 10,
                bottom: 10,
            }))
            .show(ui, |ui| {
                let pr = egui::Rect::from_min_max(
                    egui::pos2(ui.max_rect().min.x - 24.0, ui.max_rect().min.y - 10.0),
                    egui::pos2(ui.max_rect().max.x + 24.0, ui.max_rect().max.y + 10.0),
                );
                ui.painter().line_segment(
                    [
                        egui::pos2(pr.min.x, pr.max.y - 0.5),
                        egui::pos2(pr.max.x, pr.max.y - 0.5),
                    ],
                    Stroke::new(1.0, theme().hair),
                );
                let top = ui.min_rect().min.y;
                let row_avail = ui.available_width();
                let vw = ui.ctx().viewport_rect().width();
                let wd = self.cfg.workdir.display().to_string();
                let base_raw = std::path::Path::new(&wd)
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| wd.clone());
                let base_max = (row_avail * 0.26).clamp(88.0, 220.0);
                let base = ellipsize(ui.ctx(), &base_raw, f(T_SMALL), base_max);
                let base_w = Self::text_w(ui, &base, f(T_SMALL));
                let wd_eff = self.cfg.workdir.clone();
                let (eff_val, _) = self.effective_reasoning_effort_for(&wd_eff);
                let effort_tag = if eff_val.trim().is_empty() {
                    String::new()
                } else {
                    format!(" · {}", eff_val.trim())
                };
                let h_opt = self.server_health.as_ref();
                let is_loading = h_opt.map(|h| h.loading || h.starting).unwrap_or(false);
                let is_asleep = h_opt.map(|h| h.asleep).unwrap_or(false);
                let model_pill_txt = if is_loading {
                    match h_opt.and_then(|h| h.percent) {
                        Some(pct) => format!("Loading {pct}%…"),
                        None => "Starting…".to_string(),
                    }
                } else if is_asleep {
                    format!("{} · asleep", self.server_model)
                } else {
                    format!("{}{}", self.server_model, effort_tag)
                };
                let shown_pill_est = ellipsize(ui.ctx(), &model_pill_txt, f(T_MICRO), 230.0);
                let model_w = Self::text_w(ui, &shown_pill_est, f(T_MICRO)) + 42.0;
                let ctx_label = if self.ctx_window > 0 && !rp_shown {
                    let ratio = (self.ctx_tokens as f32 / self.ctx_window as f32).clamp(0.0, 1.0);
                    let pct = (ratio * 100.0).round() as u32;
                    if row_avail >= 920.0 {
                        format!("{pct}% · {}", fmt_tokens_compact(self.ctx_tokens))
                    } else {
                        format!("{pct}%")
                    }
                } else {
                    String::new()
                };
                let ctx_w = if ctx_label.is_empty() {
                    0.0
                } else {
                    16.0 + Self::text_w(ui, &ctx_label, mono(T_MONO_CAPTION)) + 18.0
                };
                let icons_w = if self.sidebar_open { 80.0 } else { 124.0 };
                let right_reserve = 22.0 + icons_w + model_w + if ctx_w > 0.0 { 8.0 + ctx_w } else { 0.0 } + 16.0;
                let title_max = (row_avail - base_w - 34.0 - right_reserve).max(72.0);
                let raw_title = self
                    .cfg
                    .session_dir
                    .as_ref()
                    .and_then(|d| session_title(d))
                    .or_else(|| {
                        self.lines
                            .iter()
                            .find_map(|l| l.strip_prefix("You: ").map(collapse_ws))
                    })
                    .unwrap_or_else(|| "New thread".to_string());
                let title = ellipsize(ui.ctx(), &raw_title, fm(T_UI), title_max);
                ui.horizontal(|ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
                        ui.label(RichText::new(&base).font(f(T_SMALL)).color(theme().muted));
                        let (cr, _) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
                        stroke_icon(ui.painter(), cr.center(), 13.0, Ico::ChevRight, theme().faint);
                        ui.label(RichText::new(title).font(fm(T_UI)).color(theme().ink));
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
                        if !self.sidebar_open {
                            let (grect, gresp) =
                                ui.allocate_at_least(Vec2::new(36.0, 36.0), Sense::click());
                            let gresp = gresp
                                .on_hover_text("Settings (Ctrl+,)")
                                .on_hover_cursor(egui::CursorIcon::PointingHand);
                            let active = self.show_settings || gresp.hovered() || gresp.has_focus();
                            ui.painter().rect(
                                grect,
                                CornerRadius::same(theme().r_ctrl),
                                if active {
                                    theme().pill_fill(26)
                                } else {
                                    Color32::TRANSPARENT
                                },
                                if active {
                                    Stroke::new(1.0, theme().hover_strong)
                                } else {
                                    Stroke::NONE
                                },
                                egui::StrokeKind::Inside,
                            );
                            stroke_icon(
                                ui.painter(),
                                grect.center(),
                                20.0,
                                Ico::Gear,
                                if active { theme().ink } else { theme().muted },
                            );
                            if gresp.has_focus() {
                                focus_ring(ui, grect, theme().r_ctrl);
                            }
                            if gresp.clicked() {
                                if self.show_settings {
                                    self.close_settings();
                                } else {
                                    self.open_settings();
                                }
                            }
                        }
                        let (irect0, presp0) =
                            ui.allocate_at_least(Vec2::new(36.0, 36.0), Sense::click());
                        let ptip = if rp_shown {
                            "Hide workspace panel (Ctrl+Shift+B)"
                        } else if self.right_panel_open {
                            "Workspace panel needs room — click to close the sidebar (Ctrl+B)"
                        } else {
                            "Show workspace panel (Ctrl+Shift+B)"
                        };
                        let presp0 = presp0
                            .on_hover_text(ptip)
                            .on_hover_cursor(egui::CursorIcon::PointingHand);
                        let hovered = presp0.hovered() || presp0.has_focus();
                        if hovered {
                            ui.painter().rect_filled(
                                irect0,
                                CornerRadius::same(theme().r_ctrl),
                                theme().hover_side,
                            );
                        }
                        stroke_icon(
                            ui.painter(),
                            irect0.center(),
                            19.0,
                            Ico::Panel,
                            if hovered {
                                theme().ink
                            } else if rp_shown {
                                theme().soft
                            } else {
                                theme().faint
                            },
                        );
                        if presp0.has_focus() {
                            focus_ring(ui, irect0, theme().r_ctrl);
                        }
                        if presp0.clicked() {
                            self.toggle_workspace_panel(vw);
                        }
                        let (crect0, cresp0) =
                            ui.allocate_at_least(Vec2::new(36.0, 36.0), Sense::click());
                        let cresp0 = cresp0
                            .on_hover_text("Toggle sidebar (Ctrl+B)")
                            .on_hover_cursor(egui::CursorIcon::PointingHand);
                        let hovered = cresp0.hovered() || cresp0.has_focus();
                        if hovered {
                            ui.painter().rect_filled(
                                crect0,
                                CornerRadius::same(theme().r_ctrl),
                                theme().hover_side,
                            );
                        }
                        stroke_icon(
                            ui.painter(),
                            crect0.center(),
                            19.0,
                            Ico::Sidebar,
                            if hovered {
                                theme().ink
                            } else if self.sidebar_open {
                                theme().soft
                            } else {
                                theme().faint
                            },
                        );
                        if cresp0.has_focus() {
                            focus_ring(ui, crect0, theme().r_ctrl);
                        }
                        if cresp0.clicked() {
                            self.sidebar_open = !self.sidebar_open;
                            self.side_dirty = true;
                        }
                        if !self.server_model.is_empty() {
                            ui.add_space(6.0);
                            if !ctx_label.is_empty() {
                                let ratio = (self.ctx_tokens as f32 / self.ctx_window as f32)
                                    .clamp(0.0, 1.0);
                                let pct = (ratio * 100.0).round() as u32;
                                let ring_col = if ratio >= 0.9 {
                                    theme().red
                                } else if ratio >= 0.75 {
                                    theme().warn
                                } else {
                                    theme().link
                                };
                                let fg = if ratio >= 0.75 {
                                    ring_col
                                } else {
                                    theme().muted
                                };
                                let tw = Self::text_w(ui, &ctx_label, mono(T_MONO_CAPTION));
                                let (cr, cresp) = ui.allocate_exact_size(
                                    Vec2::new(16.0 + tw + 18.0, 30.0),
                                    Sense::click(),
                                );
                                let cresp =
                                    cresp.on_hover_cursor(egui::CursorIcon::PointingHand);
                                let active = cresp.hovered() || cresp.has_focus();
                                if active {
                                    ui.painter().rect(
                                        cr,
                                        CornerRadius::same(theme().r_ctrl),
                                        theme().hover_side,
                                        Stroke::new(1.0, theme().hair),
                                        egui::StrokeKind::Inside,
                                    );
                                }
                                if cresp.has_focus() {
                                    focus_ring(ui, cr, theme().r_ctrl);
                                }
                                paint_context_ring(
                                    ui.painter(),
                                    egui::pos2(cr.min.x + 13.0, cr.center().y),
                                    5.5,
                                    ratio,
                                    1.8,
                                    theme().track,
                                    ring_col,
                                );
                                ui.painter().text(
                                    egui::pos2(cr.min.x + 25.0, cr.center().y),
                                    Align2::LEFT_CENTER,
                                    &ctx_label,
                                    mono(T_MONO_CAPTION),
                                    if active { theme().ink } else { fg },
                                );
                                let tip = format!(
                                    "Context: {}{} / {} tokens ({pct}%)\nClick to open context breakdown",
                                    if self.ctx_measured { "" } else { "~" },
                                    fmt_k(self.ctx_tokens),
                                    fmt_k(self.ctx_window),
                                );
                                if cresp.on_hover_text(tip).clicked() {
                                    self.show_workspace_panel(vw);
                                    self.ctx_expanded = true;
                                }
                            }
                            // Clickable model/effort/preset switcher pill
                            let shown_pill =
                                ellipsize(ui.ctx(), &model_pill_txt, f(T_MICRO), 230.0);
                            let tw = Self::text_w(ui, &shown_pill, f(T_MICRO));
                            let (pr, presp) = ui.allocate_exact_size(
                                Vec2::new(tw + 42.0, 30.0),
                                Sense::click(),
                            );
                            let active = self.model_menu_open || presp.hovered() || presp.has_focus();
                            ui.painter().rect(
                                pr,
                                CornerRadius::same(theme().r_ctrl),
                                if active { theme().hover_side } else { Color32::TRANSPARENT },
                                if active {
                                    Stroke::new(1.0, theme().hair)
                                } else {
                                    Stroke::NONE
                                },
                                egui::StrokeKind::Inside,
                            );
                            let dot_col = if is_loading || is_asleep {
                                theme().warn
                            } else if !self.probed_once {
                                theme().faint
                            } else if self.server_ok {
                                theme().ok
                            } else {
                                theme().red
                            };
                            ui.painter()
                                .circle_filled(egui::pos2(pr.min.x + 11.0, pr.center().y), 3.5, dot_col);
                            ui.painter().text(
                                egui::pos2(pr.min.x + 21.0, pr.center().y),
                                Align2::LEFT_CENTER,
                                shown_pill,
                                f(T_MICRO),
                                if active { theme().ink } else { theme().muted },
                            );
                            stroke_icon(
                                ui.painter(),
                                egui::pos2(pr.max.x - 11.0, pr.center().y),
                                12.0,
                                Ico::ChevDown,
                                theme().faint,
                            );
                            if presp.has_focus() {
                                focus_ring(ui, pr, theme().r_ctrl);
                            }
                            let effort_disp = if eff_val.trim().is_empty() {
                                "server default".to_string()
                            } else {
                                eff_val.clone()
                            };
                            self.model_menu_anchor = Some(pr);
                            if presp
                                .on_hover_text(format!(
                                    "Switch model / effort / preset · {} · {} · reasoning: {}",
                                    self.cfg.base_url,
                                    if is_loading {
                                        "loading model"
                                    } else if is_asleep {
                                        "asleep (VRAM freed)"
                                    } else if self.probe_pending {
                                        "probing…"
                                    } else if self.server_ok {
                                        "reachable"
                                    } else {
                                        "unreachable"
                                    },
                                    effort_disp
                                ))
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .clicked()
                            {
                                let next_open = !self.model_menu_open;
                                self.close_all_popups();
                                self.model_menu_open = next_open;
                                self.model_menu_anchor = Some(pr);
                            }
                        }
                    });
                });
                let used = ui.cursor().min.y - top;
                if used < 36.0 {
                    ui.add_space(36.0 - used);
                }
            });
    }

    pub(crate) fn loop_menu_popup(&mut self, ctx: &egui::Context) {
        if !self.loop_menu_open {
            return;
        }
        let screen = ctx.viewport_rect();
        let w = 316.0f32.min(screen.width() - 32.0);
        let wd = self.cfg.workdir.clone();
        let (cur_mode, _) = self.effective_loop_mode_for(&wd);
        let (verify_lbl, verify_src) = self.effective_verify_for(&wd);
        let detected = (cur_mode != folk::agent::LoopMode::Off)
            .then(|| {
                if verify_src == "off" {
                    Some("checks off".to_string())
                } else {
                    verify_lbl
                }
            })
            .flatten();
        let est_h = 156.0;
        let (pos, pivot) = if let Some(a) = self.loop_menu_anchor {
            let x = a.min.x.clamp(screen.min.x + 16.0, (screen.max.x - w - 16.0).max(16.0));
            let top_y = self.loop_menu_card_top.unwrap_or(a.min.y).min(a.min.y);
            if top_y - est_h >= screen.min.y + 16.0 {
                (egui::pos2(x, top_y - 8.0), Align2::LEFT_BOTTOM)
            } else {
                (egui::pos2(x, (a.max.y + 8.0).min(screen.max.y - 16.0)), Align2::LEFT_TOP)
            }
        } else {
            (
                egui::pos2(
                    (screen.center().x - w * 0.5).max(16.0),
                    (screen.max.y - 120.0).max(80.0),
                ),
                Align2::LEFT_BOTTOM,
            )
        };
        let all_modes = folk::agent::LoopMode::all();
        let mut pick_mode: Option<folk::agent::LoopMode> = None;
        let (left_key, right_key) = ctx.input_mut(|i| {
            (
                i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowLeft),
                i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowRight),
            )
        });
        if left_key || right_key {
            let idx = all_modes.iter().position(|&m| m == cur_mode).unwrap_or(0) as isize;
            let delta = if right_key { 1 } else { -1 };
            let next_idx = (idx + delta).rem_euclid(all_modes.len() as isize) as usize;
            pick_mode = Some(all_modes[next_idx]);
        }
        let area = egui::Area::new(egui::Id::unique("loop-switcher"))
            .order(egui::Order::Foreground)
            .pivot(pivot)
            .fixed_pos(pos)
            .show(ctx, |ui| {
                let mut preview_mode: Option<folk::agent::LoopMode> = None;
                let card = Frame::new()
                    .fill(theme().raised)
                    .stroke(Stroke::new(1.0, theme().input_border))
                    .corner_radius(CornerRadius::same(theme().r_card))
                    .inner_margin(Margin::same(10))
                    .shadow(egui::epaint::Shadow {
                        offset: [0, 16],
                        blur: 36,
                        spread: 0,
                        color: theme().shadow,
                    })
                    .show(ui, |ui| {
                        let inner_w = w - 20.0;
                        ui.set_width(inner_w);
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("Multi-pass")
                                    .font(fm(T_CAPTION))
                                    .color(theme().muted),
                            );
                            if let Some(ref lbl) = detected {
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.label(
                                        RichText::new(lbl)
                                            .font(mono(T_MONO_CAPTION))
                                            .color(theme().faint),
                                    );
                                });
                            }
                        });
                        ui.label(
                            RichText::new("Extra background passes from different angles")
                                .font(f(T_CAPTION))
                                .color(theme().faint),
                        );
                        ui.add_space(6.0);
                        // Recessed horizontal T3 segmented track (Off | Auto | Deep | Race)
                        let (track_r, _) = ui.allocate_exact_size(
                            Vec2::new(inner_w, 30.0),
                            Sense::hover(),
                        );
                        ui.painter().rect(
                            track_r,
                            CornerRadius::same(theme().r_ctrl),
                            theme().bg,
                            Stroke::new(1.0, theme().hair),
                            egui::StrokeKind::Inside,
                        );
                        let pad = 2.0;
                        let n = all_modes.len() as f32;
                        let seg_w = (track_r.width() - pad * 2.0) / n;
                        for (i, &mode) in all_modes.iter().enumerate() {
                            let seg_r = egui::Rect::from_min_size(
                                egui::pos2(track_r.min.x + pad + (i as f32) * seg_w, track_r.min.y + pad),
                                Vec2::new(seg_w, track_r.height() - pad * 2.0),
                            );
                            let is_sel = mode == cur_mode;
                            let resp = ui
                                .interact(
                                    seg_r,
                                    ui.make_persistent_id(("loop-seg", i)),
                                    Sense::click(),
                                )
                                .on_hover_cursor(egui::CursorIcon::PointingHand);
                            let active = resp.hovered() || resp.has_focus();
                            if active {
                                preview_mode = Some(mode);
                            }
                            if is_sel {
                                ui.painter().rect_filled(
                                    seg_r,
                                    CornerRadius::same(theme().r_chip),
                                    theme().sel_side,
                                );
                                paint_top_sheen(ui.painter(), seg_r, theme().r_chip);
                            } else if active {
                                ui.painter().rect_filled(
                                    seg_r,
                                    CornerRadius::same(theme().r_chip),
                                    theme().hover_side,
                                );
                            }
                            if resp.has_focus() {
                                focus_ring(ui, seg_r, theme().r_chip);
                            }
                            ui.painter().text(
                                seg_r.center(),
                                Align2::CENTER_CENTER,
                                mode.label(),
                                if is_sel { fm(T_CAPTION) } else { f(T_CAPTION) },
                                if is_sel || active { theme().ink } else { theme().muted },
                            );
                            if resp.clicked() {
                                pick_mode = Some(mode);
                            }
                        }
                        ui.add_space(8.0);
                        let shown = preview_mode.unwrap_or(cur_mode);
                        ui.label(
                            RichText::new(shown.label())
                                .font(fm(T_SMALL))
                                .color(if shown == cur_mode { theme().ink } else { theme().soft }),
                        );
                        ui.add_space(2.0);
                        ui.allocate_ui_with_layout(
                            Vec2::new(inner_w, 42.0),
                            Layout::top_down(Align::LEFT),
                            |ui| {
                                ui.set_min_height(42.0);
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(shown.description())
                                            .font(f(T_CAPTION))
                                            .color(theme().muted),
                                    )
                                    .wrap(),
                                );
                            },
                        );
                    });
                paint_top_sheen(ui.painter(), card.response.rect, theme().r_card);
            });
        if let Some(m) = pick_mode {
            self.set_active_loop_mode(m);
            if !(left_key || right_key) {
                self.loop_menu_open = false;
            }
        }
        let clicked_out = ctx.input(|i| {
            i.pointer.any_pressed()
                && i.pointer
                    .interact_pos()
                    .map(|p| {
                        !area.response.rect.contains(p)
                            && !self
                                .loop_menu_anchor
                                .map(|a| a.contains(p))
                                .unwrap_or(false)
                    })
                    .unwrap_or(false)
        });
        if clicked_out {
            self.loop_menu_open = false;
        }
    }

    pub(crate) fn model_menu_popup(&mut self, ctx: &egui::Context) {
        if !self.model_menu_open {
            return;
        }
        let screen = ctx.viewport_rect();
        let w = 360.0f32.min(screen.width() - 32.0);
        let pos = if let Some(a) = self.model_menu_anchor {
            let x = (a.max.x - w).clamp(screen.min.x + 16.0, (screen.max.x - w - 16.0).max(16.0));
            egui::pos2(x, a.max.y + 8.0)
        } else {
            egui::pos2(screen.max.x - w - 24.0, 56.0)
        };
        let mut pick_model: Option<String> = None;
        let mut pick_effort: Option<String> = None;
        let mut pick_preset: Option<PresetEntry> = None;
        let mut basalt_act: Option<&'static str> = None;
        let mut open_settings = false;
        let is_local = folk::agent::is_local_url(&self.cfg.base_url);
        let h_opt = self.server_health.clone();
        let b_loading = h_opt.as_ref().map(|h| h.loading || h.starting).unwrap_or(false);
        let b_asleep = h_opt.as_ref().map(|h| h.asleep).unwrap_or(false);
        let b_is_basalt = h_opt.as_ref().map(|h| h.is_basalt).unwrap_or(false);
        let b_pending = self.basalt_action_pending;
        let b_has_bin = self.basalt_bin_present;
        let b_server_ok = self.server_ok;
        let probed = self.probed_models.clone();
        let presets = self.presets.clone();
        let cur_model = self.cfg.model.clone();
        let cur_base = self.cfg.base_url.clone();
        let wd_mm = self.cfg.workdir.clone();
        let (cur_effort, _) = self.effective_reasoning_effort_for(&wd_mm);
        let effort_items: Vec<(&str, &str)> = if self.probed_efforts.is_empty() {
            vec![
                ("Default", ""),
                ("Low", "low"),
                ("High", "high"),
                ("Max", "xhigh"),
            ]
        } else {
            let mut v = vec![("Default", "")];
            for (lbl, key) in [
                ("Low", "low"),
                ("High", "high"),
                ("Max", "xhigh"),
            ] {
                if self.probed_efforts.iter().any(|x| x.eq_ignore_ascii_case(key)) {
                    v.push((lbl, key));
                }
            }
            v
        };
        let popup_div = |ui: &mut egui::Ui| {
            ui.add_space(6.0);
            let (div, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
            ui.painter().rect_filled(div, CornerRadius::ZERO, theme().hair);
            ui.add_space(6.0);
        };

        let area = egui::Area::new(egui::Id::unique("model-switcher"))
            .order(egui::Order::Foreground)
            .fixed_pos(pos)
            .show(ctx, |ui| {
                let card = Frame::new()
                    .fill(theme().raised)
                    .stroke(Stroke::new(1.0, theme().input_border))
                    .corner_radius(CornerRadius::same(theme().r_card))
                    .inner_margin(Margin::same(8))
                    .shadow(egui::epaint::Shadow {
                        offset: [0, 16],
                        blur: 36,
                        spread: 0,
                        color: theme().shadow,
                    })
                    .show(ui, |ui| {
                        let inner_w = w - 16.0;
                        ui.set_width(inner_w);
                        ui.horizontal(|ui| {
                            ui.add_space(8.0);
                            ui.label(
                                RichText::new("Reasoning effort")
                                    .font(fm(T_CAPTION))
                                    .color(theme().muted),
                            );
                        });
                        ui.add_space(6.0);
                        // Recessed horizontal T3 segmented track for reasoning effort
                        let (track_r, _) = ui.allocate_exact_size(
                            Vec2::new(inner_w, 30.0),
                            Sense::hover(),
                        );
                        ui.painter().rect(
                            track_r,
                            CornerRadius::same(theme().r_ctrl),
                            theme().bg,
                            Stroke::new(1.0, theme().hair),
                            egui::StrokeKind::Inside,
                        );
                        let pad = 2.0;
                        let n = effort_items.len().max(1) as f32;
                        let seg_w = (track_r.width() - pad * 2.0) / n;
                        for (i, (lbl, val)) in effort_items.iter().enumerate() {
                            let seg_r = egui::Rect::from_min_size(
                                egui::pos2(track_r.min.x + pad + (i as f32) * seg_w, track_r.min.y + pad),
                                Vec2::new(seg_w, track_r.height() - pad * 2.0),
                            );
                            let is_sel = cur_effort == *val;
                            let resp = ui
                                .interact(
                                    seg_r,
                                    ui.make_persistent_id(("mm-eff-seg", i)),
                                    Sense::click(),
                                )
                                .on_hover_cursor(egui::CursorIcon::PointingHand);
                            let active = resp.hovered() || resp.has_focus();
                            if is_sel {
                                ui.painter().rect_filled(
                                    seg_r,
                                    CornerRadius::same(theme().r_chip),
                                    theme().sel_side,
                                );
                                paint_top_sheen(ui.painter(), seg_r, theme().r_chip);
                            } else if active {
                                ui.painter().rect_filled(
                                    seg_r,
                                    CornerRadius::same(theme().r_chip),
                                    theme().hover_side,
                                );
                            }
                            if resp.has_focus() {
                                focus_ring(ui, seg_r, theme().r_chip);
                            }
                            ui.painter().text(
                                seg_r.center(),
                                Align2::CENTER_CENTER,
                                *lbl,
                                if is_sel { fm(T_CAPTION) } else { f(T_CAPTION) },
                                if is_sel || active { theme().ink } else { theme().muted },
                            );
                            if resp.clicked() {
                                pick_effort = Some((*val).to_string());
                            }
                        }
                        if !probed.is_empty() {
                            popup_div(ui);
                            ui.horizontal(|ui| {
                                ui.add_space(8.0);
                                ui.label(
                                    RichText::new("Models on server")
                                        .font(fm(T_CAPTION))
                                        .color(theme().muted),
                                );
                            });
                            ui.add_space(4.0);
                            egui::ScrollArea::vertical()
                                .id_salt("mm-models-scroll")
                                .auto_shrink([false, true])
                                .max_height(192.0)
                                .show(ui, |ui| {
                                    for m in &probed {
                                        let is_cur = m.id == cur_model;
                                        let (r, resp) = ui.allocate_exact_size(
                                            Vec2::new(ui.available_width(), 32.0),
                                            Sense::click(),
                                        );
                                        if is_cur || resp.hovered() || resp.has_focus() {
                                            ui.painter().rect(
                                                r,
                                                CornerRadius::same(theme().r_ctrl),
                                                if is_cur { theme().sel_side } else { theme().hover_side },
                                                Stroke::NONE,
                                                egui::StrokeKind::Inside,
                                            );
                                        }
                                        if resp.has_focus() {
                                            focus_ring(ui, r, theme().r_ctrl);
                                        }
                                        ui.painter().text(
                                            egui::pos2(r.min.x + 8.0, r.center().y),
                                            Align2::LEFT_CENTER,
                                            ellipsize(ui.ctx(), &m.id, f(T_SMALL), r.width() - 34.0),
                                            f(T_SMALL),
                                            if is_cur { theme().ink } else { theme().soft },
                                        );
                                        if is_cur {
                                            stroke_icon(
                                                ui.painter(),
                                                egui::pos2(r.max.x - 16.0, r.center().y),
                                                15.0,
                                                Ico::Check,
                                                theme().link_prose,
                                            );
                                        }
                                        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                            pick_model = Some(m.id.clone());
                                        }
                                    }
                                });
                        }
                        if !presets.is_empty() {
                            popup_div(ui);
                            ui.horizontal(|ui| {
                                ui.add_space(8.0);
                                ui.label(
                                    RichText::new("Presets")
                                        .font(fm(T_CAPTION))
                                        .color(theme().muted),
                                );
                            });
                            ui.add_space(4.0);
                            egui::ScrollArea::vertical()
                                .id_salt("mm-presets-scroll")
                                .auto_shrink([false, true])
                                .max_height(160.0)
                                .show(ui, |ui| {
                                    for p in &presets {
                                        let is_cur = p.base_url == cur_base && p.model == cur_model;
                                        let (r, resp) = ui.allocate_exact_size(
                                            Vec2::new(ui.available_width(), 32.0),
                                            Sense::click(),
                                        );
                                        if is_cur || resp.hovered() || resp.has_focus() {
                                            ui.painter().rect(
                                                r,
                                                CornerRadius::same(theme().r_ctrl),
                                                if is_cur { theme().sel_side } else { theme().hover_side },
                                                Stroke::NONE,
                                                egui::StrokeKind::Inside,
                                            );
                                        }
                                        if resp.has_focus() {
                                            focus_ring(ui, r, theme().r_ctrl);
                                        }
                                        ui.painter().text(
                                            egui::pos2(r.min.x + 8.0, r.center().y),
                                            Align2::LEFT_CENTER,
                                            ellipsize(ui.ctx(), &p.label, f(T_SMALL), r.width() - 34.0),
                                            f(T_SMALL),
                                            if is_cur { theme().ink } else { theme().soft },
                                        );
                                        if is_cur {
                                            stroke_icon(
                                                ui.painter(),
                                                egui::pos2(r.max.x - 16.0, r.center().y),
                                                15.0,
                                                Ico::Check,
                                                theme().link_prose,
                                            );
                                        }
                                        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                            pick_preset = Some(p.clone());
                                        }
                                    }
                                });
                        }
                        if is_local && (b_has_bin || b_is_basalt) {
                            popup_div(ui);
                            ui.horizontal(|ui| {
                                ui.add_space(8.0);
                                let status_lbl = if b_loading {
                                    match h_opt.as_ref().and_then(|h| h.percent) {
                                        Some(p) => format!("Basalt · Loading {p}%…"),
                                        None => "Basalt · Starting…".to_string(),
                                    }
                                } else if b_asleep {
                                    "Basalt · Asleep".to_string()
                                } else if b_server_ok {
                                    "Basalt · Running".to_string()
                                } else {
                                    "Basalt · Stopped".to_string()
                                };
                                ui.label(
                                    RichText::new(status_lbl)
                                        .font(fm(T_CAPTION))
                                        .color(theme().muted),
                                );
                            });
                            ui.add_space(6.0);
                            ui.horizontal(|ui| {
                                ui.add_space(8.0);
                                ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
                                ui.add_enabled_ui(!b_pending, |ui| {
                                    if !b_server_ok && !b_loading && b_has_bin {
                                        if Self::s_button(ui, "mm-b-start", "Start Basalt", None, true) {
                                            basalt_act = Some("start");
                                        }
                                    } else if b_asleep {
                                        if Self::s_button(ui, "mm-b-wake", "Wake", None, true) {
                                            basalt_act = Some("wake");
                                        }
                                        if Self::s_button(ui, "mm-b-stop", "Stop", None, false) {
                                            basalt_act = Some("stop");
                                        }
                                    } else if b_server_ok && b_is_basalt {
                                        if Self::s_button(ui, "mm-b-sleep", "Sleep", None, false) {
                                            basalt_act = Some("sleep");
                                        }
                                        if Self::s_button(ui, "mm-b-stop", "Stop", None, false) {
                                            basalt_act = Some("stop");
                                        }
                                    } else if b_loading {
                                        if Self::s_button(ui, "mm-b-stop", "Stop", None, false) {
                                            basalt_act = Some("stop");
                                        }
                                    }
                                });
                            });
                        }
                        popup_div(ui);
                        let (r, resp) = ui.allocate_exact_size(
                            Vec2::new(ui.available_width(), 32.0),
                            Sense::click(),
                        );
                        if resp.hovered() || resp.has_focus() {
                            ui.painter().rect(
                                r,
                                CornerRadius::same(theme().r_ctrl),
                                theme().hover_side,
                                Stroke::NONE,
                                egui::StrokeKind::Inside,
                            );
                        }
                        if resp.has_focus() {
                            focus_ring(ui, r, theme().r_ctrl);
                        }
                        stroke_icon(
                            ui.painter(),
                            egui::pos2(r.min.x + 15.0, r.center().y),
                            15.0,
                            Ico::Gear,
                            theme().muted,
                        );
                        ui.painter().text(
                            egui::pos2(r.min.x + 30.0, r.center().y),
                            Align2::LEFT_CENTER,
                            "Model settings…",
                            f(T_SMALL),
                            if resp.hovered() || resp.has_focus() { theme().ink } else { theme().soft },
                        );
                        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                            open_settings = true;
                        }
                    });
                paint_top_sheen(ui.painter(), card.response.rect, theme().r_card);
            });
        if let Some(e) = pick_effort {
            self.set_active_reasoning_effort(e);
            self.model_menu_open = false;
        } else if let Some(m) = pick_model {
            self.cfg.model = m.clone();
            self.model_field = m.clone();
            self.server_model = m;
            self.save_settings_live();
            self.model_menu_open = false;
        } else if let Some(p) = pick_preset {
            self.apply_preset_entry(&p);
            self.model_menu_open = false;
        } else if let Some(act) = basalt_act {
            self.trigger_basalt_action(act);
            self.model_menu_open = false;
        } else if open_settings {
            self.model_menu_open = false;
            self.open_settings();
            self.settings_tab = 0;
        }
        let card_rect = area.response.rect;
        if ctx.input(|i| i.pointer.any_pressed()) {
            if let Some(p) = ctx.input(|i| i.pointer.interact_pos()) {
                let on_anchor = self
                    .model_menu_anchor
                    .map(|a| a.contains(p))
                    .unwrap_or(false);
                if !card_rect.contains(p) && !on_anchor {
                    self.model_menu_open = false;
                }
            }
        }
    }

    pub(crate) fn dock(&mut self, ui: &mut egui::Ui) {
        if self.lines.is_empty() && !self.active_is_running() {
            return;
        }
        let lane_w = self.chat_max_w;
        egui::Panel::bottom("dock")
            .show_separator_line(false)
            .frame(Frame::new().fill(theme().bg).inner_margin(Margin {
                left: 32,
                right: 32,
                top: 0,
                bottom: if self.density_compact { 12 } else { 18 },
            }))
            .show(ui, |ui| {
                let avail = ui.available_width();
                let col = avail.min(lane_w);
                let off = ((avail - col) / 2.0).max(0.0);
                ui.horizontal(|ui| {
                    ui.add_space(off);
                    ui.vertical(|ui| {
                        ui.set_width(col);
                        self.interactive_banners(ui, col);
                        self.stash_strip(ui);
                        self.queued_chips(ui);
                        self.composer_card(ui);
                    });
                });
            });
    }

    fn stash_strip(&mut self, ui: &mut egui::Ui) {
        if self.stashed_prompts.is_empty() && !self.stash_popup_open {
            return;
        }
        let n = self.stashed_prompts.len();
        let mut restore_idx: Option<usize> = None;
        let mut delete_idx: Option<usize> = None;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
            let label = if n == 1 {
                "1 stashed".to_string()
            } else {
                format!("{n} stashed")
            };
            let tw = Self::text_w(ui, &label, f(T_MICRO));
            let (br, bresp) = ui.allocate_exact_size(Vec2::new(tw + 30.0, 26.0), Sense::click());
            if self.stash_popup_open || bresp.hovered() || bresp.has_focus() {
                ui.painter().rect(
                    br,
                    CornerRadius::same(theme().r_ctrl),
                    if self.stash_popup_open { theme().sel_side } else { theme().hover_side },
                    Stroke::new(1.0, theme().hair),
                    egui::StrokeKind::Inside,
                );
            }
            if bresp.has_focus() {
                focus_ring(ui, br, theme().r_ctrl);
            }
            stroke_icon(
                ui.painter(),
                egui::pos2(br.min.x + 11.0, br.center().y),
                13.0,
                Ico::Bookmark,
                if self.stash_popup_open { theme().ink } else { theme().muted },
            );
            ui.painter().text(
                egui::pos2(br.min.x + 22.0, br.center().y),
                Align2::LEFT_CENTER,
                &label,
                f(T_MICRO),
                if self.stash_popup_open || bresp.hovered() || bresp.has_focus() { theme().ink } else { theme().muted },
            );
            if bresp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                let next_open = !self.stash_popup_open;
                self.close_all_popups();
                self.stash_popup_open = next_open;
            }
        });
        if self.stash_popup_open {
            ui.add_space(6.0);
            let card = Frame::new()
                .fill(theme().raised)
                .stroke(Stroke::new(1.0, theme().input_border))
                .corner_radius(CornerRadius::same(theme().r_card))
                .inner_margin(Margin::same(8))
                .shadow(egui::epaint::Shadow {
                    offset: [0, 12],
                    blur: 28,
                    spread: 0,
                    color: theme().shadow,
                })
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    if self.stashed_prompts.is_empty() {
                        ui.label(RichText::new("No stashed drafts.").font(f(T_MICRO)).color(theme().muted));
                    } else {
                        egui::ScrollArea::vertical()
                            .id_salt("stash-scroll")
                            .auto_shrink([false, true])
                            .max_height(224.0)
                            .show(ui, |ui| {
                                for (idx, txt) in self.stashed_prompts.iter().enumerate() {
                                    let (r, _) = ui.allocate_exact_size(
                                        Vec2::new(ui.available_width(), 32.0),
                                        Sense::hover(),
                                    );
                                    let pick_zone = egui::Rect::from_min_max(
                                        r.min,
                                        egui::pos2(r.max.x - 28.0, r.max.y),
                                    );
                                    let presp = ui
                                        .interact(
                                            pick_zone,
                                            ui.make_persistent_id(("stash-pick", idx)),
                                            Sense::click(),
                                        )
                                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                                    if presp.hovered() || presp.has_focus() {
                                        ui.painter().rect(
                                            r,
                                            CornerRadius::same(theme().r_ctrl),
                                            theme().hover_side,
                                            Stroke::NONE,
                                            egui::StrokeKind::Inside,
                                        );
                                    }
                                    if presp.has_focus() {
                                        focus_ring(ui, r, theme().r_ctrl);
                                    }
                                    ui.painter().text(
                                        egui::pos2(r.min.x + 8.0, r.center().y),
                                        Align2::LEFT_CENTER,
                                        ellipsize(ui.ctx(), &collapse_ws(txt), f(T_SMALL), (r.width() - 44.0).max(40.0)),
                                        f(T_SMALL),
                                        if presp.hovered() || presp.has_focus() { theme().ink } else { theme().soft },
                                    );
                                    if presp.clicked() {
                                        restore_idx = Some(idx);
                                    }
                                    let del_zone = egui::Rect::from_center_size(
                                        egui::pos2(r.max.x - 14.0, r.center().y),
                                        Vec2::splat(24.0),
                                    );
                                    let dresp = ui
                                        .interact(
                                            del_zone,
                                            ui.make_persistent_id(("stash-del", idx)),
                                            Sense::click(),
                                        )
                                        .on_hover_text("Delete stashed draft")
                                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                                    if dresp.hovered() || dresp.has_focus() {
                                        ui.painter().rect(
                                            del_zone,
                                            CornerRadius::same(theme().r_chip),
                                            theme().hover_strong,
                                            Stroke::NONE,
                                            egui::StrokeKind::Inside,
                                        );
                                    }
                                    if dresp.has_focus() {
                                        focus_ring(ui, del_zone, theme().r_chip);
                                    }
                                    stroke_icon(
                                        ui.painter(),
                                        del_zone.center(),
                                        12.0,
                                        Ico::X,
                                        if dresp.hovered() || dresp.has_focus() { theme().red } else { theme().muted },
                                    );
                                    if dresp.clicked() {
                                        delete_idx = Some(idx);
                                    }
                                }
                            });
                    }
                });
            paint_top_sheen(ui.painter(), card.response.rect, theme().r_card);
        }
        ui.add_space(6.0);
        if let Some(i) = restore_idx {
            if i < self.stashed_prompts.len() {
                let text = self.stashed_prompts.remove(i);
                self.input = text;
                self.sync_active_draft_text();
                self.stash_popup_open = false;
                self.want_focus = true;
                self.save_settings_live();
            }
        } else if let Some(i) = delete_idx {
            if i < self.stashed_prompts.len() {
                self.stashed_prompts.remove(i);
                if self.stashed_prompts.is_empty() {
                    self.stash_popup_open = false;
                }
                self.save_settings_live();
            }
        }
    }

    fn interactive_banners(&mut self, ui: &mut egui::Ui, col_w: f32) {
        // 1. Oracle approval card (real run hook or visual audit demo state)
        let active_sd = self.cfg.session_dir.clone();
        let oracle_req = active_sd
            .as_ref()
            .and_then(|sd| {
                self.runs
                    .get(sd)
                    .and_then(|r| r.pending_oracle.as_ref().map(|(req, _)| req.clone()))
            })
            .or_else(|| self.demo_oracle_confirm.clone());
        if let Some(req) = oracle_req {
            let mut approve = false;
            let mut deny = false;
            let out = Frame::new()
                .fill(theme().raised)
                .stroke(Stroke::new(1.0, theme().input_border))
                .corner_radius(CornerRadius::same(theme().r_card))
                .inner_margin(Margin::same(14))
                .show(ui, |ui| {
                    ui.set_width((col_w - 30.0).max(160.0));
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
                        let (ir, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                        stroke_icon(ui.painter(), ir.center(), 15.0, Ico::Shield, theme().warn);
                        ui.label(
                            RichText::new("Oracle approval")
                                .font(fm(T_SMALL))
                                .color(theme().ink),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(
                                RichText::new(format!("{} · {}", req.kind, req.model_label))
                                    .font(f(T_MICRO))
                                    .color(theme().muted),
                            );
                        });
                    });
                    ui.add_space(10.0);
                    Frame::new()
                        .fill(theme().bg)
                        .stroke(Stroke::new(1.0, theme().hair))
                        .corner_radius(CornerRadius::same(theme().r_ctrl))
                        .inner_margin(Margin::symmetric(12, 9))
                        .show(ui, |ui| {
                            ui.set_width((col_w - 56.0).max(140.0));
                            ui.add(
                                egui::Label::new(
                                    RichText::new(truncate(&req.question, 360))
                                        .font(f(T_SMALL))
                                        .color(theme().soft),
                                )
                                .wrap(),
                            );
                        });
                    if !req.files.is_empty() || req.include_diff {
                        ui.add_space(7.0);
                        let mut ctx_parts: Vec<&str> = Vec::new();
                        if req.include_diff {
                            ctx_parts.push("git diff");
                        }
                        for file in &req.files {
                            ctx_parts.push(file.as_str());
                        }
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
                            let (fr, _) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
                            stroke_icon(ui.painter(), fr.center(), 13.0, Ico::FileText, theme().faint);
                            ui.add(
                                egui::Label::new(
                                    RichText::new(ctx_parts.join("  ·  "))
                                        .font(mono(T_MONO_CAPTION))
                                        .color(theme().muted),
                                )
                                .wrap(),
                            );
                        });
                    }
                    ui.add_space(10.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
                        if Self::s_button(ui, "oracle-approve", "Approve", None, true) {
                            approve = true;
                        }
                        if Self::s_button(ui, "oracle-deny", "Decline", None, false) {
                            deny = true;
                        }
                    });
                });
            paint_top_sheen(ui.painter(), out.response.rect, theme().r_card);
            ui.add_space(8.0);
            if approve || deny {
                if let Some(sd) = active_sd.as_ref() {
                    if let Some(run) = self.runs.get_mut(sd) {
                        if let Some((_, tx)) = run.pending_oracle.take() {
                            let _ = tx.send(approve);
                        }
                    }
                }
                self.demo_oracle_confirm = None;
            }
        }

        // 1b. Destructive bash approval card (real run hook or visual audit demo state)
        let bash_req = active_sd
            .as_ref()
            .and_then(|sd| {
                self.runs
                    .get(sd)
                    .and_then(|r| r.pending_bash.as_ref().map(|(req, _)| req.clone()))
            })
            .or_else(|| self.demo_bash_confirm.clone());
        if let Some(req) = bash_req {
            let mut approve = false;
            let mut deny = false;
            let out = Frame::new()
                .fill(theme().raised)
                .stroke(Stroke::new(1.0, theme().input_border))
                .corner_radius(CornerRadius::same(theme().r_card))
                .inner_margin(Margin::same(14))
                .show(ui, |ui| {
                    ui.set_width((col_w - 30.0).max(160.0));
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
                        let (ir, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                        stroke_icon(ui.painter(), ir.center(), 15.0, Ico::Shield, theme().red);
                        ui.label(
                            RichText::new("Confirm command")
                                .font(fm(T_SMALL))
                                .color(theme().ink),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(
                                RichText::new(&req.reason)
                                    .font(f(T_MICRO))
                                    .color(theme().muted),
                            );
                        });
                    });
                    ui.add_space(10.0);
                    Frame::new()
                        .fill(theme().bg)
                        .stroke(Stroke::new(1.0, theme().hair))
                        .corner_radius(CornerRadius::same(theme().r_ctrl))
                        .inner_margin(Margin::symmetric(12, 9))
                        .show(ui, |ui| {
                            ui.set_width((col_w - 56.0).max(140.0));
                            ui.add(
                                egui::Label::new(
                                    RichText::new(truncate(&req.command, 400))
                                        .font(mono(T_MONO_MICRO))
                                        .color(theme().soft),
                                )
                                .wrap(),
                            );
                        });
                    ui.add_space(10.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
                        let run_w = Self::text_w(ui, "Run command", fm(T_SMALL)) + 26.0;
                        let (rrect, rresp) =
                            ui.allocate_exact_size(Vec2::new(run_w, 32.0), Sense::click());
                        let rresp = rresp.on_hover_cursor(egui::CursorIcon::PointingHand);
                        ui.painter().rect(
                            rrect,
                            CornerRadius::same(theme().r_ctrl),
                            if rresp.hovered() {
                                theme().destructive_hover
                            } else {
                                theme().destructive
                            },
                            Stroke::NONE,
                            egui::StrokeKind::Inside,
                        );
                        ui.painter().text(
                            rrect.center(),
                            Align2::CENTER_CENTER,
                            "Run command",
                            fm(T_SMALL),
                            theme().destructive_fg,
                        );
                        if rresp.has_focus() {
                            focus_ring(ui, rrect, theme().r_ctrl);
                        }
                        if rresp.clicked() {
                            approve = true;
                        }
                        if Self::s_button(ui, "bash-deny", "Decline", None, false) {
                            deny = true;
                        }
                    });
                });
            paint_top_sheen(ui.painter(), out.response.rect, theme().r_card);
            ui.add_space(8.0);
            if approve || deny {
                if let Some(sd) = active_sd.as_ref() {
                    if let Some(run) = self.runs.get_mut(sd) {
                        if let Some((_, tx)) = run.pending_bash.take() {
                            let _ = tx.send(approve);
                        }
                    }
                }
                self.demo_bash_confirm = None;
            }
        }

        // 2. Interactive ask_user banner (real run hook or visual audit demo state)
        let mut submit_q: Option<Result<String, String>> = None;
        let is_real_q = active_sd
            .as_ref()
            .and_then(|sd| self.runs.get(sd))
            .map(|r| r.pending_question.is_some())
            .unwrap_or(false);
        let q_view = if is_real_q {
            active_sd.as_ref().and_then(|sd| {
                self.runs
                    .get_mut(sd)
                    .and_then(|r| r.pending_question.as_mut().map(|(req, _, sel, other)| (req.clone(), sel, other)))
            })
        } else {
            self.demo_question.as_mut().map(|(req, sel, other)| (req.clone(), sel, other))
        };
        if let Some((req, sel, other)) = q_view {
            if sel.len() != req.options.len() {
                sel.resize(req.options.len(), false);
            }
            let out = Frame::new()
                .fill(theme().raised)
                .stroke(Stroke::new(1.0, theme().input_border))
                .corner_radius(CornerRadius::same(theme().r_card))
                .inner_margin(Margin::same(14))
                .show(ui, |ui| {
                    ui.set_width((col_w - 30.0).max(160.0));
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&req.header).font(fm(T_MICRO)).color(theme().muted));
                        if req.multi_select {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.label(RichText::new("Select one or more").font(f(T_CAPTION)).color(theme().muted));
                            });
                        }
                    });
                    ui.add_space(4.0);
                    ui.add(
                        egui::Label::new(RichText::new(&req.question).font(fm(T_SMALL)).color(theme().ink))
                            .wrap(),
                    );
                    ui.add_space(8.0);
                    let digit_keys = [
                        egui::Key::Num1,
                        egui::Key::Num2,
                        egui::Key::Num3,
                        egui::Key::Num4,
                        egui::Key::Num5,
                        egui::Key::Num6,
                        egui::Key::Num7,
                        egui::Key::Num8,
                        egui::Key::Num9,
                    ];
                    let text_focused = ui.ctx().text_edit_focused();
                    for (idx, opt) in req.options.iter().enumerate() {
                        let chosen = sel[idx];
                        let row_h = if opt.description.is_empty() { 34.0 } else { 54.0 };
                        let (r, resp) = ui.allocate_exact_size(
                            Vec2::new(ui.available_width(), row_h),
                            Sense::click(),
                        );
                        if resp.hovered() || resp.has_focus() {
                            ui.painter().rect(
                                r,
                                CornerRadius::same(theme().r_ctrl),
                                theme().hover_side,
                                Stroke::NONE,
                                egui::StrokeKind::Inside,
                            );
                        }
                        if resp.has_focus() {
                            focus_ring(ui, r, theme().r_ctrl);
                        }
                        // T3 OptionRadio / CheckboxMark on the left
                        let ind_center = egui::pos2(r.min.x + 14.0, r.center().y);
                        if req.multi_select {
                            let cb = egui::Rect::from_center_size(ind_center, Vec2::splat(15.0));
                            ui.painter().rect(
                                cb,
                                CornerRadius::same(theme().r_chip),
                                if chosen { theme().link } else { Color32::TRANSPARENT },
                                Stroke::new(1.2, if chosen { theme().link } else { theme().faint }),
                                egui::StrokeKind::Inside,
                            );
                            if chosen {
                                stroke_icon(ui.painter(), cb.center(), 11.0, Ico::Check, theme().primary_fg);
                            }
                        } else if chosen {
                            ui.painter().circle_filled(ind_center, 7.5, theme().link);
                            ui.painter().circle_filled(ind_center, 2.7, theme().primary_fg);
                        } else {
                            ui.painter()
                                .circle_stroke(ind_center, 7.5, Stroke::new(1.2, theme().faint));
                        }
                        let tx = r.min.x + 34.0;
                        let text_max = (r.width() - 72.0).max(40.0);
                        if opt.description.is_empty() {
                            ui.painter().text(
                                egui::pos2(tx, r.center().y),
                                Align2::LEFT_CENTER,
                                ellipsize(ui.ctx(), &opt.label, fm(T_SMALL), text_max),
                                fm(T_SMALL),
                                if chosen { theme().ink } else { theme().soft },
                            );
                        } else {
                            ui.painter().text(
                                egui::pos2(tx, r.min.y + 17.0),
                                Align2::LEFT_CENTER,
                                ellipsize(ui.ctx(), &opt.label, fm(T_SMALL), text_max),
                                fm(T_SMALL),
                                if chosen { theme().ink } else { theme().soft },
                            );
                            ui.painter().text(
                                egui::pos2(tx, r.min.y + 38.0),
                                Align2::LEFT_CENTER,
                                ellipsize(ui.ctx(), &opt.description, f(T_MICRO), text_max),
                                f(T_MICRO),
                                theme().muted,
                            );
                        }
                        // T3 subtle <Kbd> shortcut badge on the right
                        if idx < digit_keys.len() {
                            let kbd = egui::Rect::from_center_size(
                                egui::pos2(r.max.x - 16.0, r.center().y),
                                Vec2::splat(20.0),
                            );
                            ui.painter().rect_filled(
                                kbd,
                                CornerRadius::same(theme().r_chip),
                                theme().chip_subtle,
                            );
                            ui.painter().text(
                                kbd.center(),
                                Align2::CENTER_CENTER,
                                format!("{}", idx + 1),
                                mono(T_MONO_CAPTION),
                                theme().muted,
                            );
                        }
                        let key_hit = !text_focused
                            && idx < digit_keys.len()
                            && ui.input(|i| i.key_pressed(digit_keys[idx]));
                        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() || key_hit {
                            if req.multi_select {
                                sel[idx] = !sel[idx];
                            } else {
                                for s in sel.iter_mut() {
                                    *s = false;
                                }
                                sel[idx] = true;
                            }
                        }
                        ui.add_space(2.0);
                    }
                    ui.add_space(6.0);
                    let oid = ui.make_persistent_id("ask-other-input");
                    let ofoc = ui.memory(|m| m.has_focus(oid));
                    let oresp = ui.add(
                        egui::TextEdit::singleline(other)
                            .id(oid)
                            .hint_text(
                                RichText::new("Other answer (optional)…")
                                    .font(f(T_SMALL))
                                    .color(theme().faint),
                            )
                            .desired_width(ui.available_width().max(80.0))
                            .font(f(T_SMALL))
                            .text_color(theme().ink)
                            .frame(
                                Frame::new()
                                    .fill(theme().bg)
                                    .stroke(Stroke::new(
                                        if ofoc { 1.5 } else { 1.0 },
                                        if ofoc { theme().link } else { theme().input_border },
                                    ))
                                    .corner_radius(CornerRadius::same(theme().r_ctrl))
                                    .inner_margin(Margin::symmetric(10, 6)),
                            ),
                    );
                    ui.add_space(10.0);
                    let mut picked: Vec<String> = req
                        .options
                        .iter()
                        .enumerate()
                        .filter(|(i, _)| sel[*i])
                        .map(|(_, o)| o.label.clone())
                        .collect();
                    if !other.trim().is_empty() {
                        picked.push(other.trim().to_string());
                    }
                    let can_send = !picked.is_empty();
                    if can_send
                        && (oresp.has_focus() || oresp.lost_focus())
                        && ui.input(|i| i.key_pressed(egui::Key::Enter))
                    {
                        submit_q = Some(Ok(picked.join(", ")));
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
                        ui.add_enabled_ui(can_send, |ui| {
                            if Self::s_button(ui, "ask-submit", "Submit", None, true) && can_send {
                                submit_q = Some(Ok(picked.join(", ")));
                            }
                        });
                        if Self::s_button(ui, "ask-skip", "Skip", None, false) {
                            submit_q = Some(Err("User skipped the question.".to_string()));
                        }
                    });
                });
            paint_top_sheen(ui.painter(), out.response.rect, theme().r_card);
            ui.add_space(8.0);
        }
        if let Some(res) = submit_q {
            if is_real_q {
                if let Some(sd) = active_sd.as_ref() {
                    if let Some(run) = self.runs.get_mut(sd) {
                        if let Some((_, tx, _, _)) = run.pending_question.take() {
                            let _ = tx.send(res);
                        }
                    }
                }
            } else {
                self.demo_question = None;
            }
        }
    }

    fn queued_chips(&mut self, ui: &mut egui::Ui) {
        let Some(sd) = self.cfg.session_dir.clone() else {
            return;
        };
        let queued: Vec<(String, Vec<folk::agent::Attachment>)> = self
            .runs
            .get(&sd)
            .map(|r| r.queued.clone())
            .unwrap_or_default();
        if queued.is_empty() {
            return;
        }
        let mut remove_idx: Option<usize> = None;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
            for (idx, (item, atts)) in queued.iter().enumerate() {
                Frame::new()
                    .fill(theme().raised)
                    .stroke(Stroke::new(1.0, theme().hair))
                    .corner_radius(CornerRadius::same(theme().r_ctrl))
                    .inner_margin(Margin::symmetric(8, 4))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
                            ui.label(RichText::new("Queued").font(fm(T_CAPTION)).color(theme().muted));
                            let disp = if item.trim().is_empty() && !atts.is_empty() {
                                format!("{} attachment{}", atts.len(), if atts.len() == 1 { "" } else { "s" })
                            } else if !atts.is_empty() {
                                format!("{} (+{})", truncate(&collapse_ws(item), 38), atts.len())
                            } else {
                                truncate(&collapse_ws(item), 48)
                            };
                            ui.label(
                                RichText::new(disp)
                                    .font(f(T_MICRO))
                                    .color(theme().soft),
                            );
                            let (xr, xresp) =
                                ui.allocate_exact_size(Vec2::splat(16.0), Sense::click());
                            if xresp.has_focus() {
                                focus_ring(ui, xr, theme().r_chip);
                            }
                            stroke_icon(
                                ui.painter(),
                                xr.center(),
                                11.0,
                                Ico::X,
                                if xresp.hovered() || xresp.has_focus() { theme().red } else { theme().muted },
                            );
                            if xresp
                                .on_hover_text("Remove queued message")
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .clicked()
                            {
                                remove_idx = Some(idx);
                            }
                        });
                    });
            }
        });
        ui.add_space(6.0);
        if let Some(i) = remove_idx {
            if let Some(run) = self.runs.get_mut(&sd) {
                if i < run.queued.len() {
                    run.queued.remove(i);
                }
            }
        }
    }

    pub(crate) fn composer_card(&mut self, ui: &mut egui::Ui) {
        let is_running = self.active_is_running();
        let has_text = !self.input.trim().is_empty();
        let has_payload = has_text || !self.pending_attachments.is_empty();

        // Slash-command / @file mention popups (dismissible via Esc without clearing input)
        let popup_dismissed =
            self.composer_popup_dismissed_for.as_deref() == Some(self.input.as_str());
        let custom_cmds = if !popup_dismissed
            && self.input.starts_with('/')
            && !self.input.contains('\n')
            && !self.input.contains(' ')
        {
            self.cached_custom_commands()
        } else {
            Vec::new()
        };
        let slash_matches: Vec<(String, String)> = if !popup_dismissed
            && self.input.starts_with('/')
            && !self.input.contains('\n')
            && !self.input.contains(' ')
        {
            let q = self.input.to_lowercase();
            let mut list: Vec<(String, String)> = SLASH_COMMANDS
                .iter()
                .filter(|(cmd, _)| cmd.starts_with(&q))
                .map(|(cmd, desc)| (cmd.to_string(), desc.to_string()))
                .collect();
            for cc in custom_cmds {
                if cc.name.starts_with(&q) && !list.iter().any(|(c, _)| c == &cc.name) {
                    let desc = if cc.scope == "project" {
                        format!("[project] {}", cc.description)
                    } else {
                        cc.description
                    };
                    list.push((cc.name, desc));
                }
            }
            list
        } else {
            Vec::new()
        };
        let mention_matches: Vec<String> = if !popup_dismissed && slash_matches.is_empty() {
            if let Some(prefix) = active_mention_prefix(&self.input) {
                let p = prefix.to_lowercase();
                self.ensure_file_index();
                self.file_index
                    .iter()
                    .filter(|rel| p.is_empty() || rel.to_lowercase().contains(&p))
                    .take(8)
                    .cloned()
                    .collect()
            } else {
                Vec::new()
            }
        } else {
            Vec::new()
        };

        let composer_id = ui.make_persistent_id("composer-input");
        let was_focused = ui.memory(|m| m.has_focus(composer_id));
        let mut picked_slash: Option<String> = None;
        let mut slash_via_enter = false;
        let mut picked_mention: Option<String> = None;
        let mut popup_consumed_enter = false;
        let mut enter_submit = false;
        let mut queue_submit = false;
        if was_focused {
            if !slash_matches.is_empty() {
                let sel = self.slash_sel.min(slash_matches.len() - 1);
                ui.ctx().input_mut(|i| {
                    if i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp) {
                        self.slash_sel = if sel == 0 {
                            slash_matches.len() - 1
                        } else {
                            sel - 1
                        };
                    }
                    if i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown) {
                        self.slash_sel = (sel + 1) % slash_matches.len();
                    }
                    let sel = self.slash_sel.min(slash_matches.len() - 1);
                    if i.consume_key(egui::Modifiers::NONE, egui::Key::Tab) {
                        picked_slash = Some(slash_matches[sel].0.clone());
                        popup_consumed_enter = true;
                    } else if i.consume_key(egui::Modifiers::NONE, egui::Key::Enter) {
                        picked_slash = Some(slash_matches[sel].0.clone());
                        slash_via_enter = true;
                        popup_consumed_enter = true;
                    }
                });
            } else if !mention_matches.is_empty() {
                let sel = self.mention_sel.min(mention_matches.len() - 1);
                ui.ctx().input_mut(|i| {
                    if i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp) {
                        self.mention_sel = if sel == 0 {
                            mention_matches.len() - 1
                        } else {
                            sel - 1
                        };
                    }
                    if i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown) {
                        self.mention_sel = (sel + 1) % mention_matches.len();
                    }
                    let sel = self.mention_sel.min(mention_matches.len() - 1);
                    if i.consume_key(egui::Modifiers::NONE, egui::Key::Tab)
                        || i.consume_key(egui::Modifiers::NONE, egui::Key::Enter)
                    {
                        picked_mention = Some(mention_matches[sel].clone());
                        popup_consumed_enter = true;
                    }
                });
            } else if has_payload {
                ui.ctx().input_mut(|i| {
                    if is_running && i.consume_key(egui::Modifiers::COMMAND, egui::Key::Enter) {
                        queue_submit = true;
                    } else if i.consume_key(egui::Modifiers::NONE, egui::Key::Enter) {
                        enter_submit = true;
                    }
                });
            }
        }
        if !slash_matches.is_empty() {
            let sel = self.slash_sel.min(slash_matches.len() - 1);
            let scard = Frame::new()
                .fill(theme().raised)
                .stroke(Stroke::new(1.0, theme().input_border))
                .corner_radius(CornerRadius::same(theme().r_card))
                .inner_margin(Margin::same(8))
                .shadow(egui::epaint::Shadow {
                    offset: [0, 12],
                    blur: 28,
                    spread: 0,
                    color: theme().shadow,
                })
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    egui::ScrollArea::vertical()
                        .id_salt("slash-popup-scroll")
                        .auto_shrink([false, true])
                        .max_height(256.0)
                        .show(ui, |ui| {
                            for (idx, (cmd, desc)) in slash_matches.iter().enumerate() {
                                let (r, resp) = ui.allocate_exact_size(
                                    Vec2::new(ui.available_width(), 32.0),
                                    Sense::click(),
                                );
                                if idx == sel || resp.hovered() || resp.has_focus() {
                                    ui.painter().rect(
                                        r,
                                        CornerRadius::same(theme().r_ctrl),
                                        if idx == sel { theme().sel_side } else { theme().hover_side },
                                        Stroke::NONE,
                                        egui::StrokeKind::Inside,
                                    );
                                }
                                if resp.has_focus() {
                                    focus_ring(ui, r, theme().r_ctrl);
                                }
                                ui.painter().text(
                                    egui::pos2(r.min.x + 10.0, r.center().y),
                                    Align2::LEFT_CENTER,
                                    cmd,
                                    mono(T_MONO_MICRO),
                                    theme().ink,
                                );
                                let desc_max = (r.width() - 144.0).max(40.0);
                                ui.painter().text(
                                    egui::pos2(r.min.x + 132.0, r.center().y),
                                    Align2::LEFT_CENTER,
                                    ellipsize(ui.ctx(), desc, f(T_MICRO), desc_max),
                                    f(T_MICRO),
                                    theme().muted,
                                );
                                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                    picked_slash = Some(cmd.clone());
                                }
                            }
                        });
                });
            paint_top_sheen(ui.painter(), scard.response.rect, theme().r_card);
            ui.add_space(6.0);
        } else if !mention_matches.is_empty() {
            let sel = self.mention_sel.min(mention_matches.len() - 1);
            let mcard = Frame::new()
                .fill(theme().raised)
                .stroke(Stroke::new(1.0, theme().input_border))
                .corner_radius(CornerRadius::same(theme().r_card))
                .inner_margin(Margin::same(8))
                .shadow(egui::epaint::Shadow {
                    offset: [0, 12],
                    blur: 28,
                    spread: 0,
                    color: theme().shadow,
                })
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    egui::ScrollArea::vertical()
                        .id_salt("mention-popup-scroll")
                        .auto_shrink([false, true])
                        .max_height(256.0)
                        .show(ui, |ui| {
                            for (idx, rel) in mention_matches.iter().enumerate() {
                                let (r, resp) = ui.allocate_exact_size(
                                    Vec2::new(ui.available_width(), 32.0),
                                    Sense::click(),
                                );
                                if idx == sel || resp.hovered() || resp.has_focus() {
                                    ui.painter().rect(
                                        r,
                                        CornerRadius::same(theme().r_ctrl),
                                        if idx == sel { theme().sel_side } else { theme().hover_side },
                                        Stroke::NONE,
                                        egui::StrokeKind::Inside,
                                    );
                                }
                                if resp.has_focus() {
                                    focus_ring(ui, r, theme().r_ctrl);
                                }
                                stroke_icon(
                                    ui.painter(),
                                    egui::pos2(r.min.x + 14.0, r.center().y),
                                    14.0,
                                    Ico::FileText,
                                    theme().muted,
                                );
                                let rmax = (r.width() - 40.0).max(40.0);
                                ui.painter().text(
                                    egui::pos2(r.min.x + 30.0, r.center().y),
                                    Align2::LEFT_CENTER,
                                    ellipsize(ui.ctx(), rel, mono(T_MONO_MICRO), rmax),
                                    mono(T_MONO_MICRO),
                                    if idx == sel || resp.hovered() || resp.has_focus() { theme().ink } else { theme().soft },
                                );
                                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                    picked_mention = Some(rel.clone());
                                }
                            }
                        });
                });
            paint_top_sheen(ui.painter(), mcard.response.rect, theme().r_card);
            ui.add_space(6.0);
        }

        let mut composer_focused = false;
        let mut send_clicked = false;
        let mut stop_clicked = false;
        let mut remove_attach_idx: Option<usize> = None;
        let mut open_attach = false;
        let mut toggle_loop_menu = false;
        let mut loop_anchor: Option<egui::Rect> = None;
        let is_hovering_drop = ui.ctx().input(|i| !i.raw.hovered_files.is_empty());
        let out = Frame::new()
            .fill(theme().raised)
            .corner_radius(CornerRadius::same(theme().r_modal))
            .inner_margin(Margin {
                left: 16,
                right: 14,
                top: 10,
                bottom: 8,
            })
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                // Conditional attachment strip (0px when empty)
                if !self.pending_attachments.is_empty() {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(6.0, 4.0);
                        for (idx, att) in self.pending_attachments.iter().enumerate() {
                            let shown_name =
                                ellipsize(ui.ctx(), &att.name, mono(T_MONO_CAPTION), 200.0);
                            Frame::new()
                                .fill(theme().bg)
                                .stroke(Stroke::new(1.0, theme().hair))
                                .corner_radius(CornerRadius::same(theme().r_chip))
                                .inner_margin(Margin::symmetric(8, 3))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing = Vec2::new(5.0, 0.0);
                                        ui.label(
                                            RichText::new(att.badge_kind())
                                                .font(mono(T_MONO_CAPTION))
                                                .color(if att.is_image() {
                                                    theme().link_prose
                                                } else {
                                                    theme().badge_accent
                                                }),
                                        );
                                        ui.label(
                                            RichText::new(shown_name)
                                                .font(mono(T_MONO_CAPTION))
                                                .color(theme().soft),
                                        )
                                        .on_hover_text(att.name.as_str());
                                        ui.label(
                                            RichText::new(att.meta_label())
                                                .font(mono(T_MONO_CAPTION))
                                                .color(theme().muted),
                                        );
                                        let (xr, xresp) = ui.allocate_exact_size(
                                            Vec2::splat(20.0),
                                            Sense::click(),
                                        );
                                        let xresp = xresp
                                            .on_hover_text("Remove attachment")
                                            .on_hover_cursor(egui::CursorIcon::PointingHand);
                                        if xresp.hovered() || xresp.has_focus() {
                                            ui.painter().rect(
                                                xr,
                                                CornerRadius::same(theme().r_chip),
                                                theme().hover_side,
                                                Stroke::NONE,
                                                egui::StrokeKind::Inside,
                                            );
                                        }
                                        if xresp.has_focus() {
                                            focus_ring(ui, xr, theme().r_chip);
                                        }
                                        stroke_icon(
                                            ui.painter(),
                                            xr.center(),
                                            11.0,
                                            Ico::X,
                                            if xresp.hovered() || xresp.has_focus() {
                                                theme().red
                                            } else {
                                                theme().muted
                                            },
                                        );
                                        if xresp.clicked() {
                                            remove_attach_idx = Some(idx);
                                        }
                                    });
                                });
                        }
                    });
                    ui.add_space(6.0);
                }

                let avail = ui.available_width();
                let te_w = avail.max(80.0);
                let hint_str = if is_hovering_drop {
                    "Drop files to attach"
                } else if is_running {
                    "Steer now (Enter) · Ctrl+Enter to queue"
                } else {
                    "Ask anything"
                };
                let hint = RichText::new(hint_str)
                    .font(f(T_PROSE))
                    .color(if is_hovering_drop { theme().link } else { theme().faint });
                let sample = if self.input.is_empty() {
                    "M".to_string()
                } else if self.input.ends_with('\n') {
                    format!("{} ", self.input)
                } else {
                    self.input.clone()
                };
                let galley_h = ui.ctx().fonts_mut(|fv| {
                    fv.layout(sample, f(T_PROSE), theme().ink, (te_w - 8.0).max(40.0))
                        .size()
                        .y
                });
                let want_h = (galley_h + 10.0).clamp(32.0, 200.0);
                let resp = ui
                    .allocate_ui_with_layout(
                        Vec2::new(te_w, want_h),
                        Layout::top_down(Align::LEFT),
                        |ui| {
                            egui::ScrollArea::vertical()
                                .id_salt("composer-scroll")
                                .min_scrolled_height(want_h)
                                .max_height(want_h)
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    ui.add(
                                        egui::TextEdit::multiline(&mut self.input)
                                            .id(composer_id)
                                            .desired_rows(1)
                                            .desired_width(te_w)
                                            .hint_text(hint)
                                            .font(f(T_PROSE))
                                            .text_color(theme().ink)
                                            .frame(Frame::new().inner_margin(Margin {
                                                left: 2,
                                                right: 2,
                                                top: 3,
                                                bottom: 3,
                                            })),
                                    )
                                })
                                .inner
                        },
                    )
                    .inner;
                composer_focused = resp.has_focus();
                if self.want_focus {
                    resp.request_focus();
                    self.want_focus = false;
                }
                // Check Wayland PNG clipboard paste on Ctrl+V when no text paste event arrived.
                if composer_focused {
                    let (ctrl_v, had_text_paste) = ui.ctx().input(|i| {
                        let cv = i.events.iter().any(|e| {
                            matches!(
                                e,
                                egui::Event::Key {
                                    key: egui::Key::V,
                                    pressed: true,
                                    modifiers,
                                    ..
                                } if modifiers.command && !modifiers.shift
                            )
                        });
                        let tp = i.events.iter().any(|e| matches!(e, egui::Event::Paste(_)));
                        (cv, tp)
                    });
                    if ctrl_v && !had_text_paste {
                        self.paste_clipboard_image();
                    }
                }

                ui.add_space(4.0);
                // Quiet utility footer bar (bounded height — never stretches)
                let (foot_r, _) = ui.allocate_exact_size(Vec2::new(avail, 32.0), Sense::hover());
                // Left: `+` attach icon button (28px, aligned to foot_r center)
                let plus_r =
                    egui::Rect::from_min_size(egui::pos2(foot_r.min.x, foot_r.min.y + 2.0), Vec2::splat(28.0));
                let plus_resp = ui
                    .interact(plus_r, ui.make_persistent_id("comp-attach"), Sense::click())
                    .on_hover_text("Attach image, PDF, or file")
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                if plus_resp.hovered() || plus_resp.has_focus() {
                    ui.painter().rect_filled(
                        plus_r,
                        CornerRadius::same(theme().r_ctrl),
                        theme().hover_side,
                    );
                }
                if plus_resp.has_focus() {
                    focus_ring(ui, plus_r, theme().r_ctrl);
                }
                stroke_icon(
                    ui.painter(),
                    plus_r.center(),
                    15.0,
                    Ico::Plus,
                    if plus_resp.hovered() || plus_resp.has_focus() {
                        theme().ink
                    } else {
                        theme().muted
                    },
                );
                if plus_resp.clicked() {
                    open_attach = true;
                }

                // Quiet T3 ghost Multi-pass trigger (28px, borderless at rest)
                let wd_lp = self.cfg.workdir.clone();
                let (lmode, _) = self.effective_loop_mode_for(&wd_lp);
                let loop_label = lmode.label();
                let max_pill_w = (avail - 120.0).max(64.0);
                let lshown = ellipsize(ui.ctx(), loop_label, fm(T_CAPTION), (max_pill_w - 42.0).max(24.0));
                let ltw = Self::text_w(ui, &lshown, fm(T_CAPTION));
                let lw = (ltw + 42.0).min(max_pill_w);
                let lr = egui::Rect::from_min_size(
                    egui::pos2(plus_r.max.x + 6.0, foot_r.min.y + 2.0),
                    Vec2::new(lw, 28.0),
                );
                let lresp = ui
                    .interact(lr, ui.make_persistent_id("comp-loop-pill"), Sense::click())
                    .on_hover_text("Background multi-pass reasoning (Single / Auto / Critique / Parallel)")
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                let l_active = self.loop_menu_open || lresp.hovered() || lresp.has_focus();
                if l_active {
                    ui.painter().rect_filled(
                        lr,
                        CornerRadius::same(theme().r_ctrl),
                        theme().hover_side,
                    );
                }
                if lresp.has_focus() {
                    focus_ring(ui, lr, theme().r_ctrl);
                }
                let l_on = lmode != folk::agent::LoopMode::Off;
                stroke_icon(
                    ui.painter(),
                    egui::pos2(lr.min.x + 12.0, lr.center().y),
                    13.0,
                    Ico::Refresh,
                    if l_on {
                        theme().link_prose
                    } else if l_active {
                        theme().ink
                    } else {
                        theme().muted
                    },
                );
                ui.painter().text(
                    egui::pos2(lr.min.x + 23.0, lr.center().y),
                    Align2::LEFT_CENTER,
                    &lshown,
                    fm(T_CAPTION),
                    if l_active {
                        theme().ink
                    } else if l_on {
                        theme().soft
                    } else {
                        theme().muted
                    },
                );
                stroke_icon(
                    ui.painter(),
                    egui::pos2(lr.max.x - 10.0, lr.center().y),
                    10.0,
                    Ico::ChevDown,
                    theme().faint,
                );
                loop_anchor = Some(lr);
                if lresp.clicked() {
                    toggle_loop_menu = true;
                }

                // Right: Send / Stop button cluster
                let srect = egui::Rect::from_min_size(
                    egui::pos2(foot_r.max.x - 32.0, foot_r.min.y),
                    Vec2::splat(32.0),
                );
                if is_running && has_payload {
                    let st_r = egui::Rect::from_min_size(
                        egui::pos2(srect.min.x - 38.0, foot_r.min.y),
                        Vec2::splat(32.0),
                    );
                    let st_resp = ui
                        .interact(st_r, ui.make_persistent_id("comp-stop-inline"), Sense::click())
                        .on_hover_text("Stop (Esc)")
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    let fill = if st_resp.hovered() || st_resp.has_focus() {
                        theme().destructive_hover
                    } else {
                        theme().destructive
                    };
                    ui.painter().circle_filled(st_r.center(), 16.0, fill);
                    stroke_icon(
                        ui.painter(),
                        st_r.center(),
                        14.0,
                        Ico::Square,
                        theme().destructive_fg,
                    );
                    if st_resp.has_focus() {
                        focus_ring_color(ui, st_r, 16, theme().destructive_fg);
                    }
                    if st_resp.clicked() {
                        stop_clicked = true;
                    }
                }
                let stop_only = is_running && !has_payload;
                let empty = !is_running && !has_payload;
                let tip = if stop_only {
                    "Stop (Esc)"
                } else if is_running && has_payload {
                    "Click to steer now (Enter) · Ctrl+click to queue"
                } else if empty {
                    "Write a message or attach a file"
                } else {
                    "Send (Enter)"
                };
                let sresp = ui
                    .interact(srect, ui.make_persistent_id("comp-send-btn"), Sense::click())
                    .on_hover_text(tip)
                    .on_hover_cursor(if empty {
                        egui::CursorIcon::Default
                    } else {
                        egui::CursorIcon::PointingHand
                    });
                let (fill, glyph) = if empty {
                    (theme().track, theme().muted)
                } else if stop_only {
                    (
                        if sresp.hovered() || sresp.has_focus() {
                            theme().destructive_hover
                        } else {
                            theme().destructive
                        },
                        theme().destructive_fg,
                    )
                } else if sresp.hovered() || sresp.has_focus() {
                    (theme().send_hover, theme().primary_fg)
                } else {
                    (theme().link, theme().primary_fg)
                };
                ui.painter().circle_filled(srect.center(), 16.0, fill);
                stroke_icon(
                    ui.painter(),
                    srect.center(),
                    16.0,
                    if stop_only { Ico::Square } else { Ico::ArrowUp },
                    glyph,
                );
                if sresp.has_focus() {
                    focus_ring_color(
                        ui,
                        srect,
                        16,
                        if empty {
                            theme().link
                        } else if stop_only {
                            theme().destructive_fg
                        } else {
                            theme().primary_fg
                        },
                    );
                }
                if sresp.clicked() {
                    if stop_only {
                        stop_clicked = true;
                    } else if has_payload {
                        if is_running && ui.input(|i| i.modifiers.command) {
                            queue_submit = true;
                        } else {
                            send_clicked = true;
                        }
                    }
                }
            });
        if let Some(idx) = remove_attach_idx {
            if idx < self.pending_attachments.len() {
                self.pending_attachments.remove(idx);
            }
        }
        if open_attach {
            self.open_attach_picker();
        }
        if let Some(a) = loop_anchor {
            self.loop_menu_anchor = Some(a);
        }
        if toggle_loop_menu {
            let next_open = !self.loop_menu_open;
            self.close_all_popups();
            self.loop_menu_open = next_open;
        }
        let rect = out.response.rect;
        if loop_anchor.is_some() {
            self.loop_menu_card_top = Some(rect.min.y);
        }
        let hovered = ui.rect_contains_pointer(rect);
        let (stroke_w, stroke_col) = if is_hovering_drop {
            (2.0, theme().link)
        } else if composer_focused {
            (1.0, theme().hover_strong)
        } else if hovered {
            (1.0, theme().input_border)
        } else {
            (1.0, theme().hair)
        };
        if is_hovering_drop {
            ui.painter().rect_filled(
                rect,
                CornerRadius::same(theme().r_modal),
                with_alpha(theme().link, 16),
            );
        }
        ui.painter().rect_stroke(
            rect.shrink(0.5),
            CornerRadius::same(theme().r_modal),
            Stroke::new(stroke_w, stroke_col),
            egui::StrokeKind::Inside,
        );
        paint_top_sheen(ui.painter(), rect, theme().r_modal);

        if let Some(cmd) = picked_slash {
            if slash_via_enter && self.input.trim() == cmd {
                self.input.clear();
                self.run_slash_command(&cmd);
            } else if matches!(
                cmd.as_str(),
                "/compact" | "/effort" | "/checkpoint" | "/oracle" | "/oracle-plan" | "/plan-oracle" | "/passes" | "/loop" | "/verify"
            ) || !SLASH_COMMANDS.iter().any(|(name, _)| *name == cmd.as_str())
            {
                self.input = format!("{cmd} ");
            } else {
                self.input.clear();
                self.run_slash_command(&cmd);
            }
            self.want_focus = true;
            popup_consumed_enter = true;
        } else if let Some(rel) = picked_mention {
            self.input = replace_mention_token(&self.input, &rel);
            self.mention_sel = 0;
            self.want_focus = true;
            popup_consumed_enter = true;
        }

        if stop_clicked {
            self.stop_active_run();
        } else if queue_submit && has_payload {
            let task = self.input.trim_end().to_string();
            self.input.clear();
            self.queue_followup(task);
            self.want_focus = true;
        } else if (send_clicked || (enter_submit && !popup_consumed_enter)) && has_payload {
            if is_running && !self.input.trim_start().starts_with('/') {
                let text = self.input.trim_end().to_string();
                self.input.clear();
                self.steer_active_run(text);
                self.want_focus = true;
            } else {
                self.submit();
            }
        }
    }

    pub(crate) fn transcript(&mut self, ui: &mut egui::Ui) {
        let lane_w = self.chat_max_w;
        let compact = self.density_compact;
        egui::CentralPanel::default()
            .frame(Frame::new().fill(theme().bg).inner_margin(Margin {
                left: 32,
                right: 32,
                top: if compact { 10 } else { 16 },
                bottom: if compact { 14 } else { 24 },
            }))
            .show(ui, |ui| {
                let t_rect = ui.max_rect();
                let pointer_in = ui
                    .ctx()
                    .pointer_hover_pos()
                    .map(|p| t_rect.contains(p))
                    .unwrap_or(false);
                let wheel_up = ui.input(|i| i.smooth_scroll_delta.y) > 0.0;
                let mut follow = self.follow;
                if wheel_up && pointer_in {
                    follow = false;
                }
                let is_running = self.active_is_running();
                let active_live = self.cfg.session_dir.as_ref().and_then(|sd| {
                    self.runs.get(sd).map(|r| {
                        (
                            r.started,
                            r.partial.clone(),
                            r.reasoning.clone(),
                            r.live_tool_cmd.clone(),
                            r.live_tool_out.clone(),
                            r.live_subagent.clone(),
                        )
                    })
                });
                let mut actions = MessageActions::default();

                // Optional in-thread Ctrl+F bar
                let mut tf_matches: Vec<usize> = Vec::new();
                let mut tf_active_idx: Option<usize> = None;
                let mut tf_scroll_now = false;
                if self.thread_find_open {
                    let q_low = self.thread_find_query.trim().to_lowercase();
                    if !q_low.is_empty() {
                        for (idx, line) in self.lines.iter().enumerate() {
                            let searchable = line
                                .strip_prefix("You: ")
                                .or_else(|| line.strip_prefix("--- final ---\n"))
                                .or_else(|| line.strip_prefix("thinking: "))
                                .or_else(|| line.strip_prefix("@turn "))
                                .or_else(|| line.strip_prefix("@note "))
                                .or_else(|| line.strip_prefix("@loop "))
                                .or_else(|| line.strip_prefix("@steer "))
                                .unwrap_or(line);
                            if searchable.to_lowercase().contains(&q_low) {
                                tf_matches.push(idx);
                            }
                        }
                    }
                    let mut step_delta: isize = 0;
                    let mut close_tf = false;
                    let mut q_changed = false;
                    let tf_bar_w = ui.available_width().min(lane_w);
                    let tf_off = ((ui.available_width() - tf_bar_w) / 2.0).max(0.0);
                    ui.horizontal(|ui| {
                        ui.add_space(tf_off);
                        let tcard = Frame::new()
                            .fill(theme().raised)
                            .stroke(Stroke::new(1.0, theme().input_border))
                            .corner_radius(CornerRadius::same(theme().r_ctrl))
                            .inner_margin(Margin::symmetric(10, 6))
                            .show(ui, |ui| {
                                ui.set_width((tf_bar_w - 22.0).max(160.0));
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
                                    let tid = ui.make_persistent_id("thread-find-input");
                                    let tfoc = ui.memory(|m| m.has_focus(tid));
                                    let resp = ui.add(
                                        egui::TextEdit::singleline(&mut self.thread_find_query)
                                            .id(tid)
                                            .hint_text(
                                                RichText::new("Find in thread…")
                                                    .font(f(T_SMALL))
                                                    .color(theme().faint),
                                            )
                                            .font(f(T_SMALL))
                                            .text_color(theme().ink)
                                            .desired_width(240.0)
                                            .frame(
                                                Frame::new()
                                                    .fill(theme().bg)
                                                    .stroke(Stroke::new(
                                                        if tfoc { 1.5 } else { 1.0 },
                                                        if tfoc { theme().link } else { theme().input_border },
                                                    ))
                                                    .corner_radius(CornerRadius::same(theme().r_ctrl))
                                                    .inner_margin(Margin::symmetric(8, 4)),
                                            ),
                                    );
                                    if self.thread_find_focus {
                                        resp.request_focus();
                                        self.thread_find_focus = false;
                                    }
                                    if resp.changed() {
                                        q_changed = true;
                                    }
                                    if (resp.has_focus() || resp.lost_focus())
                                        && ui.input(|i| i.key_pressed(egui::Key::Enter))
                                    {
                                        step_delta = if ui.input(|i| i.modifiers.shift) { -1 } else { 1 };
                                        resp.request_focus();
                                    }
                                    let counter = if self.thread_find_query.trim().is_empty() {
                                        String::new()
                                    } else if tf_matches.is_empty() {
                                        "0 matches".to_string()
                                    } else {
                                        format!(
                                            "{} / {}",
                                            self.thread_find_idx.min(tf_matches.len() - 1) + 1,
                                            tf_matches.len()
                                        )
                                    };
                                    if !counter.is_empty() {
                                        ui.label(
                                            RichText::new(counter)
                                                .font(f(T_MICRO))
                                                .color(if tf_matches.is_empty() { theme().red } else { theme().muted }),
                                        );
                                    }
                                    let tf_btn = |ui: &mut egui::Ui, _salt: &str, icon: Ico, tip: &str, enabled: bool| -> bool {
                                        let (br, bresp) = ui.allocate_exact_size(Vec2::splat(26.0), Sense::click());
                                        let bresp = bresp
                                            .on_hover_text(tip)
                                            .on_hover_cursor(if enabled {
                                                egui::CursorIcon::PointingHand
                                            } else {
                                                egui::CursorIcon::Default
                                            });
                                        let active = enabled && (bresp.hovered() || bresp.has_focus());
                                        if active {
                                            ui.painter().rect(
                                                br,
                                                CornerRadius::same(theme().r_ctrl),
                                                theme().hover_side,
                                                Stroke::NONE,
                                                egui::StrokeKind::Inside,
                                            );
                                        }
                                        if enabled && bresp.has_focus() {
                                            focus_ring(ui, br, theme().r_ctrl);
                                        }
                                        stroke_icon(
                                            ui.painter(),
                                            br.center(),
                                            13.0,
                                            icon,
                                            if !enabled {
                                                theme().faint
                                            } else if active {
                                                theme().ink
                                            } else {
                                                theme().muted
                                            },
                                        );
                                        enabled && bresp.clicked()
                                    };
                                    let has_m = !tf_matches.is_empty();
                                    if tf_btn(ui, "tf-prev", Ico::ChevUp, "Previous (Shift+Enter)", has_m) {
                                        step_delta = -1;
                                    }
                                    if tf_btn(ui, "tf-next", Ico::ChevDown, "Next (Enter)", has_m) {
                                        step_delta = 1;
                                    }
                                    if tf_btn(ui, "tf-close", Ico::X, "Close find (Esc)", true) {
                                        close_tf = true;
                                    }
                                });
                            });
                        paint_top_sheen(ui.painter(), tcard.response.rect, theme().r_ctrl);
                    });
                    ui.add_space(6.0);
                    if close_tf {
                        self.thread_find_open = false;
                        self.thread_find_query.clear();
                    } else {
                        if q_changed {
                            self.thread_find_idx = 0;
                            self.thread_find_scroll_to = true;
                        }
                        if !tf_matches.is_empty() && step_delta != 0 {
                            let len = tf_matches.len() as isize;
                            let cur = self.thread_find_idx.min(tf_matches.len() - 1) as isize;
                            self.thread_find_idx = (cur + step_delta).rem_euclid(len) as usize;
                            self.thread_find_scroll_to = true;
                        }
                        tf_active_idx = tf_matches
                            .get(self.thread_find_idx.min(tf_matches.len().saturating_sub(1)))
                            .copied();
                        if self.thread_find_scroll_to && tf_active_idx.is_some() {
                            tf_scroll_now = true;
                            self.thread_find_scroll_to = false;
                            follow = false;
                        }
                    }
                }
                let scroll_target_idx = if tf_scroll_now {
                    tf_active_idx
                } else {
                    self.scroll_to_line_idx.take()
                };
                if scroll_target_idx.is_some() {
                    follow = false;
                }
                let turn_marks: Vec<(usize, String)> = self
                    .lines
                    .iter()
                    .enumerate()
                    .filter_map(|(idx, l)| l.strip_prefix("You: ").map(|s| (idx, truncate(&collapse_ws(s), 64))))
                    .collect();

                let out = egui::ScrollArea::vertical()
                    .scroll_bar_visibility(
                        egui::containers::scroll_area::ScrollBarVisibility::AlwaysHidden,
                    )
                    .stick_to_bottom(follow)
                    .show(ui, |ui| {
                        let vh = ui.max_rect().height();
                        ui.horizontal(|ui| {
                            let free = ui.available_width() - lane_w;
                            if free > 0.0 {
                                ui.add_space(free / 2.0);
                            }
                            ui.vertical(|ui| {
                                let col_w = ui.available_width().min(lane_w);
                                ui.set_width(col_w);
                                ui.spacing_mut().item_spacing.y = if compact { 2.0 } else { 6.0 };
                                let lines_empty = self.lines.is_empty();
                                if lines_empty && !is_running {
                                    let est_content_h: f32 = 224.0;
                                    ui.add_space(((vh - est_content_h) / 2.0).max(20.0));
                                    ui.vertical_centered(|ui| {
                                        let (mrect, _) = ui.allocate_exact_size(
                                            Vec2::splat(44.0),
                                            Sense::hover(),
                                        );
                                        paint_folk_mark(ui.painter(), mrect, theme());
                                        ui.add_space(8.0);
                                        ui.label(
                                            RichText::new("folk")
                                                .font(fb(26.0))
                                                .color(theme().ink),
                                        );
                                    });
                                    ui.add_space(10.0);
                                    let hero_w = ui.available_width().min(lane_w);
                                    ui.set_width(hero_w);
                                    self.draft_project_heading(ui);
                                    ui.add_space(12.0);
                                    self.interactive_banners(ui, hero_w);
                                    self.stash_strip(ui);
                                    self.composer_card(ui);
                                }
                                let last_final_idx = self
                                    .lines
                                    .iter()
                                    .rposition(|l| l.starts_with("--- final ---\n"));
                                let can_regen = !is_running && self.cfg.session_dir.is_some();
                                let mut first_you = true;
                                let mut final_ord = 0usize;
                                let mut i = 0;
                                while i < self.lines.len() {
                                    let is_work = |s: &str| {
                                        s.starts_with("$ ")
                                            || s.starts_with("> ")
                                            || s.starts_with("thinking: ")
                                            || s.starts_with("@oracle ")
                                    };
                                    if is_work(&self.lines[i]) {
                                        let start = i;
                                        while i < self.lines.len() && is_work(&self.lines[i]) {
                                            i += 1;
                                        }
                                        let end = i;
                                        let block_match = tf_active_idx
                                            .map(|t| t >= start && t < end)
                                            .unwrap_or(false);
                                        let block_resp = ui.scope(|ui| {
                                            render_work_group(
                                                ui,
                                                &self.lines[start..end],
                                                start,
                                                &mut self.expanded_tools,
                                                &mut self.auto_expanded_tools,
                                            );
                                        });
                                        if block_match {
                                            let bar = egui::Rect::from_min_size(
                                                egui::pos2(block_resp.response.rect.min.x - 8.0, block_resp.response.rect.min.y),
                                                Vec2::new(2.5, block_resp.response.rect.height().max(18.0)),
                                            );
                                            ui.painter().rect_filled(bar, CornerRadius::same(2), theme().find_active);
                                        }
                                        if scroll_target_idx.map(|t| t >= start && t < end).unwrap_or(false) {
                                            ui.scroll_to_rect(block_resp.response.rect, Some(Align::Center));
                                        }
                                    } else if let Some(rest) = self.lines[i].strip_prefix("ERROR: ") {
                                        let can_retry = self.last_prompt.is_some() && !is_running;
                                        let (retry, open_settings) =
                                            render_error(ui, rest, col_w, can_retry);
                                        actions.retry |= retry;
                                        actions.open_settings |= open_settings;
                                        i += 1;
                                    } else {
                                        let cur_final_ord = if self.lines[i].starts_with("--- final ---\n") {
                                            let o = final_ord;
                                            final_ord += 1;
                                            Some(o)
                                        } else {
                                            None
                                        };
                                        let is_you = self.lines[i].starts_with("You: ");
                                        let is_find_active = tf_active_idx == Some(i);
                                        let row_resp = ui.scope(|ui| {
                                            let ctx = ui.ctx().clone();
                                            let sd_ref = self.cfg.session_dir.as_deref();
                                            let wd_ref = &self.cfg.workdir;
                                            let cache_ref = &mut self.thumb_cache;
                                            let mut lookup = |name: &str| {
                                                let path = super::resolve_attachment_path(sd_ref, wd_ref, name)?;
                                                let (tid, sz) = super::load_png_texture(&ctx, cache_ref, &path, 360)?;
                                                Some((path, tid, sz))
                                            };
                                            render_message(
                                                ui,
                                                &self.lines[i],
                                                col_w,
                                                i,
                                                cur_final_ord,
                                                last_final_idx == Some(i),
                                                can_regen,
                                                is_find_active,
                                                &mut self.open_thoughts,
                                                &mut first_you,
                                                &mut actions,
                                                &mut lookup,
                                            );
                                        });
                                        if is_find_active && !is_you {
                                            let bar = egui::Rect::from_min_size(
                                                egui::pos2(row_resp.response.rect.min.x - 8.0, row_resp.response.rect.min.y + 4.0),
                                                Vec2::new(2.5, (row_resp.response.rect.height() - 8.0).max(16.0)),
                                            );
                                            ui.painter().rect_filled(bar, CornerRadius::same(2), theme().find_active);
                                        }
                                        if scroll_target_idx == Some(i) {
                                            ui.scroll_to_rect(row_resp.response.rect, Some(Align::Center));
                                        }
                                        i += 1;
                                    }
                                }
                                if let Some((started, partial, reasoning, tool_cmd, tool_out, subagent)) =
                                    active_live
                                {
                                    let secs = started.elapsed().as_secs();
                                    if partial.is_empty()
                                        && reasoning.is_empty()
                                        && tool_cmd.is_none()
                                        && subagent.is_none()
                                    {
                                        ui.add_space(10.0);
                                        let (rrect, _) = ui.allocate_exact_size(
                                            Vec2::new(ui.available_width(), 28.0),
                                            Sense::hover(),
                                        );
                                        ui.painter().circle_filled(
                                            egui::pos2(rrect.min.x + 6.0, rrect.center().y),
                                            3.0,
                                            theme().link,
                                        );
                                        ui.painter().text(
                                            egui::pos2(rrect.min.x + 18.0, rrect.center().y),
                                            Align2::LEFT_CENTER,
                                            format!("Working… {secs}s"),
                                            f(T_SMALL),
                                            theme().muted,
                                        );
                                    }
                                    if !reasoning.is_empty() {
                                        ui.add_space(8.0);
                                        let (rrect, _) = ui.allocate_exact_size(
                                            Vec2::new(ui.available_width(), 28.0),
                                            Sense::hover(),
                                        );
                                        ui.painter().circle_filled(
                                            egui::pos2(rrect.min.x + 8.0, rrect.center().y),
                                            3.0,
                                            theme().link,
                                        );
                                        ui.painter().text(
                                            egui::pos2(rrect.min.x + 22.0, rrect.center().y),
                                            Align2::LEFT_CENTER,
                                            "Thinking",
                                            f(T_SMALL),
                                            theme().muted,
                                        );
                                        let chars: Vec<char> = reasoning.chars().collect();
                                        let start = chars.len().saturating_sub(600);
                                        let tail: String = chars[start..].iter().collect();
                                        let y0 = ui.cursor().min.y;
                                        ui.horizontal(|ui| {
                                            ui.add_space(22.0);
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(tail.trim())
                                                        .font(f(T_SMALL))
                                                        .color(theme().muted),
                                                )
                                                .selectable(true)
                                                .wrap(),
                                            );
                                        });
                                        let y1 = ui.cursor().min.y;
                                        ui.painter().rect_filled(
                                            egui::Rect::from_min_size(
                                                egui::pos2(rrect.min.x + 8.0, y0),
                                                Vec2::new(2.0, (y1 - y0).max(12.0)),
                                            ),
                                            CornerRadius::same(1),
                                            theme().guide_line,
                                        );
                                        ui.add_space(6.0);
                                    }
                                    if let Some(cmd) = tool_cmd {
                                        ui.add_space(6.0);
                                        Frame::new()
                                            .fill(theme().code_bg)
                                            .stroke(Stroke::new(1.0, theme().code_border))
                                            .corner_radius(CornerRadius::same(theme().r_ctrl))
                                            .inner_margin(Margin::ZERO)
                                            .show(ui, |ui| {
                                                let cw = (col_w - 2.0).max(160.0);
                                                ui.set_width(cw);
                                                ui.spacing_mut().item_spacing = Vec2::ZERO;
                                                Frame::new()
                                                    .fill(theme().code_header)
                                                    .corner_radius(CornerRadius {
                                                        nw: theme().r_ctrl,
                                                        ne: theme().r_ctrl,
                                                        sw: 0,
                                                        se: 0,
                                                    })
                                                    .inner_margin(Margin::symmetric(10, 5))
                                                    .show(ui, |ui| {
                                                        ui.set_width((cw - 20.0).max(80.0));
                                                        ui.horizontal(|ui| {
                                                            ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
                                                            let (dot, _) = ui.allocate_exact_size(
                                                                Vec2::splat(8.0),
                                                                Sense::hover(),
                                                            );
                                                            ui.painter().circle_filled(dot.center(), 3.0, theme().link);
                                                            ui.add(
                                                                egui::Label::new(
                                                                    RichText::new(format!("$ {cmd}"))
                                                                        .font(mono(T_MONO_MICRO))
                                                                        .color(theme().soft),
                                                                )
                                                                .selectable(true)
                                                                .wrap(),
                                                            );
                                                        });
                                                    });
                                                if !tool_out.is_empty() {
                                                    let (sep, _) = ui.allocate_exact_size(Vec2::new(cw, 1.0), Sense::hover());
                                                    ui.painter().rect_filled(sep, CornerRadius::ZERO, theme().code_border);
                                                    let tail: Vec<&str> = tool_out
                                                        .lines()
                                                        .rev()
                                                        .take(12)
                                                        .collect::<Vec<_>>()
                                                        .into_iter()
                                                        .rev()
                                                        .collect();
                                                    Frame::new().inner_margin(Margin::symmetric(10, 6)).show(ui, |ui| {
                                                        ui.add(
                                                            egui::Label::new(
                                                                RichText::new(tail.join("\n"))
                                                                    .font(mono(T_MONO_MICRO))
                                                                    .color(theme().muted),
                                                            )
                                                            .selectable(true)
                                                            .wrap(),
                                                        );
                                                    });
                                                }
                                            });
                                        ui.add_space(4.0);
                                    }
                                    if let Some(sub) = subagent {
                                        ui.add_space(4.0);
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
                                            let (dot, _) = ui.allocate_exact_size(
                                                Vec2::splat(8.0),
                                                Sense::hover(),
                                            );
                                            ui.painter().circle_filled(dot.center(), 3.0, theme().warn);
                                            ui.label(
                                                RichText::new(sub)
                                                    .font(f(T_MICRO))
                                                    .color(theme().muted),
                                            );
                                        });
                                    }
                                    if !partial.is_empty() {
                                        render_live_markdown(ui, &partial, col_w);
                                    }
                                }
                                ui.add_space(8.0);
                            });
                        });
                    });

                if actions.retry && !is_running {
                    self.retry_last_prompt();
                }
                if actions.regenerate && !is_running {
                    self.regenerate_last();
                }
                if let Some(quoted) = actions.quote {
                    let snippet: String = quoted
                        .lines()
                        .take(4)
                        .map(|l| format!("> {l}"))
                        .collect::<Vec<_>>()
                        .join("\n");
                    if !self.input.is_empty() && !self.input.ends_with('\n') {
                        self.input.push('\n');
                    }
                    self.input.push_str(&snippet);
                    self.input.push('\n');
                    self.sync_active_draft_text();
                    self.want_focus = true;
                }
                if let Some(ord) = actions.branch_at_final {
                    self.branch_current_session(Some(ord));
                }
                if let Some(img) = actions.open_image {
                    self.lightbox_image = Some(img);
                }
                if actions.open_settings {
                    self.open_settings();
                    self.settings_tab = 0;
                }

                // Subtle right-edge turn minimap (shown only for 3+ user turns with room)
                if turn_marks.len() >= 3 && t_rect.width() >= lane_w + 48.0 {
                    let rail_h = (out.inner_rect.height() - 48.0).clamp(80.0, 420.0);
                    let rail_x = t_rect.max.x - 16.0;
                    let rail_y0 = out.inner_rect.center().y - rail_h / 2.0;
                    let n = turn_marks.len();
                    for (ti, (line_idx, preview)) in turn_marks.iter().enumerate() {
                        let frac = if n <= 1 {
                            0.5
                        } else {
                            ti as f32 / (n - 1) as f32
                        };
                        let cy = rail_y0 + frac * rail_h;
                        let hit = egui::Rect::from_center_size(
                            egui::pos2(rail_x, cy),
                            Vec2::new(18.0, 14.0),
                        );
                        let mresp = ui
                            .interact(hit, ui.make_persistent_id(("minimap-tick", ti)), Sense::click())
                            .on_hover_text(format!("Turn {}: {}", ti + 1, preview))
                            .on_hover_cursor(egui::CursorIcon::PointingHand);
                        let tick_w = if mresp.hovered() || mresp.has_focus() { 12.0 } else { 7.0 };
                        let tick_col = if mresp.hovered() || mresp.has_focus() {
                            theme().ink
                        } else {
                            theme().tick
                        };
                        ui.painter().rect_filled(
                            egui::Rect::from_center_size(egui::pos2(rail_x, cy), Vec2::new(tick_w, 2.5)),
                            CornerRadius::same(1),
                            tick_col,
                        );
                        if mresp.has_focus() {
                            focus_ring(ui, hit, theme().r_chip);
                        }
                        if mresp.clicked() {
                            self.scroll_to_line_idx = Some(*line_idx);
                            self.follow = false;
                        }
                    }
                }

                let at_bottom = out.state.unclamped_offset().y + out.inner_rect.height()
                    >= out.content_size.y - 4.0;
                let overflow = out.content_size.y > out.inner_rect.height() + 4.0;
                self.follow = follow;
                if !follow && overflow && !at_bottom {
                    let rect = out.inner_rect;
                    let text = "Scroll to end";
                    let tw = Self::text_w(ui, text, f(T_SMALL));
                    let pw = tw + 46.0;
                    let pos = egui::pos2(rect.center().x - pw / 2.0, rect.max.y - 42.0);
                    let mut want = false;
                    egui::Area::new(egui::Id::unique("jump-bottom"))
                        .order(egui::Order::Foreground)
                        .fixed_pos(pos)
                        .show(ui.ctx(), |ui| {
                            let (r, resp) =
                                ui.allocate_exact_size(Vec2::new(pw, 32.0), Sense::click());
                            let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                            let hovered = resp.hovered() || resp.has_focus();
                            ui.painter().add(
                                egui::epaint::Shadow {
                                    offset: [0, 8],
                                    blur: 20,
                                    spread: 0,
                                    color: theme().shadow,
                                }
                                .as_shape(r, CornerRadius::same(16)),
                            );
                            ui.painter().rect(
                                r,
                                CornerRadius::same(16),
                                if hovered { theme().hover_side } else { theme().raised },
                                Stroke::new(1.0, theme().input_border),
                                egui::StrokeKind::Inside,
                            );
                            paint_top_sheen(ui.painter(), r, 16);
                            stroke_icon(
                                ui.painter(),
                                egui::pos2(r.min.x + 18.0, r.center().y),
                                14.0,
                                Ico::ChevDown,
                                if hovered { theme().ink } else { theme().soft },
                            );
                            ui.painter().text(
                                egui::pos2(r.min.x + 30.0, r.center().y),
                                Align2::LEFT_CENTER,
                                text,
                                f(T_SMALL),
                                if hovered { theme().ink } else { theme().soft },
                            );
                            if resp.has_focus() {
                                focus_ring(ui, r, 15);
                            }
                            if resp.clicked() {
                                want = true;
                            }
                        });
                    if want {
                        self.follow = true;
                    }
                }
            });
    }

    fn draft_project_heading(&mut self, ui: &mut egui::Ui) {
        let project = self
            .active_draft
            .and_then(|id| self.pending_drafts.iter().find(|d| d.id == id))
            .map(|d| d.project.clone())
            .unwrap_or_else(|| self.cfg.workdir.display().to_string());
        let name = project_name(Some(&project));
        let row_w = ui.available_width();
        let lead = "Start a thread in";
        let lead_font = f(24.0);
        let proj_font = fm(24.0);
        let lead_w = Self::text_w(ui, lead, lead_font.clone());
        let name_w = Self::text_w(ui, &name, proj_font.clone());
        let gap = 4.0;
        let chev_w = 18.0;
        let trig_w = 6.0 + name_w + 4.0 + chev_w + 6.0;
        let total = lead_w + gap + trig_w;
        let stacked = total > row_w - 8.0;
        let pad = if stacked { 8.0 } else { 6.0 };
        let inner_gap = if stacked { 6.0 } else { 4.0 };
        let (lead_font_draw, proj_font_draw, chev_size) = if stacked {
            (f(20.0), fm(22.0), 16.0)
        } else {
            (lead_font, proj_font, chev_w)
        };
        let (lead_w_s, trig_w_s) = if stacked {
            let lw = Self::text_w(ui, lead, lead_font_draw.clone());
            let nw = Self::text_w(ui, &name, proj_font_draw.clone());
            (lw, (pad * 2.0 + nw + inner_gap + chev_size).min(row_w))
        } else {
            (lead_w, trig_w)
        };
        let row_h = if stacked { 96.0 } else { 48.0 };
        let (rect, _) = ui.allocate_exact_size(Vec2::new(row_w, row_h), Sense::hover());
        let (lead_pos, trig_min) = if stacked {
            let lead_pos = egui::pos2(rect.center().x - lead_w_s / 2.0, rect.min.y + 18.0);
            let trig_min = egui::pos2(rect.center().x - trig_w_s / 2.0, rect.min.y + 42.0);
            (lead_pos, trig_min)
        } else {
            let x0 = rect.min.x + ((row_w - total) / 2.0).max(0.0);
            let cy = rect.center().y;
            (
                egui::pos2(x0, cy + 1.0),
                egui::pos2(x0 + lead_w + gap, cy - 24.0),
            )
        };
        ui.painter()
            .text(lead_pos, Align2::LEFT_CENTER, lead, lead_font_draw, theme().muted);
        let trig = egui::Rect::from_min_size(trig_min, Vec2::new(trig_w_s, 48.0));
        let cy = trig.center().y;
        let cresp = ui
            .interact(
                trig,
                ui.make_persistent_id("hero-project-chip"),
                Sense::click(),
            )
            .on_hover_text("Switch project")
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        if cresp.hovered() || self.project_picker_open {
            ui.painter().rect(
                trig,
                CornerRadius::same(theme().r_card),
                theme().hover_side,
                Stroke::NONE,
                egui::StrokeKind::Inside,
            );
        }
        if cresp.has_focus() {
            focus_ring(ui, trig, theme().r_card);
        }
        ui.painter().text(
            egui::pos2(trig.min.x + pad, cy),
            Align2::LEFT_CENTER,
            ellipsize(
                ui.ctx(),
                &name,
                proj_font_draw.clone(),
                (trig.width() - pad * 2.0 - chev_size - inner_gap).max(40.0),
            ),
            proj_font_draw,
            theme().ink,
        );
        stroke_icon(
            ui.painter(),
            egui::pos2(trig.max.x - pad - chev_size / 2.0, cy),
            chev_size,
            Ico::ChevDown,
            theme().muted,
        );
        if cresp.clicked() {
            let next_open = !self.project_picker_open;
            self.close_all_popups();
            self.project_picker_open = next_open;
            self.picker_anchor = Some(trig);
            if self.project_picker_open {
                self.picker_query.clear();
                self.picker_sel = 0;
                self.picker_focus = true;
            }
        }
    }

    pub(crate) fn project_picker_popup(&mut self, ctx: &egui::Context) {
        if !self.project_picker_open {
            return;
        }
        let screen = ctx.viewport_rect();
        let w = 400.0f32.min(screen.width() - 48.0);
        let pos = if let Some(a) = self.picker_anchor {
            let x = (a.min.x + a.width() / 2.0 - w / 2.0).clamp(
                screen.min.x + 24.0,
                (screen.max.x - w - 24.0).max(screen.min.x + 24.0),
            );
            let y = (a.max.y + 8.0).min((screen.max.y - 160.0).max(screen.min.y + 72.0));
            egui::pos2(x, y)
        } else {
            egui::pos2(
                screen.center().x - w / 2.0,
                (screen.center().y - 60.0).max(72.0),
            )
        };
        let list_max_h = (screen.max.y - pos.y - 130.0).clamp(110.0, 320.0);
        let current = self.cfg.workdir.display().to_string();
        let all_projects = self.projects.clone();
        let q = self.picker_query.trim().to_lowercase();
        let projects: Vec<String> = all_projects
            .iter()
            .filter(|p| {
                q.is_empty()
                    || p.to_lowercase().contains(&q)
                    || project_name(Some(p)).to_lowercase().contains(&q)
            })
            .cloned()
            .collect();
        let mut pick: Option<String> = None;
        let mut add = false;
        let area = egui::Area::new(egui::Id::unique("project-picker"))
            .order(egui::Order::Foreground)
            .fixed_pos(pos)
            .show(ctx, |ui| {
                let card = Frame::new()
                    .fill(theme().raised)
                    .stroke(Stroke::new(1.0, theme().input_border))
                    .corner_radius(CornerRadius::same(theme().r_card))
                    .inner_margin(Margin::same(8))
                    .shadow(egui::epaint::Shadow {
                        offset: [0, 16],
                        blur: 36,
                        spread: 0,
                        color: theme().shadow,
                    })
                    .show(ui, |ui| {
                        ui.set_width(w - 16.0);
                        ui.add_space(2.0);
                        let (srect, _) = ui.allocate_exact_size(
                            Vec2::new(ui.available_width(), 40.0),
                            Sense::hover(),
                        );
                        let qid = ui.make_persistent_id("picker-search");
                        let sfoc = ui.memory(|m| m.has_focus(qid));
                        ui.painter().line_segment(
                            [
                                egui::pos2(srect.min.x + 6.0, srect.max.y - 1.0),
                                egui::pos2(srect.max.x - 6.0, srect.max.y - 1.0),
                            ],
                            Stroke::new(1.0, if sfoc { theme().link } else { theme().hair }),
                        );
                        stroke_icon(
                            ui.painter(),
                            egui::pos2(srect.min.x + 14.0, srect.center().y),
                            18.0,
                            Ico::Search,
                            theme().muted,
                        );
                        let te_rect = egui::Rect::from_min_max(
                            egui::pos2(srect.min.x + 36.0, srect.min.y),
                            egui::pos2(srect.max.x - 10.0, srect.max.y),
                        );
                        let search_resp = ui
                            .scope_builder(
                                egui::UiBuilder::new()
                                    .max_rect(te_rect)
                                    .layout(Layout::left_to_right(Align::Center)),
                                |ui| {
                                    ui.add(
                                        egui::TextEdit::singleline(&mut self.picker_query)
                                            .id(qid)
                                            .hint_text(
                                                RichText::new("Search projects")
                                                    .font(f(T_SMALL))
                                                    .color(theme().faint),
                                            )
                                            .font(f(T_SMALL))
                                            .text_color(theme().ink)
                                            .frame(Frame::NONE)
                                            .desired_width(te_rect.width()),
                                    )
                                },
                            )
                            .inner;
                        if self.picker_focus {
                            search_resp.request_focus();
                            self.picker_focus = false;
                        }
                        if search_resp.changed() {
                            self.picker_sel = 0;
                        }
                        ui.add_space(4.0);
                        let sel_clamped = if projects.is_empty() {
                            0
                        } else {
                            self.picker_sel.min(projects.len() - 1)
                        };
                        let (up, down, enter) = ui.ctx().input_mut(|i| {
                            (
                                i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp),
                                i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown),
                                i.consume_key(egui::Modifiers::NONE, egui::Key::Enter),
                            )
                        });
                        if !projects.is_empty() {
                            if up {
                                self.picker_sel = if sel_clamped == 0 {
                                    projects.len() - 1
                                } else {
                                    sel_clamped - 1
                                };
                            }
                            if down {
                                self.picker_sel = (sel_clamped + 1) % projects.len();
                            }
                            if enter {
                                pick = Some(projects[sel_clamped].clone());
                            }
                        }
                        let sel_clamped = if projects.is_empty() {
                            0
                        } else {
                            self.picker_sel.min(projects.len() - 1)
                        };
                        egui::ScrollArea::vertical()
                            .id_salt("picker-list-scroll")
                            .auto_shrink([false, true])
                            .max_height(list_max_h)
                            .show(ui, |ui| {
                                for (pi, p) in projects.iter().enumerate() {
                                    let name = project_name(Some(p));
                                    let is_cur = p == &current;
                                    let (rect, presp) = ui.allocate_exact_size(
                                        Vec2::new(ui.available_width(), 54.0),
                                        Sense::click(),
                                    );
                                    let hovered = presp.hovered();
                                    let is_sel = pi == sel_clamped;
                                    if hovered || is_sel || is_cur {
                                        ui.painter().rect_filled(
                                            rect,
                                            CornerRadius::same(theme().r_ctrl),
                                            if is_sel {
                                                theme().sel_side
                                            } else {
                                                theme().hover_side
                                            },
                                        );
                                    }
                                    if is_sel && (up || down) {
                                        ui.scroll_to_rect(rect, None);
                                    }
                                    let cy = rect.center().y;
                                    let tile = egui::Rect::from_min_size(
                                        egui::pos2(rect.min.x + 10.0, cy - 12.0),
                                        Vec2::splat(24.0),
                                    );
                                    paint_monogram_tile(ui.painter(), tile, &name, T_MONOGRAM, theme().r_ctrl);
                                    ui.painter().text(
                                        egui::pos2(rect.min.x + 44.0, cy - 9.0),
                                        Align2::LEFT_CENTER,
                                        ellipsize(ui.ctx(), &name, fm(T_SMALL), rect.width() - 76.0),
                                        fm(T_SMALL),
                                        theme().ink,
                                    );
                                    ui.painter().text(
                                        egui::pos2(rect.min.x + 44.0, cy + 12.0),
                                        Align2::LEFT_CENTER,
                                        ellipsize(ui.ctx(), p, f(T_MICRO), rect.width() - 76.0),
                                        f(T_MICRO),
                                        theme().muted,
                                    );
                                    if is_cur {
                                        stroke_icon(
                                            ui.painter(),
                                            egui::pos2(rect.max.x - 18.0, cy),
                                            15.0,
                                            Ico::Check,
                                            theme().link_prose,
                                        );
                                    }
                                    if presp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                        pick = Some(p.clone());
                                    }
                                }
                            });
                        if projects.is_empty() {
                            ui.add_space(10.0);
                            ui.horizontal(|ui| {
                                ui.add_space(12.0);
                                ui.label(
                                    RichText::new("No matching projects")
                                        .font(f(T_SMALL))
                                        .color(theme().muted),
                                );
                            });
                            ui.add_space(10.0);
                        }
                        ui.add_space(6.0);
                        let (div, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
                        ui.painter().rect_filled(div, CornerRadius::ZERO, theme().hair);
                        ui.add_space(6.0);
                        let (rect, aresp) = ui.allocate_exact_size(
                            Vec2::new(ui.available_width(), 44.0),
                            Sense::click(),
                        );
                        let hovered = aresp.hovered() || aresp.has_focus();
                        if hovered {
                            ui.painter().rect(
                                rect,
                                CornerRadius::same(theme().r_ctrl),
                                theme().hover_side,
                                Stroke::NONE,
                                egui::StrokeKind::Inside,
                            );
                        }
                        if aresp.has_focus() {
                            focus_ring(ui, rect, theme().r_ctrl);
                        }
                        stroke_icon(
                            ui.painter(),
                            egui::pos2(rect.min.x + 22.0, rect.center().y),
                            18.0,
                            Ico::FolderPlus,
                            if hovered { theme().ink } else { theme().muted },
                        );
                        ui.painter().text(
                            egui::pos2(rect.min.x + 44.0, rect.center().y),
                            Align2::LEFT_CENTER,
                            "Add project…",
                            fm(T_SMALL),
                            if hovered { theme().ink } else { theme().soft },
                        );
                        if aresp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                            add = true;
                        }
                    });
                paint_top_sheen(ui.painter(), card.response.rect, theme().r_card);
            });
        if let Some(p) = pick {
            self.save_current_input();
            if self.active_draft.is_some() {
                if let Some(id) = self.active_draft {
                    if let Some(d) = self.pending_drafts.iter_mut().find(|d| d.id == id) {
                        d.project = p.clone();
                    }
                    self.mark_drafts_dirty();
                }
                self.cfg.workdir = PathBuf::from(&p);
                self.default_project = p.clone();
                ensure_project(&mut self.projects, &p);
                self.expanded_projects.insert(p.clone());
                self.clear_project_caches();
                self.open_file = None;
                self.save_settings_live();
                self.want_focus = true;
            } else {
                let _ = self.open_new_thread(&p);
            }
            self.project_picker_open = false;
        } else if add {
            self.project_picker_open = false;
            self.open_add_project(AddProjectOrigin::ProjectPicker);
        }
        let card_rect = area.response.rect;
        if ctx.input(|i| i.pointer.any_pressed()) {
            if let Some(p) = ctx.input(|i| i.pointer.interact_pos()) {
                let on_anchor = self
                    .picker_anchor
                    .map(|a| a.contains(p))
                    .unwrap_or(false);
                if !card_rect.contains(p) && !on_anchor {
                    self.project_picker_open = false;
                }
            }
        }
    }
}
