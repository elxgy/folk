// Cached syntax tokenizer and GPUI StyledText code highlighting.
use crate::gui::theme::{SynTok, Theme};
use gpui::{HighlightStyle, StyledText};
use std::collections::HashMap;
use std::ops::Range;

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

pub(crate) fn styled_code_line(line: &str, lang: &str, t: Theme) -> StyledText {
    styled_segments(&hl_segments(line, lang), t)
}

pub(crate) fn styled_segments(segs: &[(String, SynTok)], t: Theme) -> StyledText {
    let mut text = String::new();
    let mut highlights: Vec<(Range<usize>, HighlightStyle)> = Vec::new();
    for (seg, tok) in segs {
        let start = text.len();
        text.push_str(seg);
        let end = text.len();
        if end > start && *tok != SynTok::Plain {
            highlights.push((
                start..end,
                HighlightStyle {
                    color: Some(tok.color(t)),
                    ..Default::default()
                },
            ));
        }
    }
    if text.is_empty() {
        return StyledText::new(" ");
    }
    StyledText::new(text).with_highlights(highlights)
}

pub(crate) fn styled_code_block(body: &str, lang: &str, t: Theme) -> StyledText {
    let mut text = String::new();
    let mut highlights: Vec<(Range<usize>, HighlightStyle)> = Vec::new();
    for (li, line) in body.lines().enumerate() {
        if li > 0 {
            text.push('\n');
        }
        for (seg, tok) in hl_segments(line, lang) {
            let start = text.len();
            text.push_str(&seg);
            let end = text.len();
            if end > start && tok != SynTok::Plain {
                highlights.push((
                    start..end,
                    HighlightStyle {
                        color: Some(tok.color(t)),
                        ..Default::default()
                    },
                ));
            }
        }
    }
    if text.is_empty() {
        return StyledText::new(" ");
    }
    StyledText::new(text).with_highlights(highlights)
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
