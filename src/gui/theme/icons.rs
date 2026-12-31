// Crisp embedded Lucide-style SVG icon AssetSource and theme-adaptive GPUI canvas Silver Stamp mark.
#![allow(dead_code)]
use super::{spx, Theme};
use gpui::{
    canvas, div, point, prelude::*, px, svg, AssetSource, Bounds, Hsla, PathBuilder, SharedString,
    Svg,
};
use std::borrow::Cow;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Ico {
    ChevLeft,
    ChevRight,
    ChevDown,
    ChevUp,
    Plus,
    X,
    Refresh,
    ArrowUp,
    SendArrowT3,
    CornerUpRight,
    Square,
    StopT3,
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
    CircleDashed,
    Brain,
    Bot,
    Redo2,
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
    MoreHorizontal,
    Detach,
    Dock,
}

impl Ico {
    pub(crate) fn path(self) -> &'static str {
        match self {
            Ico::ChevLeft => "icons/chev_left.svg",
            Ico::ChevRight => "icons/chev_right.svg",
            Ico::ChevDown => "icons/chev_down.svg",
            Ico::ChevUp => "icons/chev_up.svg",
            Ico::Plus => "icons/plus.svg",
            Ico::X => "icons/x.svg",
            Ico::Refresh => "icons/refresh.svg",
            Ico::ArrowUp => "icons/arrow_up.svg",
            Ico::SendArrowT3 => "icons/send_arrow_t3.svg",
            Ico::CornerUpRight => "icons/corner_up_right.svg",
            Ico::Square => "icons/square.svg",
            Ico::StopT3 => "icons/stop_t3.svg",
            Ico::Search => "icons/search.svg",
            Ico::Panel => "icons/panel.svg",
            Ico::Sidebar => "icons/sidebar.svg",
            Ico::Gear => "icons/gear.svg",
            Ico::Sliders => "icons/sliders.svg",
            Ico::Folder => "icons/folder.svg",
            Ico::FolderOpen => "icons/folder_open.svg",
            Ico::Copy => "icons/copy.svg",
            Ico::Check => "icons/check.svg",
            Ico::SquarePen => "icons/square_pen.svg",
            Ico::FolderPlus => "icons/folder_plus.svg",
            Ico::Trash => "icons/trash.svg",
            Ico::Info => "icons/info.svg",
            Ico::Server => "icons/server.svg",
            Ico::Keyboard => "icons/keyboard.svg",
            Ico::FileText => "icons/file_text.svg",
            Ico::FileDiff => "icons/file_diff.svg",
            Ico::LayoutGrid => "icons/layout_grid.svg",
            Ico::Circle => "icons/circle.svg",
            Ico::CircleDot => "icons/circle_dot.svg",
            Ico::CircleDashed => "icons/circle_dashed.svg",
            Ico::Brain => "icons/brain.svg",
            Ico::Bot => "icons/bot.svg",
            Ico::Redo2 => "icons/redo2.svg",
            Ico::Pencil => "icons/pencil.svg",
            Ico::Wrap => "icons/wrap.svg",
            Ico::GitBranch => "icons/git_branch.svg",
            Ico::Shield => "icons/shield.svg",
            Ico::ArrowUpRight => "icons/arrow_up_right.svg",
            Ico::Bookmark => "icons/bookmark.svg",
            Ico::Reply => "icons/reply.svg",
            Ico::GitFork => "icons/git_fork.svg",
            Ico::Terminal => "icons/terminal.svg",
            Ico::Globe => "icons/globe.svg",
            Ico::MoreHorizontal => "icons/more_horizontal.svg",
            Ico::Detach => "icons/detach.svg",
            Ico::Dock => "icons/dock.svg",
        }
    }
}

pub(crate) fn icon(kind: Ico, size: f32, color: Hsla) -> Svg {
    svg()
        .path(kind.path())
        .size(spx(size))
        .flex_shrink_0()
        .text_color(color)
}

fn svg_wrap(body: &str) -> Vec<u8> {
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"#000\" stroke-width=\"1.85\" stroke-linecap=\"round\" stroke-linejoin=\"round\">{body}</svg>"
    )
    .into_bytes()
}

pub(crate) struct FolkAssets;

impl AssetSource for FolkAssets {
    fn load(&self, path: &str) -> anyhow::Result<Option<Cow<'static, [u8]>>> {
        // Exact T3 Code SVG assets with their native viewBoxes / stroke weights.
        match path {
            "icons/stop_t3.svg" => {
                return Ok(Some(Cow::Borrowed(
                    b"<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"12\" height=\"12\" viewBox=\"0 0 12 12\" fill=\"#000\" stroke=\"none\"><rect x=\"2\" y=\"2\" width=\"8\" height=\"8\" rx=\"1.5\"/></svg>",
                )));
            }
            "icons/send_arrow_t3.svg" => {
                return Ok(Some(Cow::Borrowed(
                    b"<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"14\" height=\"14\" viewBox=\"0 0 14 14\" fill=\"none\"><path d=\"M7 11.5V2.5M7 2.5L3 6.5M7 2.5L11 6.5\" stroke=\"#000\" stroke-width=\"1.8\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/></svg>",
                )));
            }
            "icons/loader_circle.svg" => {
                return Ok(Some(Cow::Borrowed(
                    b"<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"#000\" stroke-width=\"2.1\" stroke-linecap=\"round\" stroke-linejoin=\"round\"><path d=\"M21 12a9 9 0 1 1-6.219-8.56\"/></svg>",
                )));
            }
            _ => {}
        }
        let body = match path {
            "icons/chev_left.svg" => "<path d=\"m15 18-6-6 6-6\"/>",
            "icons/chev_right.svg" => "<path d=\"m9 18 6-6-6-6\"/>",
            "icons/chev_down.svg" => "<path d=\"m6 9 6 6 6-6\"/>",
            "icons/chev_up.svg" => "<path d=\"m18 15-6-6-6 6\"/>",
            "icons/plus.svg" => "<path d=\"M5 12h14\"/><path d=\"M12 5v14\"/>",
            "icons/x.svg" => "<path d=\"M18 6 6 18\"/><path d=\"m6 6 12 12\"/>",
            "icons/refresh.svg" => "<path d=\"M3 12a9 9 0 0 1 9-9 9.75 9.75 0 0 1 6.74 2.74L21 8\"/><path d=\"M21 3v5h-5\"/><path d=\"M21 12a9 9 0 0 1-9 9 9.75 9.75 0 0 1-6.74-2.74L3 16\"/><path d=\"M8 16H3v5\"/>",
            "icons/arrow_up.svg" => "<path d=\"m5 12 7-7 7 7\"/><path d=\"M12 19V5\"/>",
            "icons/corner_up_right.svg" => "<polyline points=\"15 14 20 9 15 4\"/><path d=\"M4 20v-7a4 4 0 0 1 4-4h12\"/>",
            "icons/square.svg" => "<rect width=\"12\" height=\"12\" x=\"6\" y=\"6\" rx=\"2\" fill=\"#000\" stroke=\"none\"/>",
            "icons/search.svg" => "<circle cx=\"11\" cy=\"11\" r=\"7\"/><path d=\"m20 20-3.5-3.5\"/>",
            "icons/panel.svg" => "<rect width=\"18\" height=\"18\" x=\"3\" y=\"3\" rx=\"2\"/><path d=\"M15 3v18\"/>",
            "icons/sidebar.svg" => "<rect width=\"18\" height=\"18\" x=\"3\" y=\"3\" rx=\"2\"/><path d=\"M9 3v18\"/>",
            "icons/gear.svg" => "<circle cx=\"12\" cy=\"12\" r=\"3\"/><path d=\"M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 1 1-4 0v-.09a1.65 1.65 0 0 0-1-1.51 1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 1 1-2.83-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 1 1 0-4h.09a1.65 1.65 0 0 0 1.51-1 1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 1 1 2.83-2.83l.06.06a1.65 1.65 0 0 0 1.82.33h.08a1.65 1.65 0 0 0 1-1.51V3a2 2 0 1 1 4 0v.09a1.65 1.65 0 0 0 1 1.51h.08a1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82v.08a1.65 1.65 0 0 0 1.51 1H21a2 2 0 1 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1z\"/>",
            "icons/sliders.svg" => "<line x1=\"4\" x2=\"20\" y1=\"8\" y2=\"8\"/><circle cx=\"9\" cy=\"8\" r=\"2.2\" fill=\"#000\" stroke=\"none\"/><line x1=\"4\" x2=\"20\" y1=\"16\" y2=\"16\"/><circle cx=\"15\" cy=\"16\" r=\"2.2\" fill=\"#000\" stroke=\"none\"/>",
            "icons/folder.svg" => "<path d=\"M20 20a2 2 0 0 0 2-2V8a2 2 0 0 0-2-2h-7.9a2 2 0 0 1-1.69-.9L9.6 3.9A2 2 0 0 0 7.93 3H4a2 2 0 0 0-2 2v13a2 2 0 0 0 2 2Z\"/>",
            "icons/folder_open.svg" => "<path d=\"m6 14 1.5-2.9A2 2 0 0 1 9.24 10H20a2 2 0 0 1 1.94 2.5l-1.54 6a2 2 0 0 1-1.95 1.5H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h3.9a2 2 0 0 1 1.69.9l.81 1.2a2 2 0 0 0 1.67.9H18a2 2 0 0 1 2 2v2\"/>",
            "icons/copy.svg" => "<rect width=\"13\" height=\"13\" x=\"9\" y=\"9\" rx=\"2\"/><path d=\"M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1\"/>",
            "icons/check.svg" => "<path d=\"M20 6 9 17l-5-5\"/>",
            "icons/square_pen.svg" => "<path d=\"M12 3H5a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h14a2 2 0 0 0 2-2v-7\"/><path d=\"M18.375 2.625a2.121 2.121 0 1 1 3 3L12 15l-4 1 1-4Z\"/>",
            "icons/folder_plus.svg" => "<path d=\"M12 10v6\"/><path d=\"M9 13h6\"/><path d=\"M20 20a2 2 0 0 0 2-2V8a2 2 0 0 0-2-2h-7.9a2 2 0 0 1-1.69-.9L9.6 3.9A2 2 0 0 0 7.93 3H4a2 2 0 0 0-2 2v13a2 2 0 0 0 2 2Z\"/>",
            "icons/trash.svg" => "<path d=\"M3 6h18\"/><path d=\"M19 6v14c0 1-1 2-2 2H7c-1 0-2-1-2-2V6\"/><path d=\"M8 6V4c0-1 1-2 2-2h4c1 0 2 1 2 2v2\"/>",
            "icons/info.svg" => "<circle cx=\"12\" cy=\"12\" r=\"9\"/><path d=\"M12 16v-4\"/><path d=\"M12 8h.01\"/>",
            "icons/server.svg" => "<rect width=\"18\" height=\"7\" x=\"3\" y=\"3\" rx=\"2\"/><rect width=\"18\" height=\"7\" x=\"3\" y=\"14\" rx=\"2\"/><line x1=\"7\" x2=\"7.01\" y1=\"6.5\" y2=\"6.5\"/><line x1=\"7\" x2=\"7.01\" y1=\"17.5\" y2=\"17.5\"/>",
            "icons/keyboard.svg" => "<rect width=\"20\" height=\"14\" x=\"2\" y=\"5\" rx=\"2\"/><path d=\"M6 9h.01M10 9h.01M14 9h.01M18 9h.01M6 13h.01M18 13h.01M9 13h6\"/>",
            "icons/file_text.svg" => "<path d=\"M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7Z\"/><path d=\"M14 2v4a2 2 0 0 0 2 2h4\"/><path d=\"M8 13h8\"/><path d=\"M8 17h6\"/>",
            "icons/file_diff.svg" => "<path d=\"M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7Z\"/><path d=\"M9 10h6\"/><path d=\"M12 7v6\"/><path d=\"M9 17h6\"/>",
            "icons/layout_grid.svg" => "<rect width=\"7\" height=\"7\" x=\"3\" y=\"3\" rx=\"1.5\"/><rect width=\"7\" height=\"7\" x=\"14\" y=\"3\" rx=\"1.5\"/><rect width=\"7\" height=\"7\" x=\"14\" y=\"14\" rx=\"1.5\"/><rect width=\"7\" height=\"7\" x=\"3\" y=\"14\" rx=\"1.5\"/>",
            "icons/circle.svg" => "<circle cx=\"12\" cy=\"12\" r=\"8\"/>",
            "icons/circle_dot.svg" => "<circle cx=\"12\" cy=\"12\" r=\"8\"/><circle cx=\"12\" cy=\"12\" r=\"2.2\" fill=\"#000\" stroke=\"none\"/>",
            "icons/circle_dashed.svg" => "<path d=\"M10.1 2.182a10 10 0 0 1 3.8 0\"/><path d=\"M13.9 21.818a10 10 0 0 1-3.8 0\"/><path d=\"M17.609 3.721a10 10 0 0 1 2.69 2.7\"/><path d=\"M2.182 13.9a10 10 0 0 1 0-3.8\"/><path d=\"M20.279 17.609a10 10 0 0 1-2.7 2.69\"/><path d=\"M21.818 10.1a10 10 0 0 1 0 3.8\"/><path d=\"M3.721 6.391a10 10 0 0 1 2.7-2.69\"/><path d=\"M6.391 20.279a10 10 0 0 1-2.69-2.7\"/>",
            "icons/brain.svg" => "<path d=\"M12 5a3 3 0 1 0-5.997.125 4 4 0 0 0-2.526 5.77 4 4 0 0 0 .556 6.588A4 4 0 1 0 12 18Z\"/><path d=\"M12 5a3 3 0 1 1 5.997.125 4 4 0 0 1 2.526 5.77 4 4 0 0 1-.556 6.588A4 4 0 1 1 12 18Z\"/><path d=\"M15 13a4.5 4.5 0 0 1-3-4 4.5 4.5 0 0 1-3 4\"/><path d=\"M17.599 6.5a3 3 0 0 0 .399-1.375\"/><path d=\"M6.003 5.125A3 3 0 0 0 6.401 6.5\"/><path d=\"M3.477 10.896a4 4 0 0 1 .585-.396\"/><path d=\"M19.938 10.5a4 4 0 0 1 .585.396\"/><path d=\"M6 18a4 4 0 0 1-1.967-.516\"/><path d=\"M19.967 17.484A4 4 0 0 1 18 18\"/>",
            "icons/bot.svg" => "<path d=\"M12 8V4H8\"/><rect width=\"16\" height=\"12\" x=\"4\" y=\"8\" rx=\"2\"/><path d=\"M2 14h2\"/><path d=\"M20 14h2\"/><path d=\"M15 13v2\"/><path d=\"M9 13v2\"/>",
            "icons/redo2.svg" => "<path d=\"m15 14 5-5-5-5\"/><path d=\"M20 9H9.5A5.5 5.5 0 0 0 4 14.5A5.5 5.5 0 0 0 9.5 20H13\"/>",
            "icons/pencil.svg" => "<path d=\"M17 3a2.85 2.83 0 1 1 4 4L7.5 20.5 2 22l1.5-5.5Z\"/>",
            "icons/wrap.svg" => "<path d=\"M3 6h18\"/><path d=\"M3 12h14a3 3 0 0 1 0 6h-5\"/><path d=\"m15 15-3 3 3 3\"/><path d=\"M3 18h5\"/>",
            "icons/git_branch.svg" => "<line x1=\"6\" x2=\"6\" y1=\"3\" y2=\"15\"/><circle cx=\"18\" cy=\"6\" r=\"3\"/><circle cx=\"6\" cy=\"18\" r=\"3\"/><path d=\"M18 9a9 9 0 0 1-9 9\"/>",
            "icons/shield.svg" => "<path d=\"M20 13c0 5-3.5 7.5-7.66 8.95a1 1 0 0 1-.67-.01C7.5 20.5 4 18 4 13V6a1 1 0 0 1 1-1c2 0 4.5-1.2 6.24-2.72a1.17 1.17 0 0 1 1.52 0C14.51 3.81 17 5 19 5a1 1 0 0 1 1 1z\"/>",
            "icons/arrow_up_right.svg" => "<path d=\"M7 7h10v10\"/><path d=\"M7 17 17 7\"/>",
            "icons/bookmark.svg" => "<path d=\"m19 21-7-4-7 4V5a2 2 0 0 1 2-2h10a2 2 0 0 1 2 2v16z\"/>",
            "icons/reply.svg" => "<polyline points=\"9 17 4 12 9 7\"/><path d=\"M20 18v-2a4 4 0 0 0-4-4H4\"/>",
            "icons/git_fork.svg" => "<circle cx=\"12\" cy=\"18\" r=\"3\"/><circle cx=\"6\" cy=\"6\" r=\"3\"/><circle cx=\"18\" cy=\"6\" r=\"3\"/><path d=\"M18 9v2c0 .6-.4 1-1 1H7c-.6 0-1-.4-1-1V9\"/><path d=\"M12 12v3\"/>",
            "icons/terminal.svg" => "<polyline points=\"4 17 10 11 4 5\"/><line x1=\"12\" x2=\"20\" y1=\"19\" y2=\"19\"/>",
            "icons/globe.svg" => "<circle cx=\"12\" cy=\"12\" r=\"9\"/><path d=\"M3 12h18\"/><path d=\"M12 3a14 14 0 0 1 0 18\"/><path d=\"M12 3a14 14 0 0 0 0 18\"/>",
            "icons/more_horizontal.svg" => "<circle cx=\"5\" cy=\"12\" r=\"1.45\" fill=\"#000\" stroke=\"none\"/><circle cx=\"12\" cy=\"12\" r=\"1.45\" fill=\"#000\" stroke=\"none\"/><circle cx=\"19\" cy=\"12\" r=\"1.45\" fill=\"#000\" stroke=\"none\"/>",
            "icons/detach.svg" => "<path d=\"M15 3h6v6\"/><path d=\"M10 14 21 3\"/><path d=\"M18 13v6a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h6\"/>",
            "icons/dock.svg" => "<rect width=\"18\" height=\"18\" x=\"3\" y=\"3\" rx=\"2\"/><path d=\"M15 3v18\"/><path d=\"m8 9 3 3-3 3\"/>",
            _ => return Ok(None),
        };
        Ok(Some(Cow::Owned(svg_wrap(body))))
    }

    fn list(&self, _path: &str) -> anyhow::Result<Vec<SharedString>> {
        Ok(Vec::new())
    }
}

/// Theme-adaptive Silver Stamp Folk mark rendered directly via GPUI `canvas` + `PathBuilder`.
pub(crate) fn folk_mark(t: Theme, sz: f32) -> impl IntoElement {
    let radius = (sz * 15.0 / 64.0).round().max(3.0);
    div()
        .w(spx(sz))
        .h(spx(sz))
        .flex_shrink_0()
        .rounded(spx(radius))
        .bg(t.mark_bg)
        .border_1()
        .border_color(t.mark_border)
        .child(
            canvas(
                move |_, _, _| {},
                move |bounds: Bounds<gpui::Pixels>, _, window, _| {
                    let w: f32 = bounds.size.width.into();
                    let h: f32 = bounds.size.height.into();
                    let ox: f32 = bounds.origin.x.into();
                    let oy: f32 = bounds.origin.y.into();
                    let pt = |x: f32, y: f32| point(px(ox + x * w / 64.0), px(oy + y * h / 64.0));

                    // 1. Chamfered F silhouette
                    let mut f_path = PathBuilder::fill();
                    f_path.move_to(pt(18.0, 50.0));
                    f_path.line_to(pt(18.0, 14.0));
                    f_path.line_to(pt(47.0, 14.0));
                    f_path.line_to(pt(42.5, 23.0));
                    f_path.line_to(pt(28.0, 23.0));
                    f_path.line_to(pt(28.0, 29.5));
                    f_path.line_to(pt(41.5, 29.5));
                    f_path.line_to(pt(37.5, 38.0));
                    f_path.line_to(pt(28.0, 38.0));
                    f_path.line_to(pt(28.0, 50.0));
                    f_path.close();
                    if let Ok(path) = f_path.build() {
                        window.paint_path(path, t.mark_fg);
                    }

                    // 2. Bottom-right architectural accent keystone
                    let mut accent = PathBuilder::fill();
                    accent.move_to(pt(38.0, 42.0));
                    accent.line_to(pt(47.0, 42.0));
                    accent.line_to(pt(47.0, 50.0));
                    accent.line_to(pt(38.0, 50.0));
                    accent.close();
                    if let Ok(path) = accent.build() {
                        window.paint_path(path, t.mark_accent);
                    }
                },
            )
            .size_full(),
        )
}
