use crate::json::Value;
use std::fs;
use std::path::PathBuf;

pub(crate) fn bash_tool_def() -> Value {
    Value::obj(vec![
        ("type".into(), Value::str("function")),
        ("function".into(), Value::obj(vec![
            ("name".into(), Value::str("bash")),
            ("description".into(), Value::str("Run a bash command in the working directory. Returns stdout, stderr and the exit code. Oversized output is middle-truncated and saved in full to a file.")),
            ("parameters".into(), Value::obj(vec![
                ("type".into(), Value::str("object")),
                ("properties".into(), Value::obj(vec![
                    ("command".into(), Value::obj(vec![
                        ("type".into(), Value::str("string")),
                        ("description".into(), Value::str("The bash command to run.")),
                    ])),
                    ("timeout".into(), Value::obj(vec![
                        ("type".into(), Value::str("integer")),
                        ("description".into(), Value::str("Timeout in seconds (optional).")),
                    ])),
                ])),
                ("required".into(), Value::arr(vec![Value::str("command")])),
            ])),
        ])),
    ])
}

pub(crate) fn plan_tool_def() -> Value {
    Value::obj(vec![
        ("type".into(), Value::str("function")),
        ("function".into(), Value::obj(vec![
            ("name".into(), Value::str("plan")),
            ("description".into(), Value::str("Replace the persistent todo/plan for this task. Steps are stored on disk and shown in the UI; only statuses and goals reach your context. Keep <= 12 steps; update statuses as you work.")),
            ("parameters".into(), Value::obj(vec![
                ("type".into(), Value::str("object")),
                ("properties".into(), Value::obj(vec![
                    ("steps".into(), Value::obj(vec![
                        ("type".into(), Value::str("array")),
                        ("items".into(), Value::obj(vec![
                            ("type".into(), Value::str("object")),
                            ("properties".into(), Value::obj(vec![
                                ("id".into(), Value::obj(vec![("type".into(), Value::str("string"))])),
                                ("goal".into(), Value::obj(vec![("type".into(), Value::str("string"))])),
                                ("status".into(), Value::obj(vec![
                                    ("type".into(), Value::str("string")),
                                    ("enum".into(), Value::arr(vec![
                                        Value::str("pending"),
                                        Value::str("in_progress"),
                                        Value::str("completed"),
                                    ])),
                                ])),
                            ])),
                        ])),
                    ])),
                ])),
                ("required".into(), Value::arr(vec![Value::str("steps")])),
            ])),
        ])),
    ])
}

pub(crate) fn delegate_tool_def() -> Value {
    let effort_schema = Value::obj(vec![
        ("type".into(), Value::str("string")),
        ("enum".into(), Value::arr(vec![
            Value::str("low"),
            Value::str("high"),
            Value::str("xhigh"),
        ])),
        ("description".into(), Value::str("Optional reasoning effort override for this subagent.")),
    ]);
    let worktree_schema = Value::obj(vec![
        ("type".into(), Value::str("boolean")),
        ("description".into(), Value::str("If true and in a git repo, isolate writer edits inside a detached git worktree.")),
    ]);
    let task_item = Value::obj(vec![
        ("type".into(), Value::str("object")),
        ("properties".into(), Value::obj(vec![
            ("role".into(), Value::obj(vec![
                ("type".into(), Value::str("string")),
                ("description".into(), Value::str("Role name from the agents.json role list.")),
            ])),
            ("task".into(), Value::obj(vec![
                ("type".into(), Value::str("string")),
                ("description".into(), Value::str("Self-contained task text for the subagent.")),
            ])),
            ("effort".into(), effort_schema.clone()),
            ("worktree".into(), worktree_schema.clone()),
        ])),
        ("required".into(), Value::arr(vec![Value::str("task")])),
    ]);
    Value::obj(vec![
        ("type".into(), Value::str("function")),
        ("function".into(), Value::obj(vec![
            ("name".into(), Value::str("delegate")),
            ("description".into(), Value::str("Run a bounded subtask (role + task) or up to 3 independent subtasks in parallel (tasks: [{role, task, effort?, worktree?}]) in fresh loops with bash and context_prune only. Each subagent sees only its task text and role purpose; replies return to you.")),
            ("parameters".into(), Value::obj(vec![
                ("type".into(), Value::str("object")),
                ("properties".into(), Value::obj(vec![
                    ("role".into(), Value::obj(vec![
                        ("type".into(), Value::str("string")),
                        ("description".into(), Value::str("Single-task role name (scout, researcher, reviewer, planner, worker, oracle).")),
                    ])),
                    ("task".into(), Value::obj(vec![
                        ("type".into(), Value::str("string")),
                        ("description".into(), Value::str("Self-contained task text for a single subagent.")),
                    ])),
                    ("effort".into(), effort_schema),
                    ("worktree".into(), worktree_schema),
                    ("tasks".into(), Value::obj(vec![
                        ("type".into(), Value::str("array")),
                        ("description".into(), Value::str("Optional parallel batch (1 to 3 subtasks).")),
                        ("items".into(), task_item),
                    ])),
                ])),
                ("required".into(), Value::arr(vec![])),
            ])),
        ])),
    ])
}

pub(crate) fn ask_oracle_tool_def() -> Value {
    Value::obj(vec![
        ("type".into(), Value::str("function")),
        ("function".into(), Value::obj(vec![
            ("name".into(), Value::str("ask_oracle")),
            ("description".into(), Value::str("Consult a larger read-only advisor model (via OpenCode CLI or configured HTTP endpoint). Use ONLY after investigating locally—when stuck on a bug, weighing a non-obvious design trade-off, or requesting a final review of a complex diff. Include what you already tried, exact errors, and relevant file paths.")),
            ("parameters".into(), Value::obj(vec![
                ("type".into(), Value::str("object")),
                ("properties".into(), Value::obj(vec![
                    ("kind".into(), Value::obj(vec![
                        ("type".into(), Value::str("string")),
                        ("enum".into(), Value::arr(vec![
                            Value::str("debug"),
                            Value::str("design"),
                            Value::str("review"),
                            Value::str("question"),
                        ])),
                    ])),
                    ("question".into(), Value::obj(vec![
                        ("type".into(), Value::str("string")),
                        ("description".into(), Value::str("Focused problem statement including what you already checked and exact diagnostics.")),
                    ])),
                    ("files".into(), Value::obj(vec![
                        ("type".into(), Value::str("array")),
                        ("items".into(), Value::obj(vec![("type".into(), Value::str("string"))])),
                        ("description".into(), Value::str("Up to 5 workspace-relative file paths to attach.")),
                    ])),
                    ("include_diff".into(), Value::obj(vec![
                        ("type".into(), Value::str("boolean")),
                        ("description".into(), Value::str("Attach current git diff (useful for review).")),
                    ])),
                ])),
                ("required".into(), Value::arr(vec![Value::str("kind"), Value::str("question")])),
            ])),
        ])),
    ])
}

pub(crate) fn ask_user_tool_def() -> Value {
    Value::obj(vec![
        ("type".into(), Value::str("function")),
        ("function".into(), Value::obj(vec![
            ("name".into(), Value::str("ask_user")),
            ("description".into(), Value::str("Ask the user a structured multiple-choice question to resolve a material ambiguity before proceeding. Keep options concise (2 to 4 choices).")),
            ("parameters".into(), Value::obj(vec![
                ("type".into(), Value::str("object")),
                ("properties".into(), Value::obj(vec![
                    ("header".into(), Value::obj(vec![
                        ("type".into(), Value::str("string")),
                        ("description".into(), Value::str("Short chip label (max 16 chars).")),
                    ])),
                    ("question".into(), Value::obj(vec![
                        ("type".into(), Value::str("string")),
                        ("description".into(), Value::str("Specific question for the user.")),
                    ])),
                    ("options".into(), Value::obj(vec![
                        ("type".into(), Value::str("array")),
                        ("items".into(), Value::obj(vec![
                            ("type".into(), Value::str("object")),
                            ("properties".into(), Value::obj(vec![
                                ("label".into(), Value::obj(vec![("type".into(), Value::str("string"))])),
                                ("description".into(), Value::obj(vec![("type".into(), Value::str("string"))])),
                            ])),
                            ("required".into(), Value::arr(vec![Value::str("label")])),
                        ])),
                    ])),
                    ("multi_select".into(), Value::obj(vec![
                        ("type".into(), Value::str("boolean")),
                    ])),
                ])),
                ("required".into(), Value::arr(vec![Value::str("question"), Value::str("options")])),
            ])),
        ])),
    ])
}

pub(crate) fn repo_map_tool_def() -> Value {
    Value::obj(vec![
        ("type".into(), Value::str("function")),
        ("function".into(), Value::obj(vec![
            ("name".into(), Value::str("repo_map")),
            ("description".into(), Value::str("Return a compact outline of workspace source files and top-level symbol definitions (line numbers + signatures). Faster and smaller than grepping.")),
            ("parameters".into(), Value::obj(vec![
                ("type".into(), Value::str("object")),
                ("properties".into(), Value::obj(vec![
                    ("path".into(), Value::obj(vec![
                        ("type".into(), Value::str("string")),
                        ("description".into(), Value::str("Optional workspace-relative directory or file filter.")),
                    ])),
                    ("query".into(), Value::obj(vec![
                        ("type".into(), Value::str("string")),
                        ("description".into(), Value::str("Optional case-insensitive symbol or path substring filter.")),
                    ])),
                    ("max_files".into(), Value::obj(vec![
                        ("type".into(), Value::str("integer")),
                        ("description".into(), Value::str("Max files to include (default 40, max 80).")),
                    ])),
                ])),
                ("required".into(), Value::arr(vec![])),
            ])),
        ])),
    ])
}

pub(crate) fn context_prune_tool_def() -> Value {
    Value::obj(vec![
        ("type".into(), Value::str("function")),
        ("function".into(), Value::obj(vec![
            ("name".into(), Value::str("context_prune")),
            ("description".into(), Value::str("Inspect bulky earlier tool outputs in working context (call with no args), or replace selected outputs by id with concise findings + file paths so your context stays small.")),
            ("parameters".into(), Value::obj(vec![
                ("type".into(), Value::str("object")),
                ("properties".into(), Value::obj(vec![
                    ("replacements".into(), Value::obj(vec![
                        ("type".into(), Value::str("array")),
                        ("items".into(), Value::obj(vec![
                            ("type".into(), Value::str("object")),
                            ("properties".into(), Value::obj(vec![
                                ("id".into(), Value::obj(vec![
                                    ("type".into(), Value::str("string")),
                                    ("description".into(), Value::str("Observation id returned by listing, e.g. obs-3.")),
                                ])),
                                ("summary".into(), Value::obj(vec![
                                    ("type".into(), Value::str("string")),
                                    ("description".into(), Value::str("Concise factual summary preserving exact paths, errors, and numbers (max 1200 chars).")),
                                ])),
                            ])),
                            ("required".into(), Value::arr(vec![Value::str("id"), Value::str("summary")])),
                        ])),
                    ])),
                ])),
                ("required".into(), Value::arr(vec![])),
            ])),
        ])),
    ])
}

const PRUNE_MIN_CHARS: usize = 1500;
const PRUNE_MAX_SUMMARY_CHARS: usize = 1200;
const PRUNED_PREFIX: &str = "[Pruned earlier tool output]";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ContextBreakdown {
    pub system_tokens: usize,
    pub chat_tokens: usize,
    pub tool_tokens: usize,
    pub prunable_count: usize,
    pub prunable_tokens: usize,
}

impl ContextBreakdown {
    pub fn total(self) -> usize {
        self.system_tokens + self.chat_tokens + self.tool_tokens
    }

    /// Scale `(system, chat, tools)` proportionally to match an authoritative
    /// token total (e.g. server `prompt_tokens`). Falls back to `(0, total, 0)`
    /// when breakdown is empty.
    pub fn scaled_to(self, total: usize) -> (usize, usize, usize) {
        let est = self.total();
        if total == 0 {
            return (0, 0, 0);
        }
        if est == 0 {
            return (0, total, 0);
        }
        let sys = ((self.system_tokens as u128 * total as u128) / est as u128) as usize;
        let tools = ((self.tool_tokens as u128 * total as u128) / est as u128) as usize;
        let chat = total.saturating_sub(sys + tools);
        (sys, chat, tools)
    }
}

/// Partition transcript messages into system prompt, conversation, and tool
/// outputs (plus prunable bulky tool output count and token estimate).
pub fn context_breakdown(messages: &[Value]) -> ContextBreakdown {
    let mut bd = ContextBreakdown::default();
    for m in messages {
        let tok = crate::agent::prompt::text_of(m).chars().count() / 4;
        match m.get_str("role") {
            Some("system") => bd.system_tokens += tok,
            Some("tool") => {
                bd.tool_tokens += tok;
                let content = m.get_str("content").unwrap_or("");
                if !content.starts_with(PRUNED_PREFIX) {
                    let len = content.chars().count();
                    if len >= PRUNE_MIN_CHARS {
                        bd.prunable_count += 1;
                        bd.prunable_tokens += len / 4;
                    }
                }
            }
            _ => bd.chat_tokens += tok,
        }
    }
    bd
}

fn extract_spill_hint(content: &str) -> Option<String> {
    let needle = "full output saved to ";
    let idx = content.find(needle)?;
    let rest = &content[idx + needle.len()..];
    let end = rest.find(']').unwrap_or(rest.len());
    let path = rest[..end].trim();
    if path.is_empty() {
        None
    } else {
        Some(format!("(full output saved to {path})"))
    }
}

/// Count bulky unpruned `role == "tool"` messages strictly before `eligible_end`
/// and approximate their token footprint so `[harness: ...]` can nudge pruning early.
pub(crate) fn prunable_stats(messages: &[Value], eligible_end: usize) -> (usize, usize) {
    let end = eligible_end.min(messages.len());
    let mut count = 0usize;
    let mut chars = 0usize;
    for m in messages.iter().take(end) {
        if m.get_str("role") != Some("tool") {
            continue;
        }
        let content = m.get_str("content").unwrap_or("");
        if content.starts_with(PRUNED_PREFIX) {
            continue;
        }
        let len = content.chars().count();
        if len >= PRUNE_MIN_CHARS {
            count += 1;
            chars += len;
        }
    }
    (count, chars / 4)
}

/// Auto-prune bulky stale `role == "tool"` messages strictly before the last
/// `keep_recent_turns` turns while keeping head/tail excerpts and spill hints.
pub(crate) fn auto_prune_stale_tool_outputs(
    messages: &mut [Value],
    keep_recent_turns: usize,
    min_chars: usize,
) -> (usize, usize) {
    let mut seen_turns = 0usize;
    let mut cutoff = 0usize;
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
                cutoff = idx;
                break;
            }
        }
    }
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
        let head: String = orig.chars().take(320).collect();
        let tail: String = orig
            .chars()
            .rev()
            .take(240)
            .collect::<String>()
            .chars()
            .rev()
            .collect();
        let omitted = total_chars.saturating_sub(320 + 240);
        let mut replacement = format!(
            "{PRUNED_PREFIX}\n{head}\n... [auto-pruned {omitted} chars] ...\n{tail}"
        );
        if let Some(hint) = extract_spill_hint(&orig) {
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
pub(crate) fn handle_context_prune(
    messages: &mut [Value],
    args: &Value,
    eligible_end: usize,
) -> (String, bool) {
    let end = eligible_end.min(messages.len());
    let mut eligible: Vec<(usize, String, usize)> = Vec::new();
    for (idx, m) in messages.iter().take(end).enumerate() {
        if m.get_str("role") != Some("tool") {
            continue;
        }
        let content = m.get_str("content").unwrap_or("");
        if content.starts_with(PRUNED_PREFIX) {
            continue;
        }
        let chars = content.chars().count();
        if chars >= PRUNE_MIN_CHARS {
            eligible.push((idx, content.to_string(), chars));
        }
    }

    let replacements = args
        .get("replacements")
        .and_then(|r| r.as_arr())
        .unwrap_or(&[]);
    if replacements.is_empty() {
        if eligible.is_empty() {
            return ("No large tool outputs to prune.".to_string(), false);
        }
        let start = eligible.len().saturating_sub(10);
        let lines: Vec<String> = eligible[start..]
            .iter()
            .map(|(idx, content, chars)| {
                let preview: String = content
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
                    .chars()
                    .take(100)
                    .collect();
                format!("obs-{idx} · {chars} chars · {preview}")
            })
            .collect();
        return (lines.join("\n"), false);
    }

    let mut applied = 0usize;
    let mut notes: Vec<String> = Vec::new();
    let mut seen: Vec<usize> = Vec::new();
    for item in replacements {
        let id = item.get_str("id").unwrap_or("").trim();
        let summary_raw = item.get_str("summary").unwrap_or("").trim();
        let Some(idx) = id.strip_prefix("obs-").and_then(|n| n.parse::<usize>().ok()) else {
            notes.push(format!("ignored invalid id '{id}'"));
            continue;
        };
        if summary_raw.is_empty() {
            notes.push(format!("ignored {id}: empty summary"));
            continue;
        }
        if seen.contains(&idx) {
            continue;
        }
        let Some((_, orig_content, _)) = eligible.iter().find(|(i, _, _)| *i == idx) else {
            notes.push(format!("ignored {id}: not an eligible large tool output"));
            continue;
        };
        let mut summary: String = summary_raw.chars().take(PRUNE_MAX_SUMMARY_CHARS).collect();
        if let Some(hint) = extract_spill_hint(orig_content) {
            if !summary.contains(&hint) && !summary.contains("full output saved to ") {
                summary.push('\n');
                summary.push_str(&hint);
            }
        }
        let replacement = format!("{PRUNED_PREFIX}\n{summary}");
        if let Value::Obj(ref mut pairs) = messages[idx] {
            if let Some((_, val)) = pairs.iter_mut().find(|(k, _)| k == "content") {
                *val = Value::str(replacement);
            } else {
                pairs.push(("content".into(), Value::str(replacement)));
            }
            seen.push(idx);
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
    let mut out = format!("pruned {applied} tool output(s)");
    if !notes.is_empty() {
        out.push_str(&format!(" ({})", notes.join("; ")));
    }
    (out, true)
}

pub fn widgets_path() -> PathBuf {
    crate::agent::folk_home_dir().join("widgets.json")
}

pub fn load_custom_widgets() -> Vec<Value> {
    let primary = widgets_path();
    let raw = fs::read_to_string(&primary).ok().or_else(|| {
        if primary.exists() {
            return None;
        }
        crate::agent::legacy_minag_dir()
            .and_then(|d| fs::read_to_string(d.join("widgets.json")).ok())
    });
    raw.and_then(|r| crate::json::parse(&r).ok())
        .and_then(|v| v.get("custom").cloned())
        .and_then(|c| c.as_arr().map(|a| a.to_vec()))
        .unwrap_or_default()
}

pub fn save_custom_widgets(list: &[Value]) -> Result<(), String> {
    let path = widgets_path();
    if let Some(dir) = path.parent() {
        let _ = fs::create_dir_all(dir);
    }
    let doc = Value::obj(vec![("custom".into(), Value::arr(list.to_vec()))]);
    fs::write(&path, doc.to_json()).map_err(|e| e.to_string())
}

/// Filter widgets visible in `project`: includes global widgets (`project`
/// missing or empty) plus widgets scoped specifically to `project`.
pub fn widgets_for_project(all: &[Value], project: &str) -> Vec<Value> {
    let cur = project.trim();
    all.iter()
        .filter(|w| {
            let wp = w.get_str("project").unwrap_or("").trim();
            wp.is_empty() || wp == cur
        })
        .cloned()
        .collect()
}

/// Public wrapper so the GUI can validate widget names before creating them.
pub fn widget_slug(s: &str) -> String {
    slug(s)
}

pub(crate) fn slug(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if c == ' ' || c == '_' || c == '-' {
            out.push('-');
        }
    }
    while out.contains("--") {
        out = out.replace("--", "-");
    }
    out.trim_matches('-').to_string()
}

pub fn widget_tool_def() -> Value {
    Value::obj(vec![
        ("type".into(), Value::str("function")),
        ("function".into(), Value::obj(vec![
            ("name".into(), Value::str("widget")),
            ("description".into(), Value::str("Manage the user's UI-only widgets shown in folk's right workspace panel. Widgets are live views the user sees immediately; their contents never enter your context. Kinds: filetree shows a directory tree (arg root), text shows a file, Markdown rendered for .md, up to 30/14 lines (arg file), list runs a shell command in the workspace for up to 2s and shows its output (arg cmd). Relative paths resolve against the workspace. Default scope is \"project\" (current workspace); pass scope \"global\" for all projects. Actions: list, create (a name that already exists is replaced), update (change name/kind/scope/spec of an existing widget), remove. When the user asks to add, change, or remove a widget, call this tool directly with a working spec; never edit widgets.json or create widgets with bash.")),
            ("parameters".into(), Value::obj(vec![
                ("type".into(), Value::str("object")),
                ("properties".into(), Value::obj(vec![
                    ("action".into(), Value::obj(vec![
                        ("type".into(), Value::str("string")),
                        ("enum".into(), Value::arr(vec![
                            Value::str("list"),
                            Value::str("create"),
                            Value::str("update"),
                            Value::str("remove"),
                        ])),
                        ("description".into(), Value::str("list | create | update | remove")),
                    ])),
                    ("name".into(), Value::obj(vec![
                        ("type".into(), Value::str("string")),
                        ("description".into(), Value::str("Widget name to create/update/remove (lookup ignores case and punctuation).")),
                    ])),
                    ("new_name".into(), Value::obj(vec![
                        ("type".into(), Value::str("string")),
                        ("description".into(), Value::str("update only: new display name when renaming.")),
                    ])),
                    ("scope".into(), Value::obj(vec![
                        ("type".into(), Value::str("string")),
                        ("enum".into(), Value::arr(vec![
                            Value::str("project"),
                            Value::str("global"),
                        ])),
                        ("description".into(), Value::str("Widget visibility scope: project (default) or global.")),
                    ])),
                    ("kind".into(), Value::obj(vec![
                        ("type".into(), Value::str("string")),
                        ("enum".into(), Value::arr(vec![
                            Value::str("filetree"),
                            Value::str("text"),
                            Value::str("list"),
                        ])),
                    ])),
                    ("root".into(), Value::obj(vec![
                        ("type".into(), Value::str("string")),
                        ("description".into(), Value::str("filetree: directory path.")),
                    ])),
                    ("file".into(), Value::obj(vec![
                        ("type".into(), Value::str("string")),
                        ("description".into(), Value::str("text: file path.")),
                    ])),
                    ("cmd".into(), Value::obj(vec![
                        ("type".into(), Value::str("string")),
                        ("description".into(), Value::str("list: shell command.")),
                    ])),
                ])),
                ("required".into(), Value::arr(vec![Value::str("action")])),
            ])),
        ])),
    ])
}

fn widget_id_of(w: &Value) -> String {
    w.get_str("id").unwrap_or("").to_string()
}

fn widget_spec_of(w: &Value, kind: &str) -> String {
    match kind {
        "filetree" => w.get_str("root").unwrap_or("").trim().to_string(),
        "text" => w.get_str("file").unwrap_or("").trim().to_string(),
        "list" => w.get_str("cmd").unwrap_or("").trim().to_string(),
        _ => String::new(),
    }
}

/// Apply one widget action to an in-memory widget list.
/// Returns `(message, dirty)` where `dirty` means the list should be saved.
/// Pure so tests can exercise create/update/remove/scoping without touching $HOME.
fn apply_widget_action_for_project(
    list: &mut Vec<Value>,
    args: &Value,
    active_project: Option<&str>,
) -> (String, bool) {
    let action = args
        .get_str("action")
        .unwrap_or("list")
        .trim()
        .to_ascii_lowercase();
    let resolve_project = |scope_arg: Option<&str>, fallback: &str| -> String {
        match scope_arg.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
            Some("global") => String::new(),
            Some("project") => active_project.unwrap_or("").trim().to_string(),
            _ => fallback.to_string(),
        }
    };
    match action.as_str() {
        "list" => {
            if list.is_empty() {
                return ("no custom widgets".to_string(), false);
            }
            let parts: Vec<String> = list
                .iter()
                .map(|w| {
                    let id = widget_id_of(w);
                    let kind = w.get_str("kind").unwrap_or("?");
                    let spec = widget_spec_of(w, kind);
                    let spec_short: String = spec.chars().take(80).collect();
                    let proj = w.get_str("project").unwrap_or("").trim();
                    let scope = if proj.is_empty() { "global" } else { "project" };
                    format!("{id}({kind}, {scope}: {spec_short})")
                })
                .collect();
            (format!("widgets: {}", parts.join(", ")), false)
        }
        "create" => {
            let name = args.get_str("name").unwrap_or("").trim().to_string();
            let kind = args
                .get_str("kind")
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase();
            if name.is_empty() {
                return ("error: missing name".to_string(), false);
            }
            let spec = widget_spec_of(args, &kind);
            let needs = match kind.as_str() {
                "filetree" => "root",
                "text" => "file",
                "list" => "cmd",
                _ => "",
            };
            if needs.is_empty() {
                return (
                    "error: kind must be one of filetree, text, list".to_string(),
                    false,
                );
            }
            if spec.is_empty() {
                return (format!("error: kind {} needs {}", kind, needs), false);
            }
            let id = slug(&name);
            if id.is_empty() {
                return (
                    "error: widget name needs at least one letter or digit".to_string(),
                    false,
                );
            }
            let project = resolve_project(
                args.get_str("scope"),
                active_project.unwrap_or("").trim(),
            );
            let w = Value::obj(vec![
                ("id".into(), Value::str(id.clone())),
                ("name".into(), Value::str(name)),
                ("kind".into(), Value::str(kind.clone())),
                ("project".into(), Value::str(project)),
                ("root".into(), Value::str(args.get_str("root").unwrap_or("").trim().to_string())),
                ("file".into(), Value::str(args.get_str("file").unwrap_or("").trim().to_string())),
                ("cmd".into(), Value::str(args.get_str("cmd").unwrap_or("").trim().to_string())),
            ]);
            match list.iter().position(|x| widget_id_of(x) == id) {
                Some(i) => list[i] = w,
                None => list.push(w),
            }
            (format!("widget created: {} ({})", id, kind), true)
        }
        "update" => {
            let id = slug(args.get_str("name").unwrap_or(""));
            let Some(idx) = list.iter().position(|x| widget_id_of(x) == id) else {
                return (format!("error: no widget named {}", id), false);
            };
            let old = list[idx].clone();
            let new_name = {
                let n = args.get_str("new_name").unwrap_or("").trim();
                if n.is_empty() {
                    old.get_str("name").unwrap_or(&id).to_string()
                } else {
                    n.to_string()
                }
            };
            let new_id = slug(&new_name);
            if new_id.is_empty() {
                return (
                    "error: widget name needs at least one letter or digit".to_string(),
                    false,
                );
            }
            if new_id != id
                && list
                    .iter()
                    .enumerate()
                    .any(|(i, x)| i != idx && widget_id_of(x) == new_id)
            {
                return (format!("error: a widget named {} already exists", new_id), false);
            }
            let old_kind = old.get_str("kind").unwrap_or("").to_string();
            let kind = {
                let k = args.get_str("kind").unwrap_or("").trim().to_ascii_lowercase();
                if k.is_empty() { old_kind.clone() } else { k }
            };
            let needs = match kind.as_str() {
                "filetree" => "root",
                "text" => "file",
                "list" => "cmd",
                _ => "",
            };
            if needs.is_empty() {
                return (
                    "error: kind must be one of filetree, text, list".to_string(),
                    false,
                );
            }
            let mut spec = widget_spec_of(args, &kind);
            if spec.is_empty() && kind == old_kind {
                spec = widget_spec_of(&old, &kind);
            }
            if spec.is_empty() {
                return (format!("error: kind {} needs {}", kind, needs), false);
            }
            let keep = |key: &str, kind_key: &str, val: &str| -> Value {
                if kind_key == kind {
                    Value::str(val.to_string())
                } else {
                    Value::str(
                        args.get_str(key)
                            .unwrap_or_else(|| old.get_str(key).unwrap_or(""))
                            .trim()
                            .to_string(),
                    )
                }
            };
            let old_project = old.get_str("project").unwrap_or("").trim().to_string();
            let project = resolve_project(args.get_str("scope"), &old_project);
            let w = Value::obj(vec![
                ("id".into(), Value::str(new_id.clone())),
                ("name".into(), Value::str(new_name)),
                ("kind".into(), Value::str(kind.clone())),
                ("project".into(), Value::str(project)),
                ("root".into(), keep("root", "filetree", &spec)),
                ("file".into(), keep("file", "text", &spec)),
                ("cmd".into(), keep("cmd", "list", &spec)),
            ]);
            list[idx] = w;
            let msg = if new_id != id {
                format!("widget updated: {} → {} ({})", id, new_id, kind)
            } else {
                format!("widget updated: {} ({})", new_id, kind)
            };
            (msg, true)
        }
        "remove" => {
            let id = slug(args.get_str("name").unwrap_or(""));
            let before = list.len();
            list.retain(|x| widget_id_of(x) != id);
            if list.len() == before {
                return (format!("error: no widget named {}", id), false);
            }
            (format!("widget removed: {}", id), true)
        }
        other => (format!("error: unknown action {}", other), false),
    }
}

pub fn handle_widget_tool_for_project(args: &Value, active_project: Option<&str>) -> String {
    let mut list = load_custom_widgets();
    let (msg, dirty) = apply_widget_action_for_project(&mut list, args, active_project);
    if dirty {
        if let Err(e) = save_custom_widgets(&list) {
            return format!("error: {}", e);
        }
    }
    msg
}

pub fn handle_widget_tool(args: &Value) -> String {
    handle_widget_tool_for_project(args, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn widget_create_update_remove_roundtrip() {
        let mut list = Vec::new();
        let (m, d) = apply_widget_action_for_project(
            &mut list,
            &crate::json::parse(r#"{"action":"create","name":"Recent commits","kind":"list","cmd":"git log -5 --oneline"}"#).unwrap(),
            Some("/proj-a"),
        );
        assert!(m.starts_with("widget created: recent-commits"), "{m}");
        assert!(d);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].get_str("project"), Some("/proj-a"));

        // project scoping filter
        assert_eq!(widgets_for_project(&list, "/proj-a").len(), 1);
        assert_eq!(widgets_for_project(&list, "/proj-b").len(), 0);

        // update the command in place, preserving project scope
        let (m, d) = apply_widget_action_for_project(
            &mut list,
            &crate::json::parse(r#"{"action":"update","name":"Recent commits","cmd":"git log -12 --oneline"}"#).unwrap(),
            Some("/proj-b"),
        );
        assert_eq!(m, "widget updated: recent-commits (list)");
        assert!(d);
        assert_eq!(list[0].get_str("cmd"), Some("git log -12 --oneline"));
        assert_eq!(list[0].get_str("project"), Some("/proj-a"));

        // explicit scope change to global makes it visible everywhere
        let (m, d) = apply_widget_action_for_project(
            &mut list,
            &crate::json::parse(r#"{"action":"update","name":"recent-commits","new_name":"README","kind":"text","file":"README.md","scope":"global"}"#).unwrap(),
            Some("/proj-a"),
        );
        assert_eq!(m, "widget updated: recent-commits → readme (text)", "{m}");
        assert!(d);
        assert_eq!(widgets_for_project(&list, "/proj-b").len(), 1);

        let (m, _) = apply_widget_action_for_project(&mut list, &crate::json::parse(r#"{"action":"list"}"#).unwrap(), None);
        assert!(m.contains("readme(text, global: README.md)"), "{m}");

        // switching kind without the new spec fails and leaves the widget intact
        let (m, d) = apply_widget_action_for_project(
            &mut list,
            &crate::json::parse(r#"{"action":"update","name":"readme","kind":"list"}"#).unwrap(),
            None,
        );
        assert!(m.starts_with("error: kind list needs cmd"), "{m}");
        assert!(!d);
        assert_eq!(list[0].get_str("kind"), Some("text"));

        // unknown widget
        let (m, _) = apply_widget_action_for_project(&mut list, &crate::json::parse(r#"{"action":"remove","name":"nope"}"#).unwrap(), None);
        assert!(m.starts_with("error: no widget named nope"), "{m}");

        let (m, d) = apply_widget_action_for_project(&mut list, &crate::json::parse(r#"{"action":"remove","name":"README"}"#).unwrap(), None);
        assert_eq!(m, "widget removed: readme");
        assert!(d);
        assert!(list.is_empty());
    }

    #[test]
    fn widget_create_validation() {
        let mut list = Vec::new();
        let (m, d) = apply_widget_action_for_project(&mut list, &crate::json::parse(r#"{"action":"create","name":"Notes","kind":"text"}"#).unwrap(), None);
        assert_eq!(m, "error: kind text needs file");
        assert!(!d);
        let (m, _) = apply_widget_action_for_project(&mut list, &crate::json::parse(r#"{"action":"create","name":"Notes","kind":"text","file":"notes.md"}"#).unwrap(), None);
        assert!(m.starts_with("widget created"));
        let (m, _) = apply_widget_action_for_project(&mut list, &crate::json::parse(r#"{"action":"create","name":"Notes","kind":"text","file":"other.md"}"#).unwrap(), None);
        assert!(m.starts_with("widget created"));
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].get_str("file"), Some("other.md"));
    }

    #[test]
    fn context_prune_lists_and_replaces_with_spill_hint() {
        let big = format!(
            "HEADER\n{}\n... [omitted 9000 chars; full output saved to /tmp/out.txt] ...\nFOOTER",
            "a".repeat(2000)
        );
        let mut msgs = vec![
            Value::obj(vec![("role".into(), Value::str("system")), ("content".into(), Value::str("sys"))]),
            Value::obj(vec![("role".into(), Value::str("user")), ("content".into(), Value::str("task"))]),
            Value::obj(vec![("role".into(), Value::str("tool")), ("tool_call_id".into(), Value::str("1")), ("content".into(), Value::str(big))]),
            Value::obj(vec![("role".into(), Value::str("assistant")), ("content".into(), Value::str("ok"))]),
        ];
        let (listing, pruned) = handle_context_prune(&mut msgs, &Value::obj(vec![]), 3);
        assert!(!pruned);
        assert!(listing.contains("obs-2"), "got: {listing}");
        let args = crate::json::parse(r#"{"replacements":[{"id":"obs-2","summary":"Found HEADER and FOOTER."}]}"#).unwrap();
        let (res, pruned) = handle_context_prune(&mut msgs, &args, 3);
        assert!(pruned);
        assert!(res.contains("pruned 1"));
        let new_content = msgs[2].get_str("content").unwrap();
        assert!(new_content.starts_with(PRUNED_PREFIX));
        assert!(new_content.contains("Found HEADER and FOOTER."));
        assert!(new_content.contains("/tmp/out.txt"));
        // already pruned observation no longer appears
        let (listing2, _) = handle_context_prune(&mut msgs, &Value::obj(vec![]), 3);
        assert_eq!(listing2, "No large tool outputs to prune.");
    }

    #[test]
    fn context_breakdown_separates_roles_counts_prunable_and_scales_sum() {
        let big = "x".repeat(2000);
        let pruned = format!("{PRUNED_PREFIX} short summary");
        let msgs = vec![
            Value::obj(vec![
                ("role".into(), Value::str("system")),
                ("content".into(), Value::str("s".repeat(400))),
            ]),
            Value::obj(vec![
                ("role".into(), Value::str("user")),
                ("content".into(), Value::str("u".repeat(200))),
            ]),
            Value::obj(vec![
                ("role".into(), Value::str("assistant")),
                ("content".into(), Value::str("a".repeat(200))),
            ]),
            Value::obj(vec![
                ("role".into(), Value::str("tool")),
                ("tool_call_id".into(), Value::str("1")),
                ("content".into(), Value::str(big)),
            ]),
            Value::obj(vec![
                ("role".into(), Value::str("tool")),
                ("tool_call_id".into(), Value::str("2")),
                ("content".into(), Value::str(pruned)),
            ]),
        ];
        let bd = context_breakdown(&msgs);
        assert_eq!(bd.system_tokens, 100);
        assert_eq!(bd.chat_tokens, 100);
        assert!(bd.tool_tokens > 500);
        assert_eq!(bd.prunable_count, 1);
        assert_eq!(bd.prunable_tokens, 500);
        let (sys, chat, tool) = bd.scaled_to(1_000);
        assert_eq!(sys + chat + tool, 1_000);
        assert!(tool > sys && tool > chat);
        assert_eq!(ContextBreakdown::default().scaled_to(400), (0, 400, 0));
        assert_eq!(bd.scaled_to(0), (0, 0, 0));
    }

    #[test]
    fn auto_prune_stale_tool_outputs_keeps_recent_and_spill_hints() {
        let old_big = format!(
            "HEAD_START {} TAIL_END\n(full output saved to /tmp/spill.txt)",
            "z".repeat(3000)
        );
        let recent_big = format!("RECENT_KEEP {}", "r".repeat(3000));
        let mut msgs = vec![
            Value::obj(vec![
                ("role".into(), Value::str("system")),
                ("content".into(), Value::str("sys")),
            ]),
            Value::obj(vec![
                ("role".into(), Value::str("user")),
                ("content".into(), Value::str("start")),
            ]),
            Value::obj(vec![
                ("role".into(), Value::str("assistant")),
                ("content".into(), Value::str("")),
                ("tool_calls".into(), Value::arr(vec![Value::str("t1")])),
            ]),
            Value::obj(vec![
                ("role".into(), Value::str("tool")),
                ("tool_call_id".into(), Value::str("t1")),
                ("content".into(), Value::str(old_big)),
            ]),
            Value::obj(vec![
                ("role".into(), Value::str("assistant")),
                ("content".into(), Value::str("")),
                ("tool_calls".into(), Value::arr(vec![Value::str("t2")])),
            ]),
            Value::obj(vec![
                ("role".into(), Value::str("tool")),
                ("tool_call_id".into(), Value::str("t2")),
                ("content".into(), Value::str(recent_big.clone())),
            ]),
            Value::obj(vec![
                ("role".into(), Value::str("assistant")),
                ("content".into(), Value::str("")),
                ("tool_calls".into(), Value::arr(vec![Value::str("t3")])),
            ]),
            Value::obj(vec![
                ("role".into(), Value::str("tool")),
                ("tool_call_id".into(), Value::str("t3")),
                ("content".into(), Value::str("small")),
            ]),
        ];
        let (n, saved) = auto_prune_stale_tool_outputs(&mut msgs, 2, 2400);
        assert_eq!(n, 1);
        assert!(saved > 2000);
        let pruned_txt = msgs[3].get_str("content").unwrap();
        assert!(pruned_txt.starts_with(PRUNED_PREFIX));
        assert!(pruned_txt.contains("HEAD_START"));
        assert!(pruned_txt.contains("TAIL_END"));
        assert!(pruned_txt.contains("/tmp/spill.txt"));
        assert_eq!(msgs[5].get_str("content"), Some(recent_big.as_str()));
        // Idempotent second call.
        assert_eq!(auto_prune_stale_tool_outputs(&mut msgs, 2, 2400), (0, 0));
    }

    #[test]
    fn parse_tool_args_lenient_repairs_fences_prose_and_trailing_commas() {
        let (empty, repaired) = parse_tool_args_lenient_tracked("").unwrap();
        assert!(!repaired);
        assert!(matches!(empty, Value::Obj(ref o) if o.is_empty()));

        let (strict, repaired) = parse_tool_args_lenient_tracked(r#"{"command":"ls"}"#).unwrap();
        assert!(!repaired);
        assert_eq!(strict.get_str("command"), Some("ls"));

        let (fenced, repaired) =
            parse_tool_args_lenient_tracked("```json\n{\"command\":\"pwd\",}\n```").unwrap();
        assert!(repaired);
        assert_eq!(fenced.get_str("command"), Some("pwd"));

        let with_prose = "Sure, calling tool:\n{\"arr\":[1,2,],\"s\":\"a,}\",}\n";
        let (v, repaired) = parse_tool_args_lenient_tracked(with_prose).unwrap();
        assert!(repaired);
        assert_eq!(v.get_str("s"), Some("a,}"));
        assert_eq!(v.get("arr").and_then(|a| a.as_arr()).map(|a| a.len()), Some(2));
        assert!(parse_tool_args_lenient_tracked("{\"unterminated").is_err());
        assert!(parse_tool_args_lenient("{\"unterminated").is_err());
    }
}

/// Parse tool-call JSON arguments, silently repairing common local-model slips
/// (markdown code fences, wrapper prose around `{...}`, and trailing commas
/// before `}` / `]` outside string literals).
pub fn parse_tool_args_lenient(raw: &str) -> Result<Value, String> {
    parse_tool_args_lenient_tracked(raw).map(|(v, _)| v)
}

/// Same as `parse_tool_args_lenient`, also returning `true` when repair was applied.
pub fn parse_tool_args_lenient_tracked(raw: &str) -> Result<(Value, bool), String> {
    if raw.trim().is_empty() {
        return Ok((Value::obj(vec![]), false));
    }
    let strict_err = match crate::json::parse(raw) {
        Ok(v) => return Ok((v, false)),
        Err(e) => e,
    };
    let mut s = raw.trim();
    if let Some(rest) = s.strip_prefix("```") {
        let after_lang = rest
            .split_once('\n')
            .map(|(_, body)| body)
            .unwrap_or(rest);
        if let Some(stripped) = after_lang.trim_end().strip_suffix("```") {
            s = stripped.trim();
        }
    }
    let candidate = extract_balanced_object(s).unwrap_or(s);
    let cleaned = strip_trailing_commas(candidate);
    crate::json::parse(&cleaned)
        .map(|v| (v, true))
        .map_err(|_| strict_err)
}

fn extract_balanced_object(s: &str) -> Option<&str> {
    let start = s.find('{')?;
    let bytes = s.as_bytes();
    let mut depth = 0usize;
    let mut in_str = false;
    let mut escaped = false;
    for (offset, &b) in bytes[start..].iter().enumerate() {
        if in_str {
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == b'"' {
                in_str = false;
            }
            continue;
        }
        match b {
            b'"' => in_str = true,
            b'{' => depth += 1,
            b'}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some(&s[start..=start + offset]);
                }
            }
            _ => {}
        }
    }
    None
}

fn strip_trailing_commas(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len());
    let mut in_str = false;
    let mut escaped = false;
    for i in 0..chars.len() {
        let c = chars[i];
        if in_str {
            out.push(c);
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                in_str = false;
            }
            continue;
        }
        if c == '"' {
            in_str = true;
            out.push(c);
            continue;
        }
        if c == ',' {
            let mut j = i + 1;
            while j < chars.len() && chars[j].is_whitespace() {
                j += 1;
            }
            if j < chars.len() && matches!(chars[j], '}' | ']') {
                continue;
            }
        }
        out.push(c);
    }
    out
}
