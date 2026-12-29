// Inline markdown parsing (code, bold, italic, strike, links, bare URLs) and
// unified single-Galley selectable LayoutJob rendering with hover-underlined clickable links.
use crate::gui::theme::*;
use eframe::egui::text::{LayoutJob, TextFormat};
use eframe::egui::{self, Color32, CornerRadius, Margin, RichText, Stroke, Vec2};

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum SegKind {
    Plain,
    Code,
    Bold,
    Link(String),
    Italic,
    Strike,
    BoldItalic,
}

pub(crate) fn build_inline_job(
    ui: &egui::Ui,
    segs: &[(String, SegKind)],
    base_size: f32,
    base_color: Color32,
    header_bold: bool,
    wrap_w: f32,
    line_mult: f32,
) -> (LayoutJob, Vec<(usize, usize, String)>) {
    let row_h = ui.ctx().fonts_mut(|fv| fv.row_height(&f(base_size)));
    let line_h = Some(row_h * line_mult);
    let mut job = LayoutJob::default();
    job.wrap.max_width = wrap_w.max(24.0);
    let mut links: Vec<(usize, usize, String)> = Vec::new();
    let mut char_pos = 0usize;
    let t = theme();
    for (text, kind) in segs {
        if text.is_empty() {
            continue;
        }
        let clen = text.chars().count();
        let fmt = match kind {
            SegKind::Code => TextFormat {
                font_id: mono(if (base_size - T_PROSE).abs() < 0.5 {
                    T_MONO_INLINE
                } else {
                    (base_size - 2.0).max(T_MONO_CAPTION)
                }),
                color: t.soft,
                background: t.code_header,
                background_corner_radius: CornerRadius::same(t.r_chip),
                background_margin: Margin::symmetric(4, 1),
                line_height: line_h,
                ..Default::default()
            },
            SegKind::Link(url) => {
                links.push((char_pos, char_pos + clen, url.clone()));
                TextFormat {
                    font_id: if header_bold {
                        fb(base_size)
                    } else {
                        f(base_size)
                    },
                    color: t.link_prose,
                    underline: Stroke::new(1.0, with_alpha(t.link_prose, 120)),
                    line_height: line_h,
                    ..Default::default()
                }
            }
            SegKind::Bold => TextFormat {
                font_id: fb(base_size),
                color: base_color,
                line_height: line_h,
                ..Default::default()
            },
            SegKind::Italic => TextFormat {
                font_id: if header_bold {
                    fbi(base_size)
                } else {
                    fi(base_size)
                },
                color: base_color,
                line_height: line_h,
                ..Default::default()
            },
            SegKind::Strike => TextFormat {
                font_id: if header_bold {
                    fb(base_size)
                } else {
                    f(base_size)
                },
                color: t.muted,
                strikethrough: Stroke::new(1.0, t.muted),
                line_height: line_h,
                ..Default::default()
            },
            SegKind::BoldItalic => TextFormat {
                font_id: fbi(base_size),
                color: base_color,
                line_height: line_h,
                ..Default::default()
            },
            SegKind::Plain => TextFormat {
                font_id: if header_bold {
                    fb(base_size)
                } else {
                    f(base_size)
                },
                color: base_color,
                line_height: line_h,
                ..Default::default()
            },
        };
        job.append(text, 0.0, fmt);
        char_pos += clen;
    }
    (job, links)
}

pub(crate) fn render_selectable_inline(
    ui: &mut egui::Ui,
    segs: &[(String, SegKind)],
    base_size: f32,
    base_color: Color32,
    header_bold: bool,
    wrap_w: f32,
    line_mult: f32,
) -> egui::Response {
    let (job, links) = build_inline_job(
        ui,
        segs,
        base_size,
        base_color,
        header_bold,
        wrap_w,
        line_mult,
    );
    let galley = ui.painter().layout_job(job);
    let resp = ui.add(egui::Label::new(galley.clone()).selectable(true));
    if !links.is_empty() && resp.hovered() {
        if let Some(ptr) = ui.ctx().pointer_hover_pos() {
            let local = ptr - resp.rect.min;
            let ci = galley.cursor_from_pos(local).index;
            if let Some((start, end, url)) = links.iter().find(|(s, e, _)| {
                ci >= egui::text::CharIndex(*s) && ci < egui::text::CharIndex(*e)
            }) {
                let safe = url.starts_with("http://") || url.starts_with("https://");
                if safe {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                let r0 = galley.pos_from_cursor(egui::text::CCursor::new(*start));
                let r1 = galley.pos_from_cursor(egui::text::CCursor::new(*end));
                if (r0.min.y - r1.min.y).abs() < 4.0 && r1.min.x > r0.min.x {
                    let y = resp.rect.min.y + r0.max.y - 1.5;
                    ui.painter().line_segment(
                        [
                            egui::pos2(resp.rect.min.x + r0.min.x, y),
                            egui::pos2(resp.rect.min.x + r1.min.x, y),
                        ],
                        Stroke::new(1.2, theme().link_prose),
                    );
                }
                egui::Tooltip::for_widget(&resp).show(|ui| {
                    ui.label(
                        RichText::new(url.as_str())
                            .font(f(T_CAPTION))
                            .color(theme().soft),
                    );
                });
                if safe && resp.clicked() {
                    open_external_url(url);
                }
            }
        }
    }
    resp
}

pub(crate) fn prose_segs(line: &str) -> Vec<(String, SegKind)> {
    let mut segs: Vec<(String, SegKind)> = Vec::new();
    let c: Vec<char> = line.chars().collect();
    let n = c.len();
    let push = |segs: &mut Vec<(String, SegKind)>, text: String, kind: SegKind| {
        if text.is_empty() {
            return;
        }
        if let Some(last) = segs.last_mut() {
            if last.1 == kind {
                last.0.push_str(&text);
                return;
            }
        }
        segs.push((text, kind));
    };
    let push_emph = |segs: &mut Vec<(String, SegKind)>, inner: &str, kind: SegKind| {
        let chars: Vec<char> = inner.chars().collect();
        let mut plain = String::new();
        let mut i = 0usize;
        while i < chars.len() {
            if chars[i] == '`' {
                if let Some(j) = chars[i + 1..].iter().position(|&ch| ch == '`') {
                    let k = i + 1 + j;
                    if k > i + 1 {
                        if !plain.is_empty() {
                            push(segs, std::mem::take(&mut plain), kind.clone());
                        }
                        push(segs, chars[i + 1..k].iter().collect(), SegKind::Code);
                        i = k + 1;
                        continue;
                    }
                }
            }
            plain.push(chars[i]);
            i += 1;
        }
        if !plain.is_empty() {
            push(segs, plain, kind);
        }
    };
    let mut i = 0;
    while i < n {
        if c[i] == '`' {
            let mut run = 0;
            while i + run < n && c[i + run] == '`' {
                run += 1;
            }
            let mut j = i + run;
            let mut close = None;
            while j < n {
                if c[j] == '`' {
                    let mut m = 0;
                    while j + m < n && c[j + m] == '`' {
                        m += 1;
                    }
                    if m == run {
                        close = Some(j);
                        break;
                    }
                    j += m;
                } else {
                    j += 1;
                }
            }
            if let Some(k) = close {
                let mut content: Vec<char> = c[i + run..k].to_vec();
                if content.len() >= 2
                    && content.first() == Some(&' ')
                    && content.last() == Some(&' ')
                    && content.iter().any(|ch| *ch != ' ')
                {
                    content.remove(0);
                    content.pop();
                }
                push(&mut segs, content.into_iter().collect(), SegKind::Code);
                i = k + run;
                continue;
            }
        }
        if c[i] == '!' && c.get(i + 1) == Some(&'[') {
            if let Some((text, url, end)) = parse_link_like(&c, i + 1) {
                push(&mut segs, text, SegKind::Link(url));
                i = end;
                continue;
            }
        }
        if c[i] == '[' {
            if let Some((text, url, end)) = parse_link_like(&c, i) {
                push(&mut segs, text, SegKind::Link(url));
                i = end;
                continue;
            }
        }
        if c[i] == '*' || c[i] == '_' {
            let ch = c[i];
            let prev_ok = ch != '_' || i == 0 || !c[i - 1].is_alphanumeric();
            if prev_ok {
                if c.get(i + 1) == Some(&ch) && c.get(i + 2) == Some(&ch) {
                    if let Some(k) = find_delim(&c, i + 3, ch, 3, ch == '_') {
                        let inner: String = c[i + 3..k].iter().collect();
                        push_emph(&mut segs, &inner, SegKind::BoldItalic);
                        i = k + 3;
                        continue;
                    }
                }
                if c.get(i + 1) == Some(&ch) {
                    if let Some(k) = find_delim(&c, i + 2, ch, 2, ch == '_') {
                        let inner: String = c[i + 2..k].iter().collect();
                        push_emph(&mut segs, &inner, SegKind::Bold);
                        i = k + 2;
                        continue;
                    }
                }
                if let Some(k) = find_delim(&c, i + 1, ch, 1, ch == '_') {
                    let inner: String = c[i + 1..k].iter().collect();
                    push_emph(&mut segs, &inner, SegKind::Italic);
                    i = k + 1;
                    continue;
                }
            }
        }
        if c[i] == '~' && c.get(i + 1) == Some(&'~') {
            if let Some(k) = find_delim(&c, i + 2, '~', 2, false) {
                push(&mut segs, c[i + 2..k].iter().collect(), SegKind::Strike);
                i = k + 2;
                continue;
            }
        }
        if c[i] == 'h' && starts_with_http(&c, i) {
            let mut j = i;
            while j < n && !c[j].is_whitespace() {
                j += 1;
            }
            while j > i {
                let last = c[j - 1];
                if matches!(last, '.' | ',' | ';' | ':' | '!' | '?') {
                    j -= 1;
                } else if last == ')' {
                    let slice = &c[i..j];
                    let opens = slice.iter().filter(|&&ch| ch == '(').count();
                    let closes = slice.iter().filter(|&&ch| ch == ')').count();
                    if closes > opens {
                        j -= 1;
                    } else {
                        break;
                    }
                } else {
                    break;
                }
            }
            let url: String = c[i..j].iter().collect();
            push(&mut segs, url.clone(), SegKind::Link(url));
            i = j;
            continue;
        }
        let start = i;
        while i < n {
            let ch = c[i];
            if matches!(ch, '`' | '*' | '_' | '~' | '!' | '[') {
                break;
            }
            if ch == 'h' && starts_with_http(&c, i) {
                break;
            }
            i += 1;
        }
        if i == start {
            push(&mut segs, c[start].to_string(), SegKind::Plain);
            i += 1;
        } else {
            push(&mut segs, c[start..i].iter().collect(), SegKind::Plain);
        }
    }
    segs
}

fn parse_link_like(c: &[char], i: usize) -> Option<(String, String, usize)> {
    if c.get(i) != Some(&'[') {
        return None;
    }
    let rb = i + 1 + c[i + 1..].iter().position(|&x| x == ']')?;
    if c.get(rb + 1) != Some(&'(') {
        return None;
    }
    let rp = rb + 2 + c[rb + 2..].iter().position(|&x| x == ')')?;
    let label: String = c[i + 1..rb].iter().collect();
    let url: String = c[rb + 2..rp].iter().collect();
    Some((label, url, rp + 1))
}

fn find_delim(
    c: &[char],
    from: usize,
    ch: char,
    len: usize,
    close_boundary: bool,
) -> Option<usize> {
    let mut j = from;
    while j < c.len() {
        if c[j] == ch {
            let mut run = 0;
            while j + run < c.len() && c[j + run] == ch {
                run += 1;
            }
            if (run == len || (len > 1 && run > len)) && j > from {
                let ok = !close_boundary
                    || c.get(j + len)
                        .map(|a| !a.is_alphanumeric())
                        .unwrap_or(true);
                if ok {
                    return Some(j);
                }
            }
            j += run;
        } else {
            j += 1;
        }
    }
    None
}

fn starts_with_http(c: &[char], i: usize) -> bool {
    if i > 0 && c[i - 1].is_alphanumeric() {
        return false;
    }
    let rest = &c[i..];
    rest.starts_with(&['h', 't', 't', 'p', 's', ':', '/', '/'])
        || rest.starts_with(&['h', 't', 't', 'p', ':', '/', '/'])
}

fn open_external_url(url: &str) {
    let u = url.trim();
    if u.starts_with("http://") || u.starts_with("https://") {
        let _ = std::process::Command::new("xdg-open")
            .arg(u)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
    }
}

/// Prose paragraph renderer: unified single-Galley selectable `LayoutJob`
/// with hover-underlined clickable link spans.
pub(crate) fn render_prose_paragraph(ui: &mut egui::Ui, line: &str, width: f32, x_indent: f32) {
    let segs = prose_segs(line);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        ui.add_space(x_indent);
        render_selectable_inline(ui, &segs, T_PROSE, theme().ink, false, width.max(60.0), 1.12);
    });
}

#[cfg(test)]
pub(crate) fn prose_words(line: &str) -> Vec<(String, SegKind, bool)> {
    let mut words: Vec<(String, SegKind, bool)> = Vec::new();
    let mut pending_space = false;
    let mut any = false;
    for (text, kind) in prose_segs(line) {
        for (k, w) in text.split(' ').enumerate() {
            if w.is_empty() {
                pending_space = true;
            } else {
                let space_before = (k > 0 || pending_space) && any;
                words.push((w.to_string(), kind.clone(), space_before));
                pending_space = false;
                any = true;
            }
        }
    }
    words
}
