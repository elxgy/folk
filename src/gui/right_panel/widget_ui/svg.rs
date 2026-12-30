// Pure-Rust theme-aware native SVG renderer painted directly on the GPU via GPUI `canvas()` + `PathBuilder`.
// Supports viewBox, <g>, <path> (M/L/H/V/C/Q/Z), <rect>, <circle>, <ellipse>, <line>, <polyline>,
// <polygon>, translate/scale transforms, and Folk CSS variables (var(--accent), var(--ink), ...).
use crate::gui::theme::{rgba_hex, spx, with_alpha, Theme};
use gpui::{
    canvas, div, point, prelude::*, px, AnyElement, Bounds, Hsla, LineCap, LineJoin, PathBuilder,
    PathStyle, Pixels, StrokeOptions,
};
use std::f32::consts::TAU;

#[derive(Clone, Copy)]
struct Affine {
    sx: f32,
    sy: f32,
    tx: f32,
    ty: f32,
}

impl Affine {
    fn apply(self, x: f32, y: f32) -> (f32, f32) {
        (x * self.sx + self.tx, y * self.sy + self.ty)
    }

    fn scale(self) -> f32 {
        ((self.sx.abs() + self.sy.abs()) * 0.5).max(0.05)
    }
}

#[derive(Clone)]
struct SvgStyle {
    fill: Option<Hsla>,
    stroke: Option<Hsla>,
    stroke_w: f32,
    opacity: f32,
    current: Hsla,
}

#[derive(Clone)]
struct SvgNode {
    tag: String,
    attrs: Vec<(String, String)>,
    children: Vec<SvgNode>,
}

fn find_attr<'a>(attrs: &'a [(String, String)], name: &str) -> Option<&'a str> {
    attrs
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.as_str())
}

fn parse_color(raw: &str, current: Hsla, t: Theme) -> Option<Hsla> {
    let s = raw.trim();
    if s.eq_ignore_ascii_case("none") || s.eq_ignore_ascii_case("transparent") {
        return None;
    }
    if s.eq_ignore_ascii_case("currentColor") {
        return Some(current);
    }
    if let Some(inner) = s.strip_prefix("var(").and_then(|x| x.strip_suffix(')')) {
        let name = inner.split(',').next().unwrap_or("").trim();
        return Some(match name {
            "--accent" | "--link" => t.link,
            "--ok" | "--green" => t.ok,
            "--warn" | "--amber" => t.warn,
            "--red" | "--danger" | "--error" => t.red,
            "--ink" | "--fg" => t.ink,
            "--soft" => t.soft,
            "--muted" => t.muted,
            "--faint" => t.faint,
            "--hair" | "--border" => t.hair,
            "--track" => t.track,
            "--bg" => t.bg,
            "--raised" | "--surface" => t.raised,
            _ => current,
        });
    }
    if let Some(hex) = s.strip_prefix('#') {
        if hex.len() == 3 {
            let cs: Vec<char> = hex.chars().collect();
            let expanded = format!(
                "{}{}{}{}{}{}",
                cs[0], cs[0], cs[1], cs[1], cs[2], cs[2]
            );
            return u32::from_str_radix(&expanded, 16)
                .ok()
                .map(|v| rgba_hex(v, 255));
        }
        if hex.len() == 6 {
            return u32::from_str_radix(hex, 16).ok().map(|v| rgba_hex(v, 255));
        }
        if hex.len() == 8 {
            let rgb_v = u32::from_str_radix(&hex[..6], 16).ok()?;
            let a_v = u8::from_str_radix(&hex[6..8], 16).ok()?;
            return Some(rgba_hex(rgb_v, a_v));
        }
        return None;
    }
    match s.to_ascii_lowercase().as_str() {
        "white" => Some(t.ink),
        "black" => Some(t.bg),
        "red" => Some(t.red),
        "green" => Some(t.ok),
        "orange" | "yellow" | "amber" => Some(t.warn),
        "blue" | "cyan" => Some(t.link),
        "gray" | "grey" => Some(t.muted),
        _ => None,
    }
}

fn parse_num(s: &str) -> Option<f32> {
    s.trim()
        .trim_end_matches("px")
        .trim_end_matches('%')
        .parse::<f32>()
        .ok()
        .filter(|v| v.is_finite())
}

fn parse_nums(s: &str) -> Vec<f32> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for ch in s.chars() {
        if ch.is_ascii_digit() || ch == '.' || ch == 'e' || ch == 'E' {
            cur.push(ch);
        } else if (ch == '-' || ch == '+')
            && (cur.is_empty() || cur.ends_with('e') || cur.ends_with('E'))
        {
            cur.push(ch);
        } else if ch == '-' || ch == '+' {
            if let Ok(v) = cur.parse::<f32>() {
                out.push(v);
            }
            cur.clear();
            cur.push(ch);
        } else if !cur.is_empty() {
            if let Ok(v) = cur.parse::<f32>() {
                out.push(v);
            }
            cur.clear();
        }
    }
    if let Ok(v) = cur.parse::<f32>() {
        out.push(v);
    }
    out
}

fn parse_svg_root(markup: &str) -> Option<SvgNode> {
    let start = markup.find("<svg")?;
    let mut rest = &markup[start..];
    parse_element(&mut rest, 0)
}

fn parse_element(src: &mut &str, depth: usize) -> Option<SvgNode> {
    if depth > 14 {
        return None;
    }
    let lt = src.find('<')?;
    *src = &src[lt + 1..];
    if src.starts_with('/') || src.starts_with('!') || src.starts_with('?') {
        if let Some(gt) = src.find('>') {
            *src = &src[gt + 1..];
        }
        return None;
    }
    let tag_end = src
        .find(|c: char| c.is_whitespace() || c == '>' || c == '/')
        .unwrap_or(src.len());
    let tag = src[..tag_end].to_ascii_lowercase();
    *src = &src[tag_end..];

    let mut attrs = Vec::new();
    let mut self_closing = false;
    loop {
        *src = src.trim_start();
        if src.is_empty() {
            break;
        }
        if src.starts_with("/>") {
            self_closing = true;
            *src = &src[2..];
            break;
        }
        if src.starts_with('>') {
            *src = &src[1..];
            break;
        }
        let eq_pos = match src.find(|c: char| c == '=' || c == '>' || c == '/' || c.is_whitespace())
        {
            Some(p) => p,
            None => break,
        };
        let key = src[..eq_pos].to_string();
        *src = src[eq_pos..].trim_start();
        if !src.starts_with('=') {
            continue;
        }
        *src = src[1..].trim_start();
        let val = if let Some(after) = src.strip_prefix('"') {
            if let Some(end) = after.find('"') {
                let v = after[..end].to_string();
                *src = &after[end + 1..];
                v
            } else {
                break;
            }
        } else if let Some(after) = src.strip_prefix('\'') {
            if let Some(end) = after.find('\'') {
                let v = after[..end].to_string();
                *src = &after[end + 1..];
                v
            } else {
                break;
            }
        } else {
            let end = src
                .find(|c: char| c.is_whitespace() || c == '>' || c == '/')
                .unwrap_or(src.len());
            let v = src[..end].to_string();
            *src = &src[end..];
            v
        };
        if !key.is_empty() {
            attrs.push((key, val));
        }
    }

    let mut children = Vec::new();
    if !self_closing {
        let close_tag = format!("</{tag}");
        while !src.is_empty() {
            let Some(next_lt) = src.find('<') else {
                break;
            };
            *src = &src[next_lt..];
            if src.starts_with(&close_tag) {
                if let Some(gt) = src.find('>') {
                    *src = &src[gt + 1..];
                }
                break;
            }
            if src.starts_with("</") {
                if let Some(gt) = src.find('>') {
                    *src = &src[gt + 1..];
                }
                break;
            }
            if src.starts_with("<!--") {
                if let Some(end) = src.find("-->") {
                    *src = &src[end + 3..];
                } else {
                    break;
                }
                continue;
            }
            if let Some(ch) = parse_element(src, depth + 1) {
                children.push(ch);
            }
        }
    }

    Some(SvgNode {
        tag,
        attrs,
        children,
    })
}

fn parse_viewbox(root: &SvgNode) -> (f32, f32, f32, f32) {
    if let Some(vb) = find_attr(&root.attrs, "viewBox") {
        let n = parse_nums(vb);
        if n.len() >= 4 && n[2] > 0.0 && n[3] > 0.0 {
            return (n[0], n[1], n[2], n[3]);
        }
    }
    let w = find_attr(&root.attrs, "width")
        .and_then(parse_num)
        .unwrap_or(100.0);
    let h = find_attr(&root.attrs, "height")
        .and_then(parse_num)
        .unwrap_or(100.0);
    (0.0, 0.0, w.max(1.0), h.max(1.0))
}

fn apply_style(parent: &SvgStyle, attrs: &[(String, String)], t: Theme) -> SvgStyle {
    let mut s = parent.clone();
    let mut apply_kv = |k: &str, v: &str| match k {
        "color" => {
            if let Some(c) = parse_color(v, s.current, t) {
                s.current = c;
            }
        }
        "fill" => {
            if v.eq_ignore_ascii_case("none") || v.eq_ignore_ascii_case("transparent") {
                s.fill = None;
            } else if let Some(c) = parse_color(v, s.current, t) {
                s.fill = Some(c);
            }
        }
        "stroke" => {
            if v.eq_ignore_ascii_case("none") || v.eq_ignore_ascii_case("transparent") {
                s.stroke = None;
            } else if let Some(c) = parse_color(v, s.current, t) {
                s.stroke = Some(c);
            }
        }
        "stroke-width" => {
            if let Some(w) = parse_num(v) {
                s.stroke_w = w.clamp(0.2, 32.0);
            }
        }
        "opacity" => {
            if let Ok(o) = v.trim().parse::<f32>() {
                s.opacity = (s.opacity * o.clamp(0.0, 1.0)).clamp(0.0, 1.0);
            }
        }
        _ => {}
    };
    for (k, v) in attrs {
        if k != "style" {
            apply_kv(k, v);
        }
    }
    if let Some(st) = find_attr(attrs, "style") {
        for decl in st.split(';') {
            if let Some((k, v)) = decl.split_once(':') {
                apply_kv(k.trim(), v.trim());
            }
        }
    }
    s
}

fn paint_poly(
    pts: &[(f32, f32)],
    closed: bool,
    style: &SvgStyle,
    xf: Affine,
    window: &mut gpui::Window,
) {
    if pts.len() < 2 {
        return;
    }
    if closed {
        if let Some(fill) = style.fill {
            let a = (fill.a * style.opacity * 255.0).round().clamp(0.0, 255.0) as u8;
            if a > 0 {
                let mut pb = PathBuilder::fill();
                for (i, &(x, y)) in pts.iter().enumerate() {
                    let (px0, py0) = xf.apply(x, y);
                    if i == 0 {
                        pb.move_to(point(px(px0), px(py0)));
                    } else {
                        pb.line_to(point(px(px0), px(py0)));
                    }
                }
                pb.close();
                if let Ok(path) = pb.build() {
                    window.paint_path(path, with_alpha(fill, a));
                }
            }
        }
    }
    if let Some(stroke) = style.stroke {
        let a = (stroke.a * style.opacity * 255.0).round().clamp(0.0, 255.0) as u8;
        if a > 0 {
            let sw = (style.stroke_w * xf.scale()).max(0.75);
            let mut pb = PathBuilder::stroke(px(sw)).with_style(PathStyle::Stroke(StrokeOptions {
                line_width: sw,
                line_cap: LineCap::Round,
                line_join: LineJoin::Round,
                ..Default::default()
            }));
            for (i, &(x, y)) in pts.iter().enumerate() {
                let (px0, py0) = xf.apply(x, y);
                if i == 0 {
                    pb.move_to(point(px(px0), px(py0)));
                } else {
                    pb.line_to(point(px(px0), px(py0)));
                }
            }
            if closed {
                let (px0, py0) = xf.apply(pts[0].0, pts[0].1);
                pb.line_to(point(px(px0), px(py0)));
            }
            if let Ok(path) = pb.build() {
                window.paint_path(path, with_alpha(stroke, a));
            }
        }
    }
}

fn paint_svg_path_d(d: &str, style: &SvgStyle, xf: Affine, window: &mut gpui::Window) {
    // Tokenize SVG path data into commands and numbers
    let bytes = d.as_bytes();
    let mut i = 0usize;
    let mut cmd = b'M';
    let mut cur = (0.0f32, 0.0f32);
    let mut sub_start = (0.0f32, 0.0f32);
    let mut pts: Vec<(f32, f32)> = Vec::new();
    let mut closed = false;

    let next_num = |i: &mut usize| -> Option<f32> {
        while *i < bytes.len()
            && (bytes[*i].is_ascii_whitespace() || bytes[*i] == b',')
        {
            *i += 1;
        }
        if *i >= bytes.len() {
            return None;
        }
        let start = *i;
        if bytes[*i] == b'+' || bytes[*i] == b'-' {
            *i += 1;
        }
        let mut saw_dot = false;
        while *i < bytes.len() {
            let b = bytes[*i];
            if b.is_ascii_digit() {
                *i += 1;
            } else if b == b'.' && !saw_dot {
                saw_dot = true;
                *i += 1;
            } else {
                break;
            }
        }
        if *i == start {
            return None;
        }
        d[start..*i].parse::<f32>().ok()
    };

    while i < bytes.len() {
        while i < bytes.len() && (bytes[i].is_ascii_whitespace() || bytes[i] == b',') {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        if bytes[i].is_ascii_alphabetic() {
            cmd = bytes[i];
            i += 1;
            if cmd == b'Z' || cmd == b'z' {
                closed = true;
                paint_poly(&pts, true, style, xf, window);
                pts.clear();
                cur = sub_start;
                continue;
            }
        }
        match cmd {
            b'M' | b'm' => {
                if !pts.is_empty() {
                    paint_poly(&pts, closed, style, xf, window);
                    pts.clear();
                    closed = false;
                }
                let (Some(x), Some(y)) = (next_num(&mut i), next_num(&mut i)) else {
                    break;
                };
                cur = if cmd == b'm' {
                    (cur.0 + x, cur.1 + y)
                } else {
                    (x, y)
                };
                sub_start = cur;
                pts.push(cur);
                cmd = if cmd == b'm' { b'l' } else { b'L' };
            }
            b'L' | b'l' => {
                let (Some(x), Some(y)) = (next_num(&mut i), next_num(&mut i)) else {
                    break;
                };
                cur = if cmd == b'l' {
                    (cur.0 + x, cur.1 + y)
                } else {
                    (x, y)
                };
                pts.push(cur);
            }
            b'H' | b'h' => {
                let Some(x) = next_num(&mut i) else { break };
                cur.0 = if cmd == b'h' { cur.0 + x } else { x };
                pts.push(cur);
            }
            b'V' | b'v' => {
                let Some(y) = next_num(&mut i) else { break };
                cur.1 = if cmd == b'v' { cur.1 + y } else { y };
                pts.push(cur);
            }
            b'Q' | b'q' => {
                let (Some(x1), Some(y1), Some(x), Some(y)) = (
                    next_num(&mut i),
                    next_num(&mut i),
                    next_num(&mut i),
                    next_num(&mut i),
                ) else {
                    break;
                };
                let (p1, p2) = if cmd == b'q' {
                    ((cur.0 + x1, cur.1 + y1), (cur.0 + x, cur.1 + y))
                } else {
                    ((x1, y1), (x, y))
                };
                let p0 = cur;
                for s in 1..=8 {
                    let t0 = s as f32 / 8.0;
                    let mt = 1.0 - t0;
                    pts.push((
                        mt * mt * p0.0 + 2.0 * mt * t0 * p1.0 + t0 * t0 * p2.0,
                        mt * mt * p0.1 + 2.0 * mt * t0 * p1.1 + t0 * t0 * p2.1,
                    ));
                }
                cur = p2;
            }
            b'C' | b'c' => {
                let (Some(x1), Some(y1), Some(x2), Some(y2), Some(x), Some(y)) = (
                    next_num(&mut i),
                    next_num(&mut i),
                    next_num(&mut i),
                    next_num(&mut i),
                    next_num(&mut i),
                    next_num(&mut i),
                ) else {
                    break;
                };
                let (p1, p2, p3) = if cmd == b'c' {
                    (
                        (cur.0 + x1, cur.1 + y1),
                        (cur.0 + x2, cur.1 + y2),
                        (cur.0 + x, cur.1 + y),
                    )
                } else {
                    ((x1, y1), (x2, y2), (x, y))
                };
                let p0 = cur;
                for s in 1..=10 {
                    let t0 = s as f32 / 10.0;
                    let mt = 1.0 - t0;
                    pts.push((
                        mt * mt * mt * p0.0
                            + 3.0 * mt * mt * t0 * p1.0
                            + 3.0 * mt * t0 * t0 * p2.0
                            + t0 * t0 * t0 * p3.0,
                        mt * mt * mt * p0.1
                            + 3.0 * mt * mt * t0 * p1.1
                            + 3.0 * mt * t0 * t0 * p2.1
                            + t0 * t0 * t0 * p3.1,
                    ));
                }
                cur = p3;
            }
            _ => {
                // Consume one number to guarantee forward progress on unsupported commands
                if next_num(&mut i).is_none() {
                    i += 1;
                }
            }
        }
    }
    if !pts.is_empty() {
        paint_poly(&pts, closed, style, xf, window);
    }
}

fn paint_node(
    node: &SvgNode,
    parent_style: &SvgStyle,
    xf: Affine,
    t: Theme,
    window: &mut gpui::Window,
) {
    let style = apply_style(parent_style, &node.attrs, t);
    match node.tag.as_str() {
        "svg" | "g" => {
            for ch in &node.children {
                paint_node(ch, &style, xf, t, window);
            }
        }
        "line" => {
            let x1 = find_attr(&node.attrs, "x1").and_then(parse_num).unwrap_or(0.0);
            let y1 = find_attr(&node.attrs, "y1").and_then(parse_num).unwrap_or(0.0);
            let x2 = find_attr(&node.attrs, "x2").and_then(parse_num).unwrap_or(0.0);
            let y2 = find_attr(&node.attrs, "y2").and_then(parse_num).unwrap_or(0.0);
            paint_poly(&[(x1, y1), (x2, y2)], false, &style, xf, window);
        }
        "rect" => {
            let x = find_attr(&node.attrs, "x").and_then(parse_num).unwrap_or(0.0);
            let y = find_attr(&node.attrs, "y").and_then(parse_num).unwrap_or(0.0);
            let w = find_attr(&node.attrs, "width").and_then(parse_num).unwrap_or(0.0);
            let h = find_attr(&node.attrs, "height").and_then(parse_num).unwrap_or(0.0);
            if w > 0.0 && h > 0.0 {
                paint_poly(
                    &[(x, y), (x + w, y), (x + w, y + h), (x, y + h)],
                    true,
                    &style,
                    xf,
                    window,
                );
            }
        }
        "circle" => {
            let cx = find_attr(&node.attrs, "cx").and_then(parse_num).unwrap_or(0.0);
            let cy = find_attr(&node.attrs, "cy").and_then(parse_num).unwrap_or(0.0);
            let r = find_attr(&node.attrs, "r").and_then(parse_num).unwrap_or(0.0);
            if r > 0.0 {
                let pts: Vec<(f32, f32)> = (0..32)
                    .map(|k| {
                        let a = (k as f32 / 32.0) * TAU;
                        (cx + r * a.cos(), cy + r * a.sin())
                    })
                    .collect();
                paint_poly(&pts, true, &style, xf, window);
            }
        }
        "ellipse" => {
            let cx = find_attr(&node.attrs, "cx").and_then(parse_num).unwrap_or(0.0);
            let cy = find_attr(&node.attrs, "cy").and_then(parse_num).unwrap_or(0.0);
            let rx = find_attr(&node.attrs, "rx").and_then(parse_num).unwrap_or(0.0);
            let ry = find_attr(&node.attrs, "ry").and_then(parse_num).unwrap_or(0.0);
            if rx > 0.0 && ry > 0.0 {
                let pts: Vec<(f32, f32)> = (0..32)
                    .map(|k| {
                        let a = (k as f32 / 32.0) * TAU;
                        (cx + rx * a.cos(), cy + ry * a.sin())
                    })
                    .collect();
                paint_poly(&pts, true, &style, xf, window);
            }
        }
        "polyline" | "polygon" => {
            if let Some(pstr) = find_attr(&node.attrs, "points") {
                let nums = parse_nums(pstr);
                let pts: Vec<(f32, f32)> = nums
                    .chunks_exact(2)
                    .map(|c| (c[0], c[1]))
                    .collect();
                paint_poly(&pts, node.tag == "polygon", &style, xf, window);
            }
        }
        "path" => {
            if let Some(d) = find_attr(&node.attrs, "d") {
                paint_svg_path_d(d, &style, xf, window);
            }
        }
        _ => {}
    }
}

pub(super) fn render_svg_element(
    markup: String,
    height: f32,
    current_color: Hsla,
    t: Theme,
) -> AnyElement {
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::sync::Arc;
    thread_local! {
        static SVG_CACHE: RefCell<HashMap<(u64, usize), Option<Arc<SvgNode>>>> =
            RefCell::new(HashMap::new());
    }
    let mut h: u64 = 0xcbf29ce484222325;
    for &b in markup.as_bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    let key = (h, markup.len());
    let parsed = SVG_CACHE.with(|cache| {
        let mut map = cache.borrow_mut();
        if let Some(hit) = map.get(&key) {
            return hit.clone();
        }
        let doc = parse_svg_root(&markup).map(Arc::new);
        if map.len() >= 64 {
            map.clear();
        }
        map.insert(key, doc.clone());
        doc
    });
    div()
        .w_full()
        .h(spx(height.clamp(24.0, 260.0)))
        .child(
            canvas(
                move |_, _, _| {},
                move |bounds: Bounds<Pixels>, _, window, _| {
                    let Some(ref root) = parsed else { return };
                    let (vx, vy, vw, vh) = parse_viewbox(root);
                    let bw: f32 = bounds.size.width.into();
                    let bh: f32 = bounds.size.height.into();
                    if vw <= 0.0 || vh <= 0.0 || bw <= 2.0 || bh <= 2.0 {
                        return;
                    }
                    let scale = (bw / vw).min(bh / vh);
                    let ox: f32 = bounds.origin.x.into();
                    let oy: f32 = bounds.origin.y.into();
                    let xf = Affine {
                        sx: scale,
                        sy: scale,
                        tx: ox + (bw - vw * scale) * 0.5 - vx * scale,
                        ty: oy + (bh - vh * scale) * 0.5 - vy * scale,
                    };
                    let base = SvgStyle {
                        fill: Some(current_color),
                        stroke: None,
                        stroke_w: 1.5,
                        opacity: 1.0,
                        current: current_color,
                    };
                    paint_node(root, &base, xf, t, window);
                },
            )
            .size_full(),
        )
        .into_any_element()
}
