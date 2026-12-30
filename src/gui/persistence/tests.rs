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
        let prompt = rewind_transcript_to_last_user(&dir).unwrap().unwrap();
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
            r#"{"role":"user","content":[{"type":"text","text":"inspect image"},{"type":"folk_image","path":"attachments/image.png","mime":"image/png"}]}"#,
            r#"{"role":"assistant","content":"draft"}"#,
            r#"{"role":"user","content":"[User steering]: tighten it"}"#,
            r#"{"role":"assistant","content":"final"}"#,
        ];
        fs::write(dir.join("transcript.json"), rows.join("\n")).unwrap();
        let prepared = prepare_rewind_transcript(&dir).unwrap().unwrap();
        let prompt = prepared.prompt.clone();
        assert_eq!(prompt, "inspect image");
        let after = agent::load_transcript_file(&dir.join("transcript.json"));
        assert_eq!(after.len(), 2);
        assert_eq!(prepared.messages.len(), 2);
        assert_eq!(prepared.messages[1], after[1]);
        let parts = prepared.messages[1].get("content").and_then(Value::as_arr).unwrap();
        assert_eq!(
            parts
                .iter()
                .filter(|part| part.get_str("type") == Some("folk_image"))
                .count(),
            1
        );
        assert!(fs::read_to_string(&prepared.archived_transcript)
            .unwrap()
            .contains("\"content\":\"final\""));
        restore_prepared_rewind(&dir, &prepared).unwrap();
        assert_eq!(agent::load_transcript_file(&dir.join("transcript.json")).len(), 5);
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
        assert_eq!(
            rewind_transcript_to_last_user(&sess).unwrap().as_deref(),
            Some("fix bug")
        );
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

    fn unique_test_dir(prefix: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "{prefix}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn locked_session_and_corrupt_meta_reject_rewind_without_mutating_files() {
        let dir = unique_test_dir("folk-rewind-lock");
        let tx = dir.join("transcript.json");
        let meta = dir.join("meta.json");
        let original_tx = [
            r#"{"role":"system","content":"sys"}"#,
            r#"{"role":"user","content":"first"}"#,
            r#"{"role":"assistant","content":"answer one"}"#,
        ]
        .join("\n");
        let original_meta = r#"{"title":"Keep","turns":[{"tools":2,"secs":5}]}"#;
        fs::write(&tx, &original_tx).unwrap();
        fs::write(&meta, original_meta).unwrap();

        // Hold the session writer guard on another thread so rewind and restore must be denied.
        let (locked_tx, locked_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        let lock_dir = dir.clone();
        let holder = std::thread::spawn(move || {
            let cfg = agent::Config {
                session_dir: Some(lock_dir),
                ..agent::Config::default()
            };
            let _guard = agent::session_writer(&cfg).unwrap().unwrap();
            locked_tx.send(()).unwrap();
            release_rx.recv().unwrap();
        });
        locked_rx.recv().unwrap();

        let err = prepare_rewind_transcript(&dir).err().expect("locked rewind must fail");
        assert!(err.contains("active run"), "unexpected lock error: {err}");
        assert_eq!(fs::read_to_string(&tx).unwrap(), original_tx);
        assert_eq!(fs::read_to_string(&meta).unwrap(), original_meta);
        assert!(!dir.join("history").exists(), "locked rewind must not create archives");

        release_tx.send(()).unwrap();
        holder.join().unwrap();

        // Single-guard locked rewind + restore roundtrips cleanly and preserves metadata.
        let cfg = agent::Config {
            session_dir: Some(dir.clone()),
            ..agent::Config::default()
        };
        {
            let guard = agent::session_writer(&cfg).unwrap().unwrap();
            let prepared = prepare_rewind_transcript_locked(&dir, &guard)
                .unwrap()
                .unwrap();
            assert_eq!(prepared.prompt, "first");
            assert_eq!(agent::load_transcript_file(&tx).len(), 2);
            restore_prepared_rewind_locked(&dir, &prepared, &guard).unwrap();
            assert_eq!(fs::read_to_string(&tx).unwrap(), original_tx);
            assert_eq!(fs::read_to_string(&meta).unwrap(), original_meta);
        }

        // Corrupt meta.json fails before modifying transcript.json or clobbering meta.json.
        fs::write(&meta, "{corrupt json").unwrap();
        assert!(prepare_rewind_transcript(&dir).is_err());
        assert_eq!(fs::read_to_string(&tx).unwrap(), original_tx);
        assert_eq!(fs::read_to_string(&meta).unwrap(), "{corrupt json");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn regenerate_multimodal_sends_single_user_message_with_image_and_restores_on_cancel() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::sync::{Arc, Mutex};
        use std::time::{Duration, Instant};

        let _g = TEST_SETTINGS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = unique_test_dir("folk-mm-regen");
        let att_dir = dir.join("attachments");
        fs::create_dir_all(&att_dir).unwrap();
        let img_path = att_dir.join("photo.png");
        // Valid minimal 1x1 PNG header bytes.
        let mut png = Vec::new();
        png.extend_from_slice(b"\x89PNG\r\n\x1a\n");
        png.extend_from_slice(&13u32.to_be_bytes());
        png.extend_from_slice(b"IHDR");
        png.extend_from_slice(&1u32.to_be_bytes());
        png.extend_from_slice(&1u32.to_be_bytes());
        png.extend_from_slice(&[8, 6, 0, 0, 0, 0, 0, 0, 0]);
        fs::write(&img_path, &png).unwrap();

        let tx_path = dir.join("transcript.json");
        let meta_path = dir.join("meta.json");
        let user_msg = Value::obj(vec![
            ("role".into(), Value::str("user")),
            (
                "content".into(),
                Value::arr(vec![
                    Value::obj(vec![
                        ("type".into(), Value::str("text")),
                        ("text".into(), Value::str("describe photo")),
                    ]),
                    Value::obj(vec![
                        ("type".into(), Value::str("folk_image")),
                        ("name".into(), Value::str("photo.png")),
                        ("mime".into(), Value::str("image/png")),
                        ("path".into(), Value::str(img_path.display().to_string())),
                    ]),
                ]),
            ),
        ]);
        let initial_rows = [
            r#"{"role":"system","content":"sys"}"#.to_string(),
            user_msg.to_json(),
            r#"{"role":"assistant","content":"old reply"}"#.to_string(),
        ];
        fs::write(&tx_path, initial_rows.join("\n")).unwrap();
        fs::write(
            &meta_path,
            r#"{"title":"Photo thread","turns":[{"tools":1,"secs":3}]}"#,
        )
        .unwrap();

        // Mock OpenAI-compatible server capturing the exact chat completions request body.
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let seen_body = Arc::new(Mutex::new(String::new()));
        let seen_srv = seen_body.clone();
        let srv = std::thread::spawn(move || {
            for _ in 0..8 {
                let (mut stream, _) = listener.accept().unwrap();
                let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
                let mut raw = Vec::new();
                let mut buf = [0u8; 4096];
                let mut body_start = 0usize;
                let mut cl = 0usize;
                loop {
                    match stream.read(&mut buf) {
                        Ok(0) => break,
                        Ok(n) => {
                            raw.extend_from_slice(&buf[..n]);
                            if body_start == 0 {
                                if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                                    body_start = pos + 4;
                                    let hdr = String::from_utf8_lossy(&raw[..pos]);
                                    cl = hdr
                                        .lines()
                                        .find_map(|l| {
                                            let (k, v) = l.split_once(':')?;
                                            k.trim()
                                                .eq_ignore_ascii_case("content-length")
                                                .then(|| v.trim().parse::<usize>().ok())
                                                .flatten()
                                        })
                                        .unwrap_or(0);
                                }
                            }
                            if body_start > 0 && raw.len() >= body_start + cl {
                                break;
                            }
                        }
                        Err(_) => break,
                    }
                }
                let header = String::from_utf8_lossy(&raw[..body_start.min(raw.len())]);
                if header.starts_with("POST ") && header.contains("/chat/completions") {
                    *seen_srv.lock().unwrap() =
                        String::from_utf8_lossy(&raw[body_start..raw.len().min(body_start + cl)])
                            .into_owned();
                    let sse = "data: {\"choices\":[{\"delta\":{\"content\":\"new multimodal reply\"},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n";
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        sse.len(),
                        sse
                    );
                    let _ = stream.write_all(resp.as_bytes());
                    break;
                }
                let resp = "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                let _ = stream.write_all(resp.as_bytes());
            }
        });

        let mut cfg = agent::Config {
            workdir: dir.clone(),
            session_dir: Some(dir.clone()),
            base_url: "http://127.0.0.1:1/v1".into(),
            context_window: 32_768,
            ..agent::Config::default()
        };
        cfg.loop_cfg.mode = agent::LoopMode::Off;
        let mut app = crate::gui::app::FolkApp::new(cfg);
        app.demo.mode = true;
        app.cfg.base_url = format!("http://127.0.0.1:{}/v1", addr.port());
        app.regenerate_last();
        let deadline = Instant::now() + Duration::from_secs(5);
        while app.active_is_running() {
            app.drain_events();
            assert!(Instant::now() < deadline, "multimodal regenerate timed out");
            std::thread::sleep(Duration::from_millis(5));
        }
        srv.join().unwrap();

        let body = seen_body.lock().unwrap().clone();
        let req = folk::json::parse(&body).expect("valid chat request json");
        let msgs = req.get("messages").and_then(Value::as_arr).unwrap();
        let user_msgs: Vec<&Value> = msgs
            .iter()
            .filter(|m| m.get_str("role") == Some("user"))
            .collect();
        assert_eq!(
            user_msgs.len(),
            1,
            "multimodal regenerate must send exactly one user message"
        );
        let parts = user_msgs[0].get("content").and_then(Value::as_arr).unwrap();
        assert!(
            parts.iter().any(|p| p.get_str("type") == Some("text")
                && p.get_str("text") == Some("describe photo")),
            "regenerated user message must keep original text"
        );
        assert!(
            parts.iter().any(|p| p.get_str("type") == Some("image_url")
                && p.get("image_url")
                    .and_then(|u| u.get_str("url"))
                    .is_some_and(|u| u.starts_with("data:image/png;base64,"))),
            "regenerated user message must preserve inline image data"
        );

        let saved_msgs = agent::load_transcript_file(&tx_path);
        assert_eq!(saved_msgs.len(), 3);
        assert_eq!(agent::count_message_images(&saved_msgs[1]), 1);
        assert_eq!(saved_msgs[2].get_str("content"), Some("new multimodal reply"));

        // Now verify cancelling a regenerate before any committed work restores both files byte-for-byte.
        let before_cancel_tx = fs::read_to_string(&tx_path).unwrap();
        let before_cancel_meta = fs::read_to_string(&meta_path).unwrap();
        let cancel_listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let cancel_addr = cancel_listener.local_addr().unwrap();
        let (accepted_tx, accepted_rx) = std::sync::mpsc::channel();
        let (done_tx, done_rx) = std::sync::mpsc::channel();
        let cancel_srv = std::thread::spawn(move || {
            if let Ok((_stream, _)) = cancel_listener.accept() {
                let _ = accepted_tx.send(());
                let _ = done_rx.recv_timeout(Duration::from_secs(3));
            }
        });
        app.cfg.base_url = format!("http://127.0.0.1:{}/v1", cancel_addr.port());
        app.regenerate_last();
        accepted_rx.recv_timeout(Duration::from_secs(3)).unwrap();
        app.stop_active_run();
        let deadline = Instant::now() + Duration::from_secs(5);
        while app.active_is_running() {
            app.drain_events();
            assert!(Instant::now() < deadline, "cancelled regenerate timed out");
            std::thread::sleep(Duration::from_millis(5));
        }
        let _ = done_tx.send(());
        cancel_srv.join().unwrap();

        assert_eq!(fs::read_to_string(&tx_path).unwrap(), before_cancel_tx);
        assert_eq!(fs::read_to_string(&meta_path).unwrap(), before_cancel_meta);
        assert!(
            app.lines
                .iter()
                .any(|line| line == "--- final ---\nnew multimodal reply"),
            "cancelled regenerate must restore the previous reply in chat"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn compaction_preserves_stable_reply_ids_turn_summaries_and_branch_boundaries() {
        let base = unique_test_dir("folk-compact-mapping");
        let workdir = base.join("work");
        let sess = base.join("sess");
        fs::create_dir_all(&workdir).unwrap();
        fs::create_dir_all(&sess).unwrap();
        write_session_meta_title(&sess, &workdir, "Compaction Test");

        // Build turns A, B, C incrementally like a live GUI session.
        let mut transcript = vec![
            r#"{"role":"system","content":"sys"}"#.to_string(),
            r#"{"role":"user","content":"request A"}"#.to_string(),
            r#"{"role":"assistant","content":"A"}"#.to_string(),
        ];
        fs::write(sess.join("transcript.json"), transcript.join("\n")).unwrap();
        append_session_turn_summary(
            &sess,
            &TurnSummary {
                tools: 1,
                secs: 1,
                tok_s: Some(11.1),
            },
        );

        transcript.push(r#"{"role":"user","content":"request B"}"#.to_string());
        transcript.push(r#"{"role":"assistant","content":"B"}"#.to_string());
        fs::write(sess.join("transcript.json"), transcript.join("\n")).unwrap();
        append_session_turn_summary(
            &sess,
            &TurnSummary {
                tools: 2,
                secs: 2,
                tok_s: Some(22.2),
            },
        );

        transcript.push(r#"{"role":"user","content":"request C"}"#.to_string());
        transcript.push(r#"{"role":"assistant","content":"C"}"#.to_string());
        fs::write(sess.join("transcript.json"), transcript.join("\n")).unwrap();
        append_session_turn_summary(
            &sess,
            &TurnSummary {
                tools: 3,
                secs: 3,
                tok_s: Some(33.3),
            },
        );

        let pre_ids = session_final_reply_ids(&sess);
        assert_eq!(pre_ids.len(), 3);
        let (id_a, id_b, id_c) = (&pre_ids[0], &pre_ids[1], &pre_ids[2]);

        // Compact reply A into a context summary while keeping B and C verbatim.
        let compacted = [
            r#"{"role":"system","content":"sys"}"#.to_string(),
            r#"{"role":"user","content":"<context_summary>\nA summarized\n</context_summary>"}"#
                .to_string(),
            format!(
                r#"{{"role":"assistant","content":"{}"}}"#,
                agent::COMPACTION_BRIDGE_ACK
            ),
            r#"{"role":"user","content":"request B"}"#.to_string(),
            r#"{"role":"assistant","content":"B"}"#.to_string(),
            r#"{"role":"user","content":"request C"}"#.to_string(),
            r#"{"role":"assistant","content":"C"}"#.to_string(),
        ];
        fs::write(sess.join("transcript.json"), compacted.join("\n")).unwrap();

        // Reply IDs for B and C remain stable across compaction.
        let post_ids = session_final_reply_ids(&sess);
        assert_eq!(post_ids, vec![id_b.clone(), id_c.clone()]);

        // Reopening assigns B and C their exact original tool counts and durations.
        let lines = session_lines(&sess);
        assert_eq!(
            lines,
            vec![
                "[compacted: prior context summarized]",
                "You: request B",
                "--- final ---\nB",
                "@turn Done · 2 tools · 2s · 22.2 tok/s",
                "You: request C",
                "--- final ---\nC",
                "@turn Done · 3 tools · 3s · 33.3 tok/s",
            ]
        );

        // Branching from reply B by its pre-compaction stable ID must NOT include reply C.
        let branched_by_id = branch_session_at_reply(&sess, id_b, &workdir).unwrap();
        assert_eq!(
            session_lines(&branched_by_id),
            vec![
                "[compacted: prior context summarized]",
                "You: request B",
                "--- final ---\nB",
                "@turn Done · 2 tools · 2s · 22.2 tok/s",
            ]
        );
        let _ = fs::remove_dir_all(&branched_by_id);

        // Branching from reply B by current visible ordinal (0) also stops right after B.
        let branched_by_ord = branch_session(&sess, Some(0), &workdir).unwrap();
        assert_eq!(
            session_lines(&branched_by_ord),
            vec![
                "[compacted: prior context summarized]",
                "You: request B",
                "--- final ---\nB",
                "@turn Done · 2 tools · 2s · 22.2 tok/s",
            ]
        );
        let _ = fs::remove_dir_all(&branched_by_ord);

        // Compacted-away reply A and stale out-of-range ordinals are rejected cleanly.
        assert!(branch_session_at_reply(&sess, id_a, &workdir).is_err());
        assert!(branch_session(&sess, Some(2), &workdir).is_err());

        // Appending a post-compaction turn D keeps B, C, and D mapped accurately.
        let mut with_d = compacted.to_vec();
        with_d.push(r#"{"role":"user","content":"request D"}"#.to_string());
        with_d.push(r#"{"role":"assistant","content":"D"}"#.to_string());
        fs::write(sess.join("transcript.json"), with_d.join("\n")).unwrap();
        append_session_turn_summary(
            &sess,
            &TurnSummary {
                tools: 4,
                secs: 4,
                tok_s: Some(44.4),
            },
        );
        let lines_d = session_lines(&sess);
        assert!(lines_d.contains(&"@turn Done · 2 tools · 2s · 22.2 tok/s".to_string()));
        assert!(lines_d.contains(&"@turn Done · 3 tools · 3s · 33.3 tok/s".to_string()));
        assert!(lines_d.contains(&"@turn Done · 4 tools · 4s · 44.4 tok/s".to_string()));

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn legacy_mixed_and_ambiguous_threads_degrade_and_align_safely() {
        let base = unique_test_dir("folk-legacy-mapping");
        let workdir = base.join("work");
        fs::create_dir_all(&workdir).unwrap();

        // 1. Legacy meta.json (no reply_id fields) after compacting A still maps B and C accurately.
        let legacy = base.join("legacy");
        fs::create_dir_all(&legacy).unwrap();
        let legacy_tx = [
            r#"{"role":"system","content":"sys"}"#.to_string(),
            r#"{"role":"user","content":"<context_summary>\nold\n</context_summary>"}"#.to_string(),
            format!(
                r#"{{"role":"assistant","content":"{}"}}"#,
                agent::COMPACTION_BRIDGE_ACK
            ),
            r#"{"role":"user","content":"request B"}"#.to_string(),
            r#"{"role":"assistant","content":"B"}"#.to_string(),
            r#"{"role":"user","content":"request C"}"#.to_string(),
            r#"{"role":"assistant","content":"C"}"#.to_string(),
        ];
        fs::write(legacy.join("transcript.json"), legacy_tx.join("\n")).unwrap();
        fs::write(
            legacy.join("meta.json"),
            r#"{"turns":[{"tools":1,"secs":1},{"tools":2,"secs":2},{"tools":3,"secs":3}]}"#,
        )
        .unwrap();
        assert_eq!(
            session_lines(&legacy),
            vec![
                "[compacted: prior context summarized]",
                "You: request B",
                "--- final ---\nB",
                "@turn Done · 2 tools · 2s",
                "You: request C",
                "--- final ---\nC",
                "@turn Done · 3 tools · 3s",
            ]
        );
        // Unalignable legacy metadata (fewer untagged turns than visible finals) hides stats safely.
        fs::write(legacy.join("meta.json"), r#"{"turns":[{"tools":9,"secs":9}]}"#).unwrap();
        assert!(!session_lines(&legacy).iter().any(|l| l.starts_with("@turn ")));

        // 2. Mixed CLI + GUI session: GUI A, CLI B (no turn summary), GUI C -> compact A.
        // B must never inherit A's stats, C keeps C's stats, and rewinding C preserves earlier tagged turns.
        let mixed = base.join("mixed");
        fs::create_dir_all(&mixed).unwrap();
        let mut mixed_rows = vec![
            r#"{"role":"system","content":"sys"}"#.to_string(),
            r#"{"role":"user","content":"req A"}"#.to_string(),
            r#"{"role":"assistant","content":"A"}"#.to_string(),
        ];
        fs::write(mixed.join("transcript.json"), mixed_rows.join("\n")).unwrap();
        append_session_turn_summary(
            &mixed,
            &TurnSummary {
                tools: 1,
                secs: 10,
                tok_s: None,
            },
        );
        // CLI adds turn B without appending to meta.json turns.
        mixed_rows.push(r#"{"role":"user","content":"req B"}"#.to_string());
        mixed_rows.push(r#"{"role":"assistant","content":"B"}"#.to_string());
        // GUI adds turn C and appends its turn summary.
        mixed_rows.push(r#"{"role":"user","content":"req C"}"#.to_string());
        mixed_rows.push(r#"{"role":"assistant","content":"C"}"#.to_string());
        fs::write(mixed.join("transcript.json"), mixed_rows.join("\n")).unwrap();
        append_session_turn_summary(
            &mixed,
            &TurnSummary {
                tools: 5,
                secs: 50,
                tok_s: None,
            },
        );
        // Compact A out of mixed transcript: B has no summary, C keeps (5 tools, 50s).
        let mixed_compacted = [
            r#"{"role":"system","content":"sys"}"#.to_string(),
            r#"{"role":"user","content":"<context_summary>\nA\n</context_summary>"}"#.to_string(),
            format!(
                r#"{{"role":"assistant","content":"{}"}}"#,
                agent::COMPACTION_BRIDGE_ACK
            ),
            r#"{"role":"user","content":"req B"}"#.to_string(),
            r#"{"role":"assistant","content":"B"}"#.to_string(),
            r#"{"role":"user","content":"req C"}"#.to_string(),
            r#"{"role":"assistant","content":"C"}"#.to_string(),
        ];
        fs::write(mixed.join("transcript.json"), mixed_compacted.join("\n")).unwrap();
        assert_eq!(
            session_lines(&mixed),
            vec![
                "[compacted: prior context summarized]",
                "You: req B",
                "--- final ---\nB",
                "You: req C",
                "--- final ---\nC",
                "@turn Done · 5 tools · 50s",
            ]
        );

        // 3. Mid-turn compaction (initiating user prompt dropped) still matches via content_hash.
        let mid = base.join("mid-turn");
        fs::create_dir_all(&mid).unwrap();
        let mid_before = [
            r#"{"role":"system","content":"sys"}"#,
            r#"{"role":"user","content":"req B"}"#,
            r#"{"role":"assistant","content":"unique mid-turn answer"}"#,
        ];
        fs::write(mid.join("transcript.json"), mid_before.join("\n")).unwrap();
        append_session_turn_summary(
            &mid,
            &TurnSummary {
                tools: 4,
                secs: 12,
                tok_s: None,
            },
        );
        let mid_after = [
            r#"{"role":"system","content":"sys"}"#,
            r#"{"role":"user","content":"<context_summary>\nearlier\n</context_summary>"}"#,
            r#"{"role":"assistant","content":"unique mid-turn answer"}"#,
        ];
        fs::write(mid.join("transcript.json"), mid_after.join("\n")).unwrap();
        assert!(session_lines(&mid).contains(&"@turn Done · 4 tools · 12s".to_string()));

        // 4. Ambiguous identical prompt+reply pairs reject ID-based branching rather than guessing.
        let dup = base.join("dup");
        fs::create_dir_all(&dup).unwrap();
        let dup_tx = [
            r#"{"role":"system","content":"sys"}"#,
            r#"{"role":"user","content":"ping"}"#,
            r#"{"role":"assistant","content":"pong"}"#,
            r#"{"role":"user","content":"ping"}"#,
            r#"{"role":"assistant","content":"pong"}"#,
        ];
        fs::write(dup.join("transcript.json"), dup_tx.join("\n")).unwrap();
        let dup_ids = session_final_reply_ids(&dup);
        assert_eq!(dup_ids.len(), 2);
        assert_eq!(dup_ids[0], dup_ids[1]);
        assert!(branch_session_at_reply(&dup, &dup_ids[0], &workdir).is_err());

        let _ = fs::remove_dir_all(&base);
    }
