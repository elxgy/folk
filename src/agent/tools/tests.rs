use super::context::PRUNED_PREFIX;
use super::widgets::apply_widget_action_for_project;
use super::*;
use crate::json::Value;

#[test]
fn widget_create_update_remove_roundtrip() {
    let mut list = Vec::new();
    let (m, d) = apply_widget_action_for_project(
        &mut list,
        &crate::json::parse(
            r#"{"action":"create","name":"Recent commits","kind":"list","cmd":"git log -5 --oneline"}"#,
        )
        .unwrap(),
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
        &crate::json::parse(
            r#"{"action":"update","name":"Recent commits","cmd":"git log -12 --oneline"}"#,
        )
        .unwrap(),
        Some("/proj-b"),
    );
    assert_eq!(m, "widget updated: recent-commits (list)");
    assert!(d);
    assert_eq!(list[0].get_str("cmd"), Some("git log -12 --oneline"));
    assert_eq!(list[0].get_str("project"), Some("/proj-a"));

    // explicit scope change to global makes it visible everywhere
    let (m, d) = apply_widget_action_for_project(
        &mut list,
        &crate::json::parse(
            r#"{"action":"update","name":"recent-commits","new_name":"README","kind":"text","file":"README.md","scope":"global"}"#,
        )
        .unwrap(),
        Some("/proj-a"),
    );
    assert_eq!(m, "widget updated: recent-commits → readme (text)", "{m}");
    assert!(d);
    assert_eq!(widgets_for_project(&list, "/proj-b").len(), 1);

    let (m, _) = apply_widget_action_for_project(
        &mut list,
        &crate::json::parse(r#"{"action":"list"}"#).unwrap(),
        None,
    );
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
    let (m, _) = apply_widget_action_for_project(
        &mut list,
        &crate::json::parse(r#"{"action":"remove","name":"nope"}"#).unwrap(),
        None,
    );
    assert!(m.starts_with("error: no widget named nope"), "{m}");

    let (m, d) = apply_widget_action_for_project(
        &mut list,
        &crate::json::parse(r#"{"action":"remove","name":"README"}"#).unwrap(),
        None,
    );
    assert_eq!(m, "widget removed: readme");
    assert!(d);
    assert!(list.is_empty());
}

#[test]
fn widget_inspect_returns_saved_definitions_for_legacy_and_native_kinds() {
    let mut list = vec![
        crate::json::parse(
            r#"{"id":"legacy-list","name":"Legacy list","kind":"list","project":"/workspace","cmd":"printf provider-output"}"#,
        )
        .unwrap(),
        crate::json::parse(
            r#"{"id":"legacy-text","name":"Legacy text","kind":"text","project":"/workspace","file":"README.md"}"#,
        )
        .unwrap(),
        crate::json::parse(
            r#"{"id":"legacy-tree","name":"Legacy tree","kind":"filetree","project":"/workspace","root":"src"}"#,
        )
        .unwrap(),
        crate::json::parse(
            r#"{"id":"native-ui","name":"Native UI","kind":"ui","project":"/workspace","view":{"version":1,"type":"text","text":"saved definition"},"cmd":"printf ui-provider-output"}"#,
        )
        .unwrap(),
    ];

    for (id, kind) in [
        ("legacy-list", "list"),
        ("legacy-text", "text"),
        ("legacy-tree", "filetree"),
        ("native-ui", "ui"),
    ] {
        let (definition, dirty) = apply_widget_action_for_project(
            &mut list,
            &crate::json::parse(&format!(r#"{{"action":"inspect","name":"{id}"}}"#)).unwrap(),
            Some("/workspace"),
        );
        assert!(!dirty);
        let definition = crate::json::parse(&definition).unwrap();
        assert_eq!(definition.get_str("id"), Some(id));
        assert_eq!(definition.get_str("kind"), Some(kind));
        assert_ne!(definition.get_str("cmd"), Some("provider-output"));
    }
}

#[test]
fn widget_list_and_inspect_respect_project_visibility_without_changing_legacy_mutation() {
    let mut list = vec![
        crate::json::parse(
            r#"{"id":"global-note","name":"Global note","kind":"text","file":"global.md"}"#,
        )
        .unwrap(),
        crate::json::parse(
            r#"{"id":"current-list","name":"Current list","kind":"list","project":"/workspace","cmd":"git status --short"}"#,
        )
        .unwrap(),
        crate::json::parse(
            r#"{"id":"other-tree","name":"Other tree","kind":"filetree","project":"/other","root":"."}"#,
        )
        .unwrap(),
    ];

    let (project_list, _) = apply_widget_action_for_project(
        &mut list,
        &crate::json::parse(r#"{"action":"list"}"#).unwrap(),
        Some("/workspace"),
    );
    assert!(project_list.contains("global-note"), "{project_list}");
    assert!(project_list.contains("current-list"), "{project_list}");
    assert!(!project_list.contains("other-tree"), "{project_list}");

    let (all_list, _) = apply_widget_action_for_project(
        &mut list,
        &crate::json::parse(r#"{"action":"list"}"#).unwrap(),
        None,
    );
    assert!(all_list.contains("global-note"), "{all_list}");
    assert!(all_list.contains("current-list"), "{all_list}");
    assert!(all_list.contains("other-tree"), "{all_list}");

    let (hidden, _) = apply_widget_action_for_project(
        &mut list,
        &crate::json::parse(r#"{"action":"inspect","name":"other-tree"}"#).unwrap(),
        Some("/workspace"),
    );
    assert!(
        hidden.starts_with("error: no visible widget named other-tree"),
        "{hidden}"
    );

    let (updated, dirty) = apply_widget_action_for_project(
        &mut list,
        &crate::json::parse(r#"{"action":"update","name":"other-tree","root":"src"}"#).unwrap(),
        None,
    );
    assert_eq!(updated, "widget updated: other-tree (filetree)");
    assert!(dirty);
    assert_eq!(list[2].get_str("root"), Some("src"));

    let (removed, dirty) = apply_widget_action_for_project(
        &mut list,
        &crate::json::parse(r#"{"action":"remove","name":"other-tree"}"#).unwrap(),
        None,
    );
    assert_eq!(removed, "widget removed: other-tree");
    assert!(dirty);
}

#[test]
fn widget_create_validation() {
    let mut list = Vec::new();
    let (m, d) = apply_widget_action_for_project(
        &mut list,
        &crate::json::parse(r#"{"action":"create","name":"Notes","kind":"text"}"#).unwrap(),
        None,
    );
    assert_eq!(m, "error: kind text needs file");
    assert!(!d);
    let (m, _) = apply_widget_action_for_project(
        &mut list,
        &crate::json::parse(
            r#"{"action":"create","name":"Notes","kind":"text","file":"notes.md"}"#,
        )
        .unwrap(),
        None,
    );
    assert!(m.starts_with("widget created"));
    let (m, _) = apply_widget_action_for_project(
        &mut list,
        &crate::json::parse(
            r#"{"action":"create","name":"Notes","kind":"text","file":"other.md"}"#,
        )
        .unwrap(),
        None,
    );
    assert!(m.starts_with("widget created"));
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].get_str("file"), Some("other.md"));
}

#[test]
fn widget_create_can_reject_existing_id_without_replacing_definition() {
    let mut list = vec![
        crate::json::parse(
            r#"{"id":"system","name":"System","kind":"ui","project":"/workspace","view":{"version":1,"type":"text","text":"existing"},"cmd":"existing-provider"}"#,
        )
        .unwrap(),
    ];
    let (message, changed) = apply_widget_action_for_project(
        &mut list,
        &crate::json::parse(
            r#"{"action":"create","name":"System","kind":"ui","view":{"version":1,"type":"text","text":"replacement"},"replace_existing":false}"#,
        )
        .unwrap(),
        Some("/workspace"),
    );
    assert_eq!(message, "error: widget system already exists");
    assert!(!changed);
    assert_eq!(list[0].get_str("cmd"), Some("existing-provider"));
    assert_eq!(
        list[0].get("view").unwrap().get_str("text"),
        Some("existing")
    );
}

#[test]
fn ui_widget_create_update_switches_layout_sources_and_clears_provider() {
    let mut list = Vec::new();
    let (message, changed) = apply_widget_action_for_project(
        &mut list,
        &crate::json::parse(
            r#"{"action":"create","name":"System","kind":"ui","view":{"version":1,"type":"text","text":"Load {{cpu.load}}"},"cmd":"python metrics.py","refresh_secs":30}"#,
        )
        .unwrap(),
        Some("/workspace"),
    );
    assert_eq!(message, "widget created: system (ui)");
    assert!(changed);
    assert!(list[0].get("view").is_some());
    assert!(list[0].get("file").is_none());
    assert_eq!(list[0].get_num("refresh_secs"), Some(30.0));

    let (message, changed) = apply_widget_action_for_project(
        &mut list,
        &crate::json::parse(
            r#"{"action":"update","name":"System","file":".folk/widgets/system.json","cmd":"","refresh_secs":0}"#,
        )
        .unwrap(),
        Some("/workspace"),
    );
    assert_eq!(message, "widget updated: system (ui)");
    assert!(changed);
    assert!(list[0].get("view").is_none());
    assert_eq!(list[0].get_str("file"), Some(".folk/widgets/system.json"));
    assert_eq!(list[0].get_str("cmd"), Some(""));
    assert_eq!(list[0].get_num("refresh_secs"), Some(0.0));

    let (message, changed) = apply_widget_action_for_project(
        &mut list,
        &crate::json::parse(
            r#"{"action":"update","name":"System","view":{"version":1,"type":"progress","value":42}}"#,
        )
        .unwrap(),
        Some("/workspace"),
    );
    assert_eq!(message, "widget updated: system (ui)");
    assert!(changed);
    assert!(list[0].get("file").is_none());
    assert_eq!(list[0].get_str("cmd"), Some(""));
    assert_eq!(list[0].get_num("refresh_secs"), Some(0.0));
}

#[test]
fn ui_widget_rejects_missing_or_unsafe_layout_sources() {
    let mut list = Vec::new();
    for args in [
        r#"{"action":"create","name":"No layout","kind":"ui"}"#,
        r#"{"action":"create","name":"Both","kind":"ui","view":{"version":1,"type":"text","text":"ok"},"file":"view.json"}"#,
        r#"{"action":"create","name":"Outside","kind":"ui","file":"../view.json"}"#,
        r#"{"action":"create","name":"Bad refresh","kind":"ui","view":{"version":1,"type":"text","text":"ok"},"refresh_secs":1.5}"#,
    ] {
        let (message, changed) = apply_widget_action_for_project(
            &mut list,
            &crate::json::parse(args).unwrap(),
            Some("/workspace"),
        );
        assert!(message.starts_with("error:"), "{message}");
        assert!(!changed);
    }
    assert!(list.is_empty());
}

#[test]
fn global_widget_normalizes_home_paths_and_resolves_across_workspaces() {
    let mut list = Vec::new();
    let (msg, dirty) = apply_widget_action_for_project(
        &mut list,
        &crate::json::parse(
            r#"{"action":"create","name":"System Monitor","kind":"ui","scope":"global","file":"~/.folk/widgets/system-gauges.json"}"#,
        )
        .unwrap(),
        Some("/any/project"),
    );
    assert_eq!(msg, "widget created: system-monitor (ui)");
    assert!(dirty);
    assert_eq!(list[0].get_str("project"), Some(""));
    assert_eq!(
        list[0].get_str("file"),
        Some(".folk/widgets/system-gauges.json")
    );

    // Rejects paths escaping folk_home even for global widgets.
    let (err_msg, err_dirty) = apply_widget_action_for_project(
        &mut list,
        &crate::json::parse(
            r#"{"action":"create","name":"Escape","kind":"ui","scope":"global","file":"~/.folk/../../etc/passwd.json"}"#,
        )
        .unwrap(),
        Some("/any/project"),
    );
    assert!(err_msg.starts_with("error:"), "{err_msg}");
    assert!(!err_dirty);

    // Resolution checks ~/.folk/widgets first and falls back to active workspace.
    let ws = std::env::temp_dir().join(format!("folk-gw-ws-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&ws);
    std::fs::create_dir_all(&ws).unwrap();
    std::fs::write(ws.join("README.md"), "# Project readme").unwrap();
    let gdir = global_widgets_dir();
    std::fs::create_dir_all(&gdir).unwrap();
    let gfile = gdir.join("test-global-gauge.json");
    std::fs::write(&gfile, r#"{"version":1,"type":"text","text":"ok"}"#).unwrap();

    let resolved_global =
        resolve_widget_asset_file(&ws, true, ".folk/widgets/test-global-gauge.json").unwrap();
    assert_eq!(resolved_global, gfile.canonicalize().unwrap());
    let resolved_fallback = resolve_widget_asset_file(&ws, true, "README.md").unwrap();
    assert_eq!(
        resolved_fallback,
        ws.join("README.md").canonicalize().unwrap()
    );
    assert!(resolve_widget_asset_file(&ws, false, ".folk/widgets/test-global-gauge.json").is_err());

    let _ = std::fs::remove_file(&gfile);
    let _ = std::fs::remove_dir_all(&ws);
}

#[test]
fn context_prune_lists_and_replaces_with_spill_hint() {
    let big = format!(
        "HEADER\n{}\n... [omitted 9000 chars; full output saved to /tmp/out.txt] ...\nFOOTER",
        "a".repeat(2000)
    );
    let mut msgs = vec![
        Value::obj(vec![
            ("role".into(), Value::str("system")),
            ("content".into(), Value::str("sys")),
        ]),
        Value::obj(vec![
            ("role".into(), Value::str("user")),
            ("content".into(), Value::str("task")),
        ]),
        Value::obj(vec![
            ("role".into(), Value::str("tool")),
            ("tool_call_id".into(), Value::str("1")),
            ("content".into(), Value::str(big)),
        ]),
        Value::obj(vec![
            ("role".into(), Value::str("assistant")),
            ("content".into(), Value::str("ok")),
        ]),
    ];
    let (listing, pruned) = handle_context_prune(&mut msgs, &Value::obj(vec![]), 3, None);
    assert!(!pruned);
    assert!(listing.contains("obs-1"), "got: {listing}");
    let args = crate::json::parse(
        r#"{"replacements":[{"id":"obs-1","summary":"Found HEADER and FOOTER."}]}"#,
    )
    .unwrap();
    let (res, pruned) = handle_context_prune(&mut msgs, &args, 3, None);
    assert!(pruned);
    assert!(res.contains("pruned 1"));
    let new_content = msgs[2].get_str("content").unwrap();
    assert!(new_content.starts_with(PRUNED_PREFIX));
    assert!(new_content.contains("Found HEADER and FOOTER."));
    assert!(new_content.contains("/tmp/out.txt"));
    // already pruned observation no longer appears
    let (listing2, _) = handle_context_prune(&mut msgs, &Value::obj(vec![]), 3, None);
    assert_eq!(listing2, "No large tool outputs to prune.");
}

#[test]
fn context_prune_ids_survive_message_shift_and_reject_drifted_indices() {
    let big_a = format!(
        "ALPHA\n{}\n[full extracted content (5000 chars) saved to /tmp/web.md]",
        "a".repeat(2000)
    );
    let big_b = format!("BETA\n{}", "b".repeat(2000));
    let mut msgs = vec![
        Value::obj(vec![
            ("role".into(), Value::str("system")),
            ("content".into(), Value::str("sys")),
        ]),
        Value::obj(vec![
            ("role".into(), Value::str("tool")),
            ("tool_call_id".into(), Value::str("call_alpha")),
            ("content".into(), Value::str(big_a)),
        ]),
        Value::obj(vec![
            ("role".into(), Value::str("tool")),
            ("tool_call_id".into(), Value::str("call_beta")),
            ("content".into(), Value::str(big_b)),
        ]),
    ];
    let (listing, _) = handle_context_prune(&mut msgs, &Value::obj(vec![]), 3, None);
    assert!(listing.contains("obs-call_alpha"), "got: {listing}");
    assert!(listing.contains("obs-call_beta"), "got: {listing}");

    // Simulate compaction/history shift inserting a summary message at index 1!
    msgs.insert(
        1,
        Value::obj(vec![
            ("role".into(), Value::str("user")),
            ("content".into(), Value::str("compaction summary")),
        ]),
    );
    // Old raw index obs-2 now points at call_alpha instead of call_beta — must be rejected!
    let bad = crate::json::parse(r#"{"replacements":[{"id":"obs-2","summary":"wrong target"}]}"#)
        .unwrap();
    let (bad_res, bad_ok) = handle_context_prune(&mut msgs, &bad, 4, None);
    assert!(!bad_ok, "drifted raw index must not prune: {bad_res}");
    assert!(msgs[2].get_str("content").unwrap().contains("ALPHA"));
    assert!(msgs[3].get_str("content").unwrap().contains("BETA"));

    // Stable obs-call_alpha STILL hits the exact right message (now at index 2) and keeps web spill hint!
    let good = crate::json::parse(
        r#"{"replacements":[{"id":"obs-call_alpha","summary":"Alpha web notes."}]}"#,
    )
    .unwrap();
    let (good_res, good_ok) = handle_context_prune(&mut msgs, &good, 4, None);
    assert!(good_ok, "{good_res}");
    let alpha_now = msgs[2].get_str("content").unwrap();
    assert!(alpha_now.starts_with(PRUNED_PREFIX));
    assert!(alpha_now.contains("Alpha web notes."));
    assert!(alpha_now.contains("/tmp/web.md"));
    assert!(msgs[3].get_str("content").unwrap().contains("BETA"));
}

#[test]
fn context_breakdown_separates_roles_counts_prunable_and_scales_sum() {
    let big = "x".repeat(2400);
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
            ("reasoning_content".into(), Value::str("r".repeat(600))),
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
        Value::obj(vec![
            ("role".into(), Value::str("user")),
            ("content".into(), Value::str("follow up")),
        ]),
        Value::obj(vec![
            ("role".into(), Value::str("assistant")),
            ("content".into(), Value::str("done")),
        ]),
    ];
    let bd = context_breakdown(&msgs);
    assert!(bd.system_tokens >= 100);
    assert!(bd.chat_tokens >= 100);
    assert!(bd.tool_tokens >= 600);
    assert!(bd.reasoning_tokens >= 150);
    assert_eq!(bd.prunable_count, 1);
    assert!(bd.prunable_tokens > 300 && bd.prunable_tokens < bd.tool_tokens);
    let (sys, chat, tool, reas) = bd.scaled_to_4(1_000);
    assert_eq!(sys + chat + tool + reas, 1_000);
    assert!(tool > sys && tool > chat && reas > 0);
    let (s3, c3, t3) = bd.scaled_to(1_000);
    assert_eq!(s3 + c3 + t3, 1_000);
    let rec = bd.scaled_reclaimable(1_000);
    assert!(rec > 0 && rec <= tool);
    assert_eq!(ContextBreakdown::default().scaled_to(400), (0, 400, 0));
    assert_eq!(bd.scaled_to(0), (0, 0, 0));
}

#[test]
fn smart_prune_dedupes_reads_reduces_passing_tests_preserves_unresolved_errors_and_archives() {
    fn tool_call_msg(id: &str, name: &str, args: &str) -> Value {
        Value::obj(vec![
            ("role".into(), Value::str("assistant")),
            ("content".into(), Value::str("")),
            (
                "tool_calls".into(),
                Value::arr(vec![Value::obj(vec![
                    ("id".into(), Value::str(id)),
                    ("type".into(), Value::str("function")),
                    (
                        "function".into(),
                        Value::obj(vec![
                            ("name".into(), Value::str(name)),
                            ("arguments".into(), Value::str(args)),
                        ]),
                    ),
                ])]),
            ),
        ])
    }
    fn tool_res(id: &str, content: &str) -> Value {
        Value::obj(vec![
            ("role".into(), Value::str("tool")),
            ("tool_call_id".into(), Value::str(id)),
            ("content".into(), Value::str(content)),
        ])
    }

    let sd = std::env::temp_dir().join(format!("folk-smart-prune-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&sd);
    std::fs::create_dir_all(&sd).unwrap();

    let file_v1 = format!("// old version\n{}", "fn old_line() {}\n".repeat(80));
    let file_v2 = format!("// latest version\n{}", "fn new_line() {}\n".repeat(80));
    let passing_test_log = format!(
        "exit code: 0\nrunning 42 tests\n{}\ntest result: ok. 42 passed; 0 failed; 0 ignored; finished in 0.42s\n",
        "test suite::case_ok ... ok\n".repeat(60)
    );
    let unresolved_err = format!(
        "exit code: 101\nerror[E0308]: mismatched types\n --> src/main.rs:42:9\n{}",
        "note: detail line\n".repeat(120)
    );
    let web_search_out = format!(
        "1. Rust Docs — Context Management\nhttps://doc.rust-lang.org/std/\n{}\n2. GPUI Guide\nhttps://gpui.rs/docs\n{}",
        "verbose snippet text ".repeat(50),
        "more verbose snippet text ".repeat(50)
    );
    let subagent_out = format!(
        "=== [1] worker ===\nImplemented parser cleanup in src/parser.rs:88.\n\n[worktree kept: /tmp/wt-1]\nstatus:\n M src/parser.rs\ndiff:\n{}",
        "+added line in diff\n".repeat(150)
    );
    let edit_diff = format!(
        "--- a/src/lib.rs\n+++ b/src/lib.rs\n@@ -1,3 +1,3 @@\n{}",
        "+pub fn kept_edit() {}\n".repeat(30)
    );

    let mut msgs = vec![
        Value::obj(vec![
            ("role".into(), Value::str("system")),
            ("content".into(), Value::str("sys")),
        ]),
        Value::obj(vec![
            ("role".into(), Value::str("user")),
            (
                "content".into(),
                Value::str("Original user goal: fix context"),
            ),
        ]),
        // Repeated read #1 (superseded by #2)
        tool_call_msg("r1", "bash", r#"{"command":"cat src/lib.rs"}"#),
        tool_res("r1", &file_v1),
        // Passing test log (should reduce to summary)
        tool_call_msg("t1", "bash", r#"{"command":"cargo test"}"#),
        tool_res("t1", &passing_test_log),
        // Unresolved error (MUST be preserved in Soft pass!)
        tool_call_msg("e1", "bash", r#"{"command":"cargo check"}"#),
        tool_res("e1", &unresolved_err),
        // Historical web search (compressed in Aggressive, keeping URLs)
        tool_call_msg("ws1", "web_search", r#"{"query":"rust context"}"#),
        tool_res("ws1", &web_search_out),
        // Completed subagent (compressed in Aggressive, keeping conclusion + worktree)
        tool_call_msg("d1", "delegate", r#"{"role":"worker","task":"audit"}"#),
        tool_res("d1", &subagent_out),
        // Recent edit (MUST be preserved in Soft pass!)
        tool_call_msg("ed1", "edit_file", r#"{"path":"src/lib.rs"}"#),
        tool_res("ed1", &edit_diff),
        // Repeated read #2 (latest version — MUST be preserved!)
        tool_call_msg("r2", "bash", r#"{"command":"cat src/lib.rs"}"#),
        tool_res("r2", &file_v2),
        // Follow-up turns so earlier tools are outside the 4-turn soft recency guard
        tool_call_msg("n1", "bash", r#"{"command":"echo 1"}"#),
        tool_res("n1", "exit code: 0\n1"),
        tool_call_msg("n2", "bash", r#"{"command":"echo 2"}"#),
        tool_res("n2", "exit code: 0\n2"),
        tool_call_msg("n3", "bash", r#"{"command":"echo 3"}"#),
        tool_res("n3", "exit code: 0\n3"),
        tool_call_msg("n4", "bash", r#"{"command":"echo 4"}"#),
        tool_res("n4", "exit code: 0\n4"),
    ];

    // 1. Soft pass (60–75%): dedupes r1, reduces passing t1, preserves unresolved e1, edit ed1, latest r2!
    let soft = smart_prune_messages(&mut msgs, PruneLevel::Soft, Some(&sd));
    assert!(soft.repeated_reads >= 1, "expected r1 deduped: {soft:?}");
    assert!(soft.reduced_test_logs >= 1, "expected t1 reduced: {soft:?}");
    assert!(
        soft.archived_count >= 2,
        "expected archived full outputs: {soft:?}"
    );

    let r1_after = msgs[3].get_str("content").unwrap();
    assert!(r1_after.starts_with(PRUNED_PREFIX));
    assert!(r1_after.contains("Superseded by a later read"));
    assert!(r1_after.contains("full output saved to "));
    // Verify the archived file actually exists with full content!
    let archived_path = r1_after
        .split("full output saved to ")
        .nth(1)
        .unwrap()
        .trim_end_matches(')');
    assert_eq!(std::fs::read_to_string(archived_path).unwrap(), file_v1);

    let t1_after = msgs[5].get_str("content").unwrap();
    assert!(t1_after.starts_with(PRUNED_PREFIX));
    assert!(t1_after.contains("test result: ok. 42 passed"));

    // Unresolved error, recent edit, and latest read MUST remain untouched in Soft!
    assert_eq!(msgs[7].get_str("content"), Some(unresolved_err.as_str()));
    assert_eq!(msgs[13].get_str("content"), Some(edit_diff.as_str()));
    assert_eq!(msgs[15].get_str("content"), Some(file_v2.as_str()));

    // 2. Aggressive pass (75–85%): compresses historical web_search & subagent while keeping URLs & conclusions.
    let agg = smart_prune_messages(&mut msgs, PruneLevel::Aggressive, Some(&sd));
    assert!(
        agg.pruned_count >= 2,
        "expected web_search + delegate pruned: {agg:?}"
    );
    let ws_after = msgs[9].get_str("content").unwrap();
    assert!(ws_after.starts_with(PRUNED_PREFIX));
    assert!(ws_after.contains("https://doc.rust-lang.org/std/"));
    assert!(ws_after.contains("https://gpui.rs/docs"));

    let del_after = msgs[11].get_str("content").unwrap();
    assert!(del_after.starts_with(PRUNED_PREFIX));
    assert!(del_after.contains("Implemented parser cleanup in src/parser.rs:88."));
    assert!(del_after.contains("[worktree kept: /tmp/wt-1]"));
    assert!(!del_after.contains("+added line in diff"));

    // Latest file read STILL preserved!
    assert_eq!(msgs[15].get_str("content"), Some(file_v2.as_str()));

    let _ = std::fs::remove_dir_all(&sd);
}

#[test]
fn smart_prune_keeps_distinct_file_ranges_and_unresolved_package_failures() {
    fn call(id: &str, command: &str) -> Value {
        Value::obj(vec![
            ("role".into(), Value::str("assistant")),
            (
                "tool_calls".into(),
                Value::arr(vec![Value::obj(vec![
                    ("id".into(), Value::str(id)),
                    ("type".into(), Value::str("function")),
                    (
                        "function".into(),
                        Value::obj(vec![
                            ("name".into(), Value::str("bash")),
                            (
                                "arguments".into(),
                                Value::str(
                                    Value::obj(vec![(
                                        "command".into(),
                                        Value::str(command),
                                    )])
                                    .to_json(),
                                ),
                            ),
                        ]),
                    ),
                ])]),
            ),
        ])
    }
    fn result(id: &str, content: &str) -> Value {
        Value::obj(vec![
            ("role".into(), Value::str("tool")),
            ("tool_call_id".into(), Value::str(id)),
            ("content".into(), Value::str(content)),
        ])
    }

    let soft_failure = format!(
        "exit code: 101\nPARSER_DIAGNOSTIC_WITHOUT_ERROR_KEYWORD\n{}",
        "parser test output details\n".repeat(18)
    );
    let mut soft_messages = vec![
        Value::obj(vec![
            ("role".into(), Value::str("system")),
            ("content".into(), Value::str("system")),
        ]),
        Value::obj(vec![
            ("role".into(), Value::str("user")),
            ("content".into(), Value::str("fix the parser test")),
        ]),
        call("soft_fail", "cargo test -p parser"),
        result("soft_fail", &soft_failure),
        call("soft_other", "cargo test -p gui"),
        result("soft_other", "exit code: 0\ntest result: ok. 3 passed"),
    ];
    for i in 0..4 {
        let id = format!("soft_later{i}");
        soft_messages.push(call(&id, &format!("echo {i}")));
        soft_messages.push(result(&id, &format!("exit code: 0\n{i}")));
    }
    smart_prune_messages(&mut soft_messages, PruneLevel::Soft, None);
    assert_eq!(soft_messages[3].get_str("content"), Some(soft_failure.as_str()));

    let mut messages = vec![
        Value::obj(vec![
            ("role".into(), Value::str("system")),
            ("content".into(), Value::str("system")),
        ]),
        Value::obj(vec![
            ("role".into(), Value::str("user")),
            ("content".into(), Value::str("inspect the parser")),
        ]),
        call("r1", "sed -n '1,30p' src/parser.rs"),
        result(
            "r1",
            &format!("exit code: 0\nFIRST_RANGE_MARKER\n{}", "first range\n".repeat(40)),
        ),
        call("r2", "sed -n '90,120p' src/parser.rs"),
        result(
            "r2",
            &format!("exit code: 0\nSECOND_RANGE_MARKER\n{}", "second range\n".repeat(40)),
        ),
        call("fail", "cargo test -p parser"),
        result(
            "fail",
            &format!(
                "exit code: 101\nUNRESOLVED_PARSER_DIAGNOSTIC\n{}",
                "parser test failed with assertion details\n".repeat(120)
            ),
        ),
        call("other", "cargo test -p gui"),
        result("other", "exit code: 0\ntest result: ok. 3 passed"),
    ];
    for i in 0..4 {
        let id = format!("later{i}");
        messages.push(call(&id, &format!("echo {i}")));
        messages.push(result(&id, &format!("exit code: 0\n{i}")));
    }

    let report = smart_prune_messages(&mut messages, PruneLevel::Aggressive, None);
    assert_eq!(report.repeated_reads, 0, "distinct sed slices are not duplicates");
    assert!(messages[3]
        .get_str("content")
        .unwrap()
        .contains("FIRST_RANGE_MARKER"));
    assert!(messages[5]
        .get_str("content")
        .unwrap()
        .contains("SECOND_RANGE_MARKER"));
    let failed_parser = messages[7].get_str("content").unwrap();
    assert!(failed_parser.starts_with(PRUNED_PREFIX));
    assert!(failed_parser.contains("UNRESOLVED_PARSER_DIAGNOSTIC"));
    assert!(!failed_parser.contains("Superseded"));
}

#[test]
fn smart_prune_requires_matching_ranges_workdirs_targets_and_flags_and_supersedes_equivalent_passes() {
    fn call(id: &str, command: &str) -> Value {
        Value::obj(vec![
            ("role".into(), Value::str("assistant")),
            (
                "tool_calls".into(),
                Value::arr(vec![Value::obj(vec![
                    ("id".into(), Value::str(id)),
                    ("type".into(), Value::str("function")),
                    (
                        "function".into(),
                        Value::obj(vec![
                            ("name".into(), Value::str("bash")),
                            (
                                "arguments".into(),
                                Value::str(
                                    Value::obj(vec![("command".into(), Value::str(command))])
                                        .to_json(),
                                ),
                            ),
                        ]),
                    ),
                ])]),
            ),
        ])
    }
    fn result(id: &str, content: &str) -> Value {
        Value::obj(vec![
            ("role".into(), Value::str("tool")),
            ("tool_call_id".into(), Value::str(id)),
            ("content".into(), Value::str(content)),
        ])
    }

    let sd = std::env::temp_dir().join(format!(
        "folk-finding4-scopes-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    ));
    let _ = std::fs::remove_dir_all(&sd);
    std::fs::create_dir_all(&sd).unwrap();

    let head_40 = format!("exit code: 0\nHEAD_40_MARKER\n{}", "head line\n".repeat(55));
    let head_80 = format!("exit code: 0\nHEAD_80_MARKER\n{}", "head line\n".repeat(55));
    let tail_40 = format!("exit code: 0\nTAIL_40_MARKER\n{}", "tail line\n".repeat(55));
    let tail_plus = format!(
        "exit code: 0\nTAIL_PLUS_MARKER\n{}",
        "tail plus line\n".repeat(55)
    );
    let git_a = format!("exit code: 0\nREPO_A_STATUS\n{}", " M a.rs\n".repeat(70));
    let git_b = format!("exit code: 0\nREPO_B_STATUS\n{}", " M b.rs\n".repeat(70));
    let diff_staged = format!(
        "exit code: 0\nSTAGED_DIFF_MARKER\n{}",
        "+staged line\n".repeat(60)
    );
    let diff_wt = format!(
        "exit code: 0\nWORKTREE_DIFF_MARKER\n{}",
        "+wt line\n".repeat(60)
    );
    let find_files = format!(
        "exit code: 0\nFIND_FILES_MARKER\n{}",
        "src/file.rs\n".repeat(60)
    );
    let find_dirs = format!(
        "exit code: 0\nFIND_DIRS_MARKER\n{}",
        "src/subdir\n".repeat(60)
    );
    let cd_parser_fail = format!(
        "exit code: 101\nCD_PARSER_FAIL_MARKER\n{}",
        "assertion failed in parser\n".repeat(30)
    );
    let resolved_cargo_fail = format!(
        "exit code: 101\nRESOLVED_CARGO_FAIL\n{}",
        "older parser failure detail\n".repeat(30)
    );
    let resolved_script_fail = format!(
        "exit code: 1\nRESOLVED_SCRIPT_FAIL\n{}",
        "older custom check detail\n".repeat(30)
    );
    let dup_sed_1 = format!("exit code: 0\nDUP_SED_OLD\n{}", "sed line\n".repeat(50));
    let dup_sed_2 = format!("exit code: 0\nDUP_SED_NEW\n{}", "sed line\n".repeat(50));

    let mut msgs = vec![
        Value::obj(vec![
            ("role".into(), Value::str("system")),
            ("content".into(), Value::str("sys")),
        ]),
        Value::obj(vec![
            ("role".into(), Value::str("user")),
            ("content".into(), Value::str("verify scopes")),
        ]),
        call("h1", "head -n 40 src/a.rs"),
        result("h1", &head_40),
        call("h2", "head -n 80 src/a.rs"),
        result("h2", &head_80),
        call("t1", "tail -n 40 src/a.rs"),
        result("t1", &tail_40),
        call("t2", "tail -n +40 src/a.rs"),
        result("t2", &tail_plus),
        call("ga", "git -C repo_a status"),
        result("ga", &git_a),
        call("gb", "git -C repo_b status"),
        result("gb", &git_b),
        call("d1", "git diff --cached"),
        result("d1", &diff_staged),
        call("d2", "git diff"),
        result("d2", &diff_wt),
        call("f1", "find src -maxdepth 2 -type f"),
        result("f1", &find_files),
        call("f2", "find src -maxdepth 2 -type d"),
        result("f2", &find_dirs),
        call("cp1", "cd crates/parser && cargo test"),
        result("cp1", &cd_parser_fail),
        call("cg1", "cd crates/gui && cargo test"),
        result("cg1", "exit code: 0\ntest result: ok. 5 passed"),
        call("rf1", "cargo test -p parser --lib"),
        result("rf1", &resolved_cargo_fail),
        call("rf2", "cargo test -p parser --lib"),
        result("rf2", "exit code: 0\ntest result: ok. 12 passed"),
        call("sf1", "./scripts/check.sh --parser"),
        result("sf1", &resolved_script_fail),
        call("sf2", "./scripts/check.sh --parser"),
        result("sf2", "exit code: 0\nall parser checks ok"),
        call("s1", "sed -n '1,30p' src/parser.rs"),
        result("s1", &dup_sed_1),
        call("s2", "sed -n '1,30p' src/parser.rs"),
        result("s2", &dup_sed_2),
    ];
    for i in 0..4 {
        let id = format!("pad{i}");
        msgs.push(call(&id, &format!("echo {i}")));
        msgs.push(result(&id, &format!("exit code: 0\n{i}")));
    }

    let report = smart_prune_messages(&mut msgs, PruneLevel::Soft, Some(&sd));
    assert_eq!(
        report.repeated_reads, 1,
        "only the exact repeated sed slice should dedupe: {report:?}"
    );
    assert_eq!(
        report.superseded_terminal, 2,
        "only the two resolved checks with matching invocation should supersede: {report:?}"
    );

    // Distinct ranges, workdirs, diff scopes, and find flags stay untouched in Soft.
    assert_eq!(msgs[3].get_str("content"), Some(head_40.as_str()));
    assert_eq!(msgs[5].get_str("content"), Some(head_80.as_str()));
    assert_eq!(msgs[7].get_str("content"), Some(tail_40.as_str()));
    assert_eq!(msgs[9].get_str("content"), Some(tail_plus.as_str()));
    assert_eq!(msgs[11].get_str("content"), Some(git_a.as_str()));
    assert_eq!(msgs[13].get_str("content"), Some(git_b.as_str()));
    assert_eq!(msgs[15].get_str("content"), Some(diff_staged.as_str()));
    assert_eq!(msgs[17].get_str("content"), Some(diff_wt.as_str()));
    assert_eq!(msgs[19].get_str("content"), Some(find_files.as_str()));
    assert_eq!(msgs[21].get_str("content"), Some(find_dirs.as_str()));
    // Failure in crates/parser is NOT superseded by passing test in crates/gui.
    assert_eq!(msgs[23].get_str("content"), Some(cd_parser_fail.as_str()));

    // Equivalent passing invocations DO supersede their earlier failures (with archive links).
    let rf1_after = msgs[27].get_str("content").unwrap();
    assert!(rf1_after.starts_with(PRUNED_PREFIX), "{rf1_after}");
    assert!(rf1_after.contains("Superseded `cargo test -p parser --lib`"), "{rf1_after}");
    assert!(rf1_after.contains("full output saved to "), "{rf1_after}");

    let sf1_after = msgs[31].get_str("content").unwrap();
    assert!(sf1_after.starts_with(PRUNED_PREFIX), "{sf1_after}");
    assert!(sf1_after.contains("Superseded `./scripts/check.sh --parser`"), "{sf1_after}");
    assert!(sf1_after.contains("full output saved to "), "{sf1_after}");

    // Exact repeated sed read (~475 chars) is deduped AND still archived on disk.
    let s1_after = msgs[35].get_str("content").unwrap();
    assert!(s1_after.starts_with(PRUNED_PREFIX), "{s1_after}");
    assert!(s1_after.contains("full output saved to "), "{s1_after}");
    let archived = s1_after
        .split("full output saved to ")
        .nth(1)
        .unwrap()
        .trim_end_matches(')');
    assert_eq!(std::fs::read_to_string(archived).unwrap(), dup_sed_1);

    let _ = std::fs::remove_dir_all(&sd);
}

#[test]
fn smart_prune_and_context_prune_mark_expired_session_outputs_explicitly() {
    let sd = std::env::temp_dir().join(format!(
        "folk-expired-prune-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    ));
    let outputs = sd.join("outputs");
    std::fs::create_dir_all(&outputs).unwrap();
    let expired_bash = outputs.join("t001_c01_1_10_1.txt");
    let expired_web = outputs.join("t001_c02_web_1_11_2.md");

    let mut msgs = vec![
        Value::obj(vec![
            ("role".into(), Value::str("system")),
            ("content".into(), Value::str("sys")),
        ]),
        Value::obj(vec![
            ("role".into(), Value::str("user")),
            ("content".into(), Value::str("check outputs")),
        ]),
        Value::obj(vec![
            ("role".into(), Value::str("tool")),
            ("tool_call_id".into(), Value::str("c1")),
            (
                "content".into(),
                Value::str(format!(
                    "HEAD\n{}\n... [omitted 9000 chars; full output saved to {}] ...\nTAIL",
                    "a".repeat(2000),
                    expired_bash.display()
                )),
            ),
        ]),
        Value::obj(vec![
            ("role".into(), Value::str("tool")),
            ("tool_call_id".into(), Value::str("c2")),
            (
                "content".into(),
                Value::str(format!(
                    "WEB\n{}\n[full extracted content (5000 chars) saved to {}]",
                    "b".repeat(2000),
                    expired_web.display()
                )),
            ),
        ]),
        Value::obj(vec![
            ("role".into(), Value::str("assistant")),
            ("content".into(), Value::str("done")),
        ]),
    ];

    // Manual context_prune must preserve an explicit expired marker instead of a dead saved-to link.
    let args = crate::json::parse(
        r#"{"replacements":[{"id":"obs-c2","summary":"Summarized web fetch."}]}"#,
    )
    .unwrap();
    let (res, pruned) = handle_context_prune(&mut msgs, &args, 4, Some(&sd));
    assert!(pruned, "{res}");
    let c2_after = msgs[3].get_str("content").unwrap();
    assert!(c2_after.starts_with(PRUNED_PREFIX), "{c2_after}");
    assert!(
        c2_after.contains("saved output expired (removed by retention):"),
        "{c2_after}"
    );
    assert!(!c2_after.contains("full output saved to "), "{c2_after}");

    // Expired bash link on c1 was also rewritten explicitly when context_prune ran,
    // and remains marked expired after smart_prune_messages runs.
    smart_prune_messages(&mut msgs, PruneLevel::Emergency, Some(&sd));
    let c1_after = msgs[2].get_str("content").unwrap();
    assert!(
        c1_after.contains("saved output expired (removed by retention):"),
        "{c1_after}"
    );
    assert!(!c1_after.contains("full output saved to "), "{c1_after}");
    let _ = std::fs::remove_dir_all(&sd);
}

#[test]
fn wire_context_breakdown_matches_wire_estimate_and_strips_old_reasoning() {
    let msgs = vec![
        Value::obj(vec![
            ("role".into(), Value::str("system")),
            ("content".into(), Value::str("system prompt text")),
        ]),
        Value::obj(vec![
            ("role".into(), Value::str("user")),
            ("content".into(), Value::str("turn 1")),
        ]),
        Value::obj(vec![
            ("role".into(), Value::str("assistant")),
            ("reasoning_content".into(), Value::str("r".repeat(8000))),
            ("content".into(), Value::str("answer 1")),
        ]),
        Value::obj(vec![
            ("role".into(), Value::str("user")),
            ("content".into(), Value::str("turn 2")),
        ]),
        Value::obj(vec![
            ("role".into(), Value::str("assistant")),
            ("content".into(), Value::str("answer 2")),
        ]),
    ];
    let tool_tok = crate::agent::active_tool_schema_tokens(0, false, true);
    let bd = wire_context_breakdown(&msgs, tool_tok);
    let wire_est = crate::agent::estimate_wire_tokens(&msgs, tool_tok);
    assert_eq!(bd.total(), wire_est);
    assert!(bd.system_tokens > tool_tok);
    // Prior-turn 8000-char reasoning must NOT bloat chat_tokens.
    assert!(
        bd.chat_tokens < 400,
        "stripped prior reasoning leaked into chat_tokens: {}",
        bd.chat_tokens
    );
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
    assert_eq!(
        v.get("arr").and_then(|a| a.as_arr()).map(|a| a.len()),
        Some(2)
    );
    assert!(parse_tool_args_lenient_tracked("{\"unterminated").is_err());
    assert!(parse_tool_args_lenient("{\"unterminated").is_err());
}

#[test]
fn paginated_repo_map_reads_do_not_collide_in_smart_prune_and_hints_carry_labels() {
    let page1 = format!("src/lib.rs (line 1)\n{}", "fn a() {}\n".repeat(260));
    let page2 = format!("src/lib.rs (line 81)\n{}", "fn b() {}\n".repeat(260));
    let mut msgs = vec![
        Value::obj(vec![
            ("role".into(), Value::str("system")),
            ("content".into(), Value::str("sys")),
        ]),
        Value::obj(vec![
            ("role".into(), Value::str("user")),
            ("content".into(), Value::str("inspect lib.rs")),
        ]),
        Value::obj(vec![
            ("role".into(), Value::str("assistant")),
            (
                "tool_calls".into(),
                Value::arr(vec![Value::obj(vec![
                    ("id".into(), Value::str("r1")),
                    (
                        "function".into(),
                        Value::obj(vec![
                            ("name".into(), Value::str("repo_map")),
                            (
                                "arguments".into(),
                                Value::str(
                                    r#"{"mode":"read","path":"src/lib.rs","start_line":1,"max_lines":80}"#,
                                ),
                            ),
                        ]),
                    ),
                ])]),
            ),
        ]),
        Value::obj(vec![
            ("role".into(), Value::str("tool")),
            ("tool_call_id".into(), Value::str("r1")),
            ("content".into(), Value::str(page1.clone())),
        ]),
        Value::obj(vec![
            ("role".into(), Value::str("assistant")),
            (
                "tool_calls".into(),
                Value::arr(vec![Value::obj(vec![
                    ("id".into(), Value::str("r2")),
                    (
                        "function".into(),
                        Value::obj(vec![
                            ("name".into(), Value::str("repo_map")),
                            (
                                "arguments".into(),
                                Value::str(
                                    r#"{"mode":"read","path":"src/lib.rs","start_line":81,"max_lines":80}"#,
                                ),
                            ),
                        ]),
                    ),
                ])]),
            ),
        ]),
        Value::obj(vec![
            ("role".into(), Value::str("tool")),
            ("tool_call_id".into(), Value::str("r2")),
            ("content".into(), Value::str(page2)),
        ]),
        Value::obj(vec![
            ("role".into(), Value::str("assistant")),
            (
                "tool_calls".into(),
                Value::arr(vec![Value::obj(vec![
                    ("id".into(), Value::str("r3")),
                    (
                        "function".into(),
                        Value::obj(vec![
                            ("name".into(), Value::str("bash")),
                            ("arguments".into(), Value::str(r#"{"command":"pwd"}"#)),
                        ]),
                    ),
                ])]),
            ),
        ]),
        Value::obj(vec![
            ("role".into(), Value::str("tool")),
            ("tool_call_id".into(), Value::str("r3")),
            ("content".into(), Value::str("exit code: 0\n/tmp\n")),
        ]),
        Value::obj(vec![
            ("role".into(), Value::str("assistant")),
            (
                "tool_calls".into(),
                Value::arr(vec![Value::obj(vec![
                    ("id".into(), Value::str("r4")),
                    (
                        "function".into(),
                        Value::obj(vec![
                            ("name".into(), Value::str("bash")),
                            ("arguments".into(), Value::str(r#"{"command":"ls"}"#)),
                        ]),
                    ),
                ])]),
            ),
        ]),
        Value::obj(vec![
            ("role".into(), Value::str("tool")),
            ("tool_call_id".into(), Value::str("r4")),
            ("content".into(), Value::str("exit code: 0\nsrc\n")),
        ]),
    ];

    // Soft prune must NOT treat page 1 (start_line: 1) as a duplicate of page 2 (start_line: 81).
    let rep = smart_prune_messages(&mut msgs, PruneLevel::Soft, None);
    assert_eq!(rep.repeated_reads, 0);
    assert_eq!(msgs[3].get_str("content"), Some(page1.as_str()));

    // pruning_hint must include readable label + token count.
    let hint = crate::agent::tools::pruning_hint(&msgs);
    assert!(hint.contains("obs-r1"), "got: {hint}");
    assert!(hint.contains("read src/lib.rs:1"), "got: {hint}");
    assert!(hint.contains("tok)"), "got: {hint}");
}
