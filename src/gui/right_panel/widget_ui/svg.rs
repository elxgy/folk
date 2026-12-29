// Pure-Rust, zero-dependency, theme-aware native SVG renderer for Folk widgets.
// Supports viewBox, <g>, <path> (M/L/H/V/C/S/Q/T/A/Z), <circle>, <ellipse>, <rect>,
// <line>, <polyline>, <polygon>, <text>, transforms, stroke-dasharray, non-convex
// ear-clipping polygon fills, and Folk CSS theme variables (var(--accent), var(--ink), ...).
use crate::gui::theme::*;
use eframe::egui::{self, Align2, Color32, Pos2, Rect, Shape, Stroke};
use std::f32::consts::{PI, TAU};

const MAX_PRIMITIVES: usize = 256;
const MAX_POINTS_PER_PATH: usize = 1024;
const MAX_DEPTH: usize = 16;

#[derive(Clone, Copy, Debug)]
struct Affine {
    // [a c e]
    // [b d f]
    a: f32,
    b: f32,
    c: f32,
    d: f32,
    e: f32,
    f: f32,
}

impl Affine {
    fn identity() -> Self {
        Self {
            a: 1.0,
            b: 0.0,
            c: 0.0,
            d: 1.0,
            e: 0.0,
            f: 0.0,
        }
    }

    fn mul(self, rhs: Self) -> Self {
        Self {
            a: self.a * rhs.a + self.c * rhs.b,
            b: self.b * rhs.a + self.d * rhs.b,
            c: self.a * rhs.c + self.c * rhs.d,
            d: self.b * rhs.c + self.d * rhs.d,
            e: self.a * rhs.e + self.c * rhs.f + self.e,
            f: self.b * rhs.e + self.d * rhs.f + self.f,
        }
    }

    fn apply(self, x: f32, y: f32) -> Pos2 {
        Pos2::new(self.a * x + self.c * y + self.e, self.b * x + self.d * y + self.f)
    }

    fn avg_scale(self) -> f32 {
        let sx = (self.a * self.a + self.b * self.b).sqrt();
        let sy = (self.c * self.c + self.d * self.d).sqrt();
        ((sx + sy) * 0.5).max(0.01)
    }
}

#[derive(Clone, Debug)]
struct SvgStyle {
    fill: Option<Color32>,
    stroke: Option<Color32>,
    stroke_width: f32,
    stroke_linecap_round: bool,
    dasharray: Vec<f32>,
    dashoffset: f32,
    opacity: f32,
    fill_opacity: f32,
    stroke_opacity: f32,
    current_color: Color32,
    font_size: f32,
    font_bold: bool,
    font_mono: bool,
    text_anchor: Align2,
}

impl SvgStyle {
    fn root(current_color: Color32) -> Self {
        Self {
            fill: Some(current_color),
            stroke: None,
            stroke_width: 1.0,
            stroke_linecap_round: false,
            dasharray: Vec::new(),
            dashoffset: 0.0,
            opacity: 1.0,
            fill_opacity: 1.0,
            stroke_opacity: 1.0,
            current_color,
            font_size: 12.0,
            font_bold: false,
            font_mono: false,
            text_anchor: Align2::LEFT_CENTER,
        }
    }

    fn apply_attrs(&mut self, attrs: &[(String, String)]) {
        if let Some(v) = find_attr(attrs, "color") {
            if let Some(c) = parse_color(v, self.current_color) {
                self.current_color = c;
            }
        }
        // Apply inline style first, then explicit XML attributes (or vice versa — inline style overrides in CSS).
        let mut apply_kv = |k: &str, v: &str| {
            let v = v.trim();
            match k {
                "color" => {
                    if let Some(c) = parse_color(v, self.current_color) {
                        self.current_color = c;
                    }
                }
                "fill" => {
                    if v.eq_ignore_ascii_case("none") || v.eq_ignore_ascii_case("transparent") {
                        self.fill = None;
                    } else if let Some(c) = parse_color(v, self.current_color) {
                        self.fill = Some(c);
                    }
                }
                "stroke" => {
                    if v.eq_ignore_ascii_case("none") || v.eq_ignore_ascii_case("transparent") {
                        self.stroke = None;
                    } else if let Some(c) = parse_color(v, self.current_color) {
                        self.stroke = Some(c);
                    }
                }
                "stroke-width" => {
                    if let Some(w) = parse_px(v) {
                        self.stroke_width = w.clamp(0.0, 64.0);
                    }
                }
                "stroke-linecap" => {
                    self.stroke_linecap_round = v.eq_ignore_ascii_case("round");
                }
                "stroke-dasharray" => {
                    if v.eq_ignore_ascii_case("none") {
                        self.dasharray.clear();
                    } else {
                        let nums = parse_num_list(v);
                        if !nums.is_empty() && nums.iter().all(|n| *n >= 0.0) && nums.iter().sum::<f32>() > 0.01 {
                            self.dasharray = nums;
                        }
                    }
                }
                "stroke-dashoffset" => {
                    if let Some(off) = parse_px(v) {
                        self.dashoffset = off;
                    }
                }
                "opacity" => {
                    if let Ok(o) = v.parse::<f32>() {
                        self.opacity = (self.opacity * o.clamp(0.0, 1.0)).clamp(0.0, 1.0);
                    }
                }
                "fill-opacity" => {
                    if let Ok(o) = v.parse::<f32>() {
                        self.fill_opacity = o.clamp(0.0, 1.0);
                    }
                }
                "stroke-opacity" => {
                    if let Ok(o) = v.parse::<f32>() {
                        self.stroke_opacity = o.clamp(0.0, 1.0);
                    }
                }
                "font-size" => {
                    if let Some(sz) = parse_px(v) {
                        self.font_size = sz.clamp(4.0, 128.0);
                    }
                }
                "font-weight" => {
                    self.font_bold = matches!(v, "bold" | "600" | "700" | "800" | "900" | "medium" | "500");
                }
                "font-family" => {
                    self.font_mono = v.to_ascii_lowercase().contains("mono");
                }
                "text-anchor" => {
                    self.text_anchor = match v {
                        "middle" => Align2::CENTER_CENTER,
                        "end" => Align2::RIGHT_CENTER,
                        _ => Align2::LEFT_CENTER,
                    };
                }
                _ => {}
            }
        };
        for (k, v) in attrs {
            if k != "style" {
                apply_kv(k, v);
            }
        }
        if let Some(style_str) = find_attr(attrs, "style") {
            for decl in style_str.split(';') {
                if let Some((k, v)) = decl.split_once(':') {
                    apply_kv(k.trim(), v.trim());
                }
            }
        }
    }

    fn effective_fill(&self) -> Option<Color32> {
        let c = self.fill?;
        let a = ((c.a() as f32) * self.opacity * self.fill_opacity)
            .round()
            .clamp(0.0, 255.0) as u8;
        (a > 0).then(|| with_alpha(c, a))
    }

    fn effective_stroke(&self) -> Option<Color32> {
        if self.stroke_width <= 0.01 {
            return None;
        }
        let c = self.stroke?;
        let a = ((c.a() as f32) * self.opacity * self.stroke_opacity)
            .round()
            .clamp(0.0, 255.0) as u8;
        (a > 0).then(|| with_alpha(c, a))
    }
}

#[derive(Debug)]
struct SvgNode {
    tag: String,
    attrs: Vec<(String, String)>,
    text: String,
    children: Vec<SvgNode>,
}

/// Render an inline SVG document into `rect`, preserving aspect ratio and mapping
/// Folk CSS variables (`var(--accent)`, `var(--ink)`, etc.) to the active theme.
pub(super) fn render_svg(
    painter: &egui::Painter,
    rect: Rect,
    markup: &str,
    current_color: Color32,
) -> bool {
    let Some(root) = parse_svg_root(markup) else {
        return false;
    };
    let (vx, vy, vw, vh) = parse_viewbox(&root);
    if vw <= 0.0 || vh <= 0.0 || rect.width() <= 1.0 || rect.height() <= 1.0 {
        return false;
    }
    let scale = (rect.width() / vw).min(rect.height() / vh);
    let ox = rect.left() + (rect.width() - vw * scale) * 0.5 - vx * scale;
    let oy = rect.top() + (rect.height() - vh * scale) * 0.5 - vy * scale;
    let root_xf = Affine {
        a: scale,
        b: 0.0,
        c: 0.0,
        d: scale,
        e: ox,
        f: oy,
    };
    let mut base_style = SvgStyle::root(current_color);
    base_style.apply_attrs(&root.attrs);
    let clip_painter = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
    let mut budget = MAX_PRIMITIVES;
    for child in &root.children {
        draw_node(&clip_painter, child, root_xf, &base_style, 0, &mut budget);
    }
    true
}

fn parse_viewbox(svg: &SvgNode) -> (f32, f32, f32, f32) {
    if let Some(vb) = find_attr(&svg.attrs, "viewBox").or_else(|| find_attr(&svg.attrs, "viewbox")) {
        let nums = parse_num_list(vb);
        if nums.len() >= 4 && nums[2] > 0.0 && nums[3] > 0.0 {
            return (nums[0], nums[1], nums[2], nums[3]);
        }
    }
    let w = find_attr(&svg.attrs, "width").and_then(parse_px).unwrap_or(100.0);
    let h = find_attr(&svg.attrs, "height").and_then(parse_px).unwrap_or(100.0);
    (0.0, 0.0, w.max(1.0), h.max(1.0))
}

fn draw_node(
    painter: &egui::Painter,
    node: &SvgNode,
    parent_xf: Affine,
    parent_style: &SvgStyle,
    depth: usize,
    budget: &mut usize,
) {
    if depth > MAX_DEPTH || *budget == 0 {
        return;
    }
    let mut style = parent_style.clone();
    style.apply_attrs(&node.attrs);
    let xf = if let Some(tf) = find_attr(&node.attrs, "transform") {
        parent_xf.mul(parse_transform(tf))
    } else {
        parent_xf
    };

    match node.tag.as_str() {
        "g" | "svg" => {
            for child in &node.children {
                draw_node(painter, child, xf, &style, depth + 1, budget);
            }
        }
        "defs" | "title" | "desc" | "style" | "metadata" => {}
        "circle" => {
            *budget = budget.saturating_sub(1);
            let cx = attr_f32(&node.attrs, "cx", 0.0);
            let cy = attr_f32(&node.attrs, "cy", 0.0);
            let r = attr_f32(&node.attrs, "r", 0.0);
            if r > 0.0 {
                let pts = sample_ellipse(cx, cy, r, r, 48, xf);
                paint_subpath(painter, &pts, true, &style, xf.avg_scale());
            }
        }
        "ellipse" => {
            *budget = budget.saturating_sub(1);
            let cx = attr_f32(&node.attrs, "cx", 0.0);
            let cy = attr_f32(&node.attrs, "cy", 0.0);
            let rx = attr_f32(&node.attrs, "rx", 0.0);
            let ry = attr_f32(&node.attrs, "ry", 0.0);
            if rx > 0.0 && ry > 0.0 {
                let pts = sample_ellipse(cx, cy, rx, ry, 48, xf);
                paint_subpath(painter, &pts, true, &style, xf.avg_scale());
            }
        }
        "rect" => {
            *budget = budget.saturating_sub(1);
            let x = attr_f32(&node.attrs, "x", 0.0);
            let y = attr_f32(&node.attrs, "y", 0.0);
            let w = attr_f32(&node.attrs, "width", 0.0);
            let h = attr_f32(&node.attrs, "height", 0.0);
            if w > 0.0 && h > 0.0 {
                let rx = attr_f32(&node.attrs, "rx", 0.0);
                let ry = attr_f32(&node.attrs, "ry", rx);
                let rx = if rx == 0.0 && ry > 0.0 { ry } else { rx };
                let pts = sample_rounded_rect(x, y, w, h, rx.min(w * 0.5), ry.min(h * 0.5), xf);
                paint_subpath(painter, &pts, true, &style, xf.avg_scale());
            }
        }
        "line" => {
            *budget = budget.saturating_sub(1);
            let p0 = xf.apply(attr_f32(&node.attrs, "x1", 0.0), attr_f32(&node.attrs, "y1", 0.0));
            let p1 = xf.apply(attr_f32(&node.attrs, "x2", 0.0), attr_f32(&node.attrs, "y2", 0.0));
            paint_stroke_only(painter, &[p0, p1], false, &style, xf.avg_scale());
        }
        "polyline" | "polygon" => {
            *budget = budget.saturating_sub(1);
            let closed = node.tag == "polygon";
            if let Some(raw) = find_attr(&node.attrs, "points") {
                let nums = parse_num_list(raw);
                let pts: Vec<Pos2> = nums
                    .chunks_exact(2)
                    .take(MAX_POINTS_PER_PATH)
                    .map(|pair| xf.apply(pair[0], pair[1]))
                    .collect();
                if pts.len() >= 2 {
                    paint_subpath(painter, &pts, closed, &style, xf.avg_scale());
                }
            }
        }
        "path" => {
            *budget = budget.saturating_sub(1);
            if let Some(d) = find_attr(&node.attrs, "d") {
                for (raw_pts, closed) in parse_path_subpaths(d) {
                    let pts: Vec<Pos2> = raw_pts.into_iter().map(|(x, y)| xf.apply(x, y)).collect();
                    if pts.len() >= 2 {
                        paint_subpath(painter, &pts, closed, &style, xf.avg_scale());
                    }
                }
            }
        }
        "text" => {
            *budget = budget.saturating_sub(1);
            let content = node.text.trim();
            if !content.is_empty() {
                if let Some(col) = style.effective_fill() {
                    let x = attr_f32(&node.attrs, "x", 0.0);
                    let y = attr_f32(&node.attrs, "y", 0.0);
                    let pos = xf.apply(x, y);
                    let sz = (style.font_size * xf.avg_scale()).clamp(8.0, 48.0);
                    let font = if style.font_mono {
                        mono(sz)
                    } else if style.font_bold {
                        fm(sz)
                    } else {
                        f(sz)
                    };
                    painter.text(pos, style.text_anchor, content, font, col);
                }
            }
        }
        _ => {}
    }
}

fn sample_ellipse(cx: f32, cy: f32, rx: f32, ry: f32, segs: usize, xf: Affine) -> Vec<Pos2> {
    (0..segs)
        .map(|i| {
            // Start at 3 o'clock (SVG standard for circle stroke-dasharray).
            let a = TAU * (i as f32 / segs as f32);
            xf.apply(cx + rx * a.cos(), cy + ry * a.sin())
        })
        .collect()
}

fn sample_rounded_rect(
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    rx: f32,
    ry: f32,
    xf: Affine,
) -> Vec<Pos2> {
    if rx <= 0.01 && ry <= 0.01 {
        return vec![
            xf.apply(x, y),
            xf.apply(x + w, y),
            xf.apply(x + w, y + h),
            xf.apply(x, y + h),
        ];
    }
    let mut pts = Vec::with_capacity(32);
    let corners = [
        (x + w - rx, y + ry, -PI * 0.5, 0.0),
        (x + w - rx, y + h - ry, 0.0, PI * 0.5),
        (x + rx, y + h - ry, PI * 0.5, PI),
        (x + rx, y + ry, PI, PI * 1.5),
    ];
    let steps = 6;
    for (cx, cy, a0, a1) in corners {
        for i in 0..=steps {
            let a = a0 + (a1 - a0) * (i as f32 / steps as f32);
            pts.push(xf.apply(cx + rx * a.cos(), cy + ry * a.sin()));
        }
    }
    pts
}

fn paint_subpath(
    painter: &egui::Painter,
    pts: &[Pos2],
    closed: bool,
    style: &SvgStyle,
    scale: f32,
) {
    if pts.len() < 2 {
        return;
    }
    if let Some(fill) = style.effective_fill() {
        if pts.len() >= 3 {
            fill_polygon(painter, pts, fill);
        }
    }
    paint_stroke_only(painter, pts, closed, style, scale);
}

fn paint_stroke_only(
    painter: &egui::Painter,
    pts: &[Pos2],
    closed: bool,
    style: &SvgStyle,
    scale: f32,
) {
    let Some(stroke_col) = style.effective_stroke() else {
        return;
    };
    let width = (style.stroke_width * scale).clamp(0.5, 36.0);
    let stroke = Stroke::new(width, stroke_col);
    let cap_r = (width * 0.5).max(0.5);

    if style.dasharray.is_empty() {
        if closed {
            painter.add(Shape::closed_line(pts.to_vec(), stroke));
        } else {
            painter.add(Shape::line(pts.to_vec(), stroke));
            if style.stroke_linecap_round && width >= 2.0 {
                painter.circle_filled(pts[0], cap_r, stroke_col);
                painter.circle_filled(*pts.last().unwrap(), cap_r, stroke_col);
            }
        }
        return;
    }

    // Dash-array rendering (great for custom circular gauges & dotted diagrams).
    let mut ring: Vec<Pos2> = pts.to_vec();
    if closed && ring.first() != ring.last() {
        ring.push(ring[0]);
    }
    let pattern: Vec<f32> = if style.dasharray.len() % 2 == 1 {
        style
            .dasharray
            .iter()
            .chain(style.dasharray.iter())
            .map(|d| (*d * scale).max(0.5))
            .collect()
    } else {
        style
            .dasharray
            .iter()
            .map(|d| (*d * scale).max(0.5))
            .collect()
    };
    let pat_len: f32 = pattern.iter().sum();
    if pat_len <= 0.1 {
        return;
    }
    let mut offset = (style.dashoffset * scale).rem_euclid(pat_len);
    let mut pat_idx = 0usize;
    while offset >= pattern[pat_idx] {
        offset -= pattern[pat_idx];
        pat_idx = (pat_idx + 1) % pattern.len();
    }
    let mut rem_dash = pattern[pat_idx] - offset;
    let mut drawing = pat_idx % 2 == 0;
    let mut cur_seg: Vec<Pos2> = Vec::new();
    let flush = |seg: &mut Vec<Pos2>| {
        if seg.len() >= 2 {
            painter.add(Shape::line(seg.clone(), stroke));
            if style.stroke_linecap_round && width >= 2.0 {
                painter.circle_filled(seg[0], cap_r, stroke_col);
                painter.circle_filled(*seg.last().unwrap(), cap_r, stroke_col);
            }
        }
        seg.clear();
    };
    for pair in ring.windows(2) {
        let mut a = pair[0];
        let b = pair[1];
        let mut seg_len = a.distance(b);
        while seg_len > 1e-3 {
            if drawing && cur_seg.is_empty() {
                cur_seg.push(a);
            }
            if rem_dash <= seg_len {
                let t = rem_dash / seg_len;
                let mid = Pos2::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t);
                if drawing {
                    cur_seg.push(mid);
                    flush(&mut cur_seg);
                }
                a = mid;
                seg_len -= rem_dash;
                pat_idx = (pat_idx + 1) % pattern.len();
                rem_dash = pattern[pat_idx];
                drawing = pat_idx % 2 == 0;
            } else {
                if drawing {
                    cur_seg.push(b);
                }
                rem_dash -= seg_len;
                seg_len = 0.0;
            }
        }
    }
    flush(&mut cur_seg);
}

/// Fill any simple polygon (convex or non-convex) using clean ear-clipping into an `egui::Mesh`.
fn fill_polygon(painter: &egui::Painter, raw_pts: &[Pos2], color: Color32) {
    let mut pts: Vec<Pos2> = Vec::with_capacity(raw_pts.len());
    for &p in raw_pts {
        if pts.last().is_none_or(|prev| prev.distance_sq(p) > 0.04) {
            pts.push(p);
        }
    }
    if pts.len() >= 2 && pts.first().unwrap().distance_sq(*pts.last().unwrap()) <= 0.04 {
        pts.pop();
    }
    if pts.len() < 3 {
        return;
    }
    // Compute signed area; normalize to CCW (positive area in screen coords means CW visually, we just want consistent winding).
    let mut area2 = 0.0_f32;
    for i in 0..pts.len() {
        let a = pts[i];
        let b = pts[(i + 1) % pts.len()];
        area2 += a.x * b.y - b.x * a.y;
    }
    if area2.abs() < 0.05 {
        return;
    }
    if area2 < 0.0 {
        pts.reverse();
    }

    let mut mesh = egui::Mesh::default();
    for &p in &pts {
        mesh.colored_vertex(p, color);
    }
    let mut indices: Vec<u32> = (0..pts.len() as u32).collect();
    let cross = |a: Pos2, b: Pos2, c: Pos2| (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
    let point_in_tri = |p: Pos2, a: Pos2, b: Pos2, c: Pos2| -> bool {
        let c1 = cross(a, b, p);
        let c2 = cross(b, c, p);
        let c3 = cross(c, a, p);
        c1 >= -1e-4 && c2 >= -1e-4 && c3 >= -1e-4
    };
    let mut guard = indices.len() * indices.len() + 8;
    while indices.len() > 3 && guard > 0 {
        guard -= 1;
        let n = indices.len();
        let mut clipped = false;
        for i in 0..n {
            let i0 = indices[(i + n - 1) % n];
            let i1 = indices[i];
            let i2 = indices[(i + 1) % n];
            let (a, b, c) = (pts[i0 as usize], pts[i1 as usize], pts[i2 as usize]);
            if cross(a, b, c) <= 1e-4 {
                continue;
            }
            let any_inside = indices.iter().any(|&idx| {
                idx != i0 && idx != i1 && idx != i2 && point_in_tri(pts[idx as usize], a, b, c)
            });
            if !any_inside {
                mesh.add_triangle(i0, i1, i2);
                indices.remove(i);
                clipped = true;
                break;
            }
        }
        if !clipped {
            // Degenerate/self-intersecting fallback: fan remaining vertices cleanly.
            for k in 1..indices.len().saturating_sub(1) {
                mesh.add_triangle(indices[0], indices[k], indices[k + 1]);
            }
            indices.clear();
            break;
        }
    }
    if indices.len() == 3 {
        mesh.add_triangle(indices[0], indices[1], indices[2]);
    }
    if !mesh.indices.is_empty() {
        painter.add(Shape::mesh(mesh));
    }
}

// ---------------------------------------------------------------------------
// SVG Path `d` attribute parser (M/L/H/V/C/S/Q/T/A/Z)
// ---------------------------------------------------------------------------

fn parse_path_subpaths(d: &str) -> Vec<(Vec<(f32, f32)>, bool)> {
    let mut subpaths: Vec<(Vec<(f32, f32)>, bool)> = Vec::new();
    let mut cur: Vec<(f32, f32)> = Vec::new();
    let mut x = 0.0_f32;
    let mut y = 0.0_f32;
    let mut sx = 0.0_f32;
    let mut sy = 0.0_f32;
    let mut last_ctrl: Option<(f32, f32)> = None;
    let mut last_cmd = ' ';

    let bytes = d.as_bytes();
    let mut i = 0usize;
    let mut cmd = ' ';

    let skip_sep = |i: &mut usize| {
        while *i < bytes.len()
            && (bytes[*i].is_ascii_whitespace() || bytes[*i] == b',')
        {
            *i += 1;
        }
    };
    let next_num = |i: &mut usize| -> Option<f32> {
        skip_sep(i);
        let start = *i;
        if *i < bytes.len() && (bytes[*i] == b'+' || bytes[*i] == b'-') {
            *i += 1;
        }
        let mut saw_digit = false;
        while *i < bytes.len() && bytes[*i].is_ascii_digit() {
            saw_digit = true;
            *i += 1;
        }
        if *i < bytes.len() && bytes[*i] == b'.' {
            *i += 1;
            while *i < bytes.len() && bytes[*i].is_ascii_digit() {
                saw_digit = true;
                *i += 1;
            }
        }
        if !saw_digit {
            *i = start;
            return None;
        }
        if *i < bytes.len() && (bytes[*i] == b'e' || bytes[*i] == b'E') {
            let exp_start = *i;
            *i += 1;
            if *i < bytes.len() && (bytes[*i] == b'+' || bytes[*i] == b'-') {
                *i += 1;
            }
            let mut exp_digits = false;
            while *i < bytes.len() && bytes[*i].is_ascii_digit() {
                exp_digits = true;
                *i += 1;
            }
            if !exp_digits {
                *i = exp_start;
            }
        }
        d[start..*i].parse::<f32>().ok().filter(|v| v.is_finite())
    };
    let next_flag = |i: &mut usize| -> Option<bool> {
        skip_sep(i);
        if *i < bytes.len() && (bytes[*i] == b'0' || bytes[*i] == b'1') {
            let v = bytes[*i] == b'1';
            *i += 1;
            Some(v)
        } else {
            None
        }
    };

    let push_pt = |cur: &mut Vec<(f32, f32)>, px: f32, py: f32| {
        if cur.len() < MAX_POINTS_PER_PATH {
            cur.push((px, py));
        }
    };

    let mut steps = 0usize;
    while i < bytes.len() && steps < 4096 {
        steps += 1;
        skip_sep(&mut i);
        if i >= bytes.len() {
            break;
        }
        if bytes[i].is_ascii_alphabetic() {
            cmd = bytes[i] as char;
            i += 1;
        } else if cmd == ' ' {
            break;
        }
        match cmd {
            'M' | 'm' => {
                let Some(nx) = next_num(&mut i) else { break };
                let Some(ny) = next_num(&mut i) else { break };
                if !cur.is_empty() {
                    subpaths.push((std::mem::take(&mut cur), false));
                }
                if cmd == 'm' {
                    x += nx;
                    y += ny;
                } else {
                    x = nx;
                    y = ny;
                }
                sx = x;
                sy = y;
                push_pt(&mut cur, x, y);
                last_ctrl = None;
                last_cmd = cmd;
                // Subsequent coordinate pairs after M/m are treated as L/l per SVG spec.
                cmd = if cmd == 'm' { 'l' } else { 'L' };
            }
            'L' | 'l' => {
                let Some(nx) = next_num(&mut i) else { break };
                let Some(ny) = next_num(&mut i) else { break };
                if cmd == 'l' {
                    x += nx;
                    y += ny;
                } else {
                    x = nx;
                    y = ny;
                }
                push_pt(&mut cur, x, y);
                last_ctrl = None;
                last_cmd = cmd;
            }
            'H' | 'h' => {
                let Some(nx) = next_num(&mut i) else { break };
                x = if cmd == 'h' { x + nx } else { nx };
                push_pt(&mut cur, x, y);
                last_ctrl = None;
                last_cmd = cmd;
            }
            'V' | 'v' => {
                let Some(ny) = next_num(&mut i) else { break };
                y = if cmd == 'v' { y + ny } else { ny };
                push_pt(&mut cur, x, y);
                last_ctrl = None;
                last_cmd = cmd;
            }
            'C' | 'c' => {
                let (Some(x1), Some(y1), Some(x2), Some(y2), Some(nx), Some(ny)) = (
                    next_num(&mut i),
                    next_num(&mut i),
                    next_num(&mut i),
                    next_num(&mut i),
                    next_num(&mut i),
                    next_num(&mut i),
                ) else {
                    break;
                };
                let (x1, y1, x2, y2, nx, ny) = if cmd == 'c' {
                    (x + x1, y + y1, x + x2, y + y2, x + nx, y + ny)
                } else {
                    (x1, y1, x2, y2, nx, ny)
                };
                sample_cubic(&mut cur, (x, y), (x1, y1), (x2, y2), (nx, ny));
                x = nx;
                y = ny;
                last_ctrl = Some((x2, y2));
                last_cmd = cmd;
            }
            'S' | 's' => {
                let (Some(x2), Some(y2), Some(nx), Some(ny)) = (
                    next_num(&mut i),
                    next_num(&mut i),
                    next_num(&mut i),
                    next_num(&mut i),
                ) else {
                    break;
                };
                let (x1, y1) = if matches!(last_cmd, 'C' | 'c' | 'S' | 's') {
                    if let Some((cx, cy)) = last_ctrl {
                        (2.0 * x - cx, 2.0 * y - cy)
                    } else {
                        (x, y)
                    }
                } else {
                    (x, y)
                };
                let (x2, y2, nx, ny) = if cmd == 's' {
                    (x + x2, y + y2, x + nx, y + ny)
                } else {
                    (x2, y2, nx, ny)
                };
                sample_cubic(&mut cur, (x, y), (x1, y1), (x2, y2), (nx, ny));
                x = nx;
                y = ny;
                last_ctrl = Some((x2, y2));
                last_cmd = cmd;
            }
            'Q' | 'q' => {
                let (Some(x1), Some(y1), Some(nx), Some(ny)) = (
                    next_num(&mut i),
                    next_num(&mut i),
                    next_num(&mut i),
                    next_num(&mut i),
                ) else {
                    break;
                };
                let (x1, y1, nx, ny) = if cmd == 'q' {
                    (x + x1, y + y1, x + nx, y + ny)
                } else {
                    (x1, y1, nx, ny)
                };
                sample_quad(&mut cur, (x, y), (x1, y1), (nx, ny));
                x = nx;
                y = ny;
                last_ctrl = Some((x1, y1));
                last_cmd = cmd;
            }
            'T' | 't' => {
                let (Some(nx), Some(ny)) = (next_num(&mut i), next_num(&mut i)) else {
                    break;
                };
                let (x1, y1) = if matches!(last_cmd, 'Q' | 'q' | 'T' | 't') {
                    if let Some((cx, cy)) = last_ctrl {
                        (2.0 * x - cx, 2.0 * y - cy)
                    } else {
                        (x, y)
                    }
                } else {
                    (x, y)
                };
                let (nx, ny) = if cmd == 't' { (x + nx, y + ny) } else { (nx, ny) };
                sample_quad(&mut cur, (x, y), (x1, y1), (nx, ny));
                x = nx;
                y = ny;
                last_ctrl = Some((x1, y1));
                last_cmd = cmd;
            }
            'A' | 'a' => {
                let (Some(rx), Some(ry), Some(rot), Some(large), Some(sweep), Some(nx), Some(ny)) = (
                    next_num(&mut i),
                    next_num(&mut i),
                    next_num(&mut i),
                    next_flag(&mut i),
                    next_flag(&mut i),
                    next_num(&mut i),
                    next_num(&mut i),
                ) else {
                    break;
                };
                let (nx, ny) = if cmd == 'a' { (x + nx, y + ny) } else { (nx, ny) };
                sample_svg_arc(&mut cur, (x, y), (nx, ny), rx, ry, rot, large, sweep);
                x = nx;
                y = ny;
                last_ctrl = None;
                last_cmd = cmd;
            }
            'Z' | 'z' => {
                if !cur.is_empty() {
                    subpaths.push((std::mem::take(&mut cur), true));
                }
                x = sx;
                y = sy;
                last_ctrl = None;
                last_cmd = cmd;
                cmd = ' ';
            }
            _ => break,
        }
    }
    if !cur.is_empty() {
        subpaths.push((cur, false));
    }
    subpaths
}

fn sample_cubic(
    out: &mut Vec<(f32, f32)>,
    p0: (f32, f32),
    p1: (f32, f32),
    p2: (f32, f32),
    p3: (f32, f32),
) {
    let steps = 16;
    for s in 1..=steps {
        if out.len() >= MAX_POINTS_PER_PATH {
            break;
        }
        let t = s as f32 / steps as f32;
        let u = 1.0 - t;
        let x = u * u * u * p0.0
            + 3.0 * u * u * t * p1.0
            + 3.0 * u * t * t * p2.0
            + t * t * t * p3.0;
        let y = u * u * u * p0.1
            + 3.0 * u * u * t * p1.1
            + 3.0 * u * t * t * p2.1
            + t * t * t * p3.1;
        out.push((x, y));
    }
}

fn sample_quad(out: &mut Vec<(f32, f32)>, p0: (f32, f32), p1: (f32, f32), p2: (f32, f32)) {
    let steps = 12;
    for s in 1..=steps {
        if out.len() >= MAX_POINTS_PER_PATH {
            break;
        }
        let t = s as f32 / steps as f32;
        let u = 1.0 - t;
        let x = u * u * p0.0 + 2.0 * u * t * p1.0 + t * t * p2.0;
        let y = u * u * p0.1 + 2.0 * u * t * p1.1 + t * t * p2.1;
        out.push((x, y));
    }
}

/// W3C SVG 1.1 F.6.5 endpoint-to-center elliptical arc conversion.
#[allow(clippy::too_many_arguments)]
fn sample_svg_arc(
    out: &mut Vec<(f32, f32)>,
    p1: (f32, f32),
    p2: (f32, f32),
    rx_in: f32,
    ry_in: f32,
    x_rot_deg: f32,
    large_arc: bool,
    sweep: bool,
) {
    let mut rx = rx_in.abs();
    let mut ry = ry_in.abs();
    if (p1.0 - p2.0).abs() < 1e-5 && (p1.1 - p2.1).abs() < 1e-5 {
        return;
    }
    if rx < 1e-5 || ry < 1e-5 {
        if out.len() < MAX_POINTS_PER_PATH {
            out.push(p2);
        }
        return;
    }
    let phi = x_rot_deg.to_radians();
    let (sin_p, cos_p) = phi.sin_cos();
    let dx2 = (p1.0 - p2.0) * 0.5;
    let dy2 = (p1.1 - p2.1) * 0.5;
    let x1p = cos_p * dx2 + sin_p * dy2;
    let y1p = -sin_p * dx2 + cos_p * dy2;

    let lambda = (x1p * x1p) / (rx * rx) + (y1p * y1p) / (ry * ry);
    if lambda > 1.0 {
        let s = lambda.sqrt();
        rx *= s;
        ry *= s;
    }
    let rx2 = rx * rx;
    let ry2 = ry * ry;
    let x1p2 = x1p * x1p;
    let y1p2 = y1p * y1p;
    let num = (rx2 * ry2 - rx2 * y1p2 - ry2 * x1p2).max(0.0);
    let den = (rx2 * y1p2 + ry2 * x1p2).max(1e-9);
    let sign = if large_arc == sweep { -1.0 } else { 1.0 };
    let coef = sign * (num / den).sqrt();
    let cxp = coef * (rx * y1p / ry);
    let cyp = coef * (-ry * x1p / rx);
    let cx = cos_p * cxp - sin_p * cyp + (p1.0 + p2.0) * 0.5;
    let cy = sin_p * cxp + cos_p * cyp + (p1.1 + p2.1) * 0.5;

    let angle = |ux: f32, uy: f32, vx: f32, vy: f32| -> f32 {
        let dot = ux * vx + uy * vy;
        let len = ((ux * ux + uy * uy) * (vx * vx + vy * vy)).sqrt().max(1e-9);
        let a = (dot / len).clamp(-1.0, 1.0).acos();
        if ux * vy - uy * vx < 0.0 {
            -a
        } else {
            a
        }
    };
    let ux = (x1p - cxp) / rx;
    let uy = (y1p - cyp) / ry;
    let vx = (-x1p - cxp) / rx;
    let vy = (-y1p - cyp) / ry;
    let theta1 = angle(1.0, 0.0, ux, uy);
    let mut dtheta = angle(ux, uy, vx, vy);
    if !sweep && dtheta > 0.0 {
        dtheta -= TAU;
    } else if sweep && dtheta < 0.0 {
        dtheta += TAU;
    }
    let steps = ((dtheta.abs() / (PI / 18.0)).ceil() as usize).clamp(8, 64);
    for s in 1..=steps {
        if out.len() >= MAX_POINTS_PER_PATH {
            break;
        }
        let a = theta1 + dtheta * (s as f32 / steps as f32);
        let (sa, ca) = a.sin_cos();
        let ex = rx * ca;
        let ey = ry * sa;
        let px = cos_p * ex - sin_p * ey + cx;
        let py = sin_p * ex + cos_p * ey + cy;
        out.push((px, py));
    }
}

// ---------------------------------------------------------------------------
// Minimal XML-ish SVG parser + CSS/Color/Transform helpers
// ---------------------------------------------------------------------------

fn parse_svg_root(input: &str) -> Option<SvgNode> {
    let clean = strip_comments(input);
    let bytes = clean.as_bytes();
    let mut i = 0usize;
    let mut stack: Vec<SvgNode> = Vec::new();
    let mut finished_svg: Option<SvgNode> = None;

    while i < bytes.len() {
        let Some(lt) = clean[i..].find('<') else {
            if let Some(top) = stack.last_mut() {
                top.text.push_str(&decode_entities(&clean[i..]));
            }
            break;
        };
        if lt > 0 {
            if let Some(top) = stack.last_mut() {
                top.text.push_str(&decode_entities(&clean[i..i + lt]));
            }
        }
        i += lt + 1;
        if i >= bytes.len() {
            break;
        }
        // Processing instruction or doctype
        if bytes[i] == b'?' || bytes[i] == b'!' {
            if let Some(gt) = clean[i..].find('>') {
                i += gt + 1;
                continue;
            }
            break;
        }
        // Closing tag
        if bytes[i] == b'/' {
            i += 1;
            let Some(gt) = clean[i..].find('>') else { break };
            let name = clean[i..i + gt].trim().to_ascii_lowercase();
            i += gt + 1;
            while let Some(node) = stack.pop() {
                let matched = node.tag == name;
                if let Some(parent) = stack.last_mut() {
                    parent.children.push(node);
                } else if node.tag == "svg" {
                    finished_svg = Some(node);
                }
                if matched {
                    break;
                }
            }
            continue;
        }
        // Opening or self-closing tag
        let Some((tag_end, self_closing, tag_name, attrs)) = parse_open_tag(&clean, i) else {
            break;
        };
        i = tag_end;
        let node = SvgNode {
            tag: tag_name,
            attrs,
            text: String::new(),
            children: Vec::new(),
        };
        if self_closing {
            if let Some(parent) = stack.last_mut() {
                parent.children.push(node);
            } else if node.tag == "svg" {
                finished_svg = Some(node);
            }
        } else if stack.len() < MAX_DEPTH + 4 {
            stack.push(node);
        }
    }
    while let Some(node) = stack.pop() {
        if let Some(parent) = stack.last_mut() {
            parent.children.push(node);
        } else if node.tag == "svg" {
            finished_svg = Some(node);
        }
    }
    finished_svg
}

fn strip_comments(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(start) = rest.find("<!--") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 4..];
        if let Some(end) = after.find("-->") {
            rest = &after[end + 3..];
        } else {
            return out;
        }
    }
    out.push_str(rest);
    out
}

fn parse_open_tag(s: &str, mut i: usize) -> Option<(usize, bool, String, Vec<(String, String)>)> {
    let bytes = s.as_bytes();
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    let name_start = i;
    while i < bytes.len()
        && !bytes[i].is_ascii_whitespace()
        && bytes[i] != b'>'
        && bytes[i] != b'/'
    {
        i += 1;
    }
    if i == name_start {
        return None;
    }
    let tag = s[name_start..i].to_ascii_lowercase();
    let mut attrs = Vec::new();
    let mut self_closing = false;

    while i < bytes.len() {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            return None;
        }
        if bytes[i] == b'>' {
            i += 1;
            break;
        }
        if bytes[i] == b'/' {
            self_closing = true;
            i += 1;
            if i < bytes.len() && bytes[i] == b'>' {
                i += 1;
            }
            break;
        }
        let k_start = i;
        while i < bytes.len()
            && !bytes[i].is_ascii_whitespace()
            && bytes[i] != b'='
            && bytes[i] != b'>'
            && bytes[i] != b'/'
        {
            i += 1;
        }
        let key = s[k_start..i].to_ascii_lowercase();
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let mut val = String::new();
        if i < bytes.len() && bytes[i] == b'=' {
            i += 1;
            while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            if i < bytes.len() && (bytes[i] == b'"' || bytes[i] == b'\'') {
                let quote = bytes[i];
                i += 1;
                let v_start = i;
                while i < bytes.len() && bytes[i] != quote {
                    i += 1;
                }
                val = decode_entities(&s[v_start..i]);
                if i < bytes.len() {
                    i += 1;
                }
            } else {
                let v_start = i;
                while i < bytes.len()
                    && !bytes[i].is_ascii_whitespace()
                    && bytes[i] != b'>'
                    && bytes[i] != b'/'
                {
                    i += 1;
                }
                val = decode_entities(&s[v_start..i]);
            }
        }
        if !key.is_empty() {
            attrs.push((key, val));
        }
    }
    Some((i, self_closing, tag, attrs))
}

fn decode_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    s.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&#39;", "'")
        .replace("&deg;", "°")
        .replace("&middot;", "·")
}

fn find_attr<'a>(attrs: &'a [(String, String)], key: &str) -> Option<&'a str> {
    let want = key.to_ascii_lowercase();
    attrs
        .iter()
        .rev()
        .find(|(k, _)| *k == want)
        .map(|(_, v)| v.as_str())
}

fn attr_f32(attrs: &[(String, String)], key: &str, default: f32) -> f32 {
    find_attr(attrs, key).and_then(parse_px).unwrap_or(default)
}

fn parse_px(s: &str) -> Option<f32> {
    let t = s.trim().trim_end_matches("px").trim();
    t.parse::<f32>().ok().filter(|v| v.is_finite())
}

fn parse_num_list(s: &str) -> Vec<f32> {
    let mut out = Vec::new();
    let bytes = s.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        while i < bytes.len()
            && !(bytes[i].is_ascii_digit() || bytes[i] == b'-' || bytes[i] == b'+' || bytes[i] == b'.')
        {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let start = i;
        if bytes[i] == b'-' || bytes[i] == b'+' {
            i += 1;
        }
        let mut digits = false;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            digits = true;
            i += 1;
        }
        if i < bytes.len() && bytes[i] == b'.' {
            i += 1;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                digits = true;
                i += 1;
            }
        }
        if digits && i < bytes.len() && (bytes[i] == b'e' || bytes[i] == b'E') {
            let e0 = i;
            i += 1;
            if i < bytes.len() && (bytes[i] == b'+' || bytes[i] == b'-') {
                i += 1;
            }
            let mut ed = false;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                ed = true;
                i += 1;
            }
            if !ed {
                i = e0;
            }
        }
        if digits {
            if let Ok(v) = s[start..i].parse::<f32>() {
                if v.is_finite() {
                    out.push(v);
                }
            }
        } else {
            i += 1;
        }
    }
    out
}

fn parse_transform(raw: &str) -> Affine {
    let mut xf = Affine::identity();
    let mut rest = raw.trim();
    while let Some(open) = rest.find('(') {
        let name = rest[..open].trim().to_ascii_lowercase();
        let after = &rest[open + 1..];
        let Some(close) = after.find(')') else { break };
        let nums = parse_num_list(&after[..close]);
        let step = match name.as_str() {
            "translate" if !nums.is_empty() => Affine {
                a: 1.0,
                b: 0.0,
                c: 0.0,
                d: 1.0,
                e: nums[0],
                f: *nums.get(1).unwrap_or(&0.0),
            },
            "scale" if !nums.is_empty() => Affine {
                a: nums[0],
                b: 0.0,
                c: 0.0,
                d: *nums.get(1).unwrap_or(&nums[0]),
                e: 0.0,
                f: 0.0,
            },
            "rotate" if !nums.is_empty() => {
                let rad = nums[0].to_radians();
                let (s, c) = rad.sin_cos();
                let rot = Affine {
                    a: c,
                    b: s,
                    c: -s,
                    d: c,
                    e: 0.0,
                    f: 0.0,
                };
                if nums.len() >= 3 {
                    let (cx, cy) = (nums[1], nums[2]);
                    Affine { a: 1.0, b: 0.0, c: 0.0, d: 1.0, e: cx, f: cy }
                        .mul(rot)
                        .mul(Affine { a: 1.0, b: 0.0, c: 0.0, d: 1.0, e: -cx, f: -cy })
                } else {
                    rot
                }
            }
            "matrix" if nums.len() >= 6 => Affine {
                a: nums[0],
                b: nums[1],
                c: nums[2],
                d: nums[3],
                e: nums[4],
                f: nums[5],
            },
            _ => Affine::identity(),
        };
        xf = xf.mul(step);
        rest = after[close + 1..].trim();
    }
    xf
}

fn parse_color(raw: &str, current: Color32) -> Option<Color32> {
    let s = raw.trim();
    if s.is_empty() || s.eq_ignore_ascii_case("none") || s.eq_ignore_ascii_case("transparent") {
        return None;
    }
    if s.eq_ignore_ascii_case("currentColor") {
        return Some(current);
    }
    if let Some(inner) = s.strip_prefix("var(").and_then(|v| v.strip_suffix(')')) {
        let token = inner.split(',').next().unwrap_or("").trim().to_ascii_lowercase();
        let t = theme();
        return match token.as_str() {
            "--ink" | "--fg" | "--foreground" => Some(t.ink),
            "--soft" => Some(t.soft),
            "--muted" => Some(t.muted),
            "--faint" => Some(t.faint),
            "--accent" | "--link" | "--primary" => Some(t.link),
            "--ok" | "--green" | "--success" => Some(t.ok),
            "--warn" | "--amber" | "--yellow" => Some(t.warn),
            "--danger" | "--red" | "--error" => Some(t.red),
            "--track" => Some(t.track),
            "--hair" | "--border" => Some(t.hair),
            "--surface" | "--raised" => Some(t.raised),
            "--bg" => Some(t.bg),
            "--side" => Some(t.side),
            _ => inner
                .split_once(',')
                .and_then(|(_, fb)| parse_color(fb.trim(), current)),
        };
    }
    if let Some(hex) = s.strip_prefix('#') {
        let b = hex.as_bytes();
        let hex_u8 = |hi: u8, lo: u8| -> Option<u8> {
            let h = (hi as char).to_digit(16)? as u8;
            let l = (lo as char).to_digit(16)? as u8;
            Some((h << 4) | l)
        };
        return match b.len() {
            3 => Some(Color32::from_rgb(
                hex_u8(b[0], b[0])?,
                hex_u8(b[1], b[1])?,
                hex_u8(b[2], b[2])?,
            )),
            4 => Some(Color32::from_rgba_unmultiplied(
                hex_u8(b[0], b[0])?,
                hex_u8(b[1], b[1])?,
                hex_u8(b[2], b[2])?,
                hex_u8(b[3], b[3])?,
            )),
            6 => Some(Color32::from_rgb(
                hex_u8(b[0], b[1])?,
                hex_u8(b[2], b[3])?,
                hex_u8(b[4], b[5])?,
            )),
            8 => Some(Color32::from_rgba_unmultiplied(
                hex_u8(b[0], b[1])?,
                hex_u8(b[2], b[3])?,
                hex_u8(b[4], b[5])?,
                hex_u8(b[6], b[7])?,
            )),
            _ => None,
        };
    }
    let low = s.to_ascii_lowercase();
    if let Some(inner) = low
        .strip_prefix("rgba(")
        .or_else(|| low.strip_prefix("rgb("))
        .and_then(|v| v.strip_suffix(')'))
    {
        let nums = parse_num_list(inner);
        if nums.len() >= 3 {
            let r = nums[0].clamp(0.0, 255.0) as u8;
            let g = nums[1].clamp(0.0, 255.0) as u8;
            let b = nums[2].clamp(0.0, 255.0) as u8;
            let a = nums
                .get(3)
                .map(|v| {
                    if *v <= 1.0 {
                        (*v * 255.0).round()
                    } else {
                        *v
                    }
                    .clamp(0.0, 255.0) as u8
                })
                .unwrap_or(255);
            return Some(Color32::from_rgba_unmultiplied(r, g, b, a));
        }
    }
    match low.as_str() {
        "white" => Some(Color32::WHITE),
        "black" => Some(Color32::BLACK),
        "gray" | "grey" => Some(theme().muted),
        "red" => Some(theme().red),
        "green" => Some(theme().ok),
        "blue" | "cyan" => Some(theme().link),
        "yellow" | "amber" | "orange" => Some(theme().warn),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::Vec2;

    #[test]
    fn parses_complex_svg_paths_arcs_and_theme_vars() {
        let subpaths = parse_path_subpaths("M 10 10 L 30 10 A 10 10 0 0 1 40 20 Q 40 30 30 30 C 20 30 15 25 10 20 Z");
        assert_eq!(subpaths.len(), 1);
        assert!(subpaths[0].1);
        assert!(subpaths[0].0.len() > 20);
        assert_eq!(parse_color("var(--accent)", Color32::WHITE), Some(theme().link));
        assert_eq!(parse_color("#5cc5db", Color32::WHITE), Some(Color32::from_rgb(0x5c, 0xc5, 0xdb)));
    }

    #[test]
    fn renders_svg_into_egui_shapes_without_panicking() {
        let ctx = egui::Context::default();
        let markup = r#"<svg viewBox="0 0 100 60">
            <g transform="translate(4, 2)">
                <path d="M 10 45 A 36 36 0 1 1 82 45" fill="none" stroke="var(--track)" stroke-width="6" stroke-linecap="round"/>
                <circle cx="46" cy="30" r="14" fill="var(--accent)" fill-opacity="0.25" stroke="var(--accent)" stroke-width="2" stroke-dasharray="18 6"/>
                <polygon points="46,18 49,27 58,27 51,32 54,41 46,36 38,41 41,32 34,27 43,27" fill="var(--warn)"/>
                <text x="46" y="54" text-anchor="middle" font-size="10" fill="var(--muted)">VRAM</text>
            </g>
        </svg>"#;
        let mut rendered = false;
        let mut out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(240.0, 120.0))),
                ..Default::default()
            },
            |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    let (r, _) = ui.allocate_exact_size(Vec2::new(160.0, 96.0), egui::Sense::hover());
                    rendered = render_svg(ui.painter(), r, markup, theme().ink);
                });
            },
        );
        out.textures_delta.clear();
        assert!(rendered);
        assert!(out.shapes.len() >= 4, "expected vector shapes, got {}", out.shapes.len());
    }
}
