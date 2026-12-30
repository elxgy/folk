// Rich GPUI Markdown block & inline renderer: cached block/inline/code AST with drag-selectable
// prose, clickable web/file links, de-boxed tables, checklists, blockquotes, and code fences.
use crate::gui::render::highlight::hl_segments;
use crate::gui::theme::{
    icon, spx as px, with_alpha, Ico, SynTok, Theme, MONO_FONT, T_CAPTION, T_MICRO, T_MONO,
    T_PROSE, T_SMALL, T_TITLE, UI_FONT,
};
use crate::gui::ui_kit::{folk_tooltip, SelectableText, SelectableTextCtx};
use gpui::{
    div, prelude::*, AnyElement, ClipboardItem, FontStyle, FontWeight, HighlightStyle,
    SharedString, StyledText, UnderlineStyle,
};
use std::cell::RefCell;
use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum MarkdownLinkTarget {
    Web(String),
    File {
        full: PathBuf,
        rel: String,
        line: Option<usize>,
    },
}

/// Parse a markdown link destination into a web URL or local workspace file[:line] reference.
pub(crate) fn parse_link_target(raw_url: &str, workdir: &Path) -> Option<MarkdownLinkTarget> {
    let trimmed = raw_url.trim().trim_matches('<').trim_matches('>');
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        return Some(MarkdownLinkTarget::Web(trimmed.to_string()));
    }
    let path_and_frag = trimmed.strip_prefix("file://").unwrap_or(trimmed);
    let (base_part, frag_line) = match path_and_frag.split_once('#') {
        Some((p, frag)) => {
            let ln = frag
                .trim_start_matches(['L', 'l'])
                .split(|c: char| !c.is_ascii_digit())
                .next()
                .and_then(|d| (!d.is_empty()).then(|| d.parse::<usize>().ok()).flatten());
            (p, ln)
        }
        None => (path_and_frag, None),
    };
    let (path_str, colon_line) = if frag_line.is_none() {
        if let Some((head, tail)) = base_part.rsplit_once(':') {
            if let Ok(n) = tail.parse::<usize>() {
                // Support both `path:line` and `path:line:col`
                if let Some((head2, tail2)) = head.rsplit_once(':') {
                    if let Ok(n2) = tail2.parse::<usize>() {
                        (head2, Some(n2))
                    } else {
                        (head, Some(n))
                    }
                } else {
                    (head, Some(n))
                }
            } else {
                (base_part, None)
            }
        } else {
            (base_part, None)
        }
    } else {
        (base_part, None)
    };
    let line = frag_line.or(colon_line);
    let clean_path = path_str.replace("%20", " ");
    let candidate = Path::new(&clean_path);
    let full = if candidate.is_absolute() {
        candidate.to_path_buf()
    } else {
        workdir.join(candidate)
    };
    let rel = full
        .strip_prefix(workdir)
        .map(|p| p.display().to_string())
        .unwrap_or_else(|_| clean_path);
    Some(MarkdownLinkTarget::File { full, rel, line })
}

pub(crate) fn hash_str(a: &str, b: &str) -> u64 {
    let mut h = DefaultHasher::new();
    a.hash(&mut h);
    b.hash(&mut h);
    h.finish()
}

#[derive(Debug)]
struct MdListItem {
    ordered: Option<String>,
    checked: Option<bool>,
    indent: usize,
    text: String,
}

#[derive(Debug)]
enum MdBlock<'a> {
    Heading(usize, &'a str),
    Paragraph(String),
    CodeFence { lang: &'a str, body: String },
    Quote(String),
    List(Vec<MdListItem>),
    Table { headers: Vec<String>, rows: Vec<Vec<String>> },
    Rule,
}

fn is_table_sep(line: &str) -> bool {
    let s = line.trim();
    if !s.contains('|') && !s.contains('-') {
        return false;
    }
    let cells: Vec<&str> = s.trim_matches('|').split('|').collect();
    !cells.is_empty()
        && cells.iter().all(|c| {
            let t = c.trim();
            !t.is_empty() && t.chars().all(|ch| matches!(ch, '-' | ':' | ' ')) && t.contains('-')
        })
}

fn split_table_row(line: &str) -> Vec<String> {
    line.trim()
        .trim_matches('|')
        .split('|')
        .map(|c| c.trim().to_string())
        .collect()
}

fn parse_blocks(src: &str) -> Vec<MdBlock<'_>> {
    let lines: Vec<&str> = src.lines().collect();
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < lines.len() {
        let line = lines[i];
        let trim = line.trim();
        if trim.is_empty() {
            i += 1;
            continue;
        }
        // Fenced code block
        if let Some(rest) = trim.strip_prefix("```") {
            let lang = rest.split_whitespace().next().unwrap_or("");
            i += 1;
            let mut body = Vec::new();
            while i < lines.len() && !lines[i].trim().starts_with("```") {
                body.push(lines[i]);
                i += 1;
            }
            if i < lines.len() {
                i += 1;
            }
            out.push(MdBlock::CodeFence {
                lang,
                body: body.join("\n"),
            });
            continue;
        }
        // Horizontal rule
        if trim.len() >= 3
            && (trim.chars().all(|c| c == '-' || c == ' ') && trim.matches('-').count() >= 3
                || trim.chars().all(|c| c == '*' || c == ' ') && trim.matches('*').count() >= 3
                || trim.chars().all(|c| c == '_' || c == ' ') && trim.matches('_').count() >= 3)
        {
            out.push(MdBlock::Rule);
            i += 1;
            continue;
        }
        // Heading
        if trim.starts_with('#') {
            let hashes = trim.chars().take_while(|&c| c == '#').count();
            if hashes <= 6 {
                let after = &trim[hashes..];
                if after.starts_with(' ') || after.is_empty() {
                    out.push(MdBlock::Heading(hashes, after.trim()));
                    i += 1;
                    continue;
                }
            }
        }
        // Table
        if trim.contains('|') && i + 1 < lines.len() && is_table_sep(lines[i + 1]) {
            let headers = split_table_row(trim);
            i += 2;
            let mut rows = Vec::new();
            while i < lines.len() {
                let r = lines[i].trim();
                if r.is_empty() || !r.contains('|') {
                    break;
                }
                rows.push(split_table_row(r));
                i += 1;
            }
            out.push(MdBlock::Table { headers, rows });
            continue;
        }
        // Blockquote
        if trim.starts_with('>') {
            let mut q = Vec::new();
            while i < lines.len() {
                let t = lines[i].trim();
                if let Some(after) = t.strip_prefix('>') {
                    q.push(after.trim_start());
                    i += 1;
                } else {
                    break;
                }
            }
            out.push(MdBlock::Quote(q.join("\n")));
            continue;
        }
        // Unordered / checklist / ordered list (grouped consecutively for crisp tight list rhythm)
        let parse_list_line = |raw_line: &str| -> Option<MdListItem> {
            let lead_spaces: usize = raw_line
                .chars()
                .take_while(|&c| c == ' ' || c == '\t')
                .map(|c| if c == '\t' { 2 } else { 1 })
                .sum();
            let indent = (lead_spaces / 2).min(3);
            let t = raw_line.trim();
            if let Some(after) = t
                .strip_prefix("- ")
                .or_else(|| t.strip_prefix("* "))
                .or_else(|| t.strip_prefix("+ "))
            {
                let (checked, text) = if let Some(rest) = after
                    .strip_prefix("[x] ")
                    .or_else(|| after.strip_prefix("[X] "))
                {
                    (Some(true), rest.to_string())
                } else if let Some(rest) = after.strip_prefix("[ ] ") {
                    (Some(false), rest.to_string())
                } else {
                    (None, after.to_string())
                };
                return Some(MdListItem {
                    ordered: None,
                    checked,
                    indent,
                    text,
                });
            }
            let digits = t.chars().take_while(|c| c.is_ascii_digit()).count();
            if digits > 0 && digits <= 4 {
                let rest = &t[digits..];
                if let Some(after) = rest.strip_prefix(". ").or_else(|| rest.strip_prefix(") ")) {
                    return Some(MdListItem {
                        ordered: Some(format!("{}.", &t[..digits])),
                        checked: None,
                        indent,
                        text: after.to_string(),
                    });
                }
            }
            None
        };
        if let Some(first_item) = parse_list_line(line) {
            let mut items = vec![first_item];
            i += 1;
            while i < lines.len() {
                if let Some(next_item) = parse_list_line(lines[i]) {
                    items.push(next_item);
                    i += 1;
                } else {
                    break;
                }
            }
            out.push(MdBlock::List(items));
            continue;
        }
        // Paragraph (coalesce consecutive plain lines)
        let mut para = vec![line];
        i += 1;
        while i < lines.len() {
            let next = lines[i].trim();
            if next.is_empty()
                || next.starts_with("```")
                || next.starts_with('#')
                || next.starts_with('>')
                || next.starts_with("- ")
                || next.starts_with("* ")
                || next.starts_with("+ ")
                || (next.contains('|') && i + 1 < lines.len() && is_table_sep(lines[i + 1]))
            {
                break;
            }
            let d = next.chars().take_while(|c| c.is_ascii_digit()).count();
            if d > 0 && d <= 4 && (next[d..].starts_with(". ") || next[d..].starts_with(") ")) {
                break;
            }
            para.push(lines[i]);
            i += 1;
        }
        out.push(MdBlock::Paragraph(para.join(" ")));
    }
    out
}

#[derive(Clone, Copy, Debug)]
enum InlineKind {
    Bold,
    Italic,
    BoldItalic,
    Code { bold: bool },
    Strike,
    Link { bold: bool },
}

#[derive(Clone, Debug)]
struct CachedInline {
    text: SharedString,
    spans: Vec<(Range<usize>, InlineKind)>,
    links: Vec<(Range<usize>, SharedString)>,
}

impl CachedInline {
    fn to_selectable(&self, block_id: u64, t: Theme, sel: &SelectableTextCtx) -> SelectableText {
        let mut el = SelectableText::new(block_id, self.text.clone(), self.to_styled(t), sel.clone())
            .with_links(self.links.clone());
        let code_pills: Vec<Range<usize>> = self
            .spans
            .iter()
            .filter_map(|(r, kind)| matches!(kind, InlineKind::Code { .. }).then(|| r.clone()))
            .collect();
        if !code_pills.is_empty() {
            let pill_bg = if t.is_light { t.code_header } else { t.raised };
            let pill_border = with_alpha(t.code_border, if t.is_light { 130 } else { 115 });
            el = el.with_code_pills(code_pills, pill_bg, pill_border, px(t.r_chip));
        }
        el
    }

    fn to_styled(&self, t: Theme) -> StyledText {
        if self.spans.is_empty() {
            return StyledText::new(self.text.clone());
        }
        let mut highlights = Vec::with_capacity(self.spans.len());
        for (range, kind) in &self.spans {
            let style = match *kind {
                InlineKind::Bold => HighlightStyle {
                    font_weight: Some(FontWeight::SEMIBOLD),
                    color: Some(t.ink),
                    ..Default::default()
                },
                InlineKind::Italic => HighlightStyle {
                    font_style: Some(FontStyle::Italic),
                    ..Default::default()
                },
                InlineKind::BoldItalic => HighlightStyle {
                    font_weight: Some(FontWeight::SEMIBOLD),
                    font_style: Some(FontStyle::Italic),
                    color: Some(t.ink),
                    ..Default::default()
                },
                InlineKind::Code { bold } => HighlightStyle {
                    font_weight: Some(if bold {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::MEDIUM
                    }),
                    color: Some(t.ink),
                    ..Default::default()
                },
                InlineKind::Strike => HighlightStyle {
                    color: Some(t.muted),
                    strikethrough: Some(gpui::StrikethroughStyle {
                        thickness: px(1.0),
                        color: Some(t.muted),
                    }),
                    ..Default::default()
                },
                InlineKind::Link { bold } => HighlightStyle {
                    font_weight: bold.then_some(FontWeight::SEMIBOLD),
                    color: Some(t.link_prose),
                    underline: Some(UnderlineStyle {
                        thickness: px(1.0),
                        color: Some(with_alpha(t.link_prose, 140)),
                        wavy: false,
                    }),
                    ..Default::default()
                },
            };
            highlights.push((range.clone(), style));
        }
        StyledText::new(self.text.clone()).with_highlights(highlights)
    }
}

#[derive(Clone, Debug)]
struct CachedCodeBlock {
    text: SharedString,
    spans: Vec<(Range<usize>, SynTok)>,
}

impl CachedCodeBlock {
    fn from_raw(body: &str, lang: &str) -> Self {
        let mut text = String::with_capacity(body.len());
        let mut spans = Vec::new();
        for (li, line) in body.lines().enumerate() {
            if li > 0 {
                text.push('\n');
            }
            for (seg, tok) in hl_segments(line, lang) {
                let start = text.len();
                text.push_str(&seg);
                let end = text.len();
                if end > start && tok != SynTok::Plain {
                    spans.push((start..end, tok));
                }
            }
        }
        if text.is_empty() {
            text.push(' ');
        }
        Self {
            text: SharedString::from(text),
            spans,
        }
    }

    fn to_styled(&self, t: Theme) -> StyledText {
        if self.spans.is_empty() {
            return StyledText::new(self.text.clone());
        }
        let highlights: Vec<(Range<usize>, HighlightStyle)> = self
            .spans
            .iter()
            .map(|(range, tok)| {
                (
                    range.clone(),
                    HighlightStyle {
                        color: Some(tok.color(t)),
                        ..Default::default()
                    },
                )
            })
            .collect();
        StyledText::new(self.text.clone()).with_highlights(highlights)
    }
}

#[derive(Clone, Debug)]
struct CachedListItem {
    ordered: Option<SharedString>,
    checked: Option<bool>,
    indent: usize,
    text: CachedInline,
}

#[derive(Clone, Debug)]
enum CachedMdBlock {
    Heading(usize, CachedInline),
    Paragraph(CachedInline),
    CodeFence {
        lang: SharedString,
        raw_body: SharedString,
        code: CachedCodeBlock,
    },
    Quote(CachedInline),
    List(Vec<CachedListItem>),
    Table {
        headers: Vec<CachedInline>,
        rows: Vec<Vec<CachedInline>>,
    },
    Rule,
}

thread_local! {
    static MD_CACHE: RefCell<(u64, HashMap<(u64, usize), (u64, Arc<Vec<CachedMdBlock>>)>)> =
        RefCell::new((0, HashMap::new()));
}

fn parse_inline_cached(src: &str) -> CachedInline {
    let mut text = String::with_capacity(src.len());
    let mut spans: Vec<(Range<usize>, InlineKind)> = Vec::new();
    let mut links: Vec<(Range<usize>, SharedString)> = Vec::new();
    push_inline_tokens(src, false, false, &mut text, &mut spans, &mut links);
    if text.is_empty() {
        text.push(' ');
    }
    CachedInline {
        text: SharedString::from(text),
        spans,
        links,
    }
}

fn push_inline_tokens(
    src: &str,
    bold: bool,
    italic: bool,
    text: &mut String,
    spans: &mut Vec<(Range<usize>, InlineKind)>,
    links: &mut Vec<(Range<usize>, SharedString)>,
) {
    let bytes = src.as_bytes();
    let mut i = 0usize;
    let mut plain_start = text.len();
    let flush_plain = |plain_start: &mut usize,
                       text: &String,
                       spans: &mut Vec<(Range<usize>, InlineKind)>| {
        let end = text.len();
        if end > *plain_start && (bold || italic) {
            let kind = match (bold, italic) {
                (true, true) => InlineKind::BoldItalic,
                (true, false) => InlineKind::Bold,
                (false, true) => InlineKind::Italic,
                _ => unreachable!(),
            };
            spans.push((*plain_start..end, kind));
        }
        *plain_start = end;
    };

    while i < bytes.len() {
        if bytes[i] == b'`' {
            if let Some(end_rel) = src[i + 1..].find('`') {
                flush_plain(&mut plain_start, text, spans);
                let code = &src[i + 1..i + 1 + end_rel];
                let start = text.len();
                text.push_str(code);
                let end = text.len();
                spans.push((start..end, InlineKind::Code { bold }));
                plain_start = end;
                i = i + 1 + end_rel + 1;
                continue;
            }
        }
        if !bold && src[i..].starts_with("**") {
            if let Some(end_rel) = src[i + 2..].find("**") {
                if end_rel > 0 {
                    flush_plain(&mut plain_start, text, spans);
                    let inner = &src[i + 2..i + 2 + end_rel];
                    push_inline_tokens(inner, true, italic, text, spans, links);
                    plain_start = text.len();
                    i = i + 2 + end_rel + 2;
                    continue;
                }
            }
        }
        if src[i..].starts_with("~~") {
            if let Some(end_rel) = src[i + 2..].find("~~") {
                if end_rel > 0 {
                    flush_plain(&mut plain_start, text, spans);
                    let inner = &src[i + 2..i + 2 + end_rel];
                    let start = text.len();
                    text.push_str(inner);
                    let end = text.len();
                    spans.push((start..end, InlineKind::Strike));
                    plain_start = end;
                    i = i + 2 + end_rel + 2;
                    continue;
                }
            }
        }
        if bytes[i] == b'[' {
            if let Some(close_br) = src[i + 1..].find("](") {
                let label_end = i + 1 + close_br;
                let url_start = label_end + 2;
                if let Some(close_par) = src[url_start..].find(')') {
                    flush_plain(&mut plain_start, text, spans);
                    let label = &src[i + 1..label_end];
                    let url = src[url_start..url_start + close_par].trim();
                    let start = text.len();
                    text.push_str(label);
                    let end = text.len();
                    spans.push((start..end, InlineKind::Link { bold }));
                    if !url.is_empty() && end > start {
                        links.push((start..end, SharedString::from(url.to_string())));
                    }
                    plain_start = end;
                    i = url_start + close_par + 1;
                    continue;
                }
            }
        }
        if !italic
            && bytes[i] == b'*'
            && i + 1 < bytes.len()
            && bytes[i + 1] != b'*'
            && bytes[i + 1] != b' '
        {
            if let Some(end_rel) = src[i + 1..].find('*') {
                if end_rel > 0 {
                    flush_plain(&mut plain_start, text, spans);
                    let inner = &src[i + 1..i + 1 + end_rel];
                    push_inline_tokens(inner, bold, true, text, spans, links);
                    plain_start = text.len();
                    i = i + 1 + end_rel + 1;
                    continue;
                }
            }
        }
        let ch = src[i..].chars().next().unwrap();
        text.push(ch);
        i += ch.len_utf8();
    }
    flush_plain(&mut plain_start, text, spans);
}

fn cached_blocks(src: &str) -> Arc<Vec<CachedMdBlock>> {
    let key = (hash_str("md", src), src.len());
    if let Some(hit) = MD_CACHE.with(|c| {
        let mut guard = c.borrow_mut();
        guard.0 = guard.0.wrapping_add(1);
        let tick = guard.0;
        guard.1.get_mut(&key).map(|entry| {
            entry.0 = tick;
            entry.1.clone()
        })
    }) {
        return hit;
    }
    let parsed: Vec<CachedMdBlock> = parse_blocks(src)
        .into_iter()
        .map(|b| match b {
            MdBlock::Heading(level, text) => CachedMdBlock::Heading(level, parse_inline_cached(text)),
            MdBlock::Paragraph(text) => CachedMdBlock::Paragraph(parse_inline_cached(&text)),
            MdBlock::CodeFence { lang, body } => {
                let label = if lang.is_empty() { "text" } else { lang };
                let code = CachedCodeBlock::from_raw(&body, lang);
                CachedMdBlock::CodeFence {
                    lang: SharedString::from(label.to_string()),
                    raw_body: SharedString::from(body),
                    code,
                }
            }
            MdBlock::Quote(text) => CachedMdBlock::Quote(parse_inline_cached(&text)),
            MdBlock::List(items) => CachedMdBlock::List(
                items
                    .into_iter()
                    .map(|it| CachedListItem {
                        ordered: it.ordered.map(SharedString::from),
                        checked: it.checked,
                        indent: it.indent,
                        text: parse_inline_cached(&it.text),
                    })
                    .collect(),
            ),
            MdBlock::Table { headers, rows } => CachedMdBlock::Table {
                headers: headers.iter().map(|h| parse_inline_cached(h)).collect(),
                rows: rows
                    .iter()
                    .map(|r| r.iter().map(|c| parse_inline_cached(c)).collect())
                    .collect(),
            },
            MdBlock::Rule => CachedMdBlock::Rule,
        })
        .collect();
    let arc = Arc::new(parsed);
    MD_CACHE.with(|c| {
        let mut guard = c.borrow_mut();
        guard.0 = guard.0.wrapping_add(1);
        let tick = guard.0;
        if guard.1.len() >= 384 {
            // Evict the oldest half so streaming partial messages never flush historical blocks.
            let mut ticks: Vec<u64> = guard.1.values().map(|(t, _)| *t).collect();
            ticks.sort_unstable();
            let median = ticks[ticks.len() / 2];
            guard.1.retain(|_, (t, _)| *t >= median);
        }
        guard.1.insert(key, (tick, arc.clone()));
    });
    arc
}

/// Render Markdown into a GPUI column element using cached parsed blocks & syntax tokens,
/// with drag-selectable text and clickable web/file links.
pub(crate) fn render_markdown(
    src: &str,
    salt: u64,
    compact: bool,
    t: Theme,
    sel: &SelectableTextCtx,
) -> AnyElement {
    let blocks = cached_blocks(src);
    let prose_sz = if compact { T_SMALL } else { T_PROSE };
    let line_h = if compact { 19.0 } else { 23.0 };

    let mut col = div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(if compact { 6.0 } else { 10.0 }))
        .font_family(UI_FONT)
        .text_color(t.ink);

    for (bi, blk) in blocks.iter().enumerate() {
        let blk_id = salt.wrapping_mul(31).wrapping_add(bi as u64 + 1);
        match blk {
            CachedMdBlock::Heading(level, text) => {
                let (sz, lh, wt, top_pad) = match *level {
                    1 => (if compact { T_TITLE } else { 22.0 }, 28.0, FontWeight::BOLD, 10.0),
                    2 => (if compact { 16.5 } else { 19.0 }, 25.0, FontWeight::SEMIBOLD, 9.0),
                    3 => (if compact { 15.0 } else { 16.5 }, 22.0, FontWeight::SEMIBOLD, 7.0),
                    _ => (if compact { T_SMALL } else { T_PROSE }, 21.0, FontWeight::MEDIUM, 5.0),
                };
                col = col.child(
                    div()
                        .w_full()
                        .min_w_0()
                        .pt(px(if bi == 0 { 0.0 } else { top_pad }))
                        .text_size(px(sz))
                        .line_height(px(lh))
                        .font_weight(wt)
                        .text_color(if *level >= 5 { t.muted } else { t.ink })
                        .child(text.to_selectable(blk_id, t, sel)),
                );
            }
            CachedMdBlock::Paragraph(text) => {
                col = col.child(
                    div()
                        .w_full()
                        .min_w_0()
                        .text_size(px(prose_sz))
                        .line_height(px(line_h))
                        .text_color(t.ink)
                        .child(text.to_selectable(blk_id, t, sel)),
                );
            }
            CachedMdBlock::CodeFence {
                lang,
                raw_body,
                code,
            } => {
                let body_copy = raw_body.to_string();
                let copy_id = SharedString::from(format!("md-copy-{salt}-{bi}"));
                col = col.child(
                    div()
                        .w_full()
                        .rounded(px(t.r_card))
                        .bg(t.code_bg)
                        .border_1()
                        .border_color(with_alpha(
                            t.code_border,
                            if t.is_light { 165 } else { 105 },
                        ))
                        .overflow_hidden()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .h(px(30.0))
                                .px(px(12.0))
                                .bg(with_alpha(t.code_header, if t.is_light { 180 } else { 115 }))
                                .border_b_1()
                                .border_color(with_alpha(
                                    t.code_border,
                                    if t.is_light { 120 } else { 75 },
                                ))
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .font_family(MONO_FONT)
                                        .text_size(px(T_CAPTION))
                                        .text_color(t.muted)
                                        .child(lang.clone()),
                                )
                                .child(
                                    div()
                                        .id(copy_id)
                                        .h(px(22.0))
                                        .px(px(7.0))
                                        .rounded(px(t.r_chip))
                                        .cursor_pointer()
                                        .tooltip(folk_tooltip("Copy code block"))
                                        .hover(|s| s.bg(t.hover_side))
                                        .flex()
                                        .items_center()
                                        .gap(px(4.0))
                                        .on_mouse_down(gpui::MouseButton::Left, move |_, _, cx| {
                                            cx.stop_propagation();
                                            cx.write_to_clipboard(ClipboardItem::new_string(
                                                body_copy.clone(),
                                            ));
                                        })
                                        .child(icon(Ico::Copy, 12.0, t.muted))
                                        .child(
                                            div()
                                                .text_size(px(T_CAPTION))
                                                .text_color(t.muted)
                                                .child("Copy"),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .px(px(14.0))
                                .py(px(11.0))
                                .font_family(MONO_FONT)
                                .text_size(px(if compact { T_CAPTION } else { T_MONO }))
                                .line_height(px(if compact { 17.5 } else { 20.0 }))
                                .text_color(t.soft)
                                .child(SelectableText::new(
                                    blk_id,
                                    code.text.clone(),
                                    code.to_styled(t),
                                    sel.clone(),
                                )),
                        ),
                );
            }
            CachedMdBlock::Quote(text) => {
                col = col.child(
                    div()
                        .w_full()
                        .min_w_0()
                        .overflow_hidden()
                        .pl(px(12.0))
                        .py(px(2.0))
                        .border_l_2()
                        .border_color(with_alpha(t.soft, 90))
                        .text_size(px(prose_sz))
                        .line_height(px(line_h))
                        .text_color(t.soft)
                        .child(text.to_selectable(blk_id, t, sel)),
                );
            }
            CachedMdBlock::List(items) => {
                let mut list_col = div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(if compact { 3.0 } else { 4.5 }));
                for (li, item) in items.iter().enumerate() {
                    let item_id = blk_id.wrapping_mul(131).wrapping_add(li as u64 + 1);
                    let marker: AnyElement = if let Some(done) = item.checked {
                        div()
                            .mt(px(4.0))
                            .size(px(14.0))
                            .rounded(px(3.0))
                            .bg(if done { t.ok } else { t.chip_subtle })
                            .flex()
                            .items_center()
                            .justify_center()
                            .when(done, |d| d.child(icon(Ico::Check, 10.0, t.primary_fg)))
                            .into_any_element()
                    } else if let Some(ref num) = item.ordered {
                        div()
                            .min_w(px(20.0))
                            .text_size(px(T_SMALL))
                            .line_height(px(line_h))
                            .text_color(t.muted)
                            .child(num.clone())
                            .into_any_element()
                    } else {
                        div()
                            .mt(px(if compact { 7.5 } else { 9.5 }))
                            .size(px(4.5))
                            .rounded(px(99.0))
                            .bg(t.muted)
                            .into_any_element()
                    };
                    list_col = list_col.child(
                        div()
                            .w_full()
                            .pl(px(6.0 + item.indent as f32 * 14.0))
                            .flex()
                            .items_start()
                            .gap(px(9.0))
                            .child(marker)
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(px(prose_sz))
                                    .line_height(px(line_h))
                                    .text_color(t.ink)
                                    .child(item.text.to_selectable(item_id, t, sel)),
                            ),
                    );
                }
                col = col.child(list_col);
            }
            CachedMdBlock::Table { headers, rows } => {
                let col_count = headers.len().max(1);
                let mut tbl = div()
                    .w_full()
                    .rounded(px(t.r_ctrl))
                    .overflow_hidden()
                    .flex()
                    .flex_col();
                let mut hrow = div()
                    .w_full()
                    .rounded_tl(px(t.r_ctrl))
                    .rounded_tr(px(t.r_ctrl))
                    .bg(with_alpha(t.raised, 180))
                    .border_b_1()
                    .border_color(t.hair)
                    .px(px(10.0))
                    .py(px(6.0))
                    .flex()
                    .items_center()
                    .gap(px(10.0));
                for (hi, h) in headers.iter().enumerate() {
                    let cid = blk_id.wrapping_mul(131).wrapping_add(hi as u64 + 1);
                    hrow = hrow.child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(T_MICRO))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.soft)
                            .child(h.to_selectable(cid, t, sel)),
                    );
                }
                tbl = tbl.child(hrow);
                for (ri, r) in rows.iter().enumerate() {
                    let mut rdiv = div()
                        .w_full()
                        .when(ri + 1 < rows.len(), |d| {
                            d.border_b_1().border_color(with_alpha(t.hair, 140))
                        })
                        .px(px(10.0))
                        .py(px(6.0))
                        .flex()
                        .items_start()
                        .gap(px(10.0));
                    for ci in 0..col_count {
                        let cid = blk_id
                            .wrapping_mul(131)
                            .wrapping_add(((ri + 1) * 64 + ci) as u64);
                        let cell: AnyElement = r
                            .get(ci)
                            .map(|c| c.to_selectable(cid, t, sel).into_any_element())
                            .unwrap_or_else(|| StyledText::new(" ").into_any_element());
                        rdiv = rdiv.child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(px(T_SMALL))
                                .text_color(t.ink)
                                .child(cell),
                        );
                    }
                    tbl = tbl.child(rdiv);
                }
                col = col.child(tbl);
            }
            CachedMdBlock::Rule => {
                col = col.child(div().w_full().h(gpui::px(1.0)).my(px(4.0)).bg(t.hair));
            }
        }
    }

    col.into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inline_code_keeps_source_spacing_and_punctuation() {
        let inline = parse_inline_cached("Use `cargo test`, or `rg`.");
        assert_eq!(inline.text.as_ref(), "Use cargo test, or rg.");
        assert_eq!(inline.spans[0].0, 4..14);
        assert_eq!(inline.spans[1].0, 19..21);
    }
}
