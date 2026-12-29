// Modals & overlays: command palette (Ctrl+K), Add Project, New/Edit Widget, Commit, thread/undo dialogs, lightbox, and toast.
mod add_project;
mod commit;
mod dialogs;
pub(crate) mod goal;
pub(in crate::gui) mod new_widget;
mod palette;
pub(crate) mod widget_agent;

use crate::gui::theme::*;
use crate::gui::ui_kit::focus_ring;
use crate::gui::FolkApp;
use eframe::egui::{self, Align, CornerRadius, Frame, Layout, Margin, Sense, Vec2};

impl FolkApp {
    pub(crate) fn toast_overlay(&mut self, ctx: &egui::Context) {
        let fade = std::time::Duration::from_millis(300);
        let mut keep = Vec::with_capacity(self.toasts.len());
        let mut soonest: Option<std::time::Duration> = None;
        let mut animating = false;
        let now = std::time::Instant::now();
        for entry in self.toasts.drain(..) {
            let hold = std::time::Duration::from_millis(if entry.is_error { 4500 } else { 2600 });
            let elapsed = now.saturating_duration_since(entry.at);
            if elapsed < hold + fade {
                keep.push((entry, elapsed, hold));
            }
        }
        if keep.is_empty() {
            return;
        }

        let screen = ctx.viewport_rect();
        let modal_open = self.any_modal_open
            || self.settings.open
            || self.add_project.open
            || self.palette.open
            || self.widget_editor.open
            || self.dialogs.widget_agent_request.is_some()
            || self.dialogs.goal_modal.is_some()
            || self.dialogs.rename_target.is_some()
            || self.dialogs.confirm_delete.is_some()
            || self.dialogs.confirm_undo.is_some()
            || self.dialogs.confirm_revert.is_some()
            || self.commit.open
            || self.lightbox_image.is_some();

        // T3-style top-right placement below the 56px header so toasts never collide
        // with the composer dock, send button, git footer, or right workspace panel.
        let right_edge = if !modal_open
            && self.rp.left.is_finite()
            && self.rp.left > screen.min.x + 260.0
            && self.rp.left < screen.max.x
        {
            self.rp.left - 16.0
        } else {
            screen.max.x - 16.0
        };
        let avail_span = if modal_open {
            screen.width() - 32.0
        } else {
            right_edge - (screen.min.x + 16.0)
        };
        let max_toast_w = avail_span
            .min(360.0)
            .max(160.0)
            .min((screen.width() - 24.0).max(120.0));
        let t = theme();

        // Pre-measure every toast galley so widths, heights, icon alignment, and stack
        // anchoring are 100% deterministic on Frame 0 (zero pivot jump or vertical drift).
        let pad_x = 12.0_f32;
        let pad_y = 9.0_f32;
        let lead_slot = 22.0_f32; // 15px icon + 7px gap
        let btn_sz = 22.0_f32;
        let btn_gap = 4.0_f32;

        struct MeasuredToast {
            card_w: f32,
            inner_w: f32,
            row_h: f32,
            top_pad: f32,
            first_line_h: f32,
            galley: std::sync::Arc<egui::Galley>,
            alpha: f32,
        }

        let mut measured = Vec::with_capacity(keep.len());
        let mut stack_w = 0.0_f32;
        for (entry, elapsed, hold) in &keep {
            let alpha = if *elapsed < *hold {
                1.0
            } else {
                animating = true;
                (1.0 - (*elapsed - *hold).as_secs_f32() / fade.as_secs_f32()).clamp(0.0, 1.0)
            };
            if *elapsed < *hold {
                let rem = hold.saturating_sub(*elapsed);
                soonest = Some(soonest.map_or(rem, |w| w.min(rem)));
            }
            let a = (alpha * 255.0).round() as u8;
            let fg = with_alpha(t.ink, a);
            let actions_w = if entry.is_error {
                8.0 + btn_sz * 2.0 + btn_gap
            } else {
                8.0 + btn_sz
            };
            let msg_max_w = (max_toast_w - pad_x * 2.0 - lead_slot - actions_w).max(96.0);
            let galley = ctx.fonts_mut(|fv| {
                fv.layout(entry.msg.clone(), f(T_SMALL), fg, msg_max_w)
            });
            let g_sz = galley.size();
            let first_line_h = galley
                .rows
                .first()
                .map(|r| r.height())
                .unwrap_or(18.0)
                .max(15.0);
            let single_line = galley.rows.len() <= 1;
            // For multi-line toasts, pad the top by half the (btn_sz - first_line_h) delta so
            // the leading icon, the first line of text, and the 22px Copy/X buttons share the
            // exact same vertical center with zero clamping offset.
            let top_pad = if single_line {
                0.0
            } else {
                ((btn_sz - first_line_h) * 0.5).max(0.0)
            };
            let inner_w = (lead_slot + g_sz.x.ceil().min(msg_max_w) + actions_w)
                .clamp(92.0, (max_toast_w - pad_x * 2.0).max(92.0));
            let card_w = inner_w + pad_x * 2.0;
            let row_h = (g_sz.y.ceil() + top_pad).max(btn_sz);
            stack_w = stack_w.max(card_w);
            measured.push(MeasuredToast {
                card_w,
                inner_w,
                row_h,
                top_pad,
                first_line_h,
                galley,
                alpha,
            });
        }

        let area_x = if modal_open {
            (screen.center().x - stack_w * 0.5).clamp(
                screen.min.x + 12.0,
                (screen.max.x - stack_w - 12.0).max(screen.min.x + 12.0),
            )
        } else {
            (right_edge - stack_w).clamp(
                screen.min.x + 12.0,
                (screen.max.x - stack_w - 12.0).max(screen.min.x + 12.0),
            )
        };
        let area_y = if modal_open {
            screen.min.y + 18.0
        } else {
            screen.min.y + 64.0
        };

        let mut dismiss_idx: Option<usize> = None;
        let mut hovered_idx: Option<usize> = None;
        let mut copy_msg: Option<String> = None;
        let stack_align = if modal_open {
            Align::Center
        } else {
            Align::Max
        };

        let area_id = egui::Id::unique("folk-toast");
        egui::Area::new(area_id)
            .order(egui::Order::Tooltip)
            .constrain_to(screen)
            .fade_in(false)
            .fixed_pos(egui::pos2(area_x, area_y))
            .show(ctx, |ui| {
                ui.set_width(stack_w);
                ui.with_layout(Layout::top_down(stack_align), |ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(0.0, 8.0);
                    for (idx, ((entry, _, _), m)) in keep.iter().zip(measured.into_iter()).enumerate()
                    {
                        let a = (m.alpha * 255.0).round() as u8;
                        let bg = with_alpha(if entry.is_error { t.err_bg } else { t.raised }, a);
                        let fg = with_alpha(t.ink, a);
                        let muted = with_alpha(t.muted, a);
                        let mut sh = toast_shadow(t);
                        sh.color = with_alpha(
                            t.shadow,
                            (m.alpha * (t.shadow.a() as f32)).round() as u8,
                        );
                        let fr = Frame::new()
                            .fill(bg)
                            .corner_radius(CornerRadius::same(t.r_card))
                            .inner_margin(Margin::symmetric(pad_x as i8, pad_y as i8))
                            .shadow(sh)
                            .show(ui, |ui| {
                                ui.set_width(m.inner_w);
                                let (rect, _) = ui.allocate_exact_size(
                                    Vec2::new(m.inner_w, m.row_h),
                                    Sense::hover(),
                                );
                                let single_line = m.galley.rows.len() <= 1;
                                let text_top = if single_line {
                                    rect.center().y - m.galley.size().y * 0.5
                                } else {
                                    rect.top() + m.top_pad
                                };
                                // Align icon & trailing action buttons strictly with the first line center.
                                let line_cy = if single_line {
                                    rect.center().y
                                } else {
                                    text_top + m.first_line_h * 0.5
                                };

                                // Leading semantic icon
                                let (ico, icol) = if entry.is_error {
                                    (Ico::X, with_alpha(t.red, a))
                                } else {
                                    (Ico::Check, with_alpha(t.ok, a))
                                };
                                stroke_icon(
                                    ui.painter(),
                                    egui::pos2(rect.left() + 7.5, line_cy),
                                    14.5,
                                    ico,
                                    icol,
                                );

                                // Message galley
                                ui.painter().galley(
                                    egui::pos2(rect.left() + lead_slot, text_top),
                                    m.galley,
                                    fg,
                                );

                                // Trailing Dismiss (X) flush to right edge
                                let xr = egui::Rect::from_center_size(
                                    egui::pos2(rect.right() - btn_sz * 0.5, line_cy),
                                    Vec2::splat(btn_sz),
                                );
                                let xresp = ui
                                    .interact(
                                        xr,
                                        ui.make_persistent_id(("toast-dismiss", idx)),
                                        Sense::click(),
                                    )
                                    .on_hover_text("Dismiss")
                                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                                let x_act = xresp.hovered() || xresp.has_focus();
                                if x_act {
                                    ui.painter().rect_filled(
                                        xr,
                                        CornerRadius::same(t.r_chip),
                                        with_alpha(t.hover_side, a),
                                    );
                                }
                                stroke_icon(
                                    ui.painter(),
                                    xr.center(),
                                    13.0,
                                    Ico::X,
                                    if x_act { fg } else { muted },
                                );
                                if xresp.has_focus() {
                                    focus_ring(ui, xr, t.r_chip);
                                }
                                if xresp.clicked() {
                                    dismiss_idx = Some(idx);
                                }

                                // Optional Copy button to the left of X for error toasts
                                if entry.is_error {
                                    let cp_r = egui::Rect::from_center_size(
                                        egui::pos2(xr.left() - btn_gap - btn_sz * 0.5, line_cy),
                                        Vec2::splat(btn_sz),
                                    );
                                    let cp_resp = ui
                                        .interact(
                                            cp_r,
                                            ui.make_persistent_id(("toast-copy", idx)),
                                            Sense::click(),
                                        )
                                        .on_hover_text("Copy error")
                                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                                    let cp_act = cp_resp.hovered() || cp_resp.has_focus();
                                    if cp_act {
                                        ui.painter().rect_filled(
                                            cp_r,
                                            CornerRadius::same(t.r_chip),
                                            with_alpha(t.hover_side, a),
                                        );
                                    }
                                    stroke_icon(
                                        ui.painter(),
                                        cp_r.center(),
                                        13.0,
                                        Ico::Copy,
                                        if cp_act { fg } else { muted },
                                    );
                                    if cp_resp.has_focus() {
                                        focus_ring(ui, cp_r, t.r_chip);
                                    }
                                    if cp_resp.clicked() {
                                        copy_msg = Some(entry.msg.clone());
                                    }
                                }
                            });
                        let _ = m.card_w;
                        if ui.rect_contains_pointer(fr.response.rect) {
                            hovered_idx = Some(idx);
                        }
                    }
                });
            });
        if let Some(m) = copy_msg {
            ctx.copy_text(m);
        }
        for (idx, (mut entry, _, _)) in keep.into_iter().enumerate() {
            if dismiss_idx == Some(idx) {
                continue;
            }
            if hovered_idx == Some(idx) {
                entry.at = now;
            }
            self.toasts.push_back(entry);
        }
        if animating {
            ctx.request_repaint();
        } else if let Some(wait) = soonest {
            ctx.request_repaint_after(wait);
        }
    }
}
