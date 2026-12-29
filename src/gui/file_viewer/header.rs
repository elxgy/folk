// T3-Code-inspired 56px file viewer header: smart-collapsing breadcrumbs with hover-revealed
// Copy Path action, mono diffstats/metadata, Revert pill, File|Diff segmented switcher,
// Cite selection CTA, and L->R keyboard-navigable icon controls.
use crate::gui::theme::*;
use crate::gui::ui_kit;
use eframe::egui::{self, Align, Align2, CornerRadius, Sense, Stroke, Vec2};
use std::time::{Duration, Instant};

pub(crate) struct HeaderState<'a> {
    pub(crate) rel: &'a str,
    pub(crate) path_str: &'a str,
    pub(crate) lines_count: usize,
    pub(crate) bytes: usize,
    pub(crate) truncated: bool,
    pub(crate) has_error: bool,
    pub(crate) wrap: bool,
    pub(crate) is_diff: bool,
    pub(crate) is_virtual_patch: bool,
    pub(crate) has_diff: bool,
    pub(crate) diff_counts: Option<(usize, usize)>,
    pub(crate) sel_range: Option<(usize, usize)>,
    pub(crate) sel_is_deleted: bool,
    pub(crate) search_open: bool,
}

#[derive(Default)]
pub(crate) struct HeaderActions {
    pub(crate) copy_path: bool,
    pub(crate) request_revert: bool,
    pub(crate) toggle_diff: bool,
    pub(crate) cite_selection: Option<String>,
    pub(crate) toggle_wrap: bool,
    pub(crate) toggle_search: bool,
    pub(crate) copy_body: bool,
    pub(crate) close: bool,
}

fn copied_recently(ui: &egui::Ui, id: egui::Id) -> bool {
    let now = Instant::now();
    let copied_at = ui.data(|d| d.get_temp::<Instant>(id));
    let showing = copied_at
        .map(|t| now.saturating_duration_since(t) < Duration::from_millis(1500))
        .unwrap_or(false);
    if let Some(ts) = copied_at {
        if showing {
            let rem = Duration::from_millis(1500).saturating_sub(now.saturating_duration_since(ts));
            ui.ctx()
                .request_repaint_after(rem + Duration::from_millis(30));
        }
    }
    showing
}

fn mark_copied(ui: &egui::Ui, id: egui::Id) {
    ui.data_mut(|d| d.insert_temp(id, Instant::now()));
    ui.ctx().request_repaint_after(Duration::from_millis(1550));
}

pub(crate) fn render_header(ui: &mut egui::Ui, state: &HeaderState<'_>) -> HeaderActions {
    let mut actions = HeaderActions::default();
    let w = ui.available_width();
    let (hrect, _) = ui.allocate_exact_size(Vec2::new(w, 56.0), Sense::hover());
    let hy = hrect.center().y;

    // Keep header borderless when find bar is closed (top_scroll_fade softens scrolling code);
    // paint a crisp 1px hairline when the find bar sits directly underneath.
    if state.search_open {
        ui.painter().line_segment(
            [
                egui::pos2(hrect.min.x, hrect.max.y - 0.5),
                egui::pos2(hrect.max.x, hrect.max.y - 0.5),
            ],
            Stroke::new(1.0, theme().hair),
        );
    }

    let close_zone =
        egui::Rect::from_center_size(egui::pos2(hrect.max.x - 28.0, hy), Vec2::splat(32.0));
    let copy_zone =
        egui::Rect::from_center_size(egui::pos2(hrect.max.x - 64.0, hy), Vec2::splat(32.0));
    let search_zone =
        egui::Rect::from_center_size(egui::pos2(hrect.max.x - 100.0, hy), Vec2::splat(32.0));
    let wrap_zone =
        egui::Rect::from_center_size(egui::pos2(hrect.max.x - 136.0, hy), Vec2::splat(32.0));

    // Measure right-hand metadata & controls before collapsing breadcrumbs.
    let diff_parts: Option<(String, String)> = if state.is_diff {
        match state.diff_counts {
            Some((0, 0)) | None => None,
            Some((adds, dels)) => Some((format!("+{adds}"), format!("-{dels}"))),
        }
    } else {
        None
    };
    let plain_meta = if state.is_diff {
        String::new()
    } else if state.truncated {
        format!(
            "{} lines · {} · truncated",
            fmt_k(state.lines_count),
            fmt_size(state.bytes)
        )
    } else {
        format!(
            "{} lines · {}",
            fmt_k(state.lines_count),
            fmt_size(state.bytes)
        )
    };
    let show_meta = !state.has_error
        && (diff_parts.is_some() || !plain_meta.is_empty())
        && hrect.width() >= 520.0;
    let meta_w = if !show_meta {
        0.0
    } else if let Some((ref add_s, ref del_s)) = diff_parts {
        measure_text_w(ui, add_s, f(T_CAPTION))
            + 8.0
            + measure_text_w(ui, del_s, f(T_CAPTION))
    } else {
        measure_text_w(ui, &plain_meta, f(T_CAPTION))
    };

    let cite_label = if state.is_diff && state.sel_is_deleted {
        None
    } else {
        state.sel_range.map(|(a, b)| {
            if a == b {
                format!("Cite L{a}")
            } else {
                format!("Cite L{a}-L{b}")
            }
        })
    };
    let cite_w = cite_label
        .as_deref()
        .map(|lbl| measure_text_w(ui, lbl, fm(T_MICRO)) + 26.0)
        .unwrap_or(0.0);

    let show_switcher = state.has_diff && !state.has_error;
    let toggle_w = if show_switcher {
        let half = measure_text_w(ui, "File", fm(T_MICRO))
            .max(measure_text_w(ui, "Diff", fm(T_MICRO)))
            + 22.0;
        (half * 2.0 + 4.0).max(96.0)
    } else {
        0.0
    };

    let show_revert = state.is_diff && !state.has_error && !state.is_virtual_patch;
    let revert_w = if show_revert {
        (measure_text_w(ui, "Revert", fm(T_CAPTION)) + 20.0).max(62.0)
    } else {
        0.0
    };

    // Lay out control rects right-to-left, then interact & paint left-to-right for natural Tab order.
    let mut rx = wrap_zone.min.x - 10.0;
    let cite_rect = cite_label.as_ref().map(|_| {
        let r = egui::Rect::from_min_size(
            egui::pos2(rx - cite_w, hy - 14.0),
            Vec2::new(cite_w, 28.0),
        );
        rx = r.min.x - 8.0;
        r
    });
    let seg_rect = if show_switcher {
        let r = egui::Rect::from_min_size(
            egui::pos2(rx - toggle_w, hy - 14.0),
            Vec2::new(toggle_w, 28.0),
        );
        rx = r.min.x - 10.0;
        Some(r)
    } else {
        None
    };
    let revert_rect = if show_revert {
        let r = egui::Rect::from_min_size(
            egui::pos2(rx - revert_w, hy - 14.0),
            Vec2::new(revert_w, 28.0),
        );
        rx = r.min.x - 10.0;
        Some(r)
    } else {
        None
    };
    let meta_right = rx;
    let show_meta = show_meta && (rx - meta_w - 12.0) >= hrect.min.x + 140.0;
    if show_meta {
        rx -= meta_w + 12.0;
    }

    // 1. Breadcrumbs + hover-revealed Copy Path button on the left.
    if render_breadcrumbs(ui, hrect, rx, state) {
        actions.copy_path = true;
    }

    // 2. Diffstats / line-count metadata.
    if show_meta {
        if let Some((ref add_s, ref del_s)) = diff_parts {
            let del_w = measure_text_w(ui, del_s, f(T_CAPTION));
            ui.painter().text(
                egui::pos2(meta_right, hy),
                Align2::RIGHT_CENTER,
                del_s,
                f(T_CAPTION),
                theme().red,
            );
            ui.painter().text(
                egui::pos2(meta_right - del_w - 8.0, hy),
                Align2::RIGHT_CENTER,
                add_s,
                f(T_CAPTION),
                theme().ok,
            );
        } else {
            ui.painter().text(
                egui::pos2(meta_right, hy),
                Align2::RIGHT_CENTER,
                &plain_meta,
                f(T_CAPTION),
                if state.truncated {
                    theme().warn
                } else {
                    theme().faint
                },
            );
        }
    }

    // 3. Revert pill.
    if let Some(rr) = revert_rect {
        let rresp = ui
            .interact(rr, ui.make_persistent_id("fv-revert"), Sense::click())
            .on_hover_text("Revert changes to this file (saves checkpoint)")
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let active = rresp.hovered() || rresp.has_focus();
        ui.painter().rect_filled(
            rr,
            CornerRadius::same(theme().r_ctrl),
            if active {
                with_alpha(theme().red, 36)
            } else {
                theme().chip_subtle
            },
        );
        ui.painter().text(
            rr.center(),
            Align2::CENTER_CENTER,
            "Revert",
            fm(T_CAPTION),
            if active { theme().red } else { theme().soft },
        );
        if rresp.has_focus() {
            focus_ring_color(ui, rr, theme().r_ctrl, theme().red);
        }
        if rresp.clicked() {
            actions.request_revert = true;
        }
    }

    // 4. File | Diff switcher via ui_kit::segmented_control.
    if let Some(seg_r) = seg_rect {
        let mut seg_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(seg_r)
                .layout(egui::Layout::left_to_right(Align::Center)),
        );
        let picked = ui_kit::segmented_control(
            &mut seg_ui,
            "fv-mode",
            &[("File", false), ("Diff", true)],
            Some(state.is_diff),
            Some(seg_r.width()),
            seg_r.height(),
        );
        if let Some(want_diff) = picked {
            if want_diff != state.is_diff {
                actions.toggle_diff = true;
            }
        }
    }

    // 5. Cite Lx primary pill.
    if let (Some(cr), Some(lbl)) = (cite_rect, cite_label.as_deref()) {
        let cresp = ui
            .interact(cr, ui.make_persistent_id("fv-cite"), Sense::click())
            .on_hover_text("Insert line citation into composer")
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        ui.painter().rect_filled(
            cr,
            CornerRadius::same(theme().r_ctrl),
            if cresp.hovered() || cresp.has_focus() {
                theme().send_hover
            } else {
                theme().link
            },
        );
        ui_kit::paint_top_sheen(ui.painter(), cr, theme().r_ctrl);
        ui.painter().text(
            cr.center(),
            Align2::CENTER_CENTER,
            lbl,
            fm(T_MICRO),
            theme().primary_fg,
        );
        if cresp.has_focus() {
            focus_ring_color(ui, cr, theme().r_ctrl, theme().primary_fg);
        }
        if cresp.clicked() {
            if let Some((a, b)) = state.sel_range {
                let tag = if a == b {
                    format!("@{}:L{a} ", state.rel)
                } else {
                    format!("@{}:L{a}-L{b} ", state.rel)
                };
                actions.cite_selection = Some(tag);
            }
        }
    }

    // 6. Wrap, Search, Copy, Close icon buttons via ui_kit::icon_button_at in L->R Tab order.
    let ok = !state.has_error;
    if ui_kit::icon_button_at(
        ui,
        wrap_zone,
        ("fv-btn", "wrap"),
        Ico::Wrap,
        18.0,
        state.wrap,
        false,
        ok,
        if state.wrap {
            "Disable line wrap"
        } else {
            "Wrap long lines"
        },
    ) {
        actions.toggle_wrap = true;
    }
    if ui_kit::icon_button_at(
        ui,
        search_zone,
        ("fv-btn", "search"),
        Ico::Search,
        18.0,
        state.search_open,
        false,
        ok,
        "Find in file (Ctrl+F)",
    ) {
        actions.toggle_search = true;
    }
    if ui_kit::icon_button_at(
        ui,
        copy_zone,
        ("fv-btn", "copy"),
        Ico::Copy,
        18.0,
        false,
        false,
        ok,
        if state.is_diff {
            "Copy diff"
        } else {
            "Copy file text"
        },
    ) {
        actions.copy_body = true;
    }
    if ui_kit::icon_button_at(
        ui,
        close_zone,
        ("fv-btn", "close"),
        Ico::X,
        18.0,
        false,
        false,
        true,
        "Close file (Esc)",
    ) {
        actions.close = true;
    }

    actions
}

fn render_breadcrumbs(
    ui: &mut egui::Ui,
    hrect: egui::Rect,
    right_limit: f32,
    state: &HeaderState<'_>,
) -> bool {
    let hy = hrect.center().y;
    let crumbs_start = hrect.min.x + 20.0;
    let avail_left = (right_limit - crumbs_start - 12.0).max(60.0);
    let can_copy_path = !state.rel.is_empty() && avail_left >= 110.0;
    let copy_slot_w = if can_copy_path { 30.0 } else { 0.0 };
    let title_max = (avail_left - copy_slot_w).max(60.0);

    let parts: Vec<&str> = state.rel.split('/').filter(|p| !p.is_empty()).collect();
    let mut crumbs_x = crumbs_start;
    let crumb_font = f(T_SMALL);
    let leaf_font = fm(T_SMALL);

    if parts.len() <= 1 {
        let shown_rel = ellipsize(ui.ctx(), state.rel, leaf_font.clone(), title_max);
        let pw = measure_text_w(ui, &shown_rel, leaf_font.clone());
        ui.painter().text(
            egui::pos2(crumbs_x, hy),
            Align2::LEFT_CENTER,
            shown_rel,
            leaf_font,
            theme().ink,
        );
        crumbs_x += pw;
    } else {
        let mut display_parts: Vec<String> = parts.iter().map(|s| (*s).to_string()).collect();
        let calc_w = |ps: &[String]| -> f32 {
            let mut sum = 0.0f32;
            for (i, p) in ps.iter().enumerate() {
                let fn_id = if i + 1 == ps.len() {
                    leaf_font.clone()
                } else {
                    crumb_font.clone()
                };
                sum += measure_text_w(ui, p, fn_id);
                if i + 1 < ps.len() {
                    sum += 18.0;
                }
            }
            sum
        };
        while display_parts.len() > 2 && calc_w(&display_parts) > title_max {
            if display_parts[0] == "…" {
                display_parts.remove(1);
            } else {
                display_parts[0] = "…".to_string();
            }
        }
        let n_parts = display_parts.len();
        for (i, p) in display_parts.iter().enumerate() {
            let is_last = i + 1 == n_parts;
            let fn_id = if is_last {
                leaf_font.clone()
            } else {
                crumb_font.clone()
            };
            let col = if is_last { theme().ink } else { theme().muted };
            let avail_rem = (crumbs_start + title_max - crumbs_x).max(24.0);
            let seg_budget = if !is_last && n_parts == 2 {
                (title_max * 0.42)
                    .max(24.0)
                    .min((avail_rem - 42.0).max(24.0))
            } else {
                avail_rem
            };
            let shown = ellipsize(ui.ctx(), p, fn_id.clone(), seg_budget);
            let pw = measure_text_w(ui, &shown, fn_id.clone());
            ui.painter().text(
                egui::pos2(crumbs_x, hy),
                Align2::LEFT_CENTER,
                shown,
                fn_id,
                col,
            );
            crumbs_x += pw;
            if !is_last {
                stroke_icon(
                    ui.painter(),
                    egui::pos2(crumbs_x + 9.0, hy),
                    15.0,
                    Ico::ChevRight,
                    theme().faint,
                );
                crumbs_x += 18.0;
            }
        }
    }

    let crumb_end = crumbs_x.min(crumbs_start + title_max);
    let crumb_rect = egui::Rect::from_min_max(
        egui::pos2(crumbs_start, hrect.min.y + 8.0),
        egui::pos2(crumb_end.max(crumbs_start + 12.0), hrect.max.y - 8.0),
    );
    let full_tip = if !state.is_virtual_patch && !state.path_str.is_empty() {
        state.path_str
    } else {
        state.rel
    };
    if !full_tip.is_empty() {
        ui.interact(
            crumb_rect,
            ui.make_persistent_id("fv-breadcrumbs"),
            Sense::hover(),
        )
        .on_hover_text(full_tip);
    }

    if !can_copy_path {
        return false;
    }

    // Subtle hover-revealed Copy Path button right next to the breadcrumb.
    let copy_rect =
        egui::Rect::from_min_size(egui::pos2(crumb_end + 6.0, hy - 12.0), Vec2::splat(24.0));
    let hover_zone = egui::Rect::from_min_max(
        egui::pos2(crumbs_start - 4.0, hrect.min.y + 6.0),
        egui::pos2(copy_rect.max.x + 4.0, hrect.max.y - 6.0),
    );
    let copied_id = ui.make_persistent_id(("fv-copy-path-ts", state.rel));
    let copied_now = copied_recently(ui, copied_id);
    let pointer_in_zone = ui.rect_contains_pointer(hover_zone);
    let resp = ui.interact(
        copy_rect,
        ui.make_persistent_id("fv-copy-path"),
        Sense::click(),
    );
    let revealed = pointer_in_zone || copied_now || resp.has_focus();
    if !revealed {
        return false;
    }

    let resp = resp
        .on_hover_text(if copied_now { "Copied path" } else { "Copy path" })
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let hov = resp.hovered() || resp.has_focus();
    if hov {
        ui.painter().rect_filled(
            copy_rect,
            CornerRadius::same(theme().r_chip),
            theme().hover_side,
        );
    }
    let (ico, col) = if copied_now {
        (Ico::Check, theme().ok)
    } else {
        (Ico::Copy, if hov { theme().ink } else { theme().muted })
    };
    stroke_icon(ui.painter(), copy_rect.center(), 13.5, ico, col);
    if resp.has_focus() {
        focus_ring(ui, copy_rect, theme().r_chip);
    }
    if resp.clicked() {
        mark_copied(ui, copied_id);
        return true;
    }
    false
}
