use super::*;
use folk::agent;
use folk::json::Value;
use std::env;
use std::fs;

    #[test]
    fn project_helpers_dedupe_and_expand() {
        let mut list: Vec<String> = Vec::new();
        ensure_project(&mut list, "/a");
        ensure_project(&mut list, "/b");
        ensure_project(&mut list, "/a");
        ensure_project(&mut list, "  ");
        assert_eq!(list, vec!["/a".to_string(), "/b".to_string()]);
        let home = env::var("HOME").unwrap_or_default();
        assert_eq!(
            expand_tilde("~/x/y"),
            format!("{}/x/y", home.trim_end_matches('/'))
        );
        assert_eq!(expand_tilde("~"), home);
        assert_eq!(expand_tilde("/abs/path"), "/abs/path");
        let tmp = std::env::temp_dir();
        assert!(normalize_project(&tmp).is_ok());
        assert!(normalize_project(Path::new("/definitely/not/a/dir-xyz")).is_err());
    }

    #[test]
    fn session_lines_replays_tools_compaction_and_turn_summaries() {
        let dir = std::env::temp_dir().join(format!(
            "folk-session-lines-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let _ = fs::create_dir_all(&dir);
        let rows = [
            r#"{"role":"system","content":"sys"}"#.to_string(),
            r#"{"role":"user","content":"<context_summary>\nold\n</context_summary>"}"#.to_string(),
            format!(
                r#"{{"role":"assistant","content":"{}"}}"#,
                agent::COMPACTION_BRIDGE_ACK
            ),
            r#"{"role":"user","content":"list files"}"#.to_string(),
            r#"{"role":"assistant","content":"","tool_calls":[{"id":"c1","type":"function","function":{"name":"bash","arguments":"{\"command\":\"ls -la\"}"}}]}"#.to_string(),
            r#"{"role":"tool","tool_call_id":"c1","content":"exit code: 0\nhello.txt\n[harness: turn 1/50 | ctx ~100/8192 (1%) | 1s]"}"#.to_string(),
            r#"{"role":"assistant","content":"","reasoning_content":"let me plan","tool_calls":[{"id":"c2","type":"function","function":{"name":"plan","arguments":"{\"steps\":[{\"goal\":\"x\",\"status\":\"pending\"}]}"}}]}"#.to_string(),
            r#"{"role":"tool","tool_call_id":"c2","content":"plan saved: 1 steps"}"#.to_string(),
            r#"{"role":"assistant","content":"there is hello.txt"}"#.to_string(),
        ];
        fs::write(dir.join("transcript.json"), rows.join("\n")).unwrap();
        append_session_turn_summary(
            &dir,
            &TurnSummary {
                tools: 2,
                secs: 4,
                tok_s: Some(38.2),
            },
        );
        let lines = session_lines(&dir);
        assert_eq!(lines[0], "[compacted: prior context summarized]");
        assert_eq!(lines[1], "You: list files");
        assert_eq!(lines[2], "$ ls -la");
        assert!(lines[3].starts_with("> exit code: 0\nhello.txt"));
        assert!(!lines[3].contains("[harness:"), "harness meter hidden from UI");
        assert_eq!(lines[4], "thinking: let me plan");
        assert!(lines[5].starts_with("$ plan "));
        assert_eq!(lines[6], "> plan saved: 1 steps");
        assert_eq!(lines[7], "--- final ---\nthere is hello.txt");
        assert_eq!(lines[8], "@turn Done · 2 tools · 4s · 38.2 tok/s");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn session_composer_draft_survives_restart_and_clears_when_empty() {
        let dir = std::env::temp_dir().join(format!(
            "folk-composer-draft-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        let draft = "inspect this\nthen fix it";
        write_session_draft(&dir, draft).unwrap();
        assert_eq!(read_session_draft(&dir), draft);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(dir.join("composer-draft.txt"))
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o777,
                0o600
            );
        }
        write_session_draft(&dir, "").unwrap();
        assert_eq!(read_session_draft(&dir), "");
        let missing_session = dir.join("removed-session");
        assert!(write_session_draft(&missing_session, draft).is_err());
        assert!(!missing_session.exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn session_composer_draft_loads_on_start_and_clears_after_send() {
        let _g = TEST_SETTINGS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!(
            "folk-open-composer-draft-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        let draft = "continue this thread";
        write_session_draft(&dir, draft).unwrap();

        let mut cfg = folk::agent::Config::default();
        cfg.workdir = dir.clone();
        cfg.session_dir = Some(dir.clone());
        let mut app = crate::gui::app::FolkApp::new(cfg.clone());
        assert_eq!(app.composer.input, draft);

        app.composer.input.clear();
        app.save_current_input();
        let reopened = crate::gui::app::FolkApp::new(cfg);
        assert!(reopened.composer.input.is_empty());

        app.demo.mode = true;
        app.composer.input = "demo draft".into();
        app.save_current_input();
        assert!(read_session_draft(&dir).is_empty());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rewind_transcript_removes_last_answer_only() {
        let dir = std::env::temp_dir().join(format!(
            "folk-rewind-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let _ = fs::create_dir_all(&dir);
        let rows = [
            r#"{"role":"system","content":"sys"}"#,
            r#"{"role":"user","content":"first"}"#,
            r#"{"role":"assistant","content":"one"}"#,
            r#"{"role":"user","content":"second"}"#,
            r#"{"role":"assistant","content":"two"}"#,
        ];
        fs::write(dir.join("transcript.json"), rows.join("\n")).unwrap();
        let prompt = rewind_transcript_to_last_user(&dir).unwrap();
        assert_eq!(prompt, "second");
        let after = agent::load_transcript_file(&dir.join("transcript.json"));
        assert_eq!(after.len(), 4);
        assert_eq!(after[3].get_str("content"), Some("second"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rewind_transcript_handles_multimodal_and_skips_steering() {
        let dir = std::env::temp_dir().join(format!(
            "folk-rewind-mm-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let _ = fs::create_dir_all(&dir);
        let rows = [
            r#"{"role":"system","content":"sys"}"#,
            r#"{"role":"user","content":[{"type":"text","text":"inspect image"}]}"#,
            r#"{"role":"assistant","content":"draft"}"#,
            r#"{"role":"user","content":"[User steering]: tighten it"}"#,
            r#"{"role":"assistant","content":"final"}"#,
        ];
        fs::write(dir.join("transcript.json"), rows.join("\n")).unwrap();
        let prompt = rewind_transcript_to_last_user(&dir).unwrap();
        assert_eq!(prompt, "inspect image");
        let after = agent::load_transcript_file(&dir.join("transcript.json"));
        assert_eq!(after.len(), 2);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn session_lines_keeps_preamble_before_tool_calls() {
        let dir = std::env::temp_dir().join(format!(
            "folk-preamble-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let _ = fs::create_dir_all(&dir);
        let rows = [
            r#"{"role":"system","content":"sys"}"#,
            r#"{"role":"user","content":"go"}"#,
            r#"{"role":"assistant","content":"Checking files now.","tool_calls":[{"id":"c1","type":"function","function":{"name":"bash","arguments":"{\"command\":\"ls\"}"}}]}"#,
            r#"{"role":"tool","tool_call_id":"c1","content":"exit code: 0\na.rs"}"#,
            r#"{"role":"assistant","content":"Done."}"#,
        ];
        fs::write(dir.join("transcript.json"), rows.join("\n")).unwrap();
        let lines = session_lines(&dir);
        assert!(lines.iter().any(|l| l == "thinking: Checking files now."));
        assert!(!lines.iter().any(|l| l == "--- final ---\nChecking files now."));
        assert!(lines.iter().any(|l| l == "--- final ---\nDone."));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn session_lines_and_rewind_filter_internal_loop_messages_and_canonicalize_cwd() {
        let base = std::env::temp_dir().join(format!(
            "folk-loop-persist-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let real_dir = base.join("real");
        let link_dir = base.join("link");
        let sess = base.join("sess");
        let _ = fs::create_dir_all(&real_dir);
        let _ = fs::create_dir_all(&sess);
        let _ = std::os::unix::fs::symlink(&real_dir, &link_dir);
        write_meta_obj(
            &sess,
            vec![("cwd".into(), Value::str(link_dir.display().to_string()))],
        );
        assert_eq!(
            session_cwd(&sess),
            Some(fs::canonicalize(&real_dir).unwrap().display().to_string())
        );
        let rows = [
            r#"{"role":"system","content":"sys"}"#,
            r#"{"role":"user","content":"fix bug"}"#,
            r#"{"role":"assistant","content":"try 1"}"#,
            r#"{"role":"user","content":"[Loop verify]: check `cargo test` failed (exit 101):\nerr"}"#,
            r#"{"role":"assistant","content":"try 2"}"#,
            r#"{"role":"user","content":"[Loop review]:\n- missing edge case"}"#,
            r#"{"role":"assistant","content":"try 3"}"#,
            r#"{"role":"user","content":"[Static check]:\n### cargo check (exit 101)\nerr"}"#,
            r#"{"role":"assistant","content":"try 4"}"#,
            r#"{"role":"user","content":"[Second look]:\n- simplify branch"}"#,
            r#"{"role":"assistant","content":"final"}"#,
        ];
        fs::write(sess.join("transcript.json"), rows.join("\n")).unwrap();
        let lines = session_lines(&sess);
        assert!(lines.iter().any(|l| l.starts_with("@loop [Loop verify]:")));
        assert!(lines.iter().any(|l| l.starts_with("@loop [Loop review]:")));
        assert!(lines.iter().any(|l| l.starts_with("@loop [Static check]:")));
        assert!(lines.iter().any(|l| l.starts_with("@loop [Second look]:")));
        assert!(!lines.iter().any(|l| l.starts_with("You: [Loop")));
        assert!(!lines.iter().any(|l| l.starts_with("You: [Static")));
        let finals: Vec<&String> = lines
            .iter()
            .filter(|l| l.starts_with("--- final ---\n"))
            .collect();
        assert_eq!(finals, vec!["--- final ---\nfinal"]);
        assert!(!lines.iter().any(|l| l.starts_with("You: [Second")));
        assert_eq!(rewind_transcript_to_last_user(&sess).as_deref(), Some("fix bug"));
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn ensure_project_dedupes_symlinks_and_branch_session_forks_cleanly() {
        let base = std::env::temp_dir().join(format!(
            "folk-sym-branch-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let real_dir = base.join("real");
        let link_dir = base.join("link");
        let _ = fs::create_dir_all(&real_dir);
        let _ = std::os::unix::fs::symlink(&real_dir, &link_dir);
        let mut projects = Vec::new();
        ensure_project(&mut projects, &real_dir.display().to_string());
        ensure_project(&mut projects, &link_dir.display().to_string());
        assert_eq!(projects.len(), 1, "symlink must dedupe to one project");

        let src = base.join("src-session");
        let _ = fs::create_dir_all(&src);
        let rows = [
            r#"{"role":"system","content":"sys"}"#,
            r#"{"role":"user","content":"one"}"#,
            r#"{"role":"assistant","content":"ans1"}"#,
            r#"{"role":"user","content":"two"}"#,
            r#"{"role":"assistant","content":"ans2"}"#,
        ];
        fs::write(src.join("transcript.json"), rows.join("\n")).unwrap();
        write_session_meta_title(&src, &real_dir, "Orig");
        let forked = branch_session(&src, Some(0), &real_dir).unwrap();
        let fmsgs = agent::load_transcript_file(&forked.join("transcript.json"));
        assert_eq!(fmsgs.len(), 3);
        assert_eq!(fmsgs[2].get_str("content"), Some("ans1"));
        assert_eq!(session_title(&forked).as_deref(), Some("Branch · Orig"));
        let _ = fs::remove_dir_all(&forked);
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn oracle_and_stash_settings_roundtrip() {
        let _g = TEST_SETTINGS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut s = load_settings();
        s.oracle_mode = "confirm".into();
        s.oracle_model = "opencode-go/deepseek-v4-pro".into();
        s.oracle_agent = "plan".into();
        s.oracle_max_calls = 5;
        s.stashed_prompts = vec!["draft 1".into(), "draft 2".into()];
        save_settings(&s).unwrap();
        let loaded = load_settings();
        assert_eq!(loaded.oracle_mode, "confirm");
        assert_eq!(loaded.oracle_model, "opencode-go/deepseek-v4-pro");
        assert_eq!(loaded.oracle_agent, "plan");
        assert_eq!(loaded.oracle_max_calls, 5);
        assert_eq!(loaded.stashed_prompts, vec!["draft 1".to_string(), "draft 2".to_string()]);
    }

    #[test]
    fn theme_and_appearance_settings_roundtrip() {
        let _g = TEST_SETTINGS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut s = load_settings();
        s.theme_id = "elbe-nocturne".into();
        s.appearance = "light".into();
        s.loop_mode = "verify".into();
        s.loop_max_passes = 4;
        s.loop_verify_cmd = "cargo test".into();
        save_settings(&s).unwrap();
        let loaded = load_settings();
        assert_eq!(loaded.theme_id, "elbe-nocturne");
        assert_eq!(loaded.appearance, "light");
        assert_eq!(loaded.loop_mode, "auto");
        assert_eq!(loaded.loop_max_passes, 4);
        assert_eq!(loaded.loop_verify_cmd, "cargo test");
    }

    #[test]
    fn project_settings_roundtrip() {
        let _g = TEST_SETTINGS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut s = load_settings();
        let proj = "/tmp/folk-proj-roundtrip-demo".to_string();
        s.project_settings.insert(
            proj.clone(),
            agent::ProjectConfig {
                verify_cmd: Some("go vet ./...".to_string()),
                loop_mode: Some(agent::LoopMode::Deep),
                reasoning_effort: Some(String::new()),
            },
        );
        save_settings(&s).unwrap();
        let loaded = load_settings();
        let entry = loaded.project_settings.get(&proj).expect("saved project entry");
        assert_eq!(entry.verify_cmd.as_deref(), Some("go vet ./..."));
        assert_eq!(entry.loop_mode, Some(agent::LoopMode::Deep));
        assert_eq!(entry.reasoning_effort.as_deref(), Some(""));
    }

    #[test]
    fn clean_thread_title_strips_attachment_header_tags() {
        assert_eq!(
            clean_thread_title("[IMG assets/folk-icon-512.png]\nDescribe this"),
            "Describe this"
        );
        assert_eq!(
            clean_thread_title("[IMG a.png] [FILE src/main.rs]   check both"),
            "check both"
        );
        assert_eq!(
            clean_thread_title("[IMG assets/folk-icon-512.png]"),
            "Attached folk-icon-512.png"
        );
        assert_eq!(clean_thread_title("   "), "New thread");
    }

    #[test]
    fn session_lines_replays_ask_oracle_as_card() {
        let dir = std::env::temp_dir().join(format!("folk-oracle-replay-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let tx = [
            r#"{"role":"user","content":"Review boundaries"}"#,
            r#"{"role":"assistant","content":"","tool_calls":[{"id":"call_o1","type":"function","function":{"name":"ask_oracle","arguments":"{\"kind\":\"review\",\"question\":\"Check DEC-0006\"}"}}]}"#,
            "{\"role\":\"tool\",\"tool_call_id\":\"call_o1\",\"content\":\"## Verdict\\nSound deferral.\\n[harness: turn 1/20 | ctx ~100/8192 (1%) | 2s]\"}",
            r#"{"role":"assistant","content":"Done."}"#,
        ]
        .join("\n");
        fs::write(dir.join("transcript.json"), tx).unwrap();
        let lines = session_lines(&dir);
        assert!(!lines.iter().any(|l| l.starts_with("$ ask_oracle")));
        assert!(lines
            .iter()
            .any(|l| l == "@oracle review · Oracle\n## Verdict\nSound deferral."));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn floating_widget_layouts_roundtrip_and_clamp_on_load() {
        let _g = TEST_SETTINGS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut s = load_settings();
        s.floating_widgets.clear();
        s.floating_widgets.insert(
            "gpu-vram".into(),
            FloatingWidgetLayout {
                x: 420.0,
                y: 88.0,
                w: 360.0,
                h: 280.0,
                z: 5,
            },
        );
        s.floating_widgets.insert(
            "auto-height".into(),
            FloatingWidgetLayout {
                x: 120.0,
                y: 64.0,
                w: 340.0,
                h: 0.0,
                z: 6,
            },
        );
        save_settings(&s).unwrap();
        let loaded = load_settings();
        let g = loaded.floating_widgets.get("gpu-vram").expect("gpu-vram saved");
        assert_eq!((g.x, g.y, g.w, g.h, g.z), (420.0, 88.0, 360.0, 280.0, 5));
        let a = loaded
            .floating_widgets
            .get("auto-height")
            .expect("auto-height saved");
        assert_eq!((a.x, a.y, a.w, a.h, a.z), (120.0, 64.0, 340.0, 0.0, 6));
    }

    #[test]
    fn terminal_height_setting_roundtrips() {
        let _g = TEST_SETTINGS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut s = load_settings();
        s.terminal_height = 312.0;
        save_settings(&s).unwrap();
        let loaded = load_settings();
        assert_eq!(loaded.terminal_height, 312.0);
    }
