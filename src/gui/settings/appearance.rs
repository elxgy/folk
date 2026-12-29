// Settings: Appearance page (Dark/Light mode, dual-mode theme swatch grid, custom themes, UI scale, chat width, density).
use crate::gui::theme::*;
use crate::gui::ui_kit;
use crate::gui::FolkApp;
use eframe::egui::{self, Align2, CornerRadius, Frame, Margin, RichText, Sense, Vec2};
use std::fs;

impl FolkApp {
    pub(super) fn settings_page_appearance(&mut self, ui: &mut egui::Ui) {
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
            .find(|(_, v)| (self.theme_ui.ui_scale - *v).abs() < 0.02)
            .map(|(_, v)| *v);
        let cur_w = WIDTHS
            .iter()
            .find(|(_, v)| (self.theme_ui.chat_max_w - *v).abs() < 10.0)
            .map(|(_, v)| *v);
        let mut picked_mode: Option<Appearance> = None;
        let mut picked_theme_id: Option<String> = None;
        let mut open_themes_dir = false;
        let mut reload_themes = false;
        let mut picked_scale = None;
        let mut picked_w = None;
        let mut picked_density = None;

        let cur_appearance = self.theme_ui.appearance;
        let cur_theme_id = self.theme_ui.theme_id.clone();
        let themes_snapshot = self.theme_ui.themes.clone();
        let active_t = theme();

        ui_kit::section_card(ui, "Theme", "", |ui| {
            picked_mode = Self::s_row(
                ui,
                "Appearance",
                "Switch between dark and light palettes",
                148.0,
                |ui| {
                    ui_kit::chip_flow(
                        ui,
                        "appearance-mode",
                        &MODES,
                        Some(cur_appearance),
                        148.0,
                        true,
                    )
                },
            );
            ui_kit::hairline(ui, 0.0);
            let (ct_alpha, ct_need_scroll) = Self::settings_jump_check(ui, "Color theme");
            let ct_bg_slot = ui.painter().add(egui::Shape::Noop);
            let ct_fr = Frame::new()
                .inner_margin(Margin::symmetric(0, 12))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(
                        RichText::new("Color theme")
                            .font(fm(T_UI))
                            .color(active_t.ink),
                    );
                    ui.add_space(2.0);
                    ui.label(
                        RichText::new(
                            "Built-in dual-mode themes derived from your workspace palette",
                        )
                        .font(f(T_MICRO))
                        .color(active_t.muted),
                    );
                    ui.add_space(10.0);
                    let grid_w = ui.available_width().max(260.0);
                    let gap = 10.0;
                    let cols = if grid_w >= 460.0 { 2usize } else { 1usize };
                    let card_w =
                        (grid_w - gap * (cols.saturating_sub(1) as f32)) / (cols as f32);
                    let card_h = 86.0;
                    for (row_i, chunk) in themes_snapshot.chunks(cols).enumerate() {
                        if row_i > 0 {
                            ui.add_space(gap);
                        }
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing = Vec2::new(gap, 0.0);
                            for ti in chunk {
                                let preview = ti.for_appearance(cur_appearance);
                                let is_selected = ti.id == cur_theme_id;
                                let (rect, _) = ui.allocate_exact_size(
                                    Vec2::new(card_w, card_h),
                                    Sense::hover(),
                                );
                                let resp = ui
                                    .interact(
                                        rect,
                                        ui.make_persistent_id(("theme-card", &ti.id)),
                                        Sense::click(),
                                    )
                                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                                let hovered = resp.hovered() || resp.has_focus();
                                ui.painter().rect_filled(
                                    rect,
                                    CornerRadius::same(active_t.r_card),
                                    if is_selected {
                                        active_t.sel_side
                                    } else if hovered {
                                        active_t.hover_side
                                    } else {
                                        active_t.bg
                                    },
                                );
                                if resp.has_focus() {
                                    ui_kit::focus_ring(ui, rect, active_t.r_card);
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
                                ui.painter().rect_filled(
                                    card_band,
                                    CornerRadius::same(active_t.r_chip.min(4)),
                                    preview.raised,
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
                                // Title + subtitle
                                let title = if ti.is_custom {
                                    format!("{} · Custom", ti.display_name(cur_appearance))
                                } else {
                                    ti.display_name(cur_appearance).to_string()
                                };
                                let right_res = if is_selected { 40.0 } else { 24.0 };
                                ui.painter().text(
                                    egui::pos2(rect.min.x + 12.0, rect.min.y + 54.0),
                                    Align2::LEFT_CENTER,
                                    ellipsize(
                                        ui.ctx(),
                                        &title,
                                        fm(T_SMALL),
                                        (rect.width() - right_res).max(60.0),
                                    ),
                                    fm(T_SMALL),
                                    active_t.ink,
                                );
                                ui.painter().text(
                                    egui::pos2(rect.min.x + 12.0, rect.min.y + 72.0),
                                    Align2::LEFT_CENTER,
                                    ellipsize(
                                        ui.ctx(),
                                        &ti.subtitle,
                                        f(T_MICRO),
                                        (rect.width() - 24.0).max(60.0),
                                    ),
                                    f(T_MICRO),
                                    active_t.muted,
                                );
                                if is_selected {
                                    stroke_icon(
                                        ui.painter(),
                                        egui::pos2(rect.max.x - 18.0, rect.min.y + 54.0),
                                        15.0,
                                        Ico::Check,
                                        active_t.link_prose,
                                    );
                                }
                                if resp.clicked() {
                                    picked_theme_id = Some(ti.id.clone());
                                }
                            }
                        });
                    }
                });
            if ct_alpha > 0.01 {
                let hl = ct_fr.response.rect.expand2(Vec2::new(10.0, -2.0));
                ui.painter().set(
                    ct_bg_slot,
                    egui::Shape::rect_filled(
                        hl,
                        CornerRadius::same(active_t.r_ctrl),
                        with_alpha(active_t.link, (ct_alpha * 34.0) as u8),
                    ),
                );
                if ct_need_scroll {
                    Self::mark_settings_jump_scrolled(ui, ct_fr.response.rect);
                }
            }
            ui_kit::hairline(ui, 0.0);
            Self::s_row(
                ui,
                "Custom themes",
                "Drop JSON files in ~/.folk/themes",
                220.0,
                |ui| {
                    if ui_kit::button(ui, "reload-themes", "Reload", Some(Ico::Refresh), false) {
                        reload_themes = true;
                    }
                    ui.add_space(6.0);
                    if ui_kit::button(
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

        ui_kit::section_card(ui, "Interface", "", |ui| {
            let aw = ui.available_width();
            let scale_w = 400.0_f32.min((aw * 0.56).max(150.0));
            let width_w = 300.0_f32.min((aw * 0.50).max(150.0));
            let dens_w = 260.0_f32.min((aw * 0.46).max(140.0));
            picked_scale = Self::s_row(ui, "UI scale", "", scale_w, |ui| {
                let cw = ui.available_width().min(scale_w);
                ui_kit::chip_flow(ui, "ui-scale", &SCALES, cur_scale, cw, true)
            });
            ui_kit::hairline(ui, 0.0);
            picked_w = Self::s_row(ui, "Chat width", "Max transcript lane width", width_w, |ui| {
                let cw = ui.available_width().min(width_w);
                ui_kit::chip_flow(ui, "chat-w", &WIDTHS, cur_w, cw, true)
            });
            ui_kit::hairline(ui, 0.0);
            picked_density =
                Self::s_row(ui, "Density", "Vertical spacing in chat", dens_w, |ui| {
                    let cw = ui.available_width().min(dens_w);
                    ui_kit::chip_flow(
                        ui,
                        "density",
                        &DENSITY,
                        Some(self.theme_ui.density_compact),
                        cw,
                        true,
                    )
                });
        });

        if let Some(m) = picked_mode {
            if m != self.theme_ui.appearance {
                let id = self.theme_ui.theme_id.clone();
                self.apply_theme(ui.ctx(), &id, m, true);
            }
        }
        if let Some(id) = picked_theme_id {
            if id != self.theme_ui.theme_id {
                let app = self.theme_ui.appearance;
                self.apply_theme(ui.ctx(), &id, app, true);
            }
        }
        if reload_themes {
            self.theme_ui.themes = all_themes();
            let id = self.theme_ui.theme_id.clone();
            let app = self.theme_ui.appearance;
            self.apply_theme(ui.ctx(), &id, app, false);
            let custom_n = self.theme_ui.themes.iter().filter(|t| t.is_custom).count();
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
            if (v - self.theme_ui.ui_scale).abs() > 0.001 {
                self.theme_ui.ui_scale = v;
                ui.ctx().set_zoom_factor(v);
                self.save_settings_live();
            }
        }
        if let Some(w) = picked_w {
            if (w - self.theme_ui.chat_max_w).abs() > 1.0 {
                self.theme_ui.chat_max_w = w;
                self.save_settings_live();
            }
        }
        if let Some(d) = picked_density {
            if d != self.theme_ui.density_compact {
                self.theme_ui.density_compact = d;
                self.save_settings_live();
            }
        }
    }
}
