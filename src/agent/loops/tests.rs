use super::git::{changed_files_between_maps, git_dirty_fingerprint};
use super::verify::{is_custom_verify_override, resolve_verify_spec};
use super::*;
use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;

fn spawn_mock_replies(
    replies: Vec<String>,
) -> (String, Arc<AtomicUsize>, std::thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let count = Arc::new(AtomicUsize::new(0));
    let count_srv = count.clone();
    let handle = std::thread::spawn(move || {
        for body in replies {
            let Ok((mut sock, _)) = listener.accept() else {
                break;
            };
            let _ = sock.set_read_timeout(Some(std::time::Duration::from_secs(3)));
            let mut raw = Vec::new();
            let mut buf = [0u8; 4096];
            loop {
                match sock.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        raw.extend_from_slice(&buf[..n]);
                        if let Some(hdr_end) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                            let hdr = String::from_utf8_lossy(&raw[..hdr_end]);
                            let cl = hdr
                                .lines()
                                .find_map(|l| {
                                    let (k, v) = l.split_once(':')?;
                                    if k.trim().eq_ignore_ascii_case("content-length") {
                                        v.trim().parse::<usize>().ok()
                                    } else {
                                        None
                                    }
                                })
                                .unwrap_or(0);
                            if raw.len() >= hdr_end + 4 + cl {
                                break;
                            }
                        }
                    }
                    Err(_) => break,
                }
            }
            count_srv.fetch_add(1, Ordering::Relaxed);
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = sock.write_all(resp.as_bytes());
            let _ = sock.flush();
        }
    });
    (format!("http://127.0.0.1:{}/v1", addr.port()), count, handle)
}

fn text_reply(s: &str) -> String {
    let msg = Value::obj(vec![
        ("role".into(), Value::str("assistant")),
        ("content".into(), Value::str(s.to_string())),
    ]);
    Value::obj(vec![
        (
            "choices".into(),
            Value::arr(vec![Value::obj(vec![
                ("message".into(), msg),
                ("finish_reason".into(), Value::str("stop")),
            ])]),
        ),
        (
            "usage".into(),
            Value::obj(vec![
                ("prompt_tokens".into(), Value::Num(100.0)),
                ("completion_tokens".into(), Value::Num(20.0)),
            ]),
        ),
    ])
    .to_json()
}

#[test]
fn auto_loop_skips_critic_on_simple_qa() {
    let (url, count, srv) = spawn_mock_replies(vec![text_reply("Simple answer.")]);
    let cfg = Config {
        base_url: url,
        stream: false,
        context_window: 32768,
        loop_cfg: LoopConfig {
            mode: LoopMode::Auto,
            max_passes: 2,
            verify_cmd: String::new(),
        },
        ..Config::default()
    };
    let msgs = crate::agent::initial_messages("t.json", "what is 2+2?".into());
    run_agent_with_loop(&cfg, msgs, &|_| {}, AgentHooks::default()).unwrap();
    srv.join().unwrap();
    assert_eq!(count.load(Ordering::Relaxed), 1);
}

#[test]
fn auto_loop_verifies_and_stops_on_lgtm() {
    let (url, count, srv) = spawn_mock_replies(vec![
        text_reply("Draft solution."),
        text_reply("LGTM"),
    ]);
    let dir = std::env::temp_dir().join(format!("folk-auto-lgtm-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let cfg = Config {
        base_url: url,
        workdir: dir.clone(),
        stream: false,
        context_window: 32768,
        loop_cfg: LoopConfig {
            mode: LoopMode::Auto,
            max_passes: 3,
            verify_cmd: "true".to_string(),
        },
        ..Config::default()
    };
    let msgs = crate::agent::initial_messages("t.json", "write helper".into());
    let events = std::sync::Mutex::new(Vec::<String>::new());
    run_agent_with_loop(
        &cfg,
        msgs,
        &|ev| {
            if let AgentEvent::LoopProgress { detail, .. } = ev {
                events.lock().unwrap().push(detail.clone());
            }
        },
        AgentHooks::default(),
    )
    .unwrap();
    srv.join().unwrap();
    let _ = fs::remove_dir_all(&dir);
    assert_eq!(count.load(Ordering::Relaxed), 2);
    let evs = events.lock().unwrap();
    assert!(evs.iter().any(|d| d.contains("verified")));
    assert!(evs.iter().any(|d| d.contains("LGTM")));
}


#[test]
fn auto_loop_does_not_accept_lgtm_when_required_check_fails() {
    let (url, count, srv) = spawn_mock_replies(vec![
        text_reply("Draft solution."),
        text_reply("I could not fix the required check."),
        text_reply("LGTM"),
    ]);
    let dir = std::env::temp_dir().join(format!("folk-auto-check-fail-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let cfg = Config {
        base_url: url,
        workdir: dir.clone(),
        stream: false,
        context_window: 32768,
        loop_cfg: LoopConfig {
            mode: LoopMode::Auto,
            max_passes: 2,
            verify_cmd: "exit 1".to_string(),
        },
        ..Config::default()
    };
    let msgs = crate::agent::initial_messages("t.json", "write helper".into());
    let final_text = std::sync::Mutex::new(String::new());
    let result = run_agent_with_loop(
        &cfg,
        msgs,
        &|ev| {
            if let AgentEvent::Final { text } = ev {
                *final_text.lock().unwrap() = text.clone();
            }
        },
        AgentHooks::default(),
    );
    srv.join().unwrap();
    let _ = fs::remove_dir_all(&dir);
    assert_eq!(count.load(Ordering::Relaxed), 3);
    assert!(result.unwrap_err().contains("verification failed"));
    assert!(final_text.lock().unwrap().contains("**Verification failed:**"));
}

#[test]
fn auto_loop_retries_failed_verify_then_passes() {
    let dir = std::env::temp_dir().join(format!("folk-verify-test-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let marker = dir.join("ok");
    // Verify cmd creates marker on first run (exiting 1), succeeds on second run (exiting 0).
    let cmd = format!(
        "test -f '{}' || (touch '{}' && echo FAIL_ONCE && exit 1)",
        marker.display(),
        marker.display()
    );
    let (url, count, srv) = spawn_mock_replies(vec![
        text_reply("Attempt 1 done"),
        text_reply("Attempt 2 done"),
        text_reply("LGTM"),
    ]);
    let cfg = Config {
        base_url: url,
        workdir: dir.clone(),
        session_dir: Some(dir.clone()),
        stream: false,
        context_window: 32768,
        loop_cfg: LoopConfig {
            mode: LoopMode::Auto,
            max_passes: 3,
            verify_cmd: cmd,
        },
        ..Config::default()
    };
    let msgs = crate::agent::initial_messages("t.json", "fix test".into());
    run_agent_with_loop(&cfg, msgs, &|_| {}, AgentHooks::default()).unwrap();
    srv.join().unwrap();
    assert_eq!(count.load(Ordering::Relaxed), 3);
    assert!(marker.exists());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn detect_verify_spec_handles_package_json_and_skips_docs_only() {
    let dir = std::env::temp_dir().join(format!("folk-detect-spec-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("sub")).unwrap();
    fs::write(
        dir.join("package.json"),
        r#"{"scripts":{"test":"vitest","typecheck":"tsc --noEmit"}}"#,
    )
    .unwrap();
    fs::write(dir.join("pnpm-lock.yaml"), "").unwrap();

    // Docs-only changes skip auto-verify entirely.
    assert!(
        detect_verify_spec(&dir, &["README.md".to_string(), "docs/shot.png".to_string()])
            .is_none()
    );

    // Code edit picks pnpm typecheck (never runs test scripts).
    let spec = detect_verify_spec(&dir, &["sub/index.ts".to_string()]).unwrap();
    assert_eq!(spec.cmd, "pnpm run typecheck");
    assert_eq!(spec.label, "pnpm typecheck");

    // package.json with ONLY a test script returns None (strictly static-only).
    fs::write(dir.join("package.json"), r#"{"scripts":{"test":"vitest"}}"#).unwrap();
    assert!(detect_verify_spec(&dir, &["sub/index.ts".to_string()]).is_none());

    // Cargo.toml uses cargo check --tests (respecting CARGO_NET_OFFLINE).
    let cargo_dir = dir.join("rust");
    fs::create_dir_all(&cargo_dir).unwrap();
    fs::write(cargo_dir.join("Cargo.toml"), "[package]\nname = \"x\"\n").unwrap();
    let cspec = detect_verify_spec(&cargo_dir, &[]).unwrap();
    let offline = std::env::var("CARGO_NET_OFFLINE")
        .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        .unwrap_or(false);
    assert_eq!(
        cspec.cmd,
        if offline {
            "cargo check --tests --offline"
        } else {
            "cargo check --tests"
        }
    );
    assert_eq!(cspec.label, "cargo check");

    // go.mod uses go vet ./....
    let go_dir = dir.join("go");
    fs::create_dir_all(&go_dir).unwrap();
    fs::write(go_dir.join("go.mod"), "module example.com/x\n").unwrap();
    let gspec = detect_verify_spec(&go_dir, &[]).unwrap();
    assert_eq!(gspec.cmd, "go vet ./...");
    assert_eq!(gspec.label, "go vet");

    // Backward-compat parse_opt maps old modes cleanly.
    assert_eq!(LoopMode::parse_opt("refine"), Some(LoopMode::Auto));
    assert_eq!(LoopMode::parse_opt("verify"), Some(LoopMode::Auto));
    assert_eq!(LoopMode::parse_opt("deep"), Some(LoopMode::Deep));
    assert_eq!(LoopMode::parse_opt("race"), Some(LoopMode::Race));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn resolve_verify_spec_respects_folk_json_and_off_auto_sentinels() {
    let dir = std::env::temp_dir().join(format!("folk-resolve-spec-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("Cargo.toml"), "[package]\nname = \"x\"\n").unwrap();
    fs::write(
        dir.join(crate::agent::PROJECT_CONFIG_FILE),
        r#"{"verify_cmd":"cargo clippy --tests"}"#,
    )
    .unwrap();

    let mut cfg = Config {
        workdir: dir.clone(),
        ..Config::default()
    };
    // folk.json override wins when local override is empty.
    let s1 = resolve_verify_spec(&cfg, &[]).unwrap();
    assert_eq!(s1.cmd, "cargo clippy --tests");
    assert_eq!(s1.label, "cargo clippy");

    // "off" sentinel disables verification cleanly and is not a custom override.
    cfg.loop_cfg.verify_cmd = "off".into();
    assert!(!is_custom_verify_override(&cfg.loop_cfg.verify_cmd));
    assert!(resolve_verify_spec(&cfg, &[]).is_none());

    // "auto" sentinel bypasses folk.json and uses static auto-detection.
    cfg.loop_cfg.verify_cmd = "auto".into();
    assert!(!is_custom_verify_override(&cfg.loop_cfg.verify_cmd));
    let s3 = resolve_verify_spec(&cfg, &[]).unwrap();
    assert_eq!(s3.label, "cargo check");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn detect_verify_specs_matches_each_language_independently() {
    let dir = std::env::temp_dir().join(format!("folk-polyglot-spec-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::create_dir_all(dir.join("web")).unwrap();
    fs::write(dir.join("Cargo.toml"), "[package]\nname = \"x\"\n").unwrap();
    fs::write(
        dir.join("package.json"),
        r#"{"scripts":{"typecheck":"tsc --noEmit"}}"#,
    )
    .unwrap();
    fs::write(dir.join("pnpm-lock.yaml"), "").unwrap();

    // Editing only TS runs only pnpm typecheck.
    let ts_only = detect_verify_specs(&dir, &["web/App.tsx".to_string()]);
    assert_eq!(ts_only.len(), 1);
    assert_eq!(ts_only[0].cmd, "pnpm run typecheck");

    // Editing only Rust runs only cargo check.
    let rs_only = detect_verify_specs(&dir, &["src/lib.rs".to_string()]);
    assert_eq!(rs_only.len(), 1);
    assert_eq!(rs_only[0].label, "cargo check");

    // Editing both returns both checkers.
    let both = detect_verify_specs(&dir, &["src/lib.rs".to_string(), "web/App.tsx".to_string()]);
    assert_eq!(both.len(), 2);
    assert_eq!(
        format_check_labels(&both).as_deref(),
        Some("cargo check · pnpm typecheck")
    );

    // Polyglot subdirs: Go + npm + loose Python script.
    let mono = dir.join("mono");
    fs::create_dir_all(mono.join("backend")).unwrap();
    fs::create_dir_all(mono.join("frontend")).unwrap();
    fs::create_dir_all(mono.join("scripts")).unwrap();
    fs::write(mono.join("backend/go.mod"), "module example.com/b\n").unwrap();
    fs::write(
        mono.join("frontend/package.json"),
        r#"{"scripts":{"typecheck":"tsc --noEmit"}}"#,
    )
    .unwrap();
    fs::write(mono.join("scripts/tool.py"), "print(1)\n").unwrap();
    let all = detect_verify_specs(
        &mono,
        &[
            "backend/main.go".to_string(),
            "frontend/index.ts".to_string(),
            "scripts/tool.py".to_string(),
        ],
    );
    assert_eq!(all.len(), 3);
    assert!(all
        .iter()
        .any(|s| s.cmd == "go vet ./..." && s.cwd == mono.join("backend")));
    assert!(all
        .iter()
        .any(|s| s.cmd == "npm run typecheck" && s.cwd == mono.join("frontend")));
    assert!(all
        .iter()
        .any(|s| s.cmd == "python3 -m py_compile 'scripts/tool.py'" && s.cwd == mono));
    assert_eq!(
        detect_project_check_label(&mono).as_deref(),
        Some("npm typecheck · go vet")
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn deep_loop_discards_ephemeral_notes_from_transcript() {
    let (url, count, srv) = spawn_mock_replies(vec![
        text_reply("INITIAL_DRAFT_MARKER"),
        text_reply("CRITIQUE_MARKER"),
        text_reply("FINAL_SYNTH_ANSWER"),
    ]);
    let dir = std::env::temp_dir().join(format!("folk-deep-test-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let cfg = Config {
        base_url: url,
        workdir: dir.clone(),
        session_dir: Some(dir.clone()),
        stream: false,
        context_window: 32768,
        loop_cfg: LoopConfig {
            mode: LoopMode::Deep,
            max_passes: 3,
            verify_cmd: String::new(),
        },
        ..Config::default()
    };
    let msgs = crate::agent::initial_messages("t.json", "design cache".into());
    run_agent_with_loop(&cfg, msgs, &|_| {}, AgentHooks::default()).unwrap();
    srv.join().unwrap();
    assert_eq!(count.load(Ordering::Relaxed), 3);
    let saved = fs::read_to_string(dir.join("transcript.json")).unwrap();
    assert!(!saved.contains("INITIAL_DRAFT_MARKER"));
    assert!(!saved.contains("CRITIQUE_MARKER"));
    assert!(saved.contains("FINAL_SYNTH_ANSWER"));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn dirty_file_reedit_triggers_auto_verify() {
    let dir = std::env::temp_dir().join(format!("folk-dirty-fp-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    Command::new("git")
        .arg("-C")
        .arg(&dir)
        .args(["init", "-b", "main"])
        .output()
        .unwrap();
    let f = dir.join("lib.rs");
    fs::write(&f, "fn a() {}\n").unwrap();
    Command::new("git")
        .arg("-C")
        .arg(&dir)
        .args(["add", "lib.rs"])
        .output()
        .unwrap();
    Command::new("git")
        .arg("-C")
        .arg(&dir)
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@l",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-m",
            "init",
        ])
        .output()
        .unwrap();
    // Make file already dirty before pass 1.
    fs::write(&f, "fn a() { let x = 1; }\n").unwrap();
    let fp_before = git_dirty_fingerprint(&dir);
    // Edit file again (same length class, still porcelain " M lib.rs").
    fs::write(&f, "fn a() { let x = 2; }\n").unwrap();
    let fp_after = git_dirty_fingerprint(&dir);
    assert_eq!(
        changed_files_between_maps(&fp_before, &fp_after),
        vec!["lib.rs".to_string()]
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn deep_loop_stops_when_cancelled_during_draft() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let hits = Arc::new(AtomicUsize::new(0));
    let hits_srv = hits.clone();
    let srv = std::thread::spawn(move || {
        if let Ok((mut s, _)) = listener.accept() {
            hits_srv.fetch_add(1, Ordering::Relaxed);
            let mut buf = [0u8; 4096];
            let _ = s.read(&mut buf);
            let body = text_reply("draft output");
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = s.write_all(resp.as_bytes());
        }
    });
    let cancel = Arc::new(AtomicBool::new(true));
    let cfg = Config {
        base_url: format!("http://127.0.0.1:{}/v1", addr.port()),
        stream: false,
        context_window: 32768,
        loop_cfg: LoopConfig {
            mode: LoopMode::Deep,
            max_passes: 3,
            verify_cmd: String::new(),
        },
        ..Config::default()
    };
    let msgs = crate::agent::initial_messages("t.json", "plan".into());
    run_agent_with_loop(
        &cfg,
        msgs,
        &|_| {},
        AgentHooks {
            cancel: Some(cancel),
            ..AgentHooks::default()
        },
    )
    .unwrap();
    assert_eq!(hits.load(Ordering::Relaxed), 0);
    drop(srv);
}

#[test]
fn race_loop_preserves_dirty_base_and_surfaces_apply_failure() {
    let dir = std::env::temp_dir().join(format!("folk-race-dirty-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    Command::new("git")
        .arg("-C")
        .arg(&dir)
        .args(["init", "-b", "main"])
        .output()
        .unwrap();
    fs::write(dir.join("base.txt"), "v1\n").unwrap();
    Command::new("git")
        .arg("-C")
        .arg(&dir)
        .args(["add", "base.txt"])
        .output()
        .unwrap();
    Command::new("git")
        .arg("-C")
        .arg(&dir)
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@l",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-m",
            "init",
        ])
        .output()
        .unwrap();
    // Dirty tracked file + untracked file before race.
    fs::write(dir.join("base.txt"), "dirty-v2\n").unwrap();
    fs::write(dir.join("note.txt"), "keep-me\n").unwrap();

    let (url, count, srv) = spawn_mock_replies(vec![
        text_reply("cand 0 ok"),
        text_reply("cand 1 ok"),
        text_reply("WINNER: 0 — cleaner patch"),
    ]);
    let cfg = Config {
        base_url: url,
        workdir: dir.clone(),
        session_dir: Some(dir.clone()),
        stream: false,
        context_window: 32768,
        loop_cfg: LoopConfig {
            mode: LoopMode::Race,
            max_passes: 2,
            verify_cmd: String::new(),
        },
        ..Config::default()
    };
    let msgs = crate::agent::initial_messages("t.json", "check state".into());
    let events = std::sync::Mutex::new(Vec::<&'static str>::new());
    let saw_cand_progress = std::sync::Mutex::new(false);
    run_agent_with_loop(
        &cfg,
        msgs,
        &|ev| match ev {
            AgentEvent::SubagentProgress { role, .. } => {
                if role == "candidate #0" || role == "candidate #1" {
                    *saw_cand_progress.lock().unwrap() = true;
                }
            }
            AgentEvent::Turn { .. } => events.lock().unwrap().push("turn"),
            AgentEvent::Final { .. } => events.lock().unwrap().push("final"),
            _ => {}
        },
        AgentHooks::default(),
    )
    .unwrap();
    srv.join().unwrap();
    assert_eq!(count.load(Ordering::Relaxed), 3);
    assert!(*saw_cand_progress.lock().unwrap());
    let evs = events.lock().unwrap().clone();
    let turn_pos = evs.iter().position(|e| *e == "turn").expect("Turn emitted");
    let final_pos = evs
        .iter()
        .position(|e| *e == "final")
        .expect("Final emitted");
    assert!(turn_pos < final_pos, "Turn must precede Final");
    let tx = fs::read_to_string(dir.join("transcript.json")).unwrap();
    let last_msg = crate::json::parse(tx.lines().last().unwrap()).unwrap();
    let rc = last_msg.get_str("reasoning_content").unwrap_or("");
    assert!(rc.contains("selected #0"), "expected selected #0 in {rc}");
    assert!(rc.contains("cleaner patch"), "expected rationale in {rc}");
    assert_eq!(
        fs::read_to_string(dir.join("base.txt")).unwrap(),
        "dirty-v2\n"
    );
    assert_eq!(
        fs::read_to_string(dir.join("note.txt")).unwrap(),
        "keep-me\n"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn auto_loop_suppresses_delta_until_final_is_committed() {
    let dir = std::env::temp_dir().join(format!(
        "folk-auto-no-delta-flash-{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let srv = std::thread::spawn(move || {
        // 3 tool turns + 1 draft answer + 1 critic defect + 1 refined final answer = 6 requests
        let replies: Vec<&str> = vec![
            r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"t1","function":{"name":"bash","arguments":"{\"command\":\"echo 1\"}"}}]},"finish_reason":"tool_calls"}]}"#,
            r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"t2","function":{"name":"bash","arguments":"{\"command\":\"echo 2\"}"}}]},"finish_reason":"tool_calls"}]}"#,
            r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"t3","function":{"name":"bash","arguments":"{\"command\":\"echo 3\"}"}}]},"finish_reason":"tool_calls"}]}"#,
            r#"{"choices":[{"delta":{"content":"First draft answer that must NOT flash"},"finish_reason":"stop"}]}"#,
            r#"{"choices":[{"delta":{"content":"- Missing detail X"},"finish_reason":"stop"}]}"#,
            r#"{"choices":[{"delta":{"content":"Clean refined final answer."},"finish_reason":"stop"}]}"#,
        ];
        for ev in replies {
            let (mut s, _) = listener.accept().unwrap();
            let _ = s.set_read_timeout(Some(std::time::Duration::from_secs(3)));
            let mut raw = Vec::new();
            let mut buf = [0u8; 4096];
            loop {
                match s.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        raw.extend_from_slice(&buf[..n]);
                        if let Some(hdr_end) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                            let hdr = String::from_utf8_lossy(&raw[..hdr_end]);
                            let cl = hdr
                                .lines()
                                .find_map(|l| {
                                    let (k, v) = l.split_once(':')?;
                                    if k.trim().eq_ignore_ascii_case("content-length") {
                                        v.trim().parse::<usize>().ok()
                                    } else {
                                        None
                                    }
                                })
                                .unwrap_or(0);
                            if raw.len() >= hdr_end + 4 + cl {
                                break;
                            }
                        }
                    }
                    Err(_) => break,
                }
            }
            let body = format!("data: {ev}\n\ndata: [DONE]\n\n");
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = s.write_all(resp.as_bytes());
        }
    });
    let cfg = Config {
        base_url: format!("http://127.0.0.1:{port}/v1"),
        workdir: dir.clone(),
        session_dir: Some(dir.clone()),
        stream: true,
        context_window: 32768,
        loop_cfg: LoopConfig {
            mode: LoopMode::Auto,
            max_passes: 2,
            verify_cmd: String::new(),
        },
        ..Config::default()
    };
    let deltas = std::sync::Mutex::new(Vec::<String>::new());
    let finals = std::sync::Mutex::new(Vec::<String>::new());
    let loop_events = std::sync::Mutex::new(Vec::<String>::new());
    run_agent_with_loop(
        &cfg,
        crate::agent::initial_messages("t.json", "do work".into()),
        &|ev| match ev {
            AgentEvent::Delta { text } => deltas.lock().unwrap().push(text.clone()),
            AgentEvent::Final { text } => finals.lock().unwrap().push(text.clone()),
            AgentEvent::LoopProgress { detail, .. } => {
                loop_events.lock().unwrap().push(detail.clone())
            }
            _ => {}
        },
        AgentHooks::default(),
    )
    .unwrap();
    srv.join().unwrap();

    assert!(
        deltas.lock().unwrap().is_empty(),
        "deferred Auto passes must not stream Delta prose before Final: {:?}",
        *deltas.lock().unwrap()
    );
    assert!(
        loop_events
            .lock()
            .unwrap()
            .iter()
            .any(|d| d.contains("refining")),
        "expected refining loop progress: {:?}",
        *loop_events.lock().unwrap()
    );
    assert_eq!(
        *finals.lock().unwrap(),
        vec!["Clean refined final answer.".to_string()]
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn auto_loop_streams_delta_on_pure_qa_without_tools() {
    let dir = std::env::temp_dir().join(format!("folk-auto-qa-stream-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let srv = std::thread::spawn(move || {
        let (mut s, _) = listener.accept().unwrap();
        let _ = s.set_read_timeout(Some(std::time::Duration::from_secs(3)));
        let mut raw = Vec::new();
        let mut buf = [0u8; 4096];
        loop {
            match s.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    raw.extend_from_slice(&buf[..n]);
                    if let Some(hdr_end) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                        let hdr = String::from_utf8_lossy(&raw[..hdr_end]);
                        let cl = hdr
                            .lines()
                            .find_map(|l| {
                                let (k, v) = l.split_once(':')?;
                                if k.trim().eq_ignore_ascii_case("content-length") {
                                    v.trim().parse::<usize>().ok()
                                } else {
                                    None
                                }
                            })
                            .unwrap_or(0);
                        if raw.len() >= hdr_end + 4 + cl {
                            break;
                        }
                    }
                }
                Err(_) => break,
            }
        }
        let body = "data: {\"choices\":[{\"delta\":{\"content\":\"2 + 2 = 4.\"},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n";
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        let _ = s.write_all(resp.as_bytes());
    });
    let cfg = Config {
        base_url: format!("http://127.0.0.1:{port}/v1"),
        workdir: dir.clone(),
        stream: true,
        context_window: 32768,
        loop_cfg: LoopConfig {
            mode: LoopMode::Auto,
            max_passes: 2,
            verify_cmd: String::new(),
        },
        ..Config::default()
    };
    let deltas = std::sync::Mutex::new(Vec::<String>::new());
    let finals = std::sync::Mutex::new(Vec::<String>::new());
    run_agent_with_loop(
        &cfg,
        crate::agent::initial_messages("t.json", "what is 2+2?".into()),
        &|ev| match ev {
            AgentEvent::Delta { text } => deltas.lock().unwrap().push(text.clone()),
            AgentEvent::Final { text } => finals.lock().unwrap().push(text.clone()),
            _ => {}
        },
        AgentHooks::default(),
    )
    .unwrap();
    srv.join().unwrap();
    assert_eq!(deltas.lock().unwrap().join(""), "2 + 2 = 4.");
    assert_eq!(*finals.lock().unwrap(), vec!["2 + 2 = 4.".to_string()]);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn git_diff_summary_includes_new_untracked_files() {
    let dir = std::env::temp_dir().join(format!("folk-diff-untracked-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let run = |args: &[&str]| {
        assert!(Command::new("git").arg("-C").arg(&dir).args(args).status().unwrap().success());
    };
    run(&["init", "-q"]);
    run(&["config", "user.name", "Test"]);
    run(&["config", "user.email", "test@example.com"]);
    run(&["config", "commit.gpgsign", "false"]);
    fs::write(dir.join("base.txt"), "base\n").unwrap();
    run(&["add", "."]);
    run(&["commit", "-q", "-m", "init"]);

    fs::write(dir.join("brand_new.rs"), "pub fn hello() -> usize { 42 }\n").unwrap();
    let summary = super::git::git_diff_summary(&dir, 4000);
    assert!(summary.contains("brand_new.rs"));
    assert!(summary.contains("pub fn hello()"));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn resolve_goal_verify_specs_upgrades_to_test_runners() {
    let dir = std::env::temp_dir().join(format!("folk-goal-test-specs-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("web")).unwrap();
    fs::write(dir.join("Cargo.toml"), "[package]\nname = \"x\"\n").unwrap();
    fs::write(
        dir.join("web/package.json"),
        r#"{"scripts":{"test":"vitest run","typecheck":"tsc --noEmit"}}"#,
    )
    .unwrap();
    fs::write(dir.join("web/pnpm-lock.yaml"), "").unwrap();

    let mut cfg = Config {
        workdir: dir.clone(),
        ..Config::default()
    };
    let specs = super::verify::resolve_goal_verify_specs(
        &cfg,
        &["src/lib.rs".into(), "web/app.ts".into()],
    );
    assert!(specs.iter().any(|s| s.label == "cargo test"));
    assert!(specs.iter().any(|s| s.cmd == "pnpm test"));

    // Respects explicit "off" override.
    cfg.loop_cfg.verify_cmd = "off".into();
    assert!(super::verify::resolve_goal_verify_specs(&cfg, &["src/lib.rs".into()]).is_empty());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn race_loop_skips_apply_when_all_candidates_fail_checks() {
    let dir = std::env::temp_dir().join(format!("folk-race-all-fail-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let run = |args: &[&str]| {
        assert!(Command::new("git").arg("-C").arg(&dir).args(args).status().unwrap().success());
    };
    run(&["init", "-q"]);
    run(&["config", "user.name", "Test"]);
    run(&["config", "user.email", "test@example.com"]);
    run(&["config", "commit.gpgsign", "false"]);
    fs::write(dir.join("app.txt"), "clean-original\n").unwrap();
    run(&["add", "."]);
    run(&["commit", "-q", "-m", "init"]);

    let tc = |id: &str, cmd: &str| {
        let args = Value::obj(vec![("command".into(), Value::str(cmd.to_string()))]).to_json();
        let call = Value::obj(vec![
            ("id".into(), Value::str(id.to_string())),
            ("type".into(), Value::str("function")),
            (
                "function".into(),
                Value::obj(vec![
                    ("name".into(), Value::str("bash")),
                    ("arguments".into(), Value::str(args)),
                ]),
            ),
        ]);
        Value::obj(vec![(
            "choices".into(),
            Value::arr(vec![Value::obj(vec![
                (
                    "message".into(),
                    Value::obj(vec![
                        ("role".into(), Value::str("assistant")),
                        ("content".into(), Value::str("")),
                        ("tool_calls".into(), Value::arr(vec![call])),
                    ]),
                ),
                ("finish_reason".into(), Value::str("tool_calls")),
            ])]),
        )])
        .to_json()
    };

    // Single-slot local server runs 2 candidates sequentially -> deterministic reply ordering.
    let (url, _, srv) = spawn_mock_replies(vec![
        tc("c0", "printf 'broken-0\\n' > app.txt"),
        text_reply("cand 0 broken"),
        tc("c1", "printf 'broken-1\\n' > app.txt"),
        text_reply("cand 1 broken"),
        text_reply("WINNER: 0 — closest"),
    ]);
    let cfg = Config {
        base_url: url,
        workdir: dir.clone(),
        session_dir: Some(dir.clone()),
        stream: false,
        context_window: 32768,
        server_slots: 1,
        loop_cfg: LoopConfig {
            mode: LoopMode::Race,
            max_passes: 2,
            verify_cmd: "exit 1".into(),
        },
        ..Config::default()
    };
    let finals = std::sync::Mutex::new(Vec::<String>::new());
    let res = run_agent_with_loop(
        &cfg,
        crate::agent::initial_messages("t.json", "edit app.txt".into()),
        &|ev| {
            if let AgentEvent::Final { text } = ev {
                finals.lock().unwrap().push(text.clone());
            }
        },
        AgentHooks::default(),
    );
    srv.join().unwrap();
    assert!(
        res.is_err(),
        "race loop must return an error when all checked candidates fail verification"
    );

    // Live workspace MUST stay untouched when every candidate fails static checks!
    assert_eq!(
        fs::read_to_string(dir.join("app.txt")).unwrap(),
        "clean-original\n"
    );
    assert!(finals.lock().unwrap()[0].contains("Not applied"));
    assert!(dir.join("race-candidates/candidate-0.patch").is_file());
    let _ = fs::remove_dir_all(&dir);
}
