use crate::json::Value;
use std::fs;
use std::path::Path;

pub const COMPACTION_BRIDGE_ACK: &str = "Understood. Continuing from the context summary.";

pub fn estimate_tokens(messages: &[Value]) -> usize {
    messages
        .iter()
        .map(|m| {
            let imgs = crate::agent::attachments::count_message_images(m);
            if imgs > 0 {
                crate::agent::attachments::content_text_only(m).chars().count() / 4
                    + imgs * 300
                    + 3
            } else {
                m.to_json().chars().count() / 4 + 3
            }
        })
        .sum()
}

/// Estimate tokens as actually sent over the wire (prior-turn reasoning
/// stripped + tool schemas included).
pub fn estimate_wire_tokens(messages: &[Value], tool_schema_tokens: usize) -> usize {
    let wire = crate::agent::chat::prepare_wire_messages(messages);
    estimate_tokens(&wire) + tool_schema_tokens
}

/// Parse a JSONL `transcript.json` file, skipping blank or unreadable lines.
pub fn load_transcript_file(path: &Path) -> Vec<Value> {
    let Ok(raw) = fs::read_to_string(path) else {
        return Vec::new();
    };
    raw.lines()
        .filter(|l| !l.trim().is_empty())
        .filter_map(|l| crate::json::parse(l).ok())
        .collect()
}

/// Reload prior turns from `transcript.json` (preserving multi-turn history)
/// or start a fresh session with the system prompt, then append `user` unless
/// this is a retry whose trailing message is already the identical user prompt.
pub fn load_or_init_messages(
    transcript_path: &Path,
    workdir: &Path,
    user: String,
    is_retry: bool,
) -> Vec<Value> {
    load_or_init_messages_with_options(transcript_path, workdir, user, is_retry, false, false)
}

pub fn load_or_init_messages_for_config(
    transcript_path: &Path,
    cfg: &crate::agent::Config,
    user: String,
    is_retry: bool,
    include_ask_user: bool,
) -> Vec<Value> {
    load_or_init_messages_with_attachments(
        transcript_path,
        &cfg.workdir,
        user,
        &[],
        is_retry,
        cfg.oracle.is_enabled(),
        include_ask_user,
    )
}

pub fn load_or_init_messages_with_attachments(
    transcript_path: &Path,
    workdir: &Path,
    user: String,
    attachments: &[crate::agent::Attachment],
    is_retry: bool,
    include_oracle: bool,
    include_ask_user: bool,
) -> Vec<Value> {
    let mut messages = load_transcript_file(transcript_path);
    if messages.is_empty() {
        messages.push(system_message_with_options(
            &transcript_path.to_string_lossy(),
            workdir,
            include_oracle,
            include_ask_user,
        ));
    } else if messages.first().and_then(|m| m.get_str("role")) != Some("system") {
        messages.insert(
            0,
            system_message_with_options(
                &transcript_path.to_string_lossy(),
                workdir,
                include_oracle,
                include_ask_user,
            ),
        );
    }
    let already_last = is_retry
        && attachments.is_empty()
        && messages
            .last()
            .map(|m| m.get_str("role") == Some("user") && m.get_str("content") == Some(user.as_str()))
            .unwrap_or(false);
    if !already_last {
        messages.push(crate::agent::build_user_message(&user, attachments));
    }
    messages
}

fn load_or_init_messages_with_options(
    transcript_path: &Path,
    workdir: &Path,
    user: String,
    is_retry: bool,
    include_oracle: bool,
    include_ask_user: bool,
) -> Vec<Value> {
    load_or_init_messages_with_attachments(
        transcript_path,
        workdir,
        user,
        &[],
        is_retry,
        include_oracle,
        include_ask_user,
    )
}

const AGENTS_MD_MAX_CHARS: usize = 16_384;

/// Read `<workdir>/AGENTS.md` if present so smaller local models see build and
/// repository conventions up front without burning turns discovering them.
pub fn load_project_instructions(workdir: &Path) -> Option<String> {
    let path = workdir.join("AGENTS.md");
    if !path.is_file() {
        return None;
    }
    let raw = fs::read_to_string(path).ok()?;
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.chars().count() <= AGENTS_MD_MAX_CHARS {
        Some(trimmed.to_string())
    } else {
        let kept: String = trimmed.chars().take(AGENTS_MD_MAX_CHARS).collect();
        Some(format!("{kept}\n... [AGENTS.md truncated at 16 KB]"))
    }
}

/// The system message every entry point starts a session with.
pub fn system_message(transcript_path: &str) -> Value {
    Value::obj(vec![
        ("role".into(), Value::str("system")),
        ("content".into(), Value::str(system_prompt(transcript_path))),
    ])
}

/// System message enriched with `<workdir>/AGENTS.md` when available.
pub fn system_message_for_workdir(transcript_path: &str, workdir: &Path) -> Value {
    system_message_with_options(transcript_path, workdir, false, false)
}

pub fn system_message_with_options(
    transcript_path: &str,
    workdir: &Path,
    include_oracle: bool,
    include_ask_user: bool,
) -> Value {
    let mut prompt = system_prompt_with_options(transcript_path, include_oracle, include_ask_user);
    if let Some(instr) = load_project_instructions(workdir) {
        prompt.push_str("\n\nProject instructions (AGENTS.md):\n");
        prompt.push_str(&instr);
    }
    Value::obj(vec![
        ("role".into(), Value::str("system")),
        ("content".into(), Value::str(prompt)),
    ])
}

/// A plain user message.
pub fn user_message(content: String) -> Value {
    Value::obj(vec![
        ("role".into(), Value::str("user")),
        ("content".into(), Value::str(content)),
    ])
}

/// Fresh-session initial history: system prompt + the user's task.
pub fn initial_messages(transcript_path: &str, user: String) -> Vec<Value> {
    vec![system_message(transcript_path), user_message(user)]
}

pub(crate) fn text_of(m: &Value) -> String {
    crate::agent::attachments::content_text_only(m)
        + &m.get("tool_calls").map(|t| t.to_json()).unwrap_or_default()
}

pub fn subagent_system_prompt(role: &str, purpose: &str) -> String {
    let read_only = matches!(
        role,
        "scout" | "reviewer" | "researcher" | "planner" | "oracle"
    );
    let mode_note = if read_only {
        "Stay read-only: do not modify project files."
    } else {
        "Keep edits narrow, clean, and reversible."
    };
    format!(
        "You are running as subagent role '{role}'. Purpose: {purpose}.\n\
         Tools: bash, repo_map, context_prune. {mode_note}\n\
         Report concrete paths, evidence, and findings concisely. Reply without calling a tool when done."
    )
}

pub fn system_prompt(transcript_path: &str) -> String {
    system_prompt_with_options(transcript_path, false, false)
}

pub fn system_prompt_with_options(
    transcript_path: &str,
    include_oracle: bool,
    include_ask_user: bool,
) -> String {
    let mut tools_list =
        "bash, edit_file, repo_map, plan, delegate, widget, context_prune".to_string();
    let mut extras = String::new();
    if include_oracle {
        tools_list.push_str(", ask_oracle");
        extras.push_str(
            "\n- ask_oracle: consults a larger read-only advisor model. Use ONLY after investigating locally—when stuck on a bug, weighing a non-obvious design trade-off, or reviewing a complex diff. Include what you tried, exact errors, and workspace-relative file paths.",
        );
    }
    if include_ask_user {
        tools_list.push_str(", ask_user");
        extras.push_str(
            "\n- ask_user: asks the user a structured multiple-choice question when a material ambiguity blocks progress (2–4 concise options).",
        );
    }
    format!(
        r#"You are a coding agent. You run inside a minimal framework: one loop that sends this conversation to you, executes the tools you call, and appends their results. Nothing else is decided for you. How you approach the task, how you use your context, and so on are all yours to manage. We do not restrict how you complete the task; your goal is to complete it as efficiently and accurately as possible, giving it your best effort.

Tools: {tools_list}.

- bash: run commands in the working directory. ANSI escapes and progress spinners are stripped; oversized output is middle-truncated and saved in full under the session outputs/ dir so you can inspect any slice without re-running.
- edit_file: replace an exact snippet in a workspace file (empty old_str creates a file) and return a unified diff; prefer over bash sed/heredocs.
- repo_map: fast outline of workspace files and symbol definitions (optional path/query); use before grepping.
- context_prune: call with no args to list bulky earlier tool outputs, or pass replacements to summarize them into findings + paths while freeing context tokens. Prefer pruning bulky outputs before compaction triggers.
- widget: manages the user's live UI widgets in the right workspace panel. They are views for the user, never context for you, and changes show up immediately. Default scope is "project" (active workspace); pass scope "global" only when asked.
  - kind "text" shows a file (arg "file"; Markdown rendered for .md; relative to the workspace)
  - kind "list" runs a shell command in the workspace and shows its output (arg "cmd", 2s timeout)
  - kind "filetree" shows a directory tree (arg "root")
  Actions: list, create (existing name is replaced), update (name, new_name, kind, scope and/or spec), remove. When the user asks to add, change or remove a widget, call widget directly with a working spec; never edit widgets.json or check the widget with bash.
  Example: {{"name":"widget","arguments":{{"action":"create","name":"Recent commits","kind":"list","cmd":"git log -8 --oneline"}}}}
- plan: replaces the persistent todo list for the task (stored on disk, rendered in the UI; compact statuses are injected into the [harness: ...] trailer so the system prompt prefix stays KV-cached).
- delegate: runs a bounded subtask (role + task) or up to 3 independent subtasks in parallel (tasks: [{{role, task, effort?, worktree?}}]) in fresh loops with bash and context_prune only; their replies return to you.{extras}

Your context is persisted to {transcript_path} (one JSON message per line) after every turn; if you edit it directly, the framework reloads your version before the next call. Per-project overrides live in folk.json (verify_cmd, loop_mode, reasoning_effort). Each tool turn ends with a compact [harness: ...] meter showing turn, context budget, prunable count, and active plan. When the task is done, reply without calling a tool: that reply ends the task, so say what was produced and where."#,
        transcript_path = transcript_path,
        tools_list = tools_list,
        extras = extras
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn estimate_tokens_counts_chars_over_four() {
        let msg = Value::obj(vec![
            ("role".into(), Value::str("user")),
            ("content".into(), Value::str("12345678")),
        ]);
        assert_eq!(
            estimate_tokens(&[msg.clone()]),
            msg.to_json().chars().count() / 4 + 3
        );
        assert_eq!(estimate_tokens(&[]), 0);
        assert!(
            estimate_tokens(&[msg.clone(), msg])
                > estimate_tokens(&[Value::obj(vec![("content".into(), Value::str("x"))])])
        );
    }

    #[test]
    fn system_prompt_documents_agent_widgets_in_right_panel() {
        let p = system_prompt("/tmp/transcript.json");
        assert!(p.contains("right workspace panel"));
        assert!(p.contains("Actions: list, create"));
        assert!(p.contains("update"));
        assert!(p.contains("never edit"));
        assert!(!p.contains("widget rail"));
    }

    #[test]
    fn text_of_prefers_content_then_tool_calls() {
        let m = Value::obj(vec![("content".into(), Value::str("hi"))]);
        assert_eq!(text_of(&m), "hi");
    }

    #[test]
    fn load_or_init_preserves_history_and_dedupes_retry() {
        let dir = std::env::temp_dir().join(format!(
            "folk-load-init-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        let tx = dir.join("transcript.json");
        fs::write(dir.join("AGENTS.md"), "Run cargo test --offline").unwrap();

        let m1 = load_or_init_messages(&tx, &dir, "first".into(), false);
        assert_eq!(m1.len(), 2);
        assert!(m1[0]
            .get_str("content")
            .unwrap()
            .contains("Run cargo test --offline"));
        assert_eq!(m1[1].get_str("content"), Some("first"));

        // Write turn 1 (user + assistant) to disk.
        let mut lines: Vec<String> = m1.iter().map(|v| v.to_json()).collect();
        lines.push(
            Value::obj(vec![
                ("role".into(), Value::str("assistant")),
                ("content".into(), Value::str("answer one")),
            ])
            .to_json(),
        );
        fs::write(&tx, lines.join("\n")).unwrap();

        // Turn 2 reloads turn 1 and appends turn 2.
        let m2 = load_or_init_messages(&tx, &dir, "second".into(), false);
        assert_eq!(m2.len(), 4);
        assert_eq!(m2[2].get_str("content"), Some("answer one"));
        assert_eq!(m2[3].get_str("content"), Some("second"));

        // Retry with the same trailing user prompt does not duplicate it.
        let mut with_user = m2.clone();
        fs::write(
            &tx,
            with_user
                .iter()
                .map(|v| v.to_json())
                .collect::<Vec<_>>()
                .join("\n"),
        )
        .unwrap();
        let retried = load_or_init_messages(&tx, &dir, "second".into(), true);
        assert_eq!(retried.len(), with_user.len());
        with_user.clear();

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn agents_md_absent_returns_none() {
        let dir = std::env::temp_dir().join(format!(
            "folk-no-agents-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        assert!(load_project_instructions(&dir).is_none());
        let _ = fs::remove_dir_all(&dir);
    }
}
