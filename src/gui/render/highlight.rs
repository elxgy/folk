// Unified calm syntax-highlighted code blocks and cached language tokenizer.
use super::markdown::hash_str;
use crate::gui::theme::*;
use crate::gui::ui_kit;
use eframe::egui::text::{LayoutJob, TextFormat};
use eframe::egui::{self, Align, CornerRadius, Frame, Margin, RichText, Vec2};
use std::collections::HashMap;
use std::time::{Duration, Instant};

// Selectable syntax-highlighted code fence rendered as a single calm rounded card
// with a borderless integrated top strip (language label + hover-bright ghost Copy button).
pub(crate) fn render_code_fence(ui: &mut egui::Ui, col_w: f32, body: &str, lang: &str) {
    render_code_fence_indexed(ui, col_w, body, lang, 0);
}

pub(crate) fn render_code_fence_indexed(
    ui: &mut egui::Ui,
    col_w: f32,
    body: &str,
    lang: &str,
    fence_idx: usize,
) {
    ui.add_space(8.0);
    let content_w = (col_w - 2.0).max(80.0);
    let inner_w = (content_w - 28.0).max(20.0);
    let t = theme();
    let salt = hash_str(lang, body).wrapping_add(fence_idx as u64 * 0x9e37_79b9);
    let copied_id = ui.make_persistent_id(("code-fence-copied", salt));
    let now = Instant::now();
    let copied_at = ui.data(|d| d.get_temp::<Instant>(copied_id));
    let showing_copied = copied_at
        .map(|ts| now.saturating_duration_since(ts) < Duration::from_millis(1500))
        .unwrap_or(false);
    if let Some(ts) = copied_at {
        if showing_copied {
            let rem = Duration::from_millis(1500).saturating_sub(now.saturating_duration_since(ts));
            ui.ctx()
                .request_repaint_after(rem + Duration::from_millis(30));
        }
    }
    let prev_rect_id = ui.make_persistent_id(("code-fence-rect", salt));
    let prev_rect: Option<egui::Rect> = ui.data(|d| d.get_temp(prev_rect_id));
    let block_hovered = prev_rect
        .and_then(|r| ui.ctx().pointer_hover_pos().map(|p| r.contains(p)))
        .unwrap_or(false);
    let copy_btn_id = ui.make_persistent_id(("uk-copy", ("code-copy", salt)));
    let copy_focused = ui.memory(|m| m.has_focus(copy_btn_id));
    let copy_alpha = if block_hovered || copy_focused || showing_copied {
        1.0
    } else {
        0.72
    };
    let card_resp = Frame::new()
        .fill(t.code_bg)
        .corner_radius(CornerRadius::same(t.r_ctrl))
        .inner_margin(Margin::ZERO)
        .show(ui, |ui| {
            ui.set_max_width(col_w);
            ui.set_width(content_w);
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            ui.add_space(4.0);
            // Borderless integrated 26px top strip
            ui.allocate_ui_with_layout(
                Vec2::new(content_w, 26.0),
                egui::Layout::left_to_right(Align::Center),
                |ui| {
                    ui.spacing_mut().item_spacing = Vec2::ZERO;
                    ui.add_space(14.0);
                    let label = if lang.is_empty() { "text" } else { lang };
                    ui.label(
                        RichText::new(label)
                            .font(f(T_CAPTION))
                            .color(t.muted),
                    );
                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        ui.add_space(6.0);
                        ui.multiply_opacity(copy_alpha);
                        if ui_kit::copy_button(ui, ("code-copy", salt), showing_copied) {
                            ui.ctx().copy_text(body.to_string());
                            ui.data_mut(|d| d.insert_temp(copied_id, Instant::now()));
                            ui.ctx()
                                .request_repaint_after(Duration::from_millis(1550));
                        }
                    });
                },
            );
            ui.add_space(4.0);
            let mut job = LayoutJob::default();
            job.wrap.max_width = inner_w;
            let row_h = ui.ctx().fonts_mut(|fv| fv.row_height(&mono(T_MONO)));
            let line_h = Some(row_h * 1.12);
            let lines: Vec<&str> = body.lines().collect();
            for (li, l) in lines.iter().enumerate() {
                if li > 0 {
                    job.append(
                        "\n",
                        0.0,
                        TextFormat {
                            font_id: mono(T_MONO),
                            color: t.soft,
                            line_height: line_h,
                            ..Default::default()
                        },
                    );
                }
                for (seg, tok) in hl_segments(l, lang) {
                    job.append(
                        &seg,
                        0.0,
                        TextFormat {
                            font_id: mono(T_MONO),
                            color: tok.color(t),
                            line_height: line_h,
                            ..Default::default()
                        },
                    );
                }
            }
            ui.horizontal(|ui| {
                ui.add_space(14.0);
                ui.add(egui::Label::new(job).selectable(true).wrap());
                ui.add_space(14.0);
            });
            ui.add_space(12.0);
        });
    ui.data_mut(|d| d.insert_temp(prev_rect_id, card_resp.response.rect));
    ui.add_space(8.0);
}

thread_local! {
    static HL_CACHE: std::cell::RefCell<HashMap<String, Vec<(String, SynTok)>>> =
        std::cell::RefCell::new(HashMap::new());
}

pub(crate) fn hl_segments(line: &str, lang: &str) -> Vec<(String, SynTok)> {
    let key = format!("{lang}\u{0}{line}");
    if let Some(hit) = HL_CACHE.with(|c| c.borrow().get(&key).cloned()) {
        return hit;
    }
    let out = hl_segments_raw(line, lang);
    HL_CACHE.with(|c| {
        let mut m = c.borrow_mut();
        if m.len() > 4000 {
            m.clear();
        }
        m.insert(key, out.clone());
    });
    out
}

pub(crate) fn hl_segments_raw(line: &str, lang: &str) -> Vec<(String, SynTok)> {
    let kw: &[&str] = match lang {
        "rust" | "rs" => &[
            "fn", "let", "mut", "pub", "use", "mod", "struct", "enum", "impl", "match", "if",
            "else", "for", "while", "loop", "return", "self", "Self", "crate", "static", "const",
            "async", "await", "where", "trait", "type", "in", "as", "ref", "move", "true", "false",
        ],
        "js" | "javascript" | "ts" | "typescript" | "tsx" | "jsx" => &[
            "const",
            "let",
            "var",
            "function",
            "return",
            "if",
            "else",
            "for",
            "while",
            "import",
            "export",
            "async",
            "await",
            "new",
            "class",
            "typeof",
            "from",
            "default",
            "interface",
            "type",
            "true",
            "false",
            "null",
            "undefined",
        ],
        "bash" | "sh" | "shell" | "zsh" => &[
            "if", "then", "fi", "elif", "else", "for", "do", "done", "echo", "export", "local",
            "while", "case", "esac", "in", "return", "exit", "set",
        ],
        "python" | "py" => &[
            "def", "return", "if", "else", "elif", "for", "while", "import", "from", "class",
            "lambda", "with", "as", "True", "False", "None", "and", "or", "not", "in", "async",
            "await",
        ],
        "go" => &[
            "func", "var", "const", "type", "struct", "interface", "package", "import", "return",
            "if", "else", "for", "range", "switch", "case", "default", "defer", "go", "chan",
            "select", "map", "nil", "true", "false",
        ],
        "c" | "h" | "cpp" | "cc" | "hpp" => &[
            "if", "else", "for", "while", "do", "switch", "case", "return", "struct", "enum",
            "typedef", "const", "static", "void", "int", "char", "float", "double", "bool",
            "class", "namespace", "template", "auto", "nullptr", "true", "false",
        ],
        "java" => &[
            "public",
            "private",
            "protected",
            "class",
            "interface",
            "static",
            "final",
            "void",
            "return",
            "if",
            "else",
            "for",
            "while",
            "new",
            "import",
            "package",
            "true",
            "false",
            "null",
        ],
        "sql" => &[
            "SELECT", "FROM", "WHERE", "INSERT", "UPDATE", "DELETE", "JOIN", "LEFT", "RIGHT",
            "INNER", "ON", "GROUP", "BY", "ORDER", "LIMIT", "AS", "AND", "OR", "NOT", "NULL",
            "select", "from", "where", "insert", "update", "delete", "join", "on", "as", "and",
            "or", "not", "null",
        ],
        "json" => &["true", "false", "null"],
        "toml" | "yaml" | "yml" => &["true", "false", "null"],
        _ => &[],
    };
    let cmt = match lang {
        "python" | "py" | "bash" | "sh" | "shell" | "zsh" | "md" | "markdown" | "yaml" | "yml"
        | "toml" => '#',
        "sql" => '-',
        _ => '/',
    };
    let mut segs: Vec<(String, SynTok)> = Vec::new();
    let push_seg = |segs: &mut Vec<(String, SynTok)>, s: String, tok: SynTok| {
        if s.is_empty() {
            return;
        }
        if let Some((prev, pt)) = segs.last_mut() {
            if *pt == tok {
                prev.push_str(&s);
                return;
            }
        }
        segs.push((s, tok));
    };
    let chars: Vec<char> = line.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if (cmt == '#' && c == '#')
            || (cmt == '/' && c == '/' && chars.get(i + 1) == Some(&'/'))
            || (cmt == '-' && c == '-' && chars.get(i + 1) == Some(&'-'))
        {
            push_seg(&mut segs, chars[i..].iter().collect(), SynTok::Comment);
            break;
        }
        if c == '\''
            && matches!(lang, "rust" | "rs")
            && chars
                .get(i + 1)
                .map(|n| n.is_ascii_alphabetic() || *n == '_')
                .unwrap_or(false)
            && chars.get(i + 2) != Some(&'\'')
            && !matches!(
                (chars.get(i + 1), chars.get(i + 2), chars.get(i + 3)),
                (Some('\\'), Some(_), Some('\''))
            )
        {
            let start = i;
            i += 1;
            while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            push_seg(&mut segs, chars[start..i].iter().collect(), SynTok::Keyword);
            continue;
        }
        if c == '"' || c == '\'' || c == '`' {
            let start = i;
            i += 1;
            while i < chars.len() {
                if chars[i] == '\\' && i + 1 < chars.len() {
                    i += 2;
                    continue;
                }
                if chars[i] == c {
                    i += 1;
                    break;
                }
                i += 1;
            }
            push_seg(&mut segs, chars[start..i].iter().collect(), SynTok::String);
            continue;
        }
        if c.is_ascii_digit() {
            let start = i;
            while i < chars.len()
                && (chars[i].is_ascii_hexdigit()
                    || chars[i] == '.'
                    || chars[i] == '_'
                    || chars[i] == 'x'
                    || chars[i] == 'X')
            {
                i += 1;
            }
            push_seg(&mut segs, chars[start..i].iter().collect(), SynTok::Number);
            continue;
        }
        if c.is_alphanumeric() || c == '_' {
            let start = i;
            while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            let word: String = chars[start..i].iter().collect();
            let tok = if kw.contains(&word.as_str()) {
                SynTok::Keyword
            } else if chars.get(i) == Some(&'(') {
                SynTok::Func
            } else {
                SynTok::Plain
            };
            push_seg(&mut segs, word, tok);
            continue;
        }
        push_seg(&mut segs, c.to_string(), SynTok::Plain);
        i += 1;
    }
    segs
}
