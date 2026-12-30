// Central chat view module root: header, transcript, minimap, composer, floating menus, and slash helpers.
pub(crate) mod composer;
pub(crate) mod header;
pub(crate) mod menus;
pub(crate) mod minimap;
pub(crate) mod transcript;

pub(crate) use minimap::*;

use crate::gui::theme::collapse_ws;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

pub(crate) const SLASH_COMMANDS: [(&str, &str); 15] = [
    (
        "/goal",
        "Run unbounded verified goal in isolated worktree (/goal <task> | resume | apply)",
    ),
    (
        "/passes",
        "Set background multi-pass mode (/passes single|auto|critique|parallel)",
    ),
    ("/refine", "Switch to Auto (static checks + second look)"),
    ("/verify", "Enable Auto with optional static check (/verify [cmd])"),
    ("/compact", "Summarize older turns (/compact [focus])"),
    ("/effort", "Set reasoning effort (/effort low|high|xhigh|default)"),
    ("/oracle", "Consult bigger read-only model (/oracle <question>)"),
    (
        "/oracle-plan",
        "Plan with Oracle, then execute locally (/oracle-plan <task>)",
    ),
    ("/branch", "Fork current thread into a new copy"),
    ("/stash", "Stash current draft or view stashed prompts"),
    ("/widget", "Build or edit a widget with the agent"),
    ("/checkpoint", "Save git snapshot (/checkpoint [label])"),
    ("/undo", "Restore latest checkpoint (with confirmation)"),
    ("/clear", "Open a fresh draft thread in this project"),
    ("/help", "Show available slash commands"),
];

#[allow(dead_code)]
pub(crate) fn lines_fingerprint(lines: &[String]) -> u64 {
    let mut h = DefaultHasher::new();
    lines.len().hash(&mut h);
    for l in lines {
        l.len().hash(&mut h);
        if let Some(prefix) = l.get(..l.floor_char_boundary(24)) {
            prefix.hash(&mut h);
        }
    }
    h.finish()
}

/// Returns the trailing `@prefix` token if the composer currently ends with one.
pub(crate) fn active_mention_prefix(input: &str) -> Option<&str> {
    let last_tok = input.split_whitespace().next_back()?;
    if input.ends_with(char::is_whitespace) {
        return None;
    }
    let rest = last_tok.strip_prefix('@')?;
    Some(rest)
}

/// Replace the trailing `@<prefix>` token with `@<path> `.
pub(crate) fn replace_mention_token(input: &str, rel_path: &str) -> String {
    if let Some(idx) = input.rfind('@') {
        format!("{}@{} ", &input[..idx], rel_path)
    } else {
        input.to_string()
    }
}

pub(crate) fn stable_thinking_tail(reasoning: &str, max_bytes: usize) -> &str {
    let trimmed = reasoning.trim();
    if trimmed.len() <= max_bytes {
        return trimmed;
    }
    let mut start = trimmed.len().saturating_sub(max_bytes);
    while start < trimmed.len() && !trimmed.is_char_boundary(start) {
        start += 1;
    }
    let slice = &trimmed[start..];
    if let Some(nl) = slice.find('\n') {
        let after = slice[nl + 1..].trim_start();
        if !after.is_empty() {
            return after;
        }
    }
    if let Some(ws) = slice.find(char::is_whitespace) {
        let after = slice[ws..].trim_start();
        if !after.is_empty() {
            return after;
        }
    }
    slice.trim_start()
}

pub(crate) fn latest_thinking_headline(reasoning: &str) -> String {
    let line = reasoning
        .lines()
        .rev()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("");
    let cleaned = line
        .trim_start_matches(|c: char| matches!(c, '#' | '-' | '*' | '>' | ' '))
        .replace("**", "")
        .replace('`', "");
    collapse_ws(&cleaned)
}
