//! Smart semantic context pruning, archive-backed retrievability, and
//! wire-accurate token breakdowns shared by the agent loop and right sidebar.
use crate::agent::budget::{estimate_str_tokens, estimate_wire_message_tokens, MsgRoleKind};
use crate::agent::chat::WireLayout;
use crate::json::{self, Value};
use std::collections::HashMap;
use std::fs;
use std::path::Path;

const PRUNE_MIN_CHARS: usize = 1500;
const MANUAL_PRUNE_MIN_CHARS: usize = 400;
const PRUNE_MAX_SUMMARY_CHARS: usize = 1200;
pub(super) const PRUNED_PREFIX: &str = "[Pruned earlier tool output]";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PruneLevel {
    /// 60–75% pressure: deduplicate repeated file reads, drop superseded
    /// terminal output, reduce verbose passing test/build logs; preserve
    /// recent edits and unresolved errors.
    Soft,
    /// 75–85% pressure (and manual sidebar "Prune"): everything in `Soft`,
    /// plus compact historical web search/fetch results, subagent verbose diffs,
    /// and bulky older tool outputs while keeping conclusions, refs & errors.
    Aggressive,
    /// >90% / HTTP 400 overflow recovery: tighten recency guard to 1 turn and
    /// lower thresholds to reclaim maximum room before compacting.
    Emergency,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PruneReport {
    pub pruned_count: usize,
    pub saved_tokens: usize,
    pub saved_chars: usize,
    pub archived_count: usize,
    pub repeated_reads: usize,
    pub superseded_terminal: usize,
    pub reduced_test_logs: usize,
}

impl PruneReport {
    pub fn summary_line(&self) -> String {
        if self.pruned_count == 0 {
            return String::new();
        }
        let mut parts: Vec<String> = Vec::new();
        if self.repeated_reads > 0 {
            parts.push(format!(
                "{} duplicate read{}",
                self.repeated_reads,
                if self.repeated_reads == 1 { "" } else { "s" }
            ));
        }
        if self.superseded_terminal > 0 {
            parts.push(format!("{} superseded", self.superseded_terminal));
        }
        if self.reduced_test_logs > 0 {
            parts.push(format!(
                "{} test log{}",
                self.reduced_test_logs,
                if self.reduced_test_logs == 1 { "" } else { "s" }
            ));
        }
        let detail = if parts.is_empty() {
            String::new()
        } else {
            format!(" ({})", parts.join(", "))
        };
        format!(
            "pruned {} tool output{}{detail} (~{} tok saved)",
            self.pruned_count,
            if self.pruned_count == 1 { "" } else { "s" },
            self.saved_tokens
        )
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ContextBreakdown {
    pub system_tokens: usize,
    pub chat_tokens: usize,
    pub tool_tokens: usize,
    pub reasoning_tokens: usize,
    pub prunable_count: usize,
    pub prunable_tokens: usize,
}

impl ContextBreakdown {
    pub fn total(self) -> usize {
        self.system_tokens
            .saturating_add(self.chat_tokens)
            .saturating_add(self.tool_tokens)
            .saturating_add(self.reasoning_tokens)
    }

    /// Scale `(system, chat, tool, reasoning)` proportionally to match an
    /// authoritative token total (e.g. server `prompt_tokens`). Sum is exact.
    pub fn scaled_to_4(self, total: usize) -> (usize, usize, usize, usize) {
        let est = self.total();
        if total == 0 {
            return (0, 0, 0, 0);
        }
        if est == 0 {
            return (0, total, 0, 0);
        }
        let sys = ((self.system_tokens as u128 * total as u128) / est as u128) as usize;
        let tools = ((self.tool_tokens as u128 * total as u128) / est as u128) as usize;
        let reasoning = ((self.reasoning_tokens as u128 * total as u128) / est as u128) as usize;
        let chat = total.saturating_sub(sys.saturating_add(tools).saturating_add(reasoning));
        (sys, chat, tools, reasoning)
    }

    /// Scale `(system, chat + reasoning, tools)` proportionally to match an
    /// authoritative token total.
    pub fn scaled_to(self, total: usize) -> (usize, usize, usize) {
        let (sys, chat, tools, reasoning) = self.scaled_to_4(total);
        (sys, chat.saturating_add(reasoning), tools)
    }

    /// Scale reclaimable tool tokens proportionally to `total`, never exceeding
    /// the scaled tool-output share.
    pub fn scaled_reclaimable(self, total: usize) -> usize {
        if total == 0 || self.prunable_tokens == 0 {
            return 0;
        }
        let est = self.total();
        if est == 0 {
            return 0;
        }
        let (_, _, tools_scaled, _) = self.scaled_to_4(total);
        let scaled = ((self.prunable_tokens as u128 * total as u128) / est as u128) as usize;
        scaled.min(tools_scaled)
    }
}

/// Partition transcript messages into system prompt, conversation, tool
/// outputs, and reasoning (plus smart-prunable count and reclaimable tokens).
pub fn context_breakdown(messages: &[Value]) -> ContextBreakdown {
    let all_visible = WireLayout {
        reasoning_cutoff: 0,
        image_keep_from: 0,
    };
    breakdown_with_layout(messages, 0, all_visible)
}

/// Partition wire-equivalent transcript messages (prior-turn reasoning stripped,
/// old images evicted, tool schema overhead folded into `system_tokens`) so that
/// `bd.total() == estimate_wire_tokens(messages, tool_schema_tokens)`.
pub fn wire_context_breakdown(messages: &[Value], tool_schema_tokens: usize) -> ContextBreakdown {
    if messages.is_empty() {
        return ContextBreakdown::default();
    }
    let layout = WireLayout::for_messages(messages);
    breakdown_with_layout(messages, tool_schema_tokens, layout)
}

pub(crate) fn breakdown_with_layout(
    messages: &[Value],
    tool_schema_tokens: usize,
    layout: WireLayout,
) -> ContextBreakdown {
    if messages.is_empty() {
        return ContextBreakdown::default();
    }
    let mut bd = ContextBreakdown {
        system_tokens: tool_schema_tokens,
        ..ContextBreakdown::default()
    };
    for (i, m) in messages.iter().enumerate() {
        let est = estimate_wire_message_tokens(i, m, layout);
        match est.role_kind {
            Some(MsgRoleKind::System) => {
                bd.system_tokens = bd.system_tokens.saturating_add(est.body_tokens);
            }
            Some(MsgRoleKind::Tool) => {
                bd.tool_tokens = bd.tool_tokens.saturating_add(est.body_tokens);
            }
            _ => {
                bd.chat_tokens = bd.chat_tokens.saturating_add(est.body_tokens);
            }
        }
        bd.reasoning_tokens = bd.reasoning_tokens.saturating_add(est.reasoning_tokens);
    }
    let (prunable_count, prunable_tokens) = estimate_reclaimable(messages, PruneLevel::Aggressive);
    let (prunable_count, prunable_tokens) = if prunable_count > 0 {
        (prunable_count, prunable_tokens)
    } else if conversation_ended_with_final_reply(messages) {
        estimate_reclaimable(messages, PruneLevel::Emergency)
    } else {
        (0, 0)
    };
    bd.prunable_count = prunable_count;
    bd.prunable_tokens = prunable_tokens;
    bd
}

fn conversation_ended_with_final_reply(messages: &[Value]) -> bool {
    let Some(last) = messages.last() else {
        return false;
    };
    if last.get_str("role") != Some("assistant") {
        return false;
    }
    let has_calls = last
        .get("tool_calls")
        .and_then(Value::as_arr)
        .map(|a| !a.is_empty())
        .unwrap_or(false);
    !has_calls
}

fn extract_spill_hint(content: &str, session_dir: Option<&Path>) -> Option<String> {
    for needle in [
        "saved output expired (removed by retention): ",
        "saved output expired: ",
        "expired (removed by retention): ",
    ] {
        if let Some(idx) = content.find(needle) {
            if needle == "expired (removed by retention): "
                && !content[..idx].contains("full extracted content")
            {
                continue;
            }
            let rest = &content[idx + needle.len()..];
            let end = rest.find([']', ')', '\n']).unwrap_or(rest.len());
            let path = rest[..end].trim();
            if !path.is_empty() {
                return Some(format!(
                    "(saved output expired (removed by retention): {path})"
                ));
            }
        }
    }
    for needle in ["full output saved to ", "saved to "] {
        if let Some(idx) = content.find(needle) {
            if needle == "saved to " && !content[..idx].contains("full extracted content") {
                continue;
            }
            let rest = &content[idx + needle.len()..];
            let end = rest.find([']', ')', '\n']).unwrap_or(rest.len());
            let path = rest[..end].trim();
            if !path.is_empty() {
                if let Some(sd) = session_dir {
                    if crate::agent::transcript::is_expired_session_output(path, sd) {
                        return Some(format!(
                            "(saved output expired (removed by retention): {path})"
                        ));
                    }
                }
                return Some(format!("(full output saved to {path})"));
            }
        }
    }
    None
}

fn strip_harness_trailer(content: &str) -> &str {
    match content.rfind("\n[harness: ") {
        Some(idx) => &content[..idx],
        None => content,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum ReadTarget {
    File(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum TerminalFamily {
    GitStatus(String),
    GitDiff(String),
    DirList(String),
    BuildTest(String),
    ExactCmd(String),
}

#[derive(Clone, Debug)]
enum ToolKind {
    Bash {
        cmd: String,
        read_target: Option<ReadTarget>,
        family: TerminalFamily,
    },
    EditFile {
        path: String,
    },
    RepoMap {
        key: String,
    },
    WebSearch {
        query: String,
    },
    WebFetch {
        target: String,
    },
    Delegate {
        label: String,
    },
    Other,
}

#[derive(Clone, Debug)]
struct ToolCallMeta {
    kind: ToolKind,
}

fn parse_bash_classification(raw_cmd: &str) -> (Option<ReadTarget>, TerminalFamily) {
    let cmd = raw_cmd.trim();
    let norm = cmd.split_whitespace().collect::<Vec<_>>().join(" ");
    let low = norm.to_ascii_lowercase();

    // Never treat commands with redirections or chained mutators as pure file reads.
    let has_shell_ops = cmd.contains('>')
        || cmd.contains("&&")
        || cmd.contains("||")
        || cmd.contains(';')
        || cmd.contains('\n');

    let tokens: Vec<&str> = norm.split_whitespace().collect();
    let head = tokens.first().copied().unwrap_or("");

    let mut read_target = None;
    if !has_shell_ops && !cmd.contains('|') {
        match head {
            "cat" | "nl" | "head" | "tail" | "bat" => {
                // Find the file path argument (skip flags like -n 50, -ba, --number).
                let mut i = 1usize;
                let mut paths = Vec::new();
                while i < tokens.len() {
                    let t = tokens[i];
                    if matches!(t, "-n" | "-c" | "--lines" | "--bytes") {
                        i += 2;
                        continue;
                    }
                    if t.starts_with('-') {
                        i += 1;
                        continue;
                    }
                    paths.push(t.trim_matches(['"', '\'']));
                    i += 1;
                }
                if paths.len() == 1 && !paths[0].is_empty() {
                    // Treat a read as superseded only when the complete command
                    // is repeated. Different head/tail limits or numbered output
                    // can expose different evidence from the same file.
                    read_target = Some(ReadTarget::File(norm.clone()));
                }
            }
            "sed" => {
                // `sed -n '1,120p' path` (must not be -i in-place edit).
                let is_inplace = tokens
                    .iter()
                    .skip(1)
                    .any(|t| *t == "-i" || t.starts_with("-i") || *t == "--in-place");
                if !is_inplace
                    && tokens.len() >= 3
                    && tokens
                        .last()
                        .is_some_and(|last| {
                            !last.starts_with('-') && !last.contains('\'') && !last.contains('"')
                        })
                {
                    // Keep the sed expression and flags in the identity so
                    // disjoint slices of one file remain independently useful.
                    read_target = Some(ReadTarget::File(norm.clone()));
                }
            }
            _ => {}
        }
    }

    let family = if head == "git" && !has_shell_ops && !cmd.contains('|') {
        let mut gi = 1usize;
        while gi < tokens.len() && tokens[gi].starts_with('-') {
            if matches!(tokens[gi], "-C" | "-c") {
                gi += 2;
            } else {
                gi += 1;
            }
        }
        match tokens.get(gi).copied() {
            Some("status") => TerminalFamily::GitStatus(norm),
            Some("diff") => TerminalFamily::GitDiff(norm),
            _ => TerminalFamily::ExactCmd(norm),
        }
    } else if matches!(head, "ls" | "tree" | "find") && !has_shell_ops && !cmd.contains('|') {
        TerminalFamily::DirList(norm)
    } else if let Some(bt) = detect_build_test_family(&low, &tokens) {
        // A successful check only resolves a prior failure when its full
        // invocation matches. `cargo test -p parser` says nothing about `gui`.
        TerminalFamily::BuildTest(format!("{bt}|{norm}"))
    } else {
        TerminalFamily::ExactCmd(norm)
    };

    (read_target, family)
}

fn detect_build_test_family(low: &str, tokens: &[&str]) -> Option<String> {
    // Handle `cd ... && cargo test ...` or `RUSTFLAGS=... cargo check ...`
    for seg in low.split("&&") {
        let seg_toks: Vec<&str> = seg
            .split_whitespace()
            .skip_while(|t| t.contains('=') && !t.starts_with('-'))
            .collect();
        let Some(&head) = seg_toks.first() else {
            continue;
        };
        let sub = seg_toks.get(1).copied().unwrap_or("");
        match head {
            "cargo" if matches!(sub, "test" | "check" | "clippy" | "build" | "nextest") => {
                return Some(format!("cargo-{sub}"));
            }
            "pytest" => return Some("pytest".into()),
            "python" | "python3" | "uv"
                if seg_toks.iter().any(|t| *t == "pytest" || *t == "unittest") =>
            {
                return Some("pytest".into());
            }
            "npm" | "pnpm" | "yarn" | "bun"
                if matches!(sub, "test" | "build" | "lint" | "typecheck" | "run") =>
            {
                let key = if sub == "run" {
                    seg_toks.get(2).copied().unwrap_or("run")
                } else {
                    sub
                };
                if matches!(key, "test" | "build" | "lint" | "typecheck" | "check") {
                    return Some(format!("js-{key}"));
                }
            }
            "vitest" | "jest" => return Some("js-test".into()),
            "go" if matches!(sub, "test" | "build" | "vet") => {
                return Some(format!("go-{sub}"));
            }
            "tsc" | "eslint" | "ruff" | "mypy" | "flake8" => {
                return Some(head.into());
            }
            "make" | "just" if tokens.len() <= 6 => {
                return Some(format!("{head}-{sub}"));
            }
            _ => {}
        }
    }
    None
}

fn collect_tool_call_metas(messages: &[Value]) -> HashMap<String, ToolCallMeta> {
    let mut map = HashMap::new();
    for m in messages {
        if m.get_str("role") != Some("assistant") {
            continue;
        }
        let Some(calls) = m.get("tool_calls").and_then(Value::as_arr) else {
            continue;
        };
        for c in calls {
            let Some(cid) = c.get_str("id").map(str::trim).filter(|s| !s.is_empty()) else {
                continue;
            };
            let func = c.get("function");
            let name = func.and_then(|f| f.get_str("name")).unwrap_or("");
            let args_raw = func.and_then(|f| f.get_str("arguments")).unwrap_or("");
            let parsed = json::parse(args_raw).ok();
            let kind = match name {
                "bash" => {
                    let cmd = parsed
                        .as_ref()
                        .and_then(|v| v.get_str("command"))
                        .unwrap_or("")
                        .to_string();
                    let (read_target, family) = parse_bash_classification(&cmd);
                    ToolKind::Bash {
                        cmd,
                        read_target,
                        family,
                    }
                }
                "edit_file" => ToolKind::EditFile {
                    path: parsed
                        .as_ref()
                        .and_then(|v| v.get_str("path"))
                        .unwrap_or("")
                        .trim()
                        .to_string(),
                },
                "repo_map" => {
                    let mode = parsed
                        .as_ref()
                        .and_then(|v| v.get_str("mode"))
                        .unwrap_or("map")
                        .trim();
                    let p = parsed
                        .as_ref()
                        .and_then(|v| v.get_str("path"))
                        .unwrap_or("")
                        .trim();
                    let q = parsed
                        .as_ref()
                        .and_then(|v| v.get_str("query"))
                        .unwrap_or("")
                        .trim();
                    let start = parsed
                        .as_ref()
                        .and_then(|v| v.get_num("start_line"))
                        .map(|n| n as usize)
                        .unwrap_or(0);
                    let max_l = parsed
                        .as_ref()
                        .and_then(|v| v.get_num("max_lines"))
                        .map(|n| n as usize)
                        .unwrap_or(0);
                    let cursor = parsed
                        .as_ref()
                        .and_then(|v| v.get_str("cursor"))
                        .unwrap_or("")
                        .trim();
                    let max_f = parsed
                        .as_ref()
                        .and_then(|v| v.get_num("max_files"))
                        .map(|n| n as usize)
                        .unwrap_or(0);
                    ToolKind::RepoMap {
                        key: format!("{mode}|{p}|{q}|{start}|{max_l}|{cursor}|{max_f}"),
                    }
                }
                "web_search" => ToolKind::WebSearch {
                    query: parsed
                        .as_ref()
                        .and_then(|v| v.get_str("query"))
                        .unwrap_or("")
                        .trim()
                        .to_string(),
                },
                "web_fetch" => {
                    let target = parsed
                        .as_ref()
                        .and_then(|v| v.get_str("url"))
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string)
                        .or_else(|| {
                            parsed
                                .as_ref()
                                .and_then(|v| v.get("urls"))
                                .and_then(Value::as_arr)
                                .map(|a| {
                                    a.iter()
                                        .filter_map(Value::as_str)
                                        .collect::<Vec<_>>()
                                        .join(", ")
                                })
                        })
                        .unwrap_or_default();
                    ToolKind::WebFetch { target }
                }
                "delegate" => {
                    let label = parsed
                        .as_ref()
                        .and_then(|v| v.get("tasks"))
                        .and_then(Value::as_arr)
                        .map(|arr| {
                            arr.iter()
                                .map(|x| x.get_str("role").unwrap_or("worker"))
                                .collect::<Vec<_>>()
                                .join(", ")
                        })
                        .or_else(|| {
                            parsed
                                .as_ref()
                                .and_then(|v| v.get_str("role"))
                                .map(str::to_string)
                        })
                        .unwrap_or_else(|| "subagent".into());
                    ToolKind::Delegate { label }
                }
                _ => ToolKind::Other,
            };
            map.insert(cid.to_string(), ToolCallMeta { kind });
        }
    }
    map
}

fn output_is_error(body: &str) -> bool {
    let trimmed = body.trim_start();
    if let Some(rest) = trimmed.strip_prefix("exit code:") {
        let code = rest.lines().next().unwrap_or("").trim();
        return code != "0";
    }
    if trimmed.starts_with("error:")
        || trimmed.starts_with("[timed out")
        || trimmed.starts_with("[stopped by user]")
    {
        return true;
    }
    trimmed.contains("\nerror[E")
        || trimmed.starts_with("error[E")
        || trimmed.contains("test result: FAILED")
        || trimmed.contains("panicked at ")
        || trimmed.contains("Traceback (most recent call last):")
}

fn output_exit_label(body: &str) -> String {
    let trimmed = body.trim_start();
    if let Some(rest) = trimmed.strip_prefix("exit code:") {
        let code = rest.lines().next().unwrap_or("?").trim();
        return format!("exit {code}");
    }
    if trimmed.starts_with("[timed out") {
        return "timed out".into();
    }
    if output_is_error(body) {
        "error".into()
    } else {
        "ok".into()
    }
}

fn compute_recency_cutoff(
    messages: &[Value],
    keep_recent_turns: usize,
    include_prior_user_turns: bool,
) -> usize {
    let mut base = if keep_recent_turns == 0 {
        messages.len()
    } else {
        let mut seen_turns = 0usize;
        let mut found = 0usize;
        for (idx, m) in messages.iter().enumerate().rev() {
            let role = m.get_str("role").unwrap_or("");
            let is_tool_turn = role == "assistant"
                && m.get("tool_calls")
                    .and_then(|c| c.as_arr())
                    .map(|a| !a.is_empty())
                    .unwrap_or(false);
            if is_tool_turn || role == "user" {
                seen_turns += 1;
                if seen_turns >= keep_recent_turns {
                    found = idx;
                    break;
                }
            }
        }
        found
    };
    if include_prior_user_turns {
        // Any tool output strictly before the latest real user message belongs to
        // an earlier completed user turn and is eligible for aggressive pruning.
        if let Some(last_user) = messages.iter().rposition(|m| {
            m.get_str("role") == Some("user")
                && !crate::agent::attachments::content_text_only(m).starts_with("<context_summary>")
        }) {
            base = base.max(last_user);
        }
    }
    base
}

fn short_cmd(s: &str, max_chars: usize) -> String {
    let flat = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= max_chars {
        flat
    } else {
        let kept: String = flat.chars().take(max_chars).collect();
        format!("{kept}…")
    }
}

fn summarize_passing_test_log(cmd: &str, body: &str) -> String {
    let mut kept_lines: Vec<&str> = Vec::new();
    for line in body.lines() {
        let t = line.trim();
        if t.is_empty() {
            continue;
        }
        let low = t.to_ascii_lowercase();
        let is_summary = t.starts_with("exit code:")
            || low.starts_with("test result:")
            || low.starts_with("finished ")
            || low.starts_with("running ")
            || low.starts_with("ran ")
            || low.starts_with("tests:")
            || low.starts_with("test suites:")
            || low.starts_with("pass ")
            || low.starts_with("ok\t")
            || low.starts_with("warning:")
            || (low.contains(" passed")
                && (low.contains("0 failed")
                    || low.contains(" in ")
                    || low.contains("failed")
                    || low.contains("skipped")));
        if is_summary && !kept_lines.contains(&t) {
            kept_lines.push(t);
            if kept_lines.len() >= 10 {
                break;
            }
        }
    }
    if kept_lines.is_empty() {
        // Fallback: keep first 2 and last 4 non-empty lines.
        let non_empty: Vec<&str> = body
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect();
        for l in non_empty.iter().take(2) {
            kept_lines.push(l);
        }
        let tail_start = non_empty.len().saturating_sub(4).max(2);
        for l in &non_empty[tail_start..] {
            kept_lines.push(l);
        }
    }
    let mut joined = kept_lines.join("\n");
    if joined.chars().count() > 700 {
        joined = joined.chars().take(700).collect::<String>() + "…";
    }
    format!(
        "{PRUNED_PREFIX}\nPassed `{}` — results:\n{joined}",
        short_cmd(cmd, 80)
    )
}

fn summarize_web_search(query: &str, body: &str) -> String {
    let mut lines_out: Vec<String> = Vec::new();
    let mut budget = 950usize;
    for line in body.lines() {
        let t = line.trim();
        if t.is_empty() {
            continue;
        }
        let keep = t.contains("http://")
            || t.contains("https://")
            || t.starts_with('#')
            || t.chars()
                .next()
                .map(|c| c.is_ascii_digit())
                .unwrap_or(false)
            || t.starts_with("- ")
            || t.starts_with("URL:");
        if keep {
            let clipped = short_cmd(t, 160);
            let len = clipped.chars().count() + 1;
            if len > budget {
                break;
            }
            budget -= len;
            lines_out.push(clipped);
            if lines_out.len() >= 14 {
                break;
            }
        }
    }
    if lines_out.is_empty() {
        let head: String = body.chars().take(400).collect();
        format!(
            "{PRUNED_PREFIX}\nWeb search `{}`:\n{head}",
            short_cmd(query, 70)
        )
    } else {
        format!(
            "{PRUNED_PREFIX}\nWeb search `{}` — findings & refs:\n{}",
            short_cmd(query, 70),
            lines_out.join("\n")
        )
    }
}

fn summarize_web_fetch(target: &str, body: &str) -> String {
    let mut headings: Vec<String> = Vec::new();
    let mut intro: Vec<String> = Vec::new();
    for line in body.lines() {
        let t = line.trim();
        if t.is_empty() {
            continue;
        }
        if t.starts_with('#') && headings.len() < 10 {
            headings.push(short_cmd(t, 100));
        } else if intro.len() < 4 {
            intro.push(short_cmd(t, 140));
        }
    }
    let mut out = format!("{PRUNED_PREFIX}\nWeb fetch `{}`", short_cmd(target, 90));
    if !intro.is_empty() {
        out.push_str(":\n");
        out.push_str(&intro.join("\n"));
    }
    if !headings.is_empty() {
        out.push_str("\nSections: ");
        out.push_str(&headings.join(" · "));
    }
    out
}

fn summarize_delegate(label: &str, body: &str) -> String {
    let mut kept: Vec<String> = Vec::new();
    let mut in_diff = false;
    let mut budget = 1100usize;
    for line in body.lines() {
        let t = line.trim();
        if t.starts_with("=== [") && t.ends_with("===") {
            in_diff = false;
            kept.push(t.to_string());
            continue;
        }
        if t.starts_with("[worktree kept:") {
            in_diff = false;
            kept.push(t.to_string());
            continue;
        }
        if t == "diff:" || t.starts_with("diff --git ") {
            in_diff = true;
            kept.push("[worktree diff omitted; see worktree or archived output]".to_string());
            continue;
        }
        if in_diff {
            continue;
        }
        if t.is_empty() {
            continue;
        }
        let clipped = short_cmd(t, 180);
        let len = clipped.chars().count() + 1;
        if len > budget {
            break;
        }
        budget -= len;
        kept.push(clipped);
    }
    format!(
        "{PRUNED_PREFIX}\nCompleted subagent ({}) — conclusions & artifacts:\n{}",
        short_cmd(label, 60),
        kept.join("\n")
    )
}

fn summarize_edit_diff(path: &str, body: &str) -> String {
    let mut lines: Vec<&str> = Vec::new();
    for line in body.lines() {
        if line.starts_with("---")
            || line.starts_with("+++")
            || line.starts_with("@@")
            || lines.len() < 4
        {
            lines.push(line);
            if lines.len() >= 14 {
                break;
            }
        }
    }
    format!(
        "{PRUNED_PREFIX}\nEdited `{}` ({} lines in diff):\n{}",
        short_cmd(path, 80),
        body.lines().count(),
        lines.join("\n")
    )
}

fn summarize_unresolved_error(body: &str, max_chars: usize) -> String {
    let mut err_lines: Vec<String> = Vec::new();
    let mut used = 0usize;
    let first_detail = body
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty() && !line.starts_with("exit code:"));
    if let Some(line) = first_detail {
        let clipped = short_cmd(line, 180);
        used = clipped.chars().count() + 1;
        err_lines.push(clipped);
    }
    for line in body.lines() {
        let t = line.trim();
        if t.is_empty() || first_detail == Some(t) {
            continue;
        }
        let low = t.to_ascii_lowercase();
        let high_signal = t.starts_with("exit code:")
            || low.contains("error")
            || low.contains("failed")
            || low.contains("panic")
            || low.contains("exception")
            || low.contains("traceback")
            || t.starts_with("-->")
            || t.starts_with("at ");
        if high_signal {
            let clipped = short_cmd(t, 180);
            let len = clipped.chars().count() + 1;
            if used + len > max_chars {
                break;
            }
            used += len;
            err_lines.push(clipped);
        }
    }
    if err_lines.is_empty() {
        let tail: String = body
            .chars()
            .rev()
            .take(max_chars)
            .collect::<String>()
            .chars()
            .rev()
            .collect();
        format!("{PRUNED_PREFIX}\nUnresolved error (excerpt):\n{tail}")
    } else {
        format!(
            "{PRUNED_PREFIX}\nUnresolved error (key diagnostics preserved):\n{}",
            err_lines.join("\n")
        )
    }
}

fn summarize_generic_bulky(body: &str, head_chars: usize, tail_chars: usize) -> String {
    let total_chars = body.chars().count();
    let head: String = body.chars().take(head_chars).collect();
    let tail: String = body
        .chars()
        .rev()
        .take(tail_chars)
        .collect::<String>()
        .chars()
        .rev()
        .collect();
    let omitted = total_chars.saturating_sub(head_chars + tail_chars);
    format!("{PRUNED_PREFIX}\n{head}\n... [auto-pruned {omitted} chars] ...\n{tail}")
}

fn archive_full_output(
    session_dir: &Path,
    idx: usize,
    call_id: Option<&str>,
    orig: &str,
) -> Option<String> {
    let outputs_dir = session_dir.join("outputs");
    fs::create_dir_all(&outputs_dir).ok()?;
    let safe_id: String = call_id
        .unwrap_or("")
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
        .take(40)
        .collect();
    let revision = crate::agent::transcript::fnv1a64(orig.as_bytes());
    let preferred = outputs_dir.join(format!("pruned_{safe_id}_{idx}_{revision:016x}.txt"));
    let path = crate::agent::bash::reserve_spill_path(&preferred)?;
    match fs::OpenOptions::new().write(true).truncate(true).open(&path) {
        Ok(mut file) => {
            use std::io::Write;
            if file
                .write_all(orig.as_bytes())
                .and_then(|_| file.sync_data())
                .is_err()
            {
                let _ = fs::remove_file(&path);
                return None;
            }
        }
        Err(_) => {
            let _ = fs::remove_file(&path);
            return None;
        }
    }
    crate::agent::transcript::prune_output_files_keeping(
        &outputs_dir,
        crate::agent::transcript::MAX_OUTPUT_ARCHIVES,
        crate::agent::transcript::MAX_OUTPUT_ARCHIVE_BYTES,
        Some(&path),
    );
    Some(format!("(full output saved to {})", path.display()))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PruneCategory {
    RepeatedRead,
    SupersededTerminal,
    PassingTestLog,
    WebOrSubagent,
    GenericBulky,
}

struct PlannedPrune {
    idx: usize,
    replacement: String,
    category: PruneCategory,
    orig_chars: usize,
    saved_tokens: usize,
    needs_archive: bool,
    call_id: Option<String>,
}

/// Plan deterministic, semantic pruning actions without mutating `messages`.
fn plan_smart_prunes(messages: &[Value], level: PruneLevel) -> Vec<PlannedPrune> {
    let metas = collect_tool_call_metas(messages);

    let (keep_recent_turns, include_prior_user_turns) = match level {
        PruneLevel::Soft => (4, false),
        PruneLevel::Aggressive => (2, true),
        PruneLevel::Emergency => (1, true),
    };
    let mut cutoff = compute_recency_cutoff(messages, keep_recent_turns, include_prior_user_turns);
    if matches!(level, PruneLevel::Emergency) && conversation_ended_with_final_reply(messages) {
        // After a final answer is already written, all preceding tool outputs are eligible.
        cutoff = cutoff.max(messages.len().saturating_sub(1));
    }

    // Precompute latest index of every ReadTarget, TerminalFamily, passing BuildTest, and EditFile.
    let mut latest_read: HashMap<String, usize> = HashMap::new();
    let mut latest_family: HashMap<String, usize> = HashMap::new();
    let mut latest_passing_build: HashMap<String, usize> = HashMap::new();
    let mut edit_indices: Vec<usize> = Vec::new();

    for (i, m) in messages.iter().enumerate() {
        if m.get_str("role") != Some("tool") {
            continue;
        }
        let body = strip_harness_trailer(m.get_str("content").unwrap_or(""));
        let is_err = output_is_error(body);
        let Some(cid) = m.get_str("tool_call_id").map(str::trim) else {
            continue;
        };
        let Some(meta) = metas.get(cid) else {
            continue;
        };
        match &meta.kind {
            ToolKind::Bash {
                read_target,
                family,
                ..
            } => {
                if let Some(rt) = read_target {
                    if !is_err {
                        let ReadTarget::File(p) = rt;
                        latest_read.insert(format!("f:{p}"), i);
                    }
                }
                if !is_err {
                    let fkey = family_key(family);
                    latest_family.insert(fkey, i);
                    if let TerminalFamily::BuildTest(bt) = family {
                        latest_passing_build.insert(bt.clone(), i);
                    }
                }
            }
            ToolKind::RepoMap { key } => {
                if !is_err {
                    latest_read.insert(format!("r:{key}"), i);
                }
            }
            ToolKind::EditFile { .. } => {
                edit_indices.push(i);
            }
            _ => {}
        }
    }

    let protected_edit_from = if edit_indices.len() > 6 {
        edit_indices[edit_indices.len() - 6]
    } else {
        0
    };

    let mut planned = Vec::new();
    for (idx, m) in messages.iter().enumerate() {
        if m.get_str("role") != Some("tool") {
            continue;
        }
        let orig_raw = m.get_str("content").unwrap_or("");
        if orig_raw.starts_with(PRUNED_PREFIX) {
            continue;
        }
        let body = strip_harness_trailer(orig_raw);
        let orig_chars = orig_raw.chars().count();
        let orig_tokens = estimate_str_tokens(orig_raw);
        let is_err = output_is_error(body);
        let call_id = m
            .get_str("tool_call_id")
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let meta = call_id.as_deref().and_then(|cid| metas.get(cid));
        let spill_hint = extract_spill_hint(orig_raw, None);
        let is_older = idx < cutoff;

        let decision: Option<(String, PruneCategory)> = match meta.map(|x| &x.kind) {
            Some(ToolKind::Bash {
                cmd,
                read_target,
                family,
            }) => {
                // 1. Repeated file read (superseded by a strictly newer successful read).
                let is_dup_read = read_target.as_ref().is_some_and(|rt| {
                    let ReadTarget::File(p) = rt;
                    latest_read
                        .get(&format!("f:{p}"))
                        .is_some_and(|&latest| latest > idx)
                });
                if is_dup_read && orig_chars >= 400 {
                    let ReadTarget::File(target) = read_target.as_ref().unwrap();
                    Some((
                        format!(
                            "{PRUNED_PREFIX}\nSuperseded by a later read of `{target}` ({} lines, {orig_chars} chars).",
                            body.lines().count()
                        ),
                        PruneCategory::RepeatedRead,
                    ))
                } else {
                    // 2. Check resolved vs unresolved error.
                    let resolved_by_later_pass = match family {
                        TerminalFamily::BuildTest(bt) => latest_passing_build
                            .get(bt)
                            .is_some_and(|&latest| latest > idx),
                        _ => latest_family
                            .get(&family_key(family))
                            .is_some_and(|&latest| latest > idx),
                    };
                    let superseded_by_newer = latest_family
                        .get(&family_key(family))
                        .is_some_and(|&latest| latest > idx);

                    if is_err && !resolved_by_later_pass {
                        // Unresolved error: PRESERVE in Soft; keep diagnostics only if huge in Aggressive/Emergency.
                        match level {
                            PruneLevel::Soft => None,
                            PruneLevel::Aggressive if is_older && orig_chars >= 3_500 => Some((
                                summarize_unresolved_error(body, 1_600),
                                PruneCategory::GenericBulky,
                            )),
                            PruneLevel::Emergency if is_older && orig_chars >= 1_800 => Some((
                                summarize_unresolved_error(body, 1_000),
                                PruneCategory::GenericBulky,
                            )),
                            _ => None,
                        }
                    } else if is_older
                        && (resolved_by_later_pass || superseded_by_newer)
                        && orig_chars >= 450
                    {
                        // 3. Superseded terminal output (or resolved earlier check failure).
                        Some((
                            format!(
                                "{PRUNED_PREFIX}\nSuperseded `{}` ({}; newer run exists later in transcript).",
                                short_cmd(cmd, 80),
                                output_exit_label(body)
                            ),
                            PruneCategory::SupersededTerminal,
                        ))
                    } else if is_older
                        && !is_err
                        && matches!(family, TerminalFamily::BuildTest(_))
                        && orig_chars
                            >= match level {
                                PruneLevel::Soft => 800,
                                PruneLevel::Aggressive | PruneLevel::Emergency => 500,
                            }
                    {
                        // 4. Successful test/build logs -> reduce to results.
                        Some((
                            summarize_passing_test_log(cmd, body),
                            PruneCategory::PassingTestLog,
                        ))
                    } else if is_older {
                        // 5. Generic bulky bash output. Keep the latest read of a file intact
                        //    in Soft and Aggressive passes (only trimming truly huge reads).
                        let is_latest_file_read = read_target.as_ref().is_some_and(|rt| {
                            let ReadTarget::File(p) = rt;
                            latest_read.get(&format!("f:{p}")) == Some(&idx)
                        });
                        let (min_c, head_c, tail_c) = if is_latest_file_read {
                            match level {
                                PruneLevel::Soft => (usize::MAX, 320, 240),
                                PruneLevel::Aggressive => (6_000, 480, 320),
                                PruneLevel::Emergency => (1_500, 240, 200),
                            }
                        } else {
                            match level {
                                PruneLevel::Soft => (4_000, 320, 240),
                                PruneLevel::Aggressive => (1_200, 320, 240),
                                PruneLevel::Emergency => (600, 200, 180),
                            }
                        };
                        if orig_chars >= min_c {
                            Some((
                                summarize_generic_bulky(body, head_c, tail_c),
                                PruneCategory::GenericBulky,
                            ))
                        } else {
                            None
                        }
                    } else {
                        None
                    }
                }
            }
            Some(ToolKind::RepoMap { key }) => {
                let is_dup = latest_read
                    .get(&format!("r:{key}"))
                    .is_some_and(|&latest| latest > idx);
                if is_dup && orig_chars >= 400 {
                    Some((
                        format!(
                            "{PRUNED_PREFIX}\nSuperseded by a later `repo_map` ({orig_chars} chars)."
                        ),
                        PruneCategory::RepeatedRead,
                    ))
                } else if is_older {
                    let min_c = match level {
                        PruneLevel::Soft => 4_000,
                        PruneLevel::Aggressive => 1_400,
                        PruneLevel::Emergency => 700,
                    };
                    if orig_chars >= min_c {
                        Some((
                            summarize_generic_bulky(body, 360, 180),
                            PruneCategory::GenericBulky,
                        ))
                    } else {
                        None
                    }
                } else {
                    None
                }
            }
            Some(ToolKind::EditFile { path }) => {
                // Preserve recent edits; compress only old oversized diffs under Aggressive/Emergency.
                match level {
                    PruneLevel::Soft => None,
                    PruneLevel::Aggressive
                        if is_older && idx < protected_edit_from && orig_chars >= 2_000 =>
                    {
                        Some((summarize_edit_diff(path, body), PruneCategory::GenericBulky))
                    }
                    PruneLevel::Emergency if is_older && orig_chars >= 1_200 => {
                        Some((summarize_edit_diff(path, body), PruneCategory::GenericBulky))
                    }
                    _ => None,
                }
            }
            Some(ToolKind::WebSearch { query }) => {
                if is_older
                    && matches!(level, PruneLevel::Aggressive | PruneLevel::Emergency)
                    && orig_chars >= 1_200
                {
                    Some((
                        summarize_web_search(query, body),
                        PruneCategory::WebOrSubagent,
                    ))
                } else {
                    None
                }
            }
            Some(ToolKind::WebFetch { target }) => {
                let min_c = match level {
                    PruneLevel::Soft => 6_000,
                    PruneLevel::Aggressive => 1_400,
                    PruneLevel::Emergency => 700,
                };
                if is_older && orig_chars >= min_c {
                    Some((
                        summarize_web_fetch(target, body),
                        PruneCategory::WebOrSubagent,
                    ))
                } else {
                    None
                }
            }
            Some(ToolKind::Delegate { label }) => {
                let min_c = match level {
                    PruneLevel::Soft => usize::MAX, // Preserve subagent work in soft pass
                    PruneLevel::Aggressive => 2_200,
                    PruneLevel::Emergency => 1_000,
                };
                if is_older && orig_chars >= min_c {
                    Some((
                        summarize_delegate(label, body),
                        PruneCategory::WebOrSubagent,
                    ))
                } else {
                    None
                }
            }
            Some(ToolKind::Other) | None => {
                if is_err {
                    match level {
                        PruneLevel::Soft => None,
                        PruneLevel::Aggressive if is_older && orig_chars >= 3_500 => Some((
                            summarize_unresolved_error(body, 1_600),
                            PruneCategory::GenericBulky,
                        )),
                        PruneLevel::Emergency if is_older && orig_chars >= 1_800 => Some((
                            summarize_unresolved_error(body, 1_000),
                            PruneCategory::GenericBulky,
                        )),
                        _ => None,
                    }
                } else if is_older {
                    let (min_c, head_c, tail_c) = match level {
                        PruneLevel::Soft => (4_000, 320, 240),
                        PruneLevel::Aggressive => (PRUNE_MIN_CHARS, 320, 240),
                        PruneLevel::Emergency => (700, 200, 180),
                    };
                    if orig_chars >= min_c {
                        Some((
                            summarize_generic_bulky(body, head_c, tail_c),
                            PruneCategory::GenericBulky,
                        ))
                    } else {
                        None
                    }
                } else {
                    None
                }
            }
        };

        let Some((mut replacement, category)) = decision else {
            continue;
        };
        let mut needs_archive = false;
        if let Some(hint) = spill_hint {
            if !replacement.contains(&hint) {
                replacement.push('\n');
                replacement.push_str(&hint);
            }
        } else if orig_chars >= 400 {
            needs_archive = true;
        }

        // Account for an optional archive pointer (~16 tokens) when verifying net savings.
        let new_tokens = estimate_str_tokens(&replacement) + if needs_archive { 16 } else { 0 };
        if new_tokens + 20 < orig_tokens {
            planned.push(PlannedPrune {
                idx,
                replacement,
                category,
                orig_chars,
                saved_tokens: orig_tokens - new_tokens,
                needs_archive,
                call_id,
            });
        }
    }

    planned
}

fn family_key(f: &TerminalFamily) -> String {
    match f {
        TerminalFamily::GitStatus(s) => format!("git:status:{s}"),
        TerminalFamily::GitDiff(t) => format!("git:diff:{t}"),
        TerminalFamily::DirList(t) => format!("dir:{t}"),
        TerminalFamily::BuildTest(t) => format!("bt:{t}"),
        TerminalFamily::ExactCmd(c) => format!("cmd:{c}"),
    }
}

/// Dry-run estimate of how many observations and tokens `smart_prune_messages`
/// would reclaim at `level` (zero disk I/O, zero mutation).
pub(crate) fn estimate_reclaimable(messages: &[Value], level: PruneLevel) -> (usize, usize) {
    let plan = plan_smart_prunes(messages, level);
    let count = plan.len();
    let tokens: usize = plan.iter().map(|p| p.saved_tokens).sum();
    (count, tokens)
}

/// Apply smart deterministic pruning in place, archiving large outputs under
/// `<session_dir>/outputs/` so the agent can always recover full details later.
pub fn smart_prune_messages(
    messages: &mut [Value],
    level: PruneLevel,
    session_dir: Option<&Path>,
) -> PruneReport {
    if let Some(sd) = session_dir {
        crate::agent::transcript::mark_expired_session_outputs(messages, sd);
    }
    let plan = plan_smart_prunes(messages, level);
    let mut report = PruneReport::default();
    for item in plan {
        let mut replacement = item.replacement;
        if item.needs_archive {
            if let Some(sd) = session_dir {
                let orig_raw = messages[item.idx].get_str("content").unwrap_or("");
                if let Some(hint) =
                    archive_full_output(sd, item.idx, item.call_id.as_deref(), orig_raw)
                {
                    if !replacement.contains(&hint) {
                        replacement.push('\n');
                        replacement.push_str(&hint);
                    }
                    report.archived_count += 1;
                } else {
                    continue;
                }
            }
        }
        let new_chars = replacement.chars().count();
        if new_chars >= item.orig_chars {
            continue;
        }
        if let Value::Obj(ref mut pairs) = messages[item.idx] {
            if let Some((_, val)) = pairs.iter_mut().find(|(k, _)| k == "content") {
                let old_tok = estimate_str_tokens(val.as_str().unwrap_or(""));
                let new_tok = estimate_str_tokens(&replacement);
                if new_tok >= old_tok {
                    continue;
                }
                *val = Value::str(replacement);
                report.pruned_count += 1;
                report.saved_chars += item.orig_chars - new_chars;
                report.saved_tokens += old_tok.saturating_sub(new_tok);
                match item.category {
                    PruneCategory::RepeatedRead => report.repeated_reads += 1,
                    PruneCategory::SupersededTerminal => report.superseded_terminal += 1,
                    PruneCategory::PassingTestLog => report.reduced_test_logs += 1,
                    PruneCategory::WebOrSubagent | PruneCategory::GenericBulky => {}
                }
            }
        }
    }
    if let Some(sd) = session_dir {
        crate::agent::transcript::mark_expired_session_outputs(messages, sd);
    }
    report
}

fn describe_tool_meta(meta: Option<&ToolCallMeta>) -> String {
    let Some(meta) = meta else {
        return "tool".to_string();
    };
    match &meta.kind {
        ToolKind::Bash { cmd, .. } => format!("bash: {}", crate::agent::one_line(cmd, 36)),
        ToolKind::EditFile { path } => format!("edit: {}", crate::agent::one_line(path, 36)),
        ToolKind::RepoMap { key } => {
            let parts: Vec<&str> = key.split('|').collect();
            let mode = parts.first().copied().unwrap_or("map");
            let path = parts.get(1).copied().unwrap_or("");
            let query = parts.get(2).copied().unwrap_or("");
            let start = parts.get(3).copied().unwrap_or("0");
            match mode {
                "read" if !path.is_empty() && start != "0" => {
                    format!("read {path}:{start}")
                }
                "read" if !path.is_empty() => format!("read {path}"),
                "search" if !query.is_empty() => {
                    format!("search {}", crate::agent::one_line(query, 28))
                }
                _ if !path.is_empty() => format!("repo_map {path}"),
                _ => "repo_map".to_string(),
            }
        }
        ToolKind::WebSearch { query } => {
            format!("web_search: {}", crate::agent::one_line(query, 32))
        }
        ToolKind::WebFetch { target } => {
            format!("web_fetch: {}", crate::agent::one_line(target, 32))
        }
        ToolKind::Delegate { label } => format!("delegate: {label}"),
        ToolKind::Other => "tool".to_string(),
    }
}

fn fmt_tok_compact(tok: usize) -> String {
    if tok >= 1000 {
        format!("{:.1}k", tok as f64 / 1000.0)
    } else {
        tok.to_string()
    }
}

fn stable_obs_id(
    idx: usize,
    raw_id: &str,
    content: &str,
    id_counts: &HashMap<&str, usize>,
) -> String {
    let trimmed = raw_id.trim();
    if trimmed.is_empty() || trimmed.len() > 64 || id_counts.get(trimmed).copied().unwrap_or(0) != 1
    {
        let hash = crate::agent::transcript::fnv1a64(content.as_bytes());
        format!("obs-{idx}-{hash:016x}")
    } else {
        format!("obs-{trimmed}")
    }
}

pub(crate) fn pruning_hint(messages: &[Value]) -> String {
    let cutoff = compute_recency_cutoff(messages, 2, true);
    let metas = collect_tool_call_metas(messages);
    let mut id_counts: HashMap<&str, usize> = HashMap::new();
    for m in messages {
        if m.get_str("role") == Some("tool") {
            let cid = m.get_str("tool_call_id").unwrap_or("").trim();
            *id_counts.entry(cid).or_insert(0) += 1;
        }
    }
    let mut candidates = Vec::new();
    for (idx, m) in messages[..cutoff].iter().enumerate() {
        if m.get_str("role") != Some("tool") {
            continue;
        }
        let text = m.get_str("content").unwrap_or("");
        let clean = strip_harness_trailer(text);
        if clean.len() < 2048 || clean.starts_with(PRUNED_PREFIX) || output_is_error(clean) {
            continue;
        }
        let cid = m.get_str("tool_call_id").unwrap_or("").trim();
        let obs_id = stable_obs_id(idx, cid, text, &id_counts);
        let tok = estimate_str_tokens(clean);
        let label = describe_tool_meta(metas.get(cid));
        candidates.push((tok, obs_id, label));
    }
    candidates.sort_unstable_by(|a, b| b.0.cmp(&a.0));
    let items: Vec<String> = candidates
        .into_iter()
        .take(3)
        .map(|(tok, id, label)| format!("{id} ({label}, ~{} tok)", fmt_tok_compact(tok)))
        .collect();
    if items.is_empty() {
        String::new()
    } else {
        format!(" | context_prune if stale: {}", items.join(", "))
    }
}

/// Count reclaimable older `role == "tool"` messages strictly before `eligible_end`
/// and approximate their reclaimable token footprint so `[harness: ...]` can nudge
/// pruning early.
pub(crate) fn prunable_stats(messages: &[Value], eligible_end: usize) -> (usize, usize) {
    let end = eligible_end.min(messages.len());
    let result = estimate_reclaimable(&messages[..end], PruneLevel::Aggressive);
    if result.0 == 0 && conversation_ended_with_final_reply(&messages[..end]) {
        estimate_reclaimable(&messages[..end], PruneLevel::Emergency)
    } else {
        result
    }
}

/// Legacy compatibility entry point for tests / direct callers: trims bulky
/// stale `role == "tool"` messages strictly before the last `keep_recent_turns`
/// turns while keeping head/tail excerpts and spill hints.
#[cfg(test)]
pub(crate) fn auto_prune_stale_tool_outputs(
    messages: &mut [Value],
    keep_recent_turns: usize,
    min_chars: usize,
) -> (usize, usize) {
    let cutoff = compute_recency_cutoff(messages, keep_recent_turns, false);
    let mut pruned = 0usize;
    let mut saved_chars = 0usize;
    for m in messages.iter_mut().take(cutoff) {
        if m.get_str("role") != Some("tool") {
            continue;
        }
        let orig = m.get_str("content").unwrap_or("").to_string();
        if orig.starts_with(PRUNED_PREFIX) {
            continue;
        }
        let total_chars = orig.chars().count();
        if total_chars < min_chars {
            continue;
        }
        let mut replacement = summarize_generic_bulky(&orig, 320, 240);
        if let Some(hint) = extract_spill_hint(&orig, None) {
            if !replacement.contains(&hint) {
                replacement.push('\n');
                replacement.push_str(&hint);
            }
        }
        let new_chars = replacement.chars().count();
        if new_chars < total_chars {
            if let Value::Obj(ref mut pairs) = m {
                if let Some((_, val)) = pairs.iter_mut().find(|(k, _)| k == "content") {
                    *val = Value::str(replacement);
                    pruned += 1;
                    saved_chars += total_chars - new_chars;
                }
            }
        }
    }
    (pruned, saved_chars)
}

/// Inspect or replace bulky earlier `role == "tool"` messages strictly before
/// `eligible_end` so the model can actively manage context without hand-editing JSONL.
/// Observations are keyed by their stable `tool_call_id` (`obs-<tool_call_id>`) so
/// compaction or history shifts between listing and pruning never target the wrong message.
pub(crate) fn handle_context_prune(
    messages: &mut [Value],
    args: &Value,
    eligible_end: usize,
    session_dir: Option<&Path>,
) -> (String, bool) {
    struct EligibleObs {
        idx: usize,
        obs_id: String,
        tokens: usize,
        label: String,
        status: String,
    }
    if let Some(raw_rep) = args.get("replacements") {
        if !matches!(raw_rep, Value::Arr(_) | Value::Null) {
            return (
                "error: context_prune argument 'replacements' must be an array".to_string(),
                false,
            );
        }
    }
    let end = eligible_end.min(messages.len());
    let metas = collect_tool_call_metas(&messages[..end]);
    let mut counts = HashMap::new();
    for m in &messages[..end] {
        if m.get_str("role") == Some("tool") {
            *counts
                .entry(m.get_str("tool_call_id").unwrap_or("").trim())
                .or_insert(0usize) += 1;
        }
    }
    let mut eligible = Vec::new();
    for (idx, m) in messages[..end].iter().enumerate() {
        if m.get_str("role") != Some("tool") {
            continue;
        }
        let content = m.get_str("content").unwrap_or("");
        if content.starts_with(PRUNED_PREFIX)
            || content.len() < MANUAL_PRUNE_MIN_CHARS
            || content.chars().take(MANUAL_PRUNE_MIN_CHARS).count() < MANUAL_PRUNE_MIN_CHARS
        {
            continue;
        }
        let id = m.get_str("tool_call_id").unwrap_or("").trim();
        let obs_id = stable_obs_id(idx, id, content, &counts);
        let clean = strip_harness_trailer(content);
        eligible.push(EligibleObs {
            idx,
            obs_id,
            tokens: estimate_str_tokens(content),
            label: describe_tool_meta(metas.get(id)),
            status: output_exit_label(clean),
        });
    }
    let replacements = args
        .get("replacements")
        .and_then(|r| r.as_arr())
        .unwrap_or(&[]);
    if replacements.is_empty() {
        if eligible.is_empty() {
            return ("No large tool outputs to prune.".to_string(), false);
        }
        eligible.sort_by_key(|e| std::cmp::Reverse(e.tokens));
        let lines: Vec<String> = eligible
            .iter()
            .take(12)
            .map(|e| {
                let content =
                    strip_harness_trailer(messages[e.idx].get_str("content").unwrap_or(""));
                let preview: String = content
                    .chars()
                    .take(90)
                    .map(|c| if c.is_whitespace() { ' ' } else { c })
                    .collect();
                format!(
                    "{} · {} · {} · ~{} tokens · {preview}",
                    e.obs_id, e.label, e.status, e.tokens
                )
            })
            .collect();
        return (lines.join("\n"), false);
    }

    let mut applied = 0usize;
    let mut saved = 0usize;
    let mut notes: Vec<String> = Vec::new();
    let mut seen: Vec<usize> = Vec::new();
    for item in replacements {
        let id = item.get_str("id").unwrap_or("").trim();
        let summary_raw = item.get_str("summary").unwrap_or("").trim();
        if id.is_empty() {
            notes.push("ignored empty id".to_string());
            continue;
        }
        if summary_raw.is_empty() {
            notes.push(format!("ignored {id}: empty summary"));
            continue;
        }
        let canonical = if id.starts_with("obs-") {
            id.to_owned()
        } else {
            format!("obs-{id}")
        };
        let mut matches = eligible.iter().filter(|e| e.obs_id == canonical);
        let matched = matches.next().filter(|_| matches.next().is_none());
        let Some(obs) = matched else {
            notes.push(format!("ignored {id}: not an eligible large tool output"));
            continue;
        };
        if seen.contains(&obs.idx) {
            continue;
        }
        let mut summary: String = summary_raw.chars().take(PRUNE_MAX_SUMMARY_CHARS).collect();
        let original = messages[obs.idx].get_str("content").unwrap_or("");
        if let Some(hint) = extract_spill_hint(original, session_dir) {
            if !summary.contains(&hint) {
                summary.push('\n');
                summary.push_str(&hint);
            }
        } else if let Some(sd) = session_dir {
            if let Some(hint) = archive_full_output(
                sd,
                obs.idx,
                messages[obs.idx].get_str("tool_call_id"),
                original,
            ) {
                if !summary.contains(&hint) {
                    summary.push('\n');
                    summary.push_str(&hint);
                }
            } else {
                notes.push(format!("kept {id}: archive failed"));
                continue;
            }
        }
        let replacement = format!("{PRUNED_PREFIX}\n{summary}");
        let cost = estimate_str_tokens(&replacement);
        if cost >= obs.tokens {
            notes.push(format!("kept {id}: summary saves no tokens"));
            continue;
        }
        saved += obs.tokens - cost;
        if let Value::Obj(ref mut pairs) = messages[obs.idx] {
            if let Some((_, val)) = pairs.iter_mut().find(|(k, _)| k == "content") {
                *val = Value::str(replacement);
            } else {
                pairs.push(("content".into(), Value::str(replacement)));
            }
            seen.push(obs.idx);
            applied += 1;
        }
    }
    if applied == 0 {
        let msg = if notes.is_empty() {
            "error: no eligible observations pruned".to_string()
        } else {
            format!("error: no observations pruned ({})", notes.join("; "))
        };
        return (msg, false);
    }
    if let Some(sd) = session_dir {
        crate::agent::transcript::mark_expired_session_outputs(messages, sd);
    }
    let mut out = format!("pruned {applied} tool output(s), saved ~{saved} tokens");
    if !notes.is_empty() {
        out.push_str(&format!(" ({})", notes.join("; ")));
    }
    (out, true)
}
