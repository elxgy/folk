// Surface chrome, elevation shadows, focus rings, top sheen, top scroll fade, modal/popover shells, and section cards.
use crate::gui::theme::*;
use eframe::egui::{
    self, Align2, Color32, CornerRadius, Frame, Margin, RichText, Sense, Stroke, Vec2,
};

pub(crate) fn modal_shadow(t: Theme) -> egui::epaint::Shadow {
    egui::epaint::Shadow {
        offset: [0, 16],
        blur: 40,
        spread: 0,
        color: t.shadow,
    }
}

pub(crate) fn popup_shadow(t: Theme) -> egui::epaint::Shadow {
    egui::epaint::Shadow {
        offset: [0, 10],
        blur: 28,
        spread: 0,
        color: t.shadow,
    }
}

pub(crate) fn toast_shadow(t: Theme) -> egui::epaint::Shadow {
    egui::epaint::Shadow {
        offset: [0, 8],
        blur: 24,
        spread: 0,
        color: t.shadow,
    }
}

pub(crate) fn focus_ring(ui: &egui::Ui, rect: egui::Rect, radius: u8) {
    focus_ring_color(ui, rect, radius, theme().link);
}

pub(crate) fn focus_ring_color(ui: &egui::Ui, rect: egui::Rect, radius: u8, color: Color32) {
    ui.painter()
        .rect_filled(rect, CornerRadius::same(radius), with_alpha(color, 24));
}

/// Kept as a no-op helper so floating surfaces stay borderless without artificial top lines.
pub(crate) fn paint_top_sheen(_painter: &egui::Painter, _rect: egui::Rect, _radius: u8) {}

/// Format elapsed run seconds cleanly (`0s`, `14s`, `1m 08s`, `1h 02m`) matching T3 Code.
pub(crate) fn format_elapsed(secs: u64) -> String {
    if secs < 60 {
        format!("{secs}s")
    } else if secs < 3600 {
        format!("{}m {:02}s", secs / 60, secs % 60)
    } else {
        format!("{}h {:02}m", secs / 3600, (secs % 3600) / 60)
    }
}

/// Crisp T3-style thin rotating open-arc spinner (Lucide `LoaderCircle` aesthetic).
pub(crate) fn paint_spinner(
    painter: &egui::Painter,
    center: egui::Pos2,
    radius: f32,
    stroke_w: f32,
    time: f64,
    color: Color32,
) {
    painter.circle_stroke(center, radius, Stroke::new(stroke_w, with_alpha(color, 44)));
    let start = (time * 5.4) as f32;
    let sweep = std::f32::consts::TAU * 0.68;
    let steps = 20usize;
    let pts: Vec<egui::Pos2> = (0..=steps)
        .map(|i| {
            let a = start + sweep * (i as f32 / steps as f32);
            egui::pos2(center.x + radius * a.cos(), center.y + radius * a.sin())
        })
        .collect();
    let first = pts[0];
    let last = pts[steps];
    painter.add(egui::Shape::line(pts, Stroke::new(stroke_w, color)));
    let cap_r = (stroke_w * 0.5).max(0.5);
    painter.circle_filled(first, cap_r, color);
    painter.circle_filled(last, cap_r, color);
}

fn lerp_color32(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let mix = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgba_unmultiplied(
        mix(a.r(), b.r()),
        mix(a.g(), b.g()),
        mix(a.b(), b.b()),
        mix(a.a(), b.a()),
    )
}

/// Paint single-line text left-centered at `pos` with a smooth T3-style horizontal
/// light-sweep shimmer (`base_col` -> `peak_col` -> `base_col` over 2.2s).
/// Returns the laid-out text width in points.
pub(crate) fn paint_shimmer_text(
    ui: &egui::Ui,
    pos: egui::Pos2,
    text: &str,
    font: FontId,
    base_col: Color32,
    peak_col: Color32,
    time: f64,
) -> f32 {
    if text.is_empty() {
        return 0.0;
    }
    let chars: Vec<char> = text.chars().collect();
    let n = chars.len() as f32;
    let period = 2.2_f64;
    let phase = ((time.rem_euclid(period)) / period) as f32;
    let band = 5.5_f32;
    let center = -band + phase * (n + band * 2.0);
    let mut job = egui::text::LayoutJob::default();
    let mut plain_run = String::new();
    let flush_plain = |job: &mut egui::text::LayoutJob, buf: &mut String, font: &FontId| {
        if !buf.is_empty() {
            job.append(
                buf,
                0.0,
                egui::TextFormat::simple(font.clone(), base_col),
            );
            buf.clear();
        }
    };
    for (idx, ch) in chars.into_iter().enumerate() {
        let dist = (idx as f32 - center).abs();
        if dist < band {
            flush_plain(&mut job, &mut plain_run, &font);
            let w = 0.5 * (1.0 + (std::f32::consts::PI * dist / band).cos());
            let col = lerp_color32(base_col, peak_col, w);
            let mut single = [0u8; 4];
            let s = ch.encode_utf8(&mut single);
            job.append(s, 0.0, egui::TextFormat::simple(font.clone(), col));
        } else {
            plain_run.push(ch);
        }
    }
    flush_plain(&mut job, &mut plain_run, &font);
    let galley = ui.fonts_mut(|fv| fv.layout_job(job));
    let sz = galley.size();
    ui.painter()
        .galley(egui::pos2(pos.x, pos.y - sz.y * 0.5), galley, base_col);
    sz.x
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn popup_menu_at<R>(
    ui: &mut egui::Ui,
    rect: egui::Rect,
    salt: &str,
    label: &str,
    icon: Option<Ico>,
    visible: bool,
    enabled: bool,
    content: impl FnOnce(&mut egui::Ui) -> R,
) -> Option<R> {
    let response = ui.interact(
        rect,
        ui.make_persistent_id(salt),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let popup = egui::Popup::menu(&response)
        .align(egui::RectAlign::BOTTOM_END)
        .frame(
            Frame::new()
                .fill(theme().raised)
                .corner_radius(theme().r_card)
                .inner_margin(Margin::same(5))
                .shadow(popup_shadow(theme())),
        );
    let hovered = response.hovered() || response.has_focus();
    if hovered || popup.is_open() {
        ui.painter()
            .rect_filled(rect, theme().r_chip, theme().hover_side);
    }
    if visible || hovered || popup.is_open() {
        let color = if hovered { theme().ink } else { theme().muted };
        if let Some(icon) = icon {
            stroke_icon(ui.painter(), rect.center(), 15.0, icon, color);
        } else {
            for x in [-4.0, 0.0, 4.0] {
                ui.painter()
                    .circle_filled(rect.center() + Vec2::new(x, 0.0), 1.25, color);
            }
        }
    }
    if response.has_focus() {
        focus_ring(ui, rect, theme().r_chip);
    }
    response
        .on_hover_text(label)
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    enabled
        .then(|| popup.show(content))
        .flatten()
        .map(|popup| popup.inner)
}

/// Paint a smooth vertical alpha gradient (`theme().bg` opaque -> transparent) over the top
/// `fade_h` pixels of `rect` so scrolling prose dissolves smoothly beneath borderless headers.
pub(crate) fn top_scroll_fade(painter: &egui::Painter, rect: egui::Rect, fade_h: f32) {
    let h = fade_h.min(rect.height() * 0.5);
    if h <= 1.0 || rect.width() <= 1.0 {
        return;
    }
    let bg = theme().bg;
    let top_col = bg;
    let bot_col = Color32::from_rgba_unmultiplied(bg.r(), bg.g(), bg.b(), 0);
    let mut mesh = egui::Mesh::default();
    let x0 = rect.min.x;
    let x1 = rect.max.x;
    let y0 = rect.min.y;
    let y1 = rect.min.y + h;
    mesh.colored_vertex(egui::pos2(x0, y0), top_col);
    mesh.colored_vertex(egui::pos2(x1, y0), top_col);
    mesh.colored_vertex(egui::pos2(x1, y1), bot_col);
    mesh.colored_vertex(egui::pos2(x0, y1), bot_col);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    painter.add(egui::Shape::mesh(mesh));
}

/// Detect when a dynamically sized anchored/pivoted `Area` changed size between
/// layout passes and trigger an immediate zero-flicker discard pass so the final
/// position is settled before rasterization.
pub(crate) fn sync_area_size_discard(
    ctx: &egui::Context,
    id: egui::Id,
    rect: egui::Rect,
    reason: &'static str,
) {
    let key = id.with("__folk_area_sz");
    let sz = rect.size();
    let prev: Option<Vec2> = ctx.data(|d| d.get_temp(key));
    ctx.data_mut(|d| d.insert_temp(key, sz));
    if prev
        .map(|p| (p.x - sz.x).abs() > 0.5 || (p.y - sz.y).abs() > 0.5)
        .unwrap_or(true)
    {
        ctx.request_discard(reason);
    }
}

/// Unified centered modal dialog built on `egui::Area` (zero 1-frame height clip or jump).
pub(crate) fn modal_dialog<R>(
    ctx: &egui::Context,
    id: &'static str,
    w: f32,
    pad: i8,
    move_to_top: bool,
    body: impl FnOnce(&mut egui::Ui, f32) -> R,
) -> egui::InnerResponse<R> {
    let area_id = egui::Id::unique(id);
    let inner_w = (w - (pad as f32) * 2.0).max(160.0);
    let resp = egui::Area::new(area_id)
        .order(egui::Order::Foreground)
        .constrain_to(ctx.viewport_rect())
        .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
        .fade_in(false)
        .show(ctx, |ui| {
            let fr = Frame::new()
                .fill(theme().raised)
                .corner_radius(CornerRadius::same(theme().r_modal))
                .inner_margin(Margin::same(pad))
                .shadow(modal_shadow(theme()))
                .show(ui, |ui| {
                    ui.set_width(inner_w);
                    body(ui, inner_w)
                });
            paint_top_sheen(ui.painter(), fr.response.rect, theme().r_modal);
            fr.inner
        });
    if move_to_top {
        ctx.move_to_top(resp.response.layer_id);
    }
    sync_area_size_discard(ctx, area_id, resp.response.rect, id);
    resp
}

pub(crate) fn modal_header(ui: &mut egui::Ui, title: &str, close_salt: &str) -> bool {
    let w = ui.available_width();
    let (hrect, _) = ui.allocate_exact_size(Vec2::new(w, 32.0), Sense::hover());
    let cy = hrect.center().y;
    let close_rect =
        egui::Rect::from_center_size(egui::pos2(hrect.max.x - 16.0, cy), Vec2::splat(30.0));
    let title_max = (close_rect.min.x - hrect.min.x - 10.0).max(60.0);
    let shown = ellipsize(ui.ctx(), title, fb(T_TITLE), title_max);
    ui.painter().text(
        egui::pos2(hrect.min.x, cy),
        Align2::LEFT_CENTER,
        &shown,
        fb(T_TITLE),
        theme().ink,
    );
    if shown != title {
        let trect =
            egui::Rect::from_min_max(hrect.min, egui::pos2(close_rect.min.x - 8.0, hrect.max.y));
        ui.interact(
            trect,
            ui.make_persistent_id(("modal-title", close_salt)),
            Sense::hover(),
        )
        .on_hover_text(title);
    }
    let cresp = ui
        .interact(
            close_rect,
            ui.make_persistent_id(("modal-close", close_salt)),
            Sense::click(),
        )
        .on_hover_text("Close (Esc)")
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let active = cresp.hovered() || cresp.has_focus();
    if active {
        ui.painter().rect_filled(
            close_rect,
            CornerRadius::same(theme().r_ctrl),
            theme().hover_side,
        );
    }
    stroke_icon(
        ui.painter(),
        close_rect.center(),
        16.0,
        Ico::X,
        if active { theme().ink } else { theme().muted },
    );
    if cresp.has_focus() {
        focus_ring(ui, close_rect, theme().r_ctrl);
    }
    cresp.clicked()
}

/// Shared anchored floating popover card with consistent shadow, border, top sheen, and zero-flicker size sync.
#[allow(clippy::too_many_arguments)]
pub(crate) fn popover_card<R>(
    ctx: &egui::Context,
    id: &'static str,
    pos: egui::Pos2,
    pivot: Align2,
    w: f32,
    pad: i8,
    constrain_to_screen: bool,
    move_to_top: bool,
    body: impl FnOnce(&mut egui::Ui, f32) -> R,
) -> egui::InnerResponse<R> {
    let area_id = egui::Id::unique(id);
    let inner_w = (w - (pad as f32) * 2.0).max(140.0);
    let mut area = egui::Area::new(area_id)
        .order(egui::Order::Foreground)
        .fade_in(false)
        .pivot(pivot)
        .fixed_pos(pos);
    area = if constrain_to_screen {
        area.constrain_to(ctx.viewport_rect())
    } else {
        area.constrain(false)
    };
    let resp = area.show(ctx, |ui| {
        let fr = Frame::new()
            .fill(theme().raised)
            .corner_radius(CornerRadius::same(theme().r_card))
            .inner_margin(Margin::same(pad))
            .shadow(popup_shadow(theme()))
            .show(ui, |ui| {
                ui.set_width(inner_w);
                body(ui, inner_w)
            });
        paint_top_sheen(ui.painter(), fr.response.rect, theme().r_card);
        fr.inner
    });
    if move_to_top {
        ctx.move_to_top(resp.response.layer_id);
    }
    sync_area_size_discard(ctx, area_id, resp.response.rect, id);
    resp
}

pub(crate) fn section_card(
    ui: &mut egui::Ui,
    heading: &str,
    sub: &str,
    body: impl FnOnce(&mut egui::Ui),
) {
    if !heading.is_empty() {
        ui.label(
            RichText::new(heading)
                .font(fm(T_SMALL))
                .color(theme().muted),
        );
        if !sub.is_empty() {
            ui.add_space(2.0);
            ui.label(RichText::new(sub).font(f(T_MICRO)).color(theme().faint));
        }
        ui.add_space(8.0);
    }
    Frame::new()
        .fill(theme().raised)
        .corner_radius(CornerRadius::same(theme().r_card))
        .inner_margin(Margin::symmetric(20, 2))
        .show(ui, |ui| {
            ui.set_width(ui.available_width().max(100.0));
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            body(ui);
        });
    ui.add_space(22.0);
}

pub(crate) fn hairline(ui: &mut egui::Ui, inset: f32) {
    let w = ui.available_width();
    let (r, _) = ui.allocate_exact_size(Vec2::new(w, 1.0), Sense::hover());
    ui.painter().line_segment(
        [
            egui::pos2(r.min.x + inset, r.center().y),
            egui::pos2((r.max.x - inset).max(r.min.x + inset), r.center().y),
        ],
        Stroke::new(1.0, theme().hair),
    );
}

pub(crate) fn advanced_fold(
    ui: &mut egui::Ui,
    salt: &str,
    label: &str,
    open: &mut bool,
    body: impl FnOnce(&mut egui::Ui),
) {
    hairline(ui, 0.0);
    let w = ui.available_width();
    let (row, _) = ui.allocate_exact_size(Vec2::new(w, 40.0), Sense::hover());
    let lbl_w = measure_text_w(ui, label, fm(T_MICRO));
    let pill_w = (28.0 + lbl_w + 14.0).min(row.width().max(80.0));
    let pill = egui::Rect::from_min_size(
        egui::pos2(row.min.x, row.center().y - 14.0),
        Vec2::new(pill_w, 28.0),
    );
    let resp = ui
        .interact(
            pill,
            ui.make_persistent_id(("uk-adv-fold", salt)),
            Sense::click(),
        )
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let active = resp.hovered() || resp.has_focus();
    if active {
        ui.painter()
            .rect_filled(pill, CornerRadius::same(theme().r_ctrl), theme().hover_side);
    }
    let col = if active || *open {
        theme().ink
    } else {
        theme().muted
    };
    stroke_icon(
        ui.painter(),
        egui::pos2(pill.min.x + 12.0, pill.center().y),
        14.0,
        if *open { Ico::ChevDown } else { Ico::ChevRight },
        col,
    );
    ui.painter().text(
        egui::pos2(pill.min.x + 26.0, pill.center().y),
        Align2::LEFT_CENTER,
        label,
        fm(T_MICRO),
        col,
    );
    if resp.has_focus() {
        focus_ring(ui, pill, theme().r_ctrl);
    }
    if resp.clicked() {
        *open = !*open;
    }
    if *open {
        hairline(ui, 0.0);
        body(ui);
    }
}
