// Floating bounded /slash command and @file mention autocomplete popovers anchored to the composer.
use crate::gui::theme::*;
use crate::gui::ui_kit;
use crate::gui::FolkApp;
use eframe::egui::{self, Align2, CornerRadius, Frame, Margin, Sense, Vec2};

pub(crate) struct ComposerPopupResult {
    pub(crate) picked_slash: Option<String>,
    pub(crate) picked_mention: Option<String>,
}

impl FolkApp {
    /// Floating bounded `/slash` and `@mention` popovers anchored directly to the composer card.
    /// Computes exact deterministic height with `constrain(false)` + `sync_area_size_discard`
    /// so filtering never leaves a mid-air gap or jumps across frames.
    pub(crate) fn render_composer_popups(
        &mut self,
        ui: &mut egui::Ui,
        composer_rect: egui::Rect,
        slash_matches: &[(String, String)],
        mention_matches: &[String],
        slash_nav_moved: bool,
        mention_nav_moved: bool,
    ) -> ComposerPopupResult {
        let mut res = ComposerPopupResult {
            picked_slash: None,
            picked_mention: None,
        };
        let show_slash = !slash_matches.is_empty();
        let show_mention = !show_slash && !mention_matches.is_empty();
        if !show_slash && !show_mention {
            return res;
        }
        let screen = ui.ctx().viewport_rect();
        let popup_w = composer_rect
            .width()
            .clamp(240.0, (screen.width() - 32.0).max(240.0));
        let inner_w = (popup_w - 12.0).max(160.0);
        let space_above = (composer_rect.min.y - screen.min.y - 64.0).max(0.0);
        let space_below = (screen.max.y - composer_rect.max.y - 16.0).max(0.0);
        let open_above = space_above >= 180.0 || space_above >= space_below;
        let row_count = if show_slash {
            slash_matches.len()
        } else {
            mention_matches.len()
        };
        let max_h = if open_above {
            space_above.clamp(120.0, 490.0)
        } else {
            space_below.clamp(120.0, 490.0)
        };
        let rows_h = if row_count == 0 {
            0.0
        } else {
            row_count as f32 * 32.0 + (row_count - 1) as f32 * 2.0
        };
        let scroll_h = rows_h.min(max_h);
        let need_scroll = rows_h > max_h;
        let card_h = scroll_h + 10.0; // 5px top + 5px bottom margin
        let pos = if open_above {
            egui::pos2(
                composer_rect.min.x,
                (composer_rect.min.y - 6.0 - card_h).max(screen.min.y + 8.0),
            )
        } else {
            egui::pos2(composer_rect.min.x, composer_rect.max.y + 6.0)
        };
        let mut popup_rect: Option<egui::Rect> = None;

        if show_slash {
            let sel = self.composer.slash_sel.min(slash_matches.len() - 1);
            let max_cmd_w = slash_matches
                .iter()
                .map(|(cmd, _)| measure_text_w(ui, cmd, fm(T_MICRO)))
                .fold(0.0_f32, f32::max);
            let cmd_col_w = (max_cmd_w + 22.0).clamp(104.0, (inner_w * 0.40).max(104.0));
            let slash_area_id = egui::Id::unique("composer-slash-popup");
            let a = egui::Area::new(slash_area_id)
                .order(egui::Order::Foreground)
                .constrain(false)
                .fade_in(false)
                .fixed_pos(pos)
                .show(ui.ctx(), |ui| {
                    let card = Frame::new()
                        .fill(theme().raised)
                        .corner_radius(CornerRadius::same(theme().r_card))
                        .inner_margin(Margin::same(5))
                        .shadow(popup_shadow(theme()))
                        .show(ui, |ui| {
                            ui.set_width(inner_w);
                            ui.set_max_width(inner_w);
                            ui.spacing_mut().item_spacing = Vec2::new(0.0, 2.0);
                            let mut draw_rows = |ui: &mut egui::Ui, rw: f32| {
                                ui.set_width(rw);
                                ui.set_max_width(rw);
                                ui.spacing_mut().item_spacing = Vec2::new(0.0, 2.0);
                                for (idx, (cmd, desc)) in slash_matches.iter().enumerate() {
                                    let (r, resp) =
                                        ui.allocate_exact_size(Vec2::new(rw, 32.0), Sense::click());
                                    if need_scroll && idx == sel && slash_nav_moved {
                                        ui.scroll_to_rect(r, None);
                                    }
                                    if idx == sel || resp.hovered() || resp.has_focus() {
                                        ui.painter().rect_filled(
                                            r,
                                            CornerRadius::same(theme().r_ctrl),
                                            if idx == sel {
                                                theme().sel_side
                                            } else {
                                                theme().hover_side
                                            },
                                        );
                                    }
                                    if resp.has_focus() {
                                        focus_ring(ui, r, theme().r_ctrl);
                                    }
                                    let shown_cmd = ellipsize(
                                        ui.ctx(),
                                        cmd,
                                        fm(T_MICRO),
                                        (cmd_col_w - 16.0).max(40.0),
                                    );
                                    ui.painter().text(
                                        egui::pos2(r.min.x + 10.0, r.center().y),
                                        Align2::LEFT_CENTER,
                                        shown_cmd,
                                        fm(T_MICRO),
                                        theme().ink,
                                    );
                                    let desc_max = (rw - cmd_col_w - 12.0).max(40.0);
                                    ui.painter().text(
                                        egui::pos2(r.min.x + cmd_col_w, r.center().y),
                                        Align2::LEFT_CENTER,
                                        ellipsize(ui.ctx(), desc, f(T_MICRO), desc_max),
                                        f(T_MICRO),
                                        theme().muted,
                                    );
                                    if resp
                                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                                        .clicked()
                                    {
                                        res.picked_slash = Some(cmd.clone());
                                    }
                                }
                            };
                            if need_scroll {
                                egui::ScrollArea::vertical()
                                    .id_salt("slash-popup-scroll")
                                    .auto_shrink([false, false])
                                    .min_scrolled_height(scroll_h)
                                    .max_height(scroll_h)
                                    .scroll_bar_visibility(
                                        egui::containers::scroll_area::ScrollBarVisibility::VisibleWhenNeeded,
                                    )
                                    .show(ui, |ui| draw_rows(ui, (inner_w - 10.0).max(140.0)));
                            } else {
                                draw_rows(ui, inner_w);
                            }
                        });
                    ui_kit::paint_top_sheen(ui.painter(), card.response.rect, theme().r_card);
                });
            sync_area_size_discard(ui.ctx(), slash_area_id, a.response.rect, "composer-slash");
            popup_rect = Some(a.response.rect);
        } else if show_mention {
            let sel = self.composer.mention_sel.min(mention_matches.len() - 1);
            let mention_area_id = egui::Id::unique("composer-mention-popup");
            let a = egui::Area::new(mention_area_id)
                .order(egui::Order::Foreground)
                .constrain(false)
                .fade_in(false)
                .fixed_pos(pos)
                .show(ui.ctx(), |ui| {
                    let card = Frame::new()
                        .fill(theme().raised)
                        .corner_radius(CornerRadius::same(theme().r_card))
                        .inner_margin(Margin::same(5))
                        .shadow(popup_shadow(theme()))
                        .show(ui, |ui| {
                            ui.set_width(inner_w);
                            ui.set_max_width(inner_w);
                            ui.spacing_mut().item_spacing = Vec2::new(0.0, 2.0);
                            let mut draw_rows = |ui: &mut egui::Ui, rw: f32| {
                                ui.set_width(rw);
                                ui.set_max_width(rw);
                                ui.spacing_mut().item_spacing = Vec2::new(0.0, 2.0);
                                for (idx, rel) in mention_matches.iter().enumerate() {
                                    let (r, resp) =
                                        ui.allocate_exact_size(Vec2::new(rw, 32.0), Sense::click());
                                    if need_scroll && idx == sel && mention_nav_moved {
                                        ui.scroll_to_rect(r, None);
                                    }
                                    if idx == sel || resp.hovered() || resp.has_focus() {
                                        ui.painter().rect_filled(
                                            r,
                                            CornerRadius::same(theme().r_ctrl),
                                            if idx == sel {
                                                theme().sel_side
                                            } else {
                                                theme().hover_side
                                            },
                                        );
                                    }
                                    if resp.has_focus() {
                                        focus_ring(ui, r, theme().r_ctrl);
                                    }
                                    stroke_icon(
                                        ui.painter(),
                                        egui::pos2(r.min.x + 15.0, r.center().y),
                                        16.0,
                                        Ico::FileText,
                                        theme().muted,
                                    );
                                    let rmax = (rw - 40.0).max(40.0);
                                    ui.painter().text(
                                        egui::pos2(r.min.x + 32.0, r.center().y),
                                        Align2::LEFT_CENTER,
                                        ellipsize(ui.ctx(), rel, f(T_MICRO), rmax),
                                        f(T_MICRO),
                                        if idx == sel || resp.hovered() || resp.has_focus() {
                                            theme().ink
                                        } else {
                                            theme().soft
                                        },
                                    );
                                    if resp
                                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                                        .clicked()
                                    {
                                        res.picked_mention = Some(rel.clone());
                                    }
                                }
                            };
                            if need_scroll {
                                egui::ScrollArea::vertical()
                                    .id_salt("mention-popup-scroll")
                                    .auto_shrink([false, false])
                                    .min_scrolled_height(scroll_h)
                                    .max_height(scroll_h)
                                    .scroll_bar_visibility(
                                        egui::containers::scroll_area::ScrollBarVisibility::VisibleWhenNeeded,
                                    )
                                    .show(ui, |ui| draw_rows(ui, (inner_w - 10.0).max(140.0)));
                            } else {
                                draw_rows(ui, inner_w);
                            }
                        });
                    ui_kit::paint_top_sheen(ui.painter(), card.response.rect, theme().r_card);
                });
            sync_area_size_discard(
                ui.ctx(),
                mention_area_id,
                a.response.rect,
                "composer-mention",
            );
            popup_rect = Some(a.response.rect);
        }

        if let Some(pr) = popup_rect {
            let clicked_out = ui.ctx().input(|i| {
                i.pointer.any_pressed()
                    && i.pointer
                        .interact_pos()
                        .or_else(|| i.pointer.press_origin())
                        .map(|p| !pr.contains(p) && !composer_rect.contains(p))
                        .unwrap_or(false)
            });
            if clicked_out {
                self.composer.popup_dismissed_for = Some(self.composer.input.clone());
            }
        }
        res
    }
}
