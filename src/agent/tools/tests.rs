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
    assert_eq!(resolved_fallback, ws.join("README.md").canonicalize().unwrap());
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
    let (listing, pruned) = handle_context_prune(&mut msgs, &Value::obj(vec![]), 3);
    assert!(!pruned);
    assert!(listing.contains("obs-1"), "got: {listing}");
    let args = crate::json::parse(
        r#"{"replacements":[{"id":"obs-1","summary":"Found HEADER and FOOTER."}]}"#,
    )
    .unwrap();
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
    let (listing, _) = handle_context_prune(&mut msgs, &Value::obj(vec![]), 3);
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
    let bad = crate::json::parse(
        r#"{"replacements":[{"id":"obs-2","summary":"wrong target"}]}"#,
    )
    .unwrap();
    let (bad_res, bad_ok) = handle_context_prune(&mut msgs, &bad, 4);
    assert!(!bad_ok, "drifted raw index must not prune: {bad_res}");
    assert!(msgs[2].get_str("content").unwrap().contains("ALPHA"));
    assert!(msgs[3].get_str("content").unwrap().contains("BETA"));

    // Stable obs-call_alpha STILL hits the exact right message (now at index 2) and keeps web spill hint!
    let good = crate::json::parse(
        r#"{"replacements":[{"id":"obs-call_alpha","summary":"Alpha web notes."}]}"#,
    )
    .unwrap();
    let (good_res, good_ok) = handle_context_prune(&mut msgs, &good, 4);
    assert!(good_ok, "{good_res}");
    let alpha_now = msgs[2].get_str("content").unwrap();
    assert!(alpha_now.starts_with(PRUNED_PREFIX));
    assert!(alpha_now.contains("Alpha web notes."));
    assert!(alpha_now.contains("/tmp/web.md"));
    assert!(msgs[3].get_str("content").unwrap().contains("BETA"));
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
