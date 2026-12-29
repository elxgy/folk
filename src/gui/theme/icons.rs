// Brand mark and crisp vector stroke icon renderer.
use super::Theme;
use eframe::egui::{self, Color32, CornerRadius};

/// Vector renderer for the locked Option E `Silver Stamp` mark.
/// Decomposes the chamfered `F` into 3 strictly convex shapes so egui triangulates cleanly.
pub(crate) fn paint_folk_mark(painter: &egui::Painter, rect: egui::Rect, t: Theme) {
    let w = rect.width();
    let h = rect.height();
    let sx = |x: f32| rect.min.x + x * w / 64.0;
    let sy = |y: f32| rect.min.y + y * h / 64.0;
    let r = ((w.min(h) * 15.0 / 64.0).round() as u8).max(3);
    let tile = egui::Rect::from_min_max(
        egui::pos2(sx(2.0), sy(2.0)),
        egui::pos2(sx(62.0), sy(62.0)),
    );
    painter.rect_filled(tile, CornerRadius::same(r), t.mark_bg);
    painter.rect_stroke(
        tile,
        CornerRadius::same(r),
        egui::Stroke::new((w / 64.0).clamp(0.75, 1.25), t.mark_border),
        egui::StrokeKind::Inside,
    );
    // 1. Vertical stem
    painter.rect_filled(
        egui::Rect::from_min_max(egui::pos2(sx(18.0), sy(14.0)), egui::pos2(sx(28.0), sy(50.0))),
        CornerRadius::ZERO,
        t.mark_fg,
    );
    // 2. Top chamfered bar (1u overlap into stem prevents AA seam at small sizes)
    painter.add(egui::Shape::convex_polygon(
        vec![
            egui::pos2(sx(27.0), sy(14.0)),
            egui::pos2(sx(47.0), sy(14.0)),
            egui::pos2(sx(42.5), sy(23.0)),
            egui::pos2(sx(27.0), sy(23.0)),
        ],
        t.mark_fg,
        egui::Stroke::NONE,
    ));
    // 3. Middle chamfered bar
    painter.add(egui::Shape::convex_polygon(
        vec![
            egui::pos2(sx(27.0), sy(29.5)),
            egui::pos2(sx(41.5), sy(29.5)),
            egui::pos2(sx(37.5), sy(38.0)),
            egui::pos2(sx(27.0), sy(38.0)),
        ],
        t.mark_fg,
        egui::Stroke::NONE,
    ));
    // Architectural accent block
    painter.rect_filled(
        egui::Rect::from_min_max(egui::pos2(sx(38.0), sy(42.0)), egui::pos2(sx(47.0), sy(50.0))),
        CornerRadius::ZERO,
        t.mark_accent,
    );
}


#[derive(Copy, Clone)]
pub(crate) enum Ico {
    ChevLeft,
    ChevRight,
    ChevDown,
    ChevUp,
    Plus,
    X,
    Refresh,
    ArrowUp,
    Square,
    Search,
    Panel,
    Sidebar,
    Gear,
    Sliders,
    Folder,
    FolderOpen,
    Copy,
    Check,
    SquarePen,
    FolderPlus,
    Trash,
    Info,
    Server,
    Keyboard,
    FileText,
    FileDiff,
    LayoutGrid,
    Circle,
    CircleDot,
    Pencil,
    Wrap,
    GitBranch,
    Shield,
    ArrowUpRight,
    Bookmark,
    Reply,
    GitFork,
    Terminal,
    Globe,
}

pub(crate) fn stroke_icon(
    painter: &egui::Painter,
    center: egui::Pos2,
    size: f32,
    kind: Ico,
    color: Color32,
) {
    let stroke = egui::epaint::Stroke::new((size * 0.083).clamp(1.25, 1.75), color);
    let k = size / 24.0;
    let rad = |v: f32| -> CornerRadius { CornerRadius::same(((v * k).round() as u8).max(1)) };
    let pt = |x: f32, y: f32| egui::pos2(center.x + (x - 12.0) * k, center.y + (y - 12.0) * k);
    let seg = |a: (f32, f32), b: (f32, f32)| {
        painter.add(egui::Shape::line_segment([pt(a.0, a.1), pt(b.0, b.1)], stroke));
    };
    match kind {
        Ico::ChevLeft => {
            seg((14.5, 6.5), (9.0, 12.0));
            seg((9.0, 12.0), (14.5, 17.5));
        }
        Ico::ChevRight => {
            seg((9.5, 6.5), (15.0, 12.0));
            seg((15.0, 12.0), (9.5, 17.5));
        }
        Ico::ChevDown => {
            seg((6.5, 9.5), (12.0, 15.0));
            seg((12.0, 15.0), (17.5, 9.5));
        }
        Ico::ChevUp => {
            seg((6.5, 14.5), (12.0, 9.0));
            seg((12.0, 9.0), (17.5, 14.5));
        }
        Ico::Plus => {
            seg((12.0, 5.5), (12.0, 18.5));
            seg((5.5, 12.0), (18.5, 12.0));
        }
        Ico::X => {
            seg((6.5, 6.5), (17.5, 17.5));
            seg((17.5, 6.5), (6.5, 17.5));
        }
        Ico::ArrowUp => {
            seg((12.0, 19.0), (12.0, 5.5));
            seg((12.0, 5.5), (6.5, 11.0));
            seg((12.0, 5.5), (17.5, 11.0));
        }
        Ico::Search => {
            painter.circle_stroke(pt(11.0, 11.0), 7.0 * k, stroke);
            seg((15.95, 15.95), (20.8, 20.8));
        }
        Ico::Panel => {
            let body = egui::Rect::from_min_max(pt(3.5, 4.5), pt(20.5, 19.5));
            painter.rect_stroke(body, rad(2.5), stroke, egui::StrokeKind::Middle);
            seg((15.0, 4.5), (15.0, 19.5));
        }
        Ico::Sidebar => {
            let body = egui::Rect::from_min_max(pt(3.5, 4.5), pt(20.5, 19.5));
            painter.rect_stroke(body, rad(2.5), stroke, egui::StrokeKind::Middle);
            seg((9.0, 4.5), (9.0, 19.5));
        }
        Ico::Folder => {
            let pts = vec![
                pt(3.5, 19.0),
                pt(3.5, 6.5),
                pt(9.0, 6.5),
                pt(11.0, 8.8),
                pt(20.5, 8.8),
                pt(20.5, 19.0),
            ];
            painter.add(egui::Shape::closed_line(pts, stroke));
        }
        Ico::FolderOpen => {
            let back = vec![
                pt(3.0, 19.0),
                pt(3.0, 6.5),
                pt(9.0, 6.5),
                pt(11.0, 8.5),
                pt(21.0, 8.5),
                pt(21.0, 12.0),
            ];
            painter.add(egui::Shape::line(back, stroke));
            let front = vec![
                pt(3.0, 19.0),
                pt(5.5, 12.0),
                pt(21.0, 12.0),
                pt(18.5, 19.0),
            ];
            painter.add(egui::Shape::closed_line(front, stroke));
        }
        Ico::Copy => {
            let front = egui::Rect::from_min_max(pt(9.0, 9.0), pt(20.0, 20.0));
            painter.rect_stroke(front, rad(2.0), stroke, egui::StrokeKind::Middle);
            let back = vec![pt(15.0, 4.5), pt(6.0, 4.5), pt(4.5, 6.0), pt(4.5, 15.0)];
            painter.add(egui::Shape::line(back, stroke));
        }
        Ico::Check => {
            seg((5.0, 12.5), (10.0, 17.5));
            seg((10.0, 17.5), (19.0, 7.5));
        }
        Ico::Gear => {
            painter.circle_stroke(pt(12.0, 12.0), 5.2 * k, stroke);
            painter.circle_stroke(pt(12.0, 12.0), 2.4 * k, stroke);
            for i in 0..8 {
                let a = i as f32 * std::f32::consts::TAU / 8.0;
                let (sx, sy) = (12.0 + 5.2 * a.cos(), 12.0 + 5.2 * a.sin());
                let (ex, ey) = (12.0 + 7.6 * a.cos(), 12.0 + 7.6 * a.sin());
                seg((sx, sy), (ex, ey));
            }
        }
        Ico::Sliders => {
            seg((4.0, 7.0), (13.0, 7.0));
            seg((17.0, 7.0), (20.0, 7.0));
            painter.circle_stroke(pt(15.0, 7.0), 2.0 * k, stroke);
            seg((4.0, 12.0), (7.0, 12.0));
            seg((11.0, 12.0), (20.0, 12.0));
            painter.circle_stroke(pt(9.0, 12.0), 2.0 * k, stroke);
            seg((4.0, 17.0), (14.0, 17.0));
            seg((18.0, 17.0), (20.0, 17.0));
            painter.circle_stroke(pt(16.0, 17.0), 2.0 * k, stroke);
        }
        Ico::SquarePen => {
            seg((12.0, 4.5), (5.0, 4.5));
            seg((5.0, 4.5), (5.0, 19.0));
            seg((5.0, 19.0), (19.0, 19.0));
            seg((19.0, 19.0), (19.0, 12.0));
            let pen = vec![
                pt(16.8, 4.2),
                pt(19.8, 7.2),
                pt(11.0, 16.0),
                pt(7.5, 16.5),
                pt(8.0, 13.0),
            ];
            painter.add(egui::Shape::closed_line(pen, stroke));
        }
        Ico::FolderPlus => {
            let pts = vec![
                pt(3.0, 19.0),
                pt(3.0, 6.5),
                pt(9.0, 6.5),
                pt(11.0, 8.5),
                pt(21.0, 8.5),
                pt(21.0, 19.0),
            ];
            painter.add(egui::Shape::closed_line(pts, stroke));
            seg((12.0, 11.5), (12.0, 17.5));
            seg((9.0, 14.5), (15.0, 14.5));
        }
        Ico::Trash => {
            seg((4.0, 7.0), (20.0, 7.0));
            seg((9.5, 7.0), (9.5, 4.5));
            seg((9.5, 4.5), (14.5, 4.5));
            seg((14.5, 4.5), (14.5, 7.0));
            seg((6.0, 7.0), (7.0, 20.0));
            seg((7.0, 20.0), (17.0, 20.0));
            seg((17.0, 20.0), (18.0, 7.0));
            seg((10.0, 11.0), (10.0, 16.5));
            seg((14.0, 11.0), (14.0, 16.5));
        }
        Ico::Circle => {
            painter.circle_stroke(pt(12.0, 12.0), 7.6 * k, stroke);
        }
        Ico::CircleDot => {
            painter.circle_stroke(pt(12.0, 12.0), 7.6 * k, stroke);
            painter.circle_filled(pt(12.0, 12.0), 2.7 * k, color);
        }
        Ico::Info => {
            painter.circle_stroke(pt(12.0, 12.0), 8.5 * k, stroke);
            seg((12.0, 11.0), (12.0, 16.5));
            painter.circle_filled(pt(12.0, 8.0), (1.25 * k).max(1.0), color);
        }
        Ico::Server => {
            let top = egui::Rect::from_min_max(pt(4.0, 4.5), pt(20.0, 10.0));
            let bot = egui::Rect::from_min_max(pt(4.0, 14.0), pt(20.0, 19.5));
            painter.rect_stroke(top, rad(2.4), stroke, egui::StrokeKind::Middle);
            painter.rect_stroke(bot, rad(2.4), stroke, egui::StrokeKind::Middle);
            painter.circle_filled(pt(7.5, 7.25), (1.15 * k).max(1.0), color);
            painter.circle_filled(pt(7.5, 16.75), (1.15 * k).max(1.0), color);
            seg((11.5, 7.25), (16.5, 7.25));
            seg((11.5, 16.75), (16.5, 16.75));
        }
        Ico::Keyboard => {
            let body = egui::Rect::from_min_max(pt(2.5, 6.0), pt(21.5, 18.0));
            painter.rect_stroke(body, rad(2.4), stroke, egui::StrokeKind::Middle);
            for x in [6.5f32, 10.0, 13.5, 17.0] {
                painter.circle_filled(pt(x, 10.0), (1.05 * k).max(1.0), color);
            }
            seg((8.0, 14.5), (16.0, 14.5));
        }
        Ico::FileText | Ico::FileDiff => {
            let pts = vec![
                pt(6.0, 3.5),
                pt(14.0, 3.5),
                pt(18.5, 8.0),
                pt(18.5, 20.5),
                pt(6.0, 20.5),
            ];
            painter.add(egui::Shape::closed_line(pts, stroke));
            seg((14.0, 3.5), (14.0, 8.0));
            seg((14.0, 8.0), (18.5, 8.0));
            seg((9.0, 12.5), (15.5, 12.5));
            seg((9.0, 16.0), (15.5, 16.0));
            if matches!(kind, Ico::FileDiff) {
                seg((12.25, 10.25), (12.25, 14.75));
            }
        }
        Ico::LayoutGrid => {
            for (x, y) in [(4.5, 4.5), (13.5, 4.5), (4.5, 13.5), (13.5, 13.5)] {
                painter.rect_stroke(
                    egui::Rect::from_min_max(pt(x, y), pt(x + 6.0, y + 6.0)),
                    rad(1.25),
                    stroke,
                    egui::StrokeKind::Middle,
                );
            }
        }
        Ico::Square => {
            painter.rect_stroke(
                egui::Rect::from_center_size(center, egui::Vec2::splat(size * 0.58)),
                rad(3.0),
                stroke,
                egui::StrokeKind::Middle,
            );
        }
        Ico::Pencil => {
            let body = vec![
                pt(16.5, 3.5),
                pt(20.5, 7.5),
                pt(8.5, 19.5),
                pt(4.0, 20.0),
                pt(4.5, 15.5),
            ];
            painter.add(egui::Shape::closed_line(body, stroke));
            seg((14.5, 5.5), (18.5, 9.5));
        }
        Ico::Wrap => {
            seg((4.0, 7.0), (20.0, 7.0));
            seg((4.0, 12.0), (17.0, 12.0));
            seg((17.0, 12.0), (17.0, 16.5));
            seg((17.0, 16.5), (11.5, 16.5));
            seg((13.8, 14.2), (11.5, 16.5));
            seg((13.8, 18.8), (11.5, 16.5));
            seg((4.0, 16.5), (8.0, 16.5));
        }
        Ico::GitBranch => {
            painter.circle_stroke(pt(6.5, 6.0), 2.2 * k, stroke);
            painter.circle_stroke(pt(6.5, 18.0), 2.2 * k, stroke);
            painter.circle_stroke(pt(17.5, 8.0), 2.2 * k, stroke);
            seg((6.5, 8.2), (6.5, 15.8));
            seg((17.5, 10.2), (17.5, 12.0));
            seg((17.5, 12.0), (14.5, 14.8));
            seg((14.5, 14.8), (8.7, 16.6));
        }
        Ico::Shield => {
            let pts = vec![
                pt(12.0, 3.5),
                pt(19.0, 6.2),
                pt(19.0, 11.8),
                pt(16.8, 16.5),
                pt(12.0, 20.5),
                pt(7.2, 16.5),
                pt(5.0, 11.8),
                pt(5.0, 6.2),
            ];
            painter.add(egui::Shape::closed_line(pts, stroke));
        }
        Ico::ArrowUpRight => {
            seg((7.0, 17.0), (17.0, 7.0));
            seg((9.5, 7.0), (17.0, 7.0));
            seg((17.0, 7.0), (17.0, 14.5));
        }
        Ico::Bookmark => {
            let pts = vec![
                pt(6.5, 4.5),
                pt(17.5, 4.5),
                pt(17.5, 19.5),
                pt(12.0, 15.5),
                pt(6.5, 19.5),
            ];
            painter.add(egui::Shape::closed_line(pts, stroke));
        }
        Ico::Reply => {
            seg((9.5, 14.0), (5.0, 9.5));
            seg((5.0, 9.5), (9.5, 5.0));
            let curve = vec![
                pt(5.0, 9.5),
                pt(14.0, 9.5),
                pt(17.2, 10.7),
                pt(18.5, 13.5),
                pt(18.5, 18.5),
            ];
            painter.add(egui::Shape::line(curve, stroke));
        }
        Ico::GitFork => {
            painter.circle_stroke(pt(6.0, 6.0), 2.2 * k, stroke);
            painter.circle_stroke(pt(18.0, 6.0), 2.2 * k, stroke);
            painter.circle_stroke(pt(12.0, 18.0), 2.2 * k, stroke);
            seg((6.0, 8.2), (6.0, 11.2));
            seg((6.0, 11.2), (18.0, 11.2));
            seg((18.0, 11.2), (18.0, 8.2));
            seg((12.0, 11.2), (12.0, 15.8));
        }
        Ico::Terminal => {
            let body = egui::Rect::from_min_max(pt(3.5, 5.0), pt(20.5, 19.0));
            painter.rect_stroke(body, rad(2.5), stroke, egui::StrokeKind::Middle);
            seg((7.5, 9.5), (11.0, 12.0));
            seg((11.0, 12.0), (7.5, 14.5));
            seg((12.5, 14.5), (16.5, 14.5));
        }
        Ico::Globe => {
            painter.circle_stroke(pt(12.0, 12.0), 8.2 * k, stroke);
            seg((3.8, 12.0), (20.2, 12.0));
            let meridian = |sign: f32| {
                let mut pts = Vec::with_capacity(13);
                for i in 0..=12 {
                    let t = -1.0 + 2.0 * (i as f32 / 12.0);
                    let y = 12.0 + t * 8.2;
                    let x = 12.0 + sign * 3.8 * (1.0 - t * t).max(0.0).sqrt();
                    pts.push(pt(x, y));
                }
                painter.add(egui::Shape::line(pts, stroke));
            };
            meridian(-1.0);
            meridian(1.0);
        }
        Ico::Refresh => {
            let arc = |a0: f32, a1: f32| {
                let mut pts: Vec<egui::Pos2> = Vec::new();
                for i in 0..=24 {
                    let a = a0 + (a1 - a0) * (i as f32 / 24.0);
                    pts.push(pt(12.0 + 6.8 * a.cos(), 12.0 + 6.8 * a.sin()));
                }
                painter.add(egui::Shape::line(pts, stroke));
                let e = a1;
                let cx = 12.0 + 6.8 * e.cos();
                let cy = 12.0 + 6.8 * e.sin();
                let tx = -e.sin();
                let ty = e.cos();
                let nx = e.cos();
                let ny = e.sin();
                let wing = 2.6;
                let spread = 2.2;
                seg(
                    (cx - tx * wing + nx * spread, cy - ty * wing + ny * spread),
                    (cx, cy),
                );
                seg(
                    (cx - tx * wing - nx * spread, cy - ty * wing - ny * spread),
                    (cx, cy),
                );
            };
            arc(-2.55, -0.58);
            arc(0.58, 2.55);
        }
    }
}
