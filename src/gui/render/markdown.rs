// Rich GPUI Markdown block & inline renderer: selectable StyledText prose, de-boxed tables,
// checklists, blockquotes, and calm syntax-highlighted code fences with clipboard copy.
use crate::gui::render::highlight::styled_code_block;
use crate::gui::theme::{icon, with_alpha, Ico, Theme, MONO_FONT, T_CAPTION, T_MICRO, T_MONO, T_PROSE, T_SMALL, T_TITLE, T_UI, UI_FONT};
use gpui::{
    div, prelude::*, px, AnyElement, ClipboardItem, FontStyle, FontWeight, HighlightStyle,
    SharedString, StyledText, UnderlineStyle,
};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::ops::Range;

pub(crate) fn hash_str(a: &str, b: &str) -> u64 {
    let mut h = DefaultHasher::new();
    a.hash(&mut h);
    b.hash(&mut h);
    h.finish()
}

#[derive(Debug)]
enum MdBlock<'a> {
    Heading(usize, &'a str),
    Paragraph(String),
    CodeFence { lang: &'a str, body: String },
    Quote(String),
    ListItem { ordered: Option<String>, checked: Option<bool>, text: String },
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
        // Unordered list or checklist
        if let Some(after) = trim
            .strip_prefix("- ")
            .or_else(|| trim.strip_prefix("* "))
            .or_else(|| trim.strip_prefix("+ "))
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
            out.push(MdBlock::ListItem {
                ordered: None,
                checked,
                text,
            });
            i += 1;
            continue;
        }
        // Ordered list
        let digits = trim.chars().take_while(|c| c.is_ascii_digit()).count();
        if digits > 0 && digits <= 4 {
            let rest = &trim[digits..];
            if let Some(after) = rest.strip_prefix(". ").or_else(|| rest.strip_prefix(") ")) {
                out.push(MdBlock::ListItem {
                    ordered: Some(format!("{}.", &trim[..digits])),
                    checked: None,
                    text: after.to_string(),
                });
                i += 1;
                continue;
            }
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

/// Parse inline Markdown (`**bold**`, `*italic*`, `` `code` ``, `[text](url)`, `~~strike~~`)
/// recursively into a GPUI `StyledText` so nested constructs like `**Zero \`Shift+Enter\` flicker**`
/// compose cleanly.
pub(crate) fn render_inline_styled(src: &str, t: Theme) -> StyledText {
    let mut text = String::with_capacity(src.len());
    let mut highlights: Vec<(Range<usize>, HighlightStyle)> = Vec::new();
    push_inline(src, false, false, t, &mut text, &mut highlights);
    if text.is_empty() {
        return StyledText::new(" ");
    }
    StyledText::new(text).with_highlights(highlights)
}

fn push_inline(
    src: &str,
    bold: bool,
    italic: bool,
    t: Theme,
    text: &mut String,
    highlights: &mut Vec<(Range<usize>, HighlightStyle)>,
) {
    let bytes = src.as_bytes();
    let mut i = 0usize;
    let mut plain_start = text.len();
    let flush_plain = |plain_start: &mut usize,
                       text: &String,
                       highlights: &mut Vec<(Range<usize>, HighlightStyle)>| {
        let end = text.len();
        if end > *plain_start && (bold || italic) {
            highlights.push((
                *plain_start..end,
                HighlightStyle {
                    font_weight: bold.then_some(FontWeight::SEMIBOLD),
                    font_style: italic.then_some(FontStyle::Italic),
                    color: bold.then_some(t.ink),
                    ..Default::default()
                },
            ));
        }
        *plain_start = end;
    };

    while i < bytes.len() {
        // Inline code: `...`
        if bytes[i] == b'`' {
            if let Some(end_rel) = src[i + 1..].find('`') {
                flush_plain(&mut plain_start, text, highlights);
                let code = &src[i + 1..i + 1 + end_rel];
                let start = text.len();
                text.push(' ');
                text.push_str(code);
                text.push(' ');
                let end = text.len();
                highlights.push((
                    start..end,
                    HighlightStyle {
                        font_weight: bold.then_some(FontWeight::SEMIBOLD),
                        color: Some(t.ink),
                        background_color: Some(t.code_bg),
                        ..Default::default()
                    },
                ));
                plain_start = end;
                i = i + 1 + end_rel + 1;
                continue;
            }
        }
        // Bold: **...**
        if !bold && src[i..].starts_with("**") {
            if let Some(end_rel) = src[i + 2..].find("**") {
                if end_rel > 0 {
                    flush_plain(&mut plain_start, text, highlights);
                    let inner = &src[i + 2..i + 2 + end_rel];
                    push_inline(inner, true, italic, t, text, highlights);
                    plain_start = text.len();
                    i = i + 2 + end_rel + 2;
                    continue;
                }
            }
        }
        // Strikethrough: ~~...~~
        if src[i..].starts_with("~~") {
            if let Some(end_rel) = src[i + 2..].find("~~") {
                if end_rel > 0 {
                    flush_plain(&mut plain_start, text, highlights);
                    let inner = &src[i + 2..i + 2 + end_rel];
                    let start = text.len();
                    text.push_str(inner);
                    let end = text.len();
                    highlights.push((
                        start..end,
                        HighlightStyle {
                            color: Some(t.muted),
                            strikethrough: Some(gpui::StrikethroughStyle {
                                thickness: px(1.0),
                                color: Some(t.muted),
                            }),
                            ..Default::default()
                        },
                    ));
                    plain_start = end;
                    i = i + 2 + end_rel + 2;
                    continue;
                }
            }
        }
        // Markdown link: [label](url)
        if bytes[i] == b'[' {
            if let Some(close_br) = src[i + 1..].find("](") {
                let label_end = i + 1 + close_br;
                let url_start = label_end + 2;
                if let Some(close_par) = src[url_start..].find(')') {
                    flush_plain(&mut plain_start, text, highlights);
                    let label = &src[i + 1..label_end];
                    let start = text.len();
                    text.push_str(label);
                    let end = text.len();
                    highlights.push((
                        start..end,
                        HighlightStyle {
                            font_weight: bold.then_some(FontWeight::SEMIBOLD),
                            color: Some(t.link_prose),
                            underline: Some(UnderlineStyle {
                                thickness: px(1.0),
                                color: Some(with_alpha(t.link_prose, 140)),
                                wavy: false,
                            }),
                            ..Default::default()
                        },
                    ));
                    plain_start = end;
                    i = url_start + close_par + 1;
                    continue;
                }
            }
        }
        // Italic: *...*
        if !italic
            && bytes[i] == b'*'
            && i + 1 < bytes.len()
            && bytes[i + 1] != b'*'
            && bytes[i + 1] != b' '
        {
            if let Some(end_rel) = src[i + 1..].find('*') {
                if end_rel > 0 {
                    flush_plain(&mut plain_start, text, highlights);
                    let inner = &src[i + 1..i + 1 + end_rel];
                    push_inline(inner, bold, true, t, text, highlights);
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
    flush_plain(&mut plain_start, text, highlights);
}

/// Render Markdown into a GPUI column element.
pub(crate) fn render_markdown(
    src: &str,
    salt: u64,
    compact: bool,
    t: Theme,
) -> AnyElement {
    let blocks = parse_blocks(src);
    let prose_sz = if compact { T_SMALL } else { T_PROSE };
    let line_h = if compact { 19.0 } else { 23.0 };

    let mut col = div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(if compact { 6.0 } else { 10.0 }))
        .font_family(UI_FONT)
        .text_color(t.ink);

    for (bi, blk) in blocks.into_iter().enumerate() {
        match blk {
            MdBlock::Heading(level, text) => {
                let sz = match level {
                    1 => T_TITLE,
                    2 => T_UI + 1.5,
                    _ => T_PROSE,
                };
                col = col.child(
                    div()
                        .pt(px(if bi == 0 { 0.0 } else { 6.0 }))
                        .text_size(px(sz))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.ink)
                        .child(render_inline_styled(text, t)),
                );
            }
            MdBlock::Paragraph(text) => {
                col = col.child(
                    div()
                        .w_full()
                        .text_size(px(prose_sz))
                        .line_height(px(line_h))
                        .text_color(t.ink)
                        .child(render_inline_styled(&text, t)),
                );
            }
            MdBlock::CodeFence { lang, body } => {
                let label = if lang.is_empty() { "text" } else { lang };
                let body_copy = body.clone();
                let copy_id = SharedString::from(format!("md-copy-{salt}-{bi}"));
                col = col.child(
                    div()
                        .w_full()
                        .rounded(px(t.r_card))
                        .bg(t.code_bg)
                        .overflow_hidden()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .h(px(30.0))
                                .px(px(12.0))
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .text_size(px(T_CAPTION))
                                        .text_color(t.muted)
                                        .child(SharedString::from(label.to_string())),
                                )
                                .child(
                                    div()
                                        .id(copy_id)
                                        .h(px(22.0))
                                        .px(px(7.0))
                                        .rounded(px(t.r_chip))
                                        .cursor_pointer()
                                        .hover(|s| s.bg(t.hover_side))
                                        .flex()
                                        .items_center()
                                        .gap(px(4.0))
                                        .on_mouse_down(gpui::MouseButton::Left, move |_, _, cx| {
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
                                .pb(px(12.0))
                                .pt(px(2.0))
                                .font_family(MONO_FONT)
                                .text_size(px(if compact { T_CAPTION } else { T_MONO }))
                                .line_height(px(if compact { 17.0 } else { 19.5 }))
                                .text_color(t.soft)
                                .child(styled_code_block(&body, lang, t)),
                        ),
                );
            }
            MdBlock::Quote(text) => {
                col = col.child(
                    div()
                        .w_full()
                        .pl(px(12.0))
                        .py(px(2.0))
                        .border_l_2()
                        .border_color(with_alpha(t.link, 140))
                        .text_size(px(prose_sz))
                        .line_height(px(line_h))
                        .text_color(t.soft)
                        .child(render_inline_styled(&text, t)),
                );
            }
            MdBlock::ListItem {
                ordered,
                checked,
                text,
            } => {
                let marker: AnyElement = if let Some(done) = checked {
                    div()
                        .mt(px(3.0))
                        .size(px(14.0))
                        .rounded(px(3.0))
                        .bg(if done { t.ok } else { t.chip_subtle })
                        .flex()
                        .items_center()
                        .justify_center()
                        .when(done, |d| d.child(icon(Ico::Check, 10.0, t.primary_fg)))
                        .into_any_element()
                } else if let Some(num) = ordered {
                    div()
                        .w(px(20.0))
                        .text_size(px(T_SMALL))
                        .text_color(t.muted)
                        .child(SharedString::from(num))
                        .into_any_element()
                } else {
                    div()
                        .mt(px(8.0))
                        .size(px(4.5))
                        .rounded(px(99.0))
                        .bg(t.muted)
                        .into_any_element()
                };
                col = col.child(
                    div()
                        .w_full()
                        .pl(px(4.0))
                        .flex()
                        .items_start()
                        .gap(px(8.0))
                        .child(marker)
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(px(prose_sz))
                                .line_height(px(line_h))
                                .text_color(t.ink)
                                .child(render_inline_styled(&text, t)),
                        ),
                );
            }
            MdBlock::Table { headers, rows } => {
                let col_count = headers.len().max(1);
                let mut tbl = div()
                    .w_full()
                    .rounded(px(t.r_ctrl))
                    .overflow_hidden()
                    .flex()
                    .flex_col();
                // Header row (de-boxed T3 horizontal-rule style)
                let mut hrow = div()
                    .w_full()
                    .bg(with_alpha(t.raised, 180))
                    .border_b_1()
                    .border_color(t.hair)
                    .px(px(10.0))
                    .py(px(6.0))
                    .flex()
                    .items_center()
                    .gap(px(10.0));
                for h in &headers {
                    hrow = hrow.child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(T_MICRO))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.soft)
                            .child(render_inline_styled(h, t)),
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
                        let cell = r.get(ci).map(String::as_str).unwrap_or("");
                        rdiv = rdiv.child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(px(T_SMALL))
                                .text_color(t.ink)
                                .child(render_inline_styled(cell, t)),
                        );
                    }
                    tbl = tbl.child(rdiv);
                }
                col = col.child(tbl);
            }
            MdBlock::Rule => {
                col = col.child(div().w_full().h(px(1.0)).my(px(4.0)).bg(t.hair));
            }
        }
    }

    col.into_any_element()
}
