// GUI state and headless multi-frame egui layout/interaction regression tests.
mod state;
mod ui_chat;
mod ui_shell;
mod visual_audit;

use eframe::egui;

pub(crate) fn find_composer_card_rect(shapes: &[egui::epaint::ClippedShape]) -> Option<egui::Rect> {
    let mut best: Option<egui::Rect> = None;
    fn walk(sh: &egui::Shape, best: &mut Option<egui::Rect>) {
        match sh {
            egui::Shape::Vec(v) => {
                for c in v {
                    walk(c, best);
                }
            }
            egui::Shape::Rect(r) => {
                let b = r.rect;
                if r.corner_radius != egui::CornerRadius::ZERO
                    && b.width() > 500.0
                    && b.min.y > 400.0
                    && b.height() >= 70.0
                {
                    *best = Some(match *best {
                        Some(prev) if prev.width() >= b.width() && prev.height() >= b.height() => {
                            prev
                        }
                        _ => b,
                    });
                }
            }
            _ => {}
        }
    }
    for s in shapes {
        walk(&s.shape, &mut best);
    }
    best
}
