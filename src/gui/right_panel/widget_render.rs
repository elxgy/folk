// Rich GPUI renderers for `list` (git commits, file:line TODOs, JSON dashboards, KV)
// and `text` (Markdown, syntax-highlighted code) widgets.
use crate::gui::render::{hash_str, render_markdown, styled_code_line};
use crate::gui::root::FolkRoot;
use crate::gui::theme::{
    icon, spx as px, truncate, with_alpha, Ico, Theme, MONO_FONT, T_CAPTION, T_MICRO, T_SMALL,
};
use folk::json::{self, Value};
use gpui::{div, prelude::*, AnyElement, Context, FontWeight, SharedString};
use std::path::Path;

fn parse_git_oneline(line: &str) -> Option<(&str, Vec<&str>, &str)> {
    let trimmed = line.trim();
    let (sha, rest) = trimmed.split_once(' ')?;
    if !(6..=12).contains(&sha.len()) || !sha.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let rest = rest.trim_start();
    if let Some(after) = rest.strip_prefix('(') {
        if let Some(close) = after.find(") ") {
            let refs: Vec<&str> = after[..close]
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .collect();
            return Some((sha, refs, after[close + 2..].trim()));
        }
    }
    Some((sha, Vec::new(), rest))
}

fn parse_file_line(line: &str) -> Option<(&str, usize, &str)> {
    let trimmed = line.trim();
    let (file, rest) = trimmed.split_once(':')?;
    if file.is_empty() || file.contains(' ') || (!file.contains('/') && !file.contains('.')) {
        return None;
    }
    let (lnum, snippet) = rest.split_once(':')?;
    let ln = lnum.trim().parse::<usize>().ok()?;
    Some((file, ln, snippet.trim()))
}

/// Render command output for a `list` widget with smart format detection.
pub(crate) fn render_list_output(
    wid: &str,
    output: &str,
    t: Theme,
    cx: &mut Context<FolkRoot>,
) -> AnyElement {
    let trimmed = output.trim();
    if trimmed.is_empty() {
        return div()
            .text_size(px(T_CAPTION))
            .text_color(t.faint)
            .child("No output")
            .into_any_element();
    }

    // 1. Structured JSON object fallback (metrics / kv)
    if trimmed.starts_with('{') {
        if let Ok(Value::Obj(fields)) = json::parse(trimmed) {
            let mut col = div().w_full().flex().flex_col().gap(px(4.0));
            for (k, v) in fields.iter().take(12) {
                let val_s = match v {
                    Value::Str(s) => s.clone(),
                    _ => v.to_json(),
                };
                col = col.child(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(
                            div()
                                .text_size(px(T_MICRO))
                                .text_color(t.muted)
                                .truncate()
                                .child(SharedString::from(k.clone())),
                        )
                        .child(
                            div()
                                .text_size(px(T_MICRO))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(t.ink)
                                .child(SharedString::from(truncate(&val_s, 32))),
                        ),
                );
            }
            return col.into_any_element();
        }
    }

    let lines: Vec<&str> = trimmed
        .lines()
        .map(str::trim_end)
        .filter(|l| !l.trim().is_empty())
        .take(24)
        .collect();

    // 2. Git commit log (`git log --oneline --decorate`)
    if lines.len() >= 1 && lines.iter().take(3).all(|l| parse_git_oneline(l).is_some()) {
        let mut col = div().w_full().flex().flex_col().gap(px(3.0));
        for (i, l) in lines.iter().enumerate() {
            if let Some((sha, refs, msg)) = parse_git_oneline(l) {
                let sha_open = sha.to_string();
                let mut row = div()
                    .id(SharedString::from(format!("wl-git-{wid}-{i}")))
                    .min_h(px(24.0))
                    .px(px(6.0))
                    .py(px(3.0))
                    .rounded(px(t.r_chip))
                    .cursor_pointer()
                    .hover(|s| s.bg(t.hover_side))
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            this.app.open_commit_diff(&sha_open);
                            cx.notify();
                        }),
                    )
                    .child(
                        div()
                            .px(px(5.0))
                            .py(px(1.0))
                            .rounded(px(3.0))
                            .bg(t.side)
                            .font_family(MONO_FONT)
                            .text_size(px(10.5))
                            .text_color(t.link_prose)
                            .flex_shrink_0()
                            .child(SharedString::from(sha.to_string())),
                    );
                if let Some(first_ref) = refs.first() {
                    let is_head = first_ref.contains("HEAD");
                    let clean_ref = first_ref.replace("HEAD -> ", "");
                    row = row.child(
                        div()
                            .px(px(5.0))
                            .py(px(1.0))
                            .rounded(px(3.0))
                            .bg(with_alpha(if is_head { t.ok } else { t.link }, 28))
                            .text_size(px(10.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(if is_head { t.ok } else { t.link_prose })
                            .flex_shrink_0()
                            .child(SharedString::from(truncate(&clean_ref, 16))),
                    );
                }
                row = row.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(T_MICRO))
                        .text_color(t.ink)
                        .child(SharedString::from(msg.to_string())),
                );
                col = col.child(row);
            }
        }
        return col.into_any_element();
    }

    // 3. Clickable `file:line:snippet` matches / TODOs
    let fl_hits = lines.iter().filter(|l| parse_file_line(l).is_some()).count();
    if fl_hits > 0 && fl_hits * 2 >= lines.len() {
        let mut col = div().w_full().flex().flex_col().gap(px(4.0));
        for (i, l) in lines.iter().enumerate() {
            if let Some((file, ln, snip)) = parse_file_line(l) {
                let file_open = file.to_string();
                let fname = Path::new(file)
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| file.to_string());
                let tag = if snip.contains("FIXME") {
                    Some(("FIXME", t.red))
                } else if snip.contains("TODO") {
                    Some(("TODO", t.warn))
                } else if snip.contains("HACK") {
                    Some(("HACK", t.badge_accent))
                } else {
                    None
                };
                col = col.child(
                    div()
                        .id(SharedString::from(format!("wl-fl-{wid}-{i}")))
                        .px(px(6.0))
                        .py(px(4.0))
                        .rounded(px(t.r_chip))
                        .cursor_pointer()
                        .hover(|s| s.bg(t.hover_side))
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                let full = this.app.cfg.workdir.join(&file_open);
                                this.app.open_file_view_at_line(&full, &file_open, ln);
                                cx.notify();
                            }),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(5.0))
                                .when_some(tag, |d, (lbl, col)| {
                                    d.child(
                                        div()
                                            .px(px(4.5))
                                            .py(px(0.5))
                                            .rounded(px(3.0))
                                            .bg(with_alpha(col, 30))
                                            .text_size(px(9.5))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(col)
                                            .child(lbl),
                                    )
                                })
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(px(T_CAPTION))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(t.ink)
                                        .child(SharedString::from(fname)),
                                )
                                .child(
                                    div()
                                        .font_family(MONO_FONT)
                                        .text_size(px(10.5))
                                        .text_color(t.faint)
                                        .child(SharedString::from(format!(":{ln}"))),
                                ),
                        )
                        .child(
                            div()
                                .truncate()
                                .font_family(MONO_FONT)
                                .text_size(px(11.0))
                                .text_color(t.muted)
                                .child(SharedString::from(truncate(snip, 72))),
                        ),
                );
            }
        }
        return col.into_any_element();
    }

    // 4. Key: Value rows or clean status list
    let mut col = div().w_full().flex().flex_col().gap(px(3.0));
    for l in lines {
        if let Some((k, v)) = l.split_once(": ") {
            if k.len() <= 28 && !k.contains('/') {
                let pct = v
                    .trim()
                    .strip_suffix('%')
                    .and_then(|n| n.trim().parse::<f32>().ok())
                    .map(|n| (n / 100.0).clamp(0.0, 1.0));
                col = col.child(
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .text_size(px(T_MICRO))
                                        .text_color(t.muted)
                                        .truncate()
                                        .child(SharedString::from(k.trim().to_string())),
                                )
                                .child(
                                    div()
                                        .text_size(px(T_MICRO))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(t.ink)
                                        .child(SharedString::from(v.trim().to_string())),
                                ),
                        )
                        .when_some(pct, |d, r| {
                            let bc = if r >= 0.90 {
                                t.red
                            } else if r >= 0.75 {
                                t.warn
                            } else {
                                t.link
                            };
                            d.child(
                                div()
                                    .w_full()
                                    .h(px(4.0))
                                    .rounded(px(2.0))
                                    .bg(t.track)
                                    .overflow_hidden()
                                    .child(
                                        div()
                                            .h_full()
                                            .w(gpui::relative(r))
                                            .rounded(px(2.0))
                                            .bg(bc),
                                    ),
                            )
                        }),
                );
                continue;
            }
        }
        col = col.child(
            div()
                .w_full()
                .text_size(px(T_MICRO))
                .text_color(t.soft)
                .truncate()
                .child(SharedString::from(l.trim().to_string())),
        );
    }
    col.into_any_element()
}

/// Render a `text` widget (Markdown file/inline note OR syntax-highlighted code file).
pub(crate) fn render_text_widget(
    wid: &str,
    file: Option<&str>,
    content: &str,
    t: Theme,
    sel_ctx: &crate::gui::ui_kit::SelectableTextCtx,
    cx: &mut Context<FolkRoot>,
) -> AnyElement {
    let ext = file
        .and_then(|f| Path::new(f).extension())
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    let is_code = matches!(
        ext.as_str(),
        "rs" | "py" | "js" | "ts" | "tsx" | "jsx" | "sh" | "toml" | "json" | "yaml" | "yml" | "c" | "cpp" | "go"
    );

    if is_code {
        let lang = crate::gui::file_viewer::file_lang(Path::new(file.unwrap_or("")));
        let mut col = div()
            .w_full()
            .rounded(px(t.r_ctrl))
            .bg(t.code_bg)
            .p(px(8.0))
            .flex()
            .flex_col()
            .gap(px(1.0));
        for (i, line) in content.lines().take(14).enumerate() {
            col = col.child(
                div()
                    .w_full()
                    .flex()
                    .gap(px(8.0))
                    .child(
                        div()
                            .w(px(22.0))
                            .flex_shrink_0()
                            .font_family(MONO_FONT)
                            .text_size(px(10.5))
                            .text_color(t.faint)
                            .child(SharedString::from(format!("{}", i + 1))),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_family(MONO_FONT)
                            .text_size(px(11.5))
                            .text_color(t.soft)
                            .child(styled_code_line(line, lang, t)),
                    ),
            );
        }
        return col.into_any_element();
    }

    let preview: String = content.lines().take(16).collect::<Vec<_>>().join("\n");
    let truncated = content.lines().count() > 16;
    let salt = hash_str(wid, &preview);
    let mut wrap = div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(render_markdown(&preview, salt, true, t, sel_ctx));

    if truncated {
        if let Some(frel) = file {
            let f_open = frel.to_string();
            wrap = wrap.child(
                div()
                    .id(SharedString::from(format!("wt-open-{wid}")))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            let full = this.app.cfg.workdir.join(&f_open);
                            this.app.open_file_view(&full, &f_open);
                            cx.notify();
                        }),
                    )
                    .child(icon(Ico::FileText, 12.0, t.link_prose))
                    .child(
                        div()
                            .text_size(px(T_CAPTION))
                            .text_color(t.link_prose)
                            .child(SharedString::from(format!("Open full {frel}"))),
                    ),
            );
        }
    }
    let _ = T_SMALL;
    wrap.into_any_element()
}
