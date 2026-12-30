mod context_regressions;

use super::runner::{
    effective_turn_effort, is_readonly_inspection_cmd,
    is_transient_chat_err,
};
use super::*;
use crate::json::Value;
use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

#[test]
fn config_defaults_to_qwen_on_8082() {
    let c = Config::default();
    assert_eq!(c.base_url, "http://127.0.0.1:8082/v1");
    assert_eq!(c.model, "Qwen4-35B-A3B");
    assert_eq!(c.reasoning_effort, "");
    assert_eq!(c.context_window, 0);
    assert!(c.compact);
    assert!(c.stream);
    assert_eq!(c.max_tokens, 16_384);
}

#[test]
fn turn_limits_follow_agent_depth_and_respect_smaller_budgets() {
    let mut cfg = Config::default();
    assert_eq!(cfg.turn_limit(), 100);
    cfg.depth = 1;
    assert_eq!(cfg.turn_limit(), 50);
    cfg.depth = 2;
    cfg.max_turns = 200;
    assert_eq!(cfg.turn_limit(), 50);
    cfg.max_turns = 8;
    assert_eq!(cfg.turn_limit(), 8);
    cfg.max_turns = 0;
    assert_eq!(cfg.turn_limit(), 1);
}

fn msg(role: &str, content: &str) -> Value {
    Value::obj(vec![
        ("role".into(), Value::str(role)),
        ("content".into(), Value::str(content)),
    ])
}

#[test]
fn oversized_input_cannot_request_a_generation_or_discard_history() {
    let dir = new_session_dir(None);
    let cfg = Config { session_dir: Some(dir.clone()), compact: false,
        context_window: 4096, base_url: "http://127.0.0.1:1/v1".into(), ..Default::default() };
    let messages = vec![msg("system", "sys"), msg("user", "first"), msg("assistant", "history"),
        msg("user", &"large".repeat(10_000))];
    let err = run_agent(&cfg, messages.clone(), &|_| {}).unwrap_err();
    assert!(err.contains("No context space"), "{err}");
    assert_eq!(load_transcript_file(&dir.join("transcript.json")), messages);
    fs::remove_dir_all(dir).unwrap();
}

fn read_http_body(s: &mut std::net::TcpStream) -> String {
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
    String::from_utf8_lossy(&raw)
        .split_once("\r\n\r\n")
        .map(|(_, b)| b.to_string())
        .unwrap_or_default()
}

fn write_sse(s: &mut std::net::TcpStream, events: &[String]) {
    let mut body = String::new();
    for ev in events {
        body.push_str("data: ");
        body.push_str(ev);
        body.push_str("\n\n");
    }
    body.push_str("data: [DONE]\n\n");
    let resp = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        body.len(),
        body
    );
    let _ = s.write_all(resp.as_bytes());
}

#[test]
fn e2e_meter_spill_and_context_prune_loop() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let requests = Arc::new(Mutex::new(Vec::<String>::new()));
    let reqs_srv = requests.clone();
    let srv = thread::spawn(move || {
        for turn in 0..4 {
            let (mut s, _) = listener.accept().unwrap();
            let body = read_http_body(&mut s);
            reqs_srv.lock().unwrap().push(body);
            let evs = match turn {
                0 => vec![
                    r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"c1","function":{"name":"bash","arguments":"{\"command\":\"printf START_M; printf '%0.sX' {1..3000}; printf END_M\"}"}}]},"finish_reason":"tool_calls"}],"usage":{"prompt_tokens":111,"completion_tokens":10}}"#
                        .to_string(),
                ],
                1 => vec![
                    r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"c2","function":{"name":"context_prune","arguments":"{}"}}]},"finish_reason":"tool_calls"}]}"#
                        .to_string(),
                ],
                2 => vec![
                    r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"c3","function":{"name":"context_prune","arguments":"{\"replacements\":[{\"id\":\"obs-c1\",\"summary\":\"saw START_M and END_M\"}]}"}}]},"finish_reason":"tool_calls"}]}"#
                        .to_string(),
                ],
                _ => vec![
                    r#"{"choices":[{"delta":{"content":"all done"},"finish_reason":"stop"}]}"#
                        .to_string(),
                ],
            };
            write_sse(&mut s, &evs);
        }
    });
    let session = std::env::temp_dir().join(format!(
        "folk-e2e-harness-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    ));
    let cfg = Config {
        base_url: format!("http://127.0.0.1:{}/v1", addr.port()),
        workdir: std::env::temp_dir(),
        context_window: 32768,
        max_output_chars: 1800,
        session_dir: Some(session.clone()),
        ..Config::default()
    };
    let tx = session.join("transcript.json");
    let initial = load_or_init_messages(&tx, &cfg.workdir, "go".into(), false);
    let turns = Arc::new(Mutex::new(Vec::<usize>::new()));
    let turns_cb = turns.clone();
    run_agent(&cfg, initial, &|ev| {
        if let AgentEvent::Turn { context_tokens, .. } = ev {
            turns_cb.lock().unwrap().push(*context_tokens);
        }
    })
    .unwrap();
    srv.join().unwrap();
    let reqs = requests.lock().unwrap();
    assert_eq!(reqs.len(), 4);
    assert!(reqs[1].contains("START_M") && reqs[1].contains("END_M"));
    assert!(reqs[1].contains("full output saved to"));
    assert!(reqs[1].contains("[harness: turn 1/"));
    assert!(reqs[3].contains("[Pruned earlier tool output]"));
    assert!(reqs[3].contains("saw START_M and END_M"));
    let spill_path = reqs[1]
        .split("full output saved to ")
        .nth(1)
        .expect("saved output path")
        .split([']', ')', ' ', '\\', '\n'])
        .next()
        .unwrap();
    assert!(std::path::Path::new(spill_path).is_file());
    let _ = fs::remove_dir_all(&session);
}

#[test]
fn e2e_multi_request_session_keeps_distinct_bash_spill_files() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let srv = thread::spawn(move || {
        let scripted = [
            r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"req1_c1","function":{"name":"bash","arguments":"{\"command\":\"printf FIRST_REQ_EVIDENCE\\\\n; printf '%0.sA' {1..3000}\"}"}}]},"finish_reason":"tool_calls"}]}"#,
            r#"{"choices":[{"delta":{"content":"first done"},"finish_reason":"stop"}]}"#,
            r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"req2_c1","function":{"name":"bash","arguments":"{\"command\":\"printf SECOND_REQ_EVIDENCE\\\\n; printf '%0.sB' {1..3000}\"}"}}]},"finish_reason":"tool_calls"}]}"#,
            r#"{"choices":[{"delta":{"content":"second done"},"finish_reason":"stop"}]}"#,
        ];
        for reply in scripted {
            let (mut s, _) = listener.accept().unwrap();
            let _ = read_http_body(&mut s);
            write_sse(&mut s, &[reply.to_string()]);
        }
    });
    let session = std::env::temp_dir().join(format!(
        "folk-e2e-multi-spill-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    ));
    let cfg = Config {
        base_url: format!("http://127.0.0.1:{}/v1", addr.port()),
        workdir: std::env::temp_dir(),
        context_window: 32768,
        max_output_chars: 1200,
        session_dir: Some(session.clone()),
        ..Config::default()
    };
    let tx = session.join("transcript.json");

    let first_msgs = load_or_init_messages(&tx, &cfg.workdir, "first request".into(), false);
    run_agent(&cfg, first_msgs, &|_| {}).unwrap();

    let second_msgs = load_or_init_messages(&tx, &cfg.workdir, "second request".into(), false);
    run_agent(&cfg, second_msgs, &|_| {}).unwrap();

    srv.join().unwrap();
    let persisted = crate::agent::load_transcript_file(&tx);
    let spill_paths: Vec<String> = persisted
        .iter()
        .filter(|m| m.get_str("role") == Some("tool"))
        .filter_map(|m| m.get_str("content"))
        .filter_map(|content| {
            content
                .split("full output saved to ")
                .nth(1)
                .map(|rest| {
                    rest.split([']', ')', ' ', '\n'])
                        .next()
                        .unwrap_or("")
                        .to_string()
                })
        })
        .collect();
    assert_eq!(spill_paths.len(), 2, "expected two saved spill paths: {spill_paths:?}");
    assert_ne!(spill_paths[0], spill_paths[1], "second request overwrote first spill path");
    assert!(fs::read_to_string(&spill_paths[0])
        .unwrap()
        .contains("FIRST_REQ_EVIDENCE"));
    assert!(fs::read_to_string(&spill_paths[1])
        .unwrap()
        .contains("SECOND_REQ_EVIDENCE"));
    let _ = fs::remove_dir_all(&session);
}

#[test]
fn e2e_parallel_delegate_scopes_tools_and_emits_progress() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let seen_child_tools = Arc::new(Mutex::new(Vec::<Vec<String>>::new()));
    let child_tools_srv = seen_child_tools.clone();
    let srv = thread::spawn(move || {
        for _ in 0..4 {
            let (mut s, _) = listener.accept().unwrap();
            let body = read_http_body(&mut s);
            let parsed = crate::json::parse(&body).unwrap();
            let tool_names: Vec<String> = parsed
                .get("tools")
                .and_then(|t| t.as_arr())
                .unwrap_or(&[])
                .iter()
                .filter_map(|t| {
                    t.get("function")
                        .and_then(|f| f.get_str("name"))
                        .map(|s| s.to_string())
                })
                .collect();
            let is_child = !tool_names.iter().any(|n| n == "delegate");
            if is_child {
                child_tools_srv.lock().unwrap().push(tool_names);
                let reply = if body.contains("TASK_ONE") {
                    "CHILD_RES_1"
                } else {
                    "CHILD_RES_2"
                };
                write_sse(
                    &mut s,
                    &[format!(
                        r#"{{"choices":[{{"delta":{{"content":"{reply}"}},"finish_reason":"stop"}}]}}"#
                    )],
                );
            } else if body.contains("CHILD_RES_1") && body.contains("CHILD_RES_2") {
                write_sse(
                    &mut s,
                    &[
                        r#"{"choices":[{"delta":{"content":"parent done"},"finish_reason":"stop"}]}"#
                            .to_string(),
                    ],
                );
            } else {
                write_sse(
                    &mut s,
                    &[r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"d1","function":{"name":"delegate","arguments":"{\"tasks\":[{\"role\":\"scout\",\"task\":\"TASK_ONE\"},{\"role\":\"reviewer\",\"task\":\"TASK_TWO\"}]}"}}]},"finish_reason":"tool_calls"}]}"#.to_string()],
                );
            }
        }
    });
    let cfg = Config {
        base_url: format!("http://127.0.0.1:{}/v1", addr.port()),
        workdir: std::env::temp_dir(),
        context_window: 32768,
        ..Config::default()
    };
    let progress = Arc::new(Mutex::new(Vec::<String>::new()));
    let progress_cb = progress.clone();
    let initial = initial_messages("t.json", "delegate test".into());
    run_agent(&cfg, initial, &|ev| {
        if let AgentEvent::SubagentProgress { role, detail } = ev {
            progress_cb.lock().unwrap().push(format!("{role}: {detail}"));
        }
    })
    .unwrap();
    srv.join().unwrap();
    let ct = seen_child_tools.lock().unwrap();
    assert_eq!(ct.len(), 2);
    for tools in ct.iter() {
        assert_eq!(
            tools,
            &vec![
                "repo_map".to_string(),
                "web_search".to_string(),
                "web_fetch".to_string(),
                "context_prune".to_string()
            ]
        );
    }
    let prog = progress.lock().unwrap();
    assert!(prog.iter().any(|p| p.starts_with("scout: started")));
    assert!(prog.iter().any(|p| p.starts_with("reviewer: done")));
}

#[test]
fn e2e_slot_bounded_delegate_pins_slots_and_queues_overflow() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let seen_parent_slots = Arc::new(Mutex::new(Vec::<Option<i64>>::new()));
    let seen_worker_slots = Arc::new(Mutex::new(Vec::<Option<i64>>::new()));
    let parent_slots_srv = seen_parent_slots.clone();
    let worker_slots_srv = seen_worker_slots.clone();
    let srv = thread::spawn(move || {
        // Expect 1 initial parent call + 4 subagent calls + 1 final parent call = 6 requests.
        // Handle concurrently so parallel worker threads don't block on single-threaded accept.
        let mut handles = Vec::new();
        let req_count = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        for _ in 0..6 {
            let (mut s, _) = listener.accept().unwrap();
            let ps = parent_slots_srv.clone();
            let ws = worker_slots_srv.clone();
            let rc = req_count.clone();
            handles.push(thread::spawn(move || {
                let body = read_http_body(&mut s);
                let parsed = crate::json::parse(&body).unwrap();
                let id_slot = parsed.get_num("id_slot").map(|n| n as i64);
                let is_child = body.contains("You are running as subagent role");
                if is_child {
                    ws.lock().unwrap().push(id_slot);
                    // Small sleep so worker pool queueing is genuinely exercised.
                    thread::sleep(std::time::Duration::from_millis(25));
                    write_sse(
                        &mut s,
                        &[r#"{"choices":[{"delta":{"content":"subagent ok"},"finish_reason":"stop"}]}"#.to_string()],
                    );
                } else {
                    ps.lock().unwrap().push(id_slot);
                    let n = rc.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    if n == 0 {
                        write_sse(
                            &mut s,
                            &[r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"d1","function":{"name":"delegate","arguments":"{\"tasks\":[{\"role\":\"scout\",\"task\":\"T1\"},{\"role\":\"scout\",\"task\":\"T2\"},{\"role\":\"reviewer\",\"task\":\"T3\"},{\"role\":\"worker\",\"task\":\"T4\"}]}"}}]},"finish_reason":"tool_calls"}]}"#.to_string()],
                        );
                    } else {
                        write_sse(
                            &mut s,
                            &[r#"{"choices":[{"delta":{"content":"all 4 done"},"finish_reason":"stop"}]}"#.to_string()],
                        );
                    }
                }
            }));
        }
        for h in handles {
            h.join().unwrap();
        }
    });
    let cfg = Config {
        base_url: format!("http://127.0.0.1:{}/v1", addr.port()),
        workdir: std::env::temp_dir(),
        context_window: 32768,
        server_slots: 4,
        ..Config::default()
    };
    let progress = Arc::new(Mutex::new(Vec::<String>::new()));
    let progress_cb = progress.clone();
    let initial = initial_messages("t.json", "4-slot delegate test".into());
    run_agent(&cfg, initial, &|ev| {
        if let AgentEvent::SubagentProgress { role, detail } = ev {
            progress_cb.lock().unwrap().push(format!("{role}: {detail}"));
        }
    })
    .unwrap();
    srv.join().unwrap();

    let ps = seen_parent_slots.lock().unwrap();
    assert!(!ps.is_empty());
    assert!(
        ps.iter().all(|&s| s == Some(0)),
        "parent must pin to slot 0 on 4-slot local server, got {:?}",
        *ps
    );
    let ws = seen_worker_slots.lock().unwrap();
    assert_eq!(ws.len(), 4);
    assert!(
        ws.iter().all(|&s| matches!(s, Some(1) | Some(2) | Some(3))),
        "workers must use non-parent slots 1..=3, got {:?}",
        *ws
    );
    let prog = progress.lock().unwrap();
    assert!(
        prog.iter().any(|p| p.starts_with("scout #1: started")),
        "duplicate roles should disambiguate: {:?}",
        *prog
    );
    assert!(
        prog.iter().any(|p| p.starts_with("scout #2: started")),
        "duplicate roles should disambiguate: {:?}",
        *prog
    );
    assert!(
        prog.iter().any(|p| p.starts_with("worker: queued")),
        "4th task on 4-slot server (3 worker slots) should announce queued: {:?}",
        *prog
    );
}

#[test]
fn e2e_mid_stream_cancel_returns_ok_promptly() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let done = Arc::new(AtomicBool::new(false));
    let done_srv = done.clone();
    let srv = thread::spawn(move || {
        let (mut s, _) = listener.accept().unwrap();
        let _ = read_http_body(&mut s);
        let _ = s.write_all(
            b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\ndata: {\"choices\":[{\"delta\":{\"content\":\"hel\"}}]}\n\n",
        );
        let _ = s.flush();
        while !done_srv.load(Ordering::Relaxed) {
            thread::sleep(std::time::Duration::from_millis(20));
        }
    });
    let cancel = Arc::new(AtomicBool::new(false));
    let cancel_cb = cancel.clone();
    let cfg = Config {
        base_url: format!("http://127.0.0.1:{}/v1", addr.port()),
        workdir: std::env::temp_dir(),
        context_window: 32768,
        ..Config::default()
    };
    let t0 = Instant::now();
    let saw_err = Arc::new(AtomicBool::new(false));
    let saw_err_cb = saw_err.clone();
    let res = run_agent_with_cancel(
        &cfg,
        initial_messages("t.json", "hi".into()),
        &|ev| match ev {
            AgentEvent::Delta { .. } => cancel_cb.store(true, Ordering::Relaxed),
            AgentEvent::Error { .. } => saw_err_cb.store(true, Ordering::Relaxed),
            _ => {}
        },
        Some(cancel),
    );
    done.store(true, Ordering::Relaxed);
    srv.join().unwrap();
    assert!(res.is_ok());
    assert!(!saw_err.load(Ordering::Relaxed));
    assert!(t0.elapsed() < std::time::Duration::from_secs(2));
}

#[test]
fn plan_updates_never_mutate_system_message() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let requests = Arc::new(Mutex::new(Vec::<String>::new()));
    let reqs_srv = requests.clone();
    let srv = thread::spawn(move || {
        for turn in 0..2 {
            let (mut s, _) = listener.accept().unwrap();
            reqs_srv.lock().unwrap().push(read_http_body(&mut s));
            let evs = if turn == 0 {
                vec![r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"p1","function":{"name":"plan","arguments":"{\"steps\":[{\"id\":\"1\",\"goal\":\"Check KV cache\",\"status\":\"in_progress\"}]}"}}]},"finish_reason":"tool_calls"}]}"#.to_string()]
            } else {
                vec![
                    r#"{"choices":[{"delta":{"content":"plan done"},"finish_reason":"stop"}]}"#
                        .to_string(),
                ]
            };
            write_sse(&mut s, &evs);
        }
    });
    let session = std::env::temp_dir().join(format!("folk-kv-plan-{}", std::process::id()));
    let cfg = Config {
        base_url: format!("http://127.0.0.1:{}/v1", addr.port()),
        workdir: std::env::temp_dir(),
        context_window: 32768,
        session_dir: Some(session.clone()),
        ..Config::default()
    };
    let initial = initial_messages("t.json", "plan".into());
    run_agent(&cfg, initial, &|_| {}).unwrap();
    srv.join().unwrap();
    let reqs = requests.lock().unwrap();
    let r0 = crate::json::parse(&reqs[0]).unwrap();
    let r1 = crate::json::parse(&reqs[1]).unwrap();
    let s0 = r0.get("messages").unwrap().as_arr().unwrap()[0]
        .get_str("content")
        .unwrap();
    let s1 = r1.get("messages").unwrap().as_arr().unwrap()[0]
        .get_str("content")
        .unwrap();
    assert_eq!(
        s0, s1,
        "system message must stay byte-identical across plan updates"
    );
    assert!(
        reqs[1].contains("Check KV cache"),
        "plan summary must ride in trailer"
    );
    let _ = fs::remove_dir_all(&session);
}

#[test]
fn malformed_tool_json_returns_parse_error() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let requests = Arc::new(Mutex::new(Vec::<String>::new()));
    let reqs_srv = requests.clone();
    let srv = thread::spawn(move || {
        for turn in 0..2 {
            let (mut s, _) = listener.accept().unwrap();
            reqs_srv.lock().unwrap().push(read_http_body(&mut s));
            let evs = if turn == 0 {
                vec![r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"j1","function":{"name":"bash","arguments":"{broken json"}}]},"finish_reason":"tool_calls"}]}"#.to_string()]
            } else {
                vec![
                    r#"{"choices":[{"delta":{"content":"recovered"},"finish_reason":"stop"}]}"#
                        .to_string(),
                ]
            };
            write_sse(&mut s, &evs);
        }
    });
    let cfg = Config {
        base_url: format!("http://127.0.0.1:{}/v1", addr.port()),
        workdir: std::env::temp_dir(),
        context_window: 32768,
        ..Config::default()
    };
    run_agent(&cfg, initial_messages("t.json", "hi".into()), &|_| {}).unwrap();
    srv.join().unwrap();
    let reqs = requests.lock().unwrap();
    assert!(
        reqs[1].contains("invalid JSON arguments for 'bash'"),
        "got: {}",
        reqs[1]
    );
}

#[test]
fn doom_loop_detector_nudges_after_repeated_failures() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let requests = Arc::new(Mutex::new(Vec::<String>::new()));
    let reqs_srv = requests.clone();
    let srv = thread::spawn(move || {
        for turn in 0..4 {
            let (mut s, _) = listener.accept().unwrap();
            reqs_srv.lock().unwrap().push(read_http_body(&mut s));
            let evs = if turn < 3 {
                vec![r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"b1","function":{"name":"bash","arguments":"{\"command\":\"false\"}"}}]},"finish_reason":"tool_calls"}]}"#.to_string()]
            } else {
                vec![r#"{"choices":[{"delta":{"content":"changed approach"},"finish_reason":"stop"}]}"#.to_string()]
            };
            write_sse(&mut s, &evs);
        }
    });
    let cfg = Config {
        base_url: format!("http://127.0.0.1:{}/v1", addr.port()),
        workdir: std::env::temp_dir(),
        context_window: 32768,
        ..Config::default()
    };
    run_agent(&cfg, initial_messages("t.json", "go".into()), &|_| {}).unwrap();
    srv.join().unwrap();
    let reqs = requests.lock().unwrap();
    assert!(
        reqs[3].contains("loop detected"),
        "missing loop warning: {}",
        reqs[3]
    );
}

#[test]
fn mid_run_steering_injects_user_message_between_turns() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let requests = Arc::new(Mutex::new(Vec::<String>::new()));
    let reqs_srv = requests.clone();
    let srv = thread::spawn(move || {
        for turn in 0..2 {
            let (mut s, _) = listener.accept().unwrap();
            reqs_srv.lock().unwrap().push(read_http_body(&mut s));
            let evs = if turn == 0 {
                vec![r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"s1","function":{"name":"bash","arguments":"{\"command\":\"sleep 0.1; echo ok\"}"}}]},"finish_reason":"tool_calls"}]}"#.to_string()]
            } else {
                vec![
                    r#"{"choices":[{"delta":{"content":"steered ok"},"finish_reason":"stop"}]}"#
                        .to_string(),
                ]
            };
            write_sse(&mut s, &evs);
        }
    });
    let (stx, srx) = std::sync::mpsc::channel();
    stx.send("Focus on tests only".to_string()).unwrap();
    let saw_steer = Arc::new(Mutex::new(Vec::<String>::new()));
    let steer_cb = saw_steer.clone();
    let cfg = Config {
        base_url: format!("http://127.0.0.1:{}/v1", addr.port()),
        workdir: std::env::temp_dir(),
        context_window: 32768,
        ..Config::default()
    };
    run_agent_with_hooks(
        &cfg,
        initial_messages("t.json", "go".into()),
        &|ev| {
            if let AgentEvent::Steer { text } = ev {
                steer_cb.lock().unwrap().push(text.clone());
            }
        },
        AgentHooks {
            steer_rx: Some(srx),
            ..AgentHooks::default()
        },
    )
    .unwrap();
    srv.join().unwrap();
    let reqs = requests.lock().unwrap();
    assert!(reqs[1].contains("[User steering]: Focus on tests only"));
    assert_eq!(
        *saw_steer.lock().unwrap(),
        vec!["Focus on tests only".to_string()]
    );
}

#[test]
fn oracle_tool_respects_budget_and_confirmation() {
    use std::os::unix::fs::PermissionsExt;
    let dir = std::env::temp_dir().join(format!(
        "folk-oracle-budget-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    ));
    fs::create_dir_all(&dir).unwrap();
    let stub = dir.join("fake-opencode.sh");
    fs::write(
        &stub,
        "#!/bin/sh\nprintf '{\"type\":\"text\",\"part\":{\"type\":\"text\",\"text\":\"ORACLE_ADVICE\"}}\\n'\n",
    )
    .unwrap();
    let mut perms = fs::metadata(&stub).unwrap().permissions();
    perms.set_mode(0o755);
    fs::set_permissions(&stub, perms).unwrap();

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let requests = Arc::new(Mutex::new(Vec::<String>::new()));
    let reqs_srv = requests.clone();
    let srv = thread::spawn(move || {
        for turn in 0..3 {
            let (mut s, _) = listener.accept().unwrap();
            reqs_srv.lock().unwrap().push(read_http_body(&mut s));
            let evs = match turn {
                0 | 1 => vec![r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"o1","function":{"name":"ask_oracle","arguments":"{\"kind\":\"debug\",\"question\":\"why?\"}"}}]},"finish_reason":"tool_calls"}]}"#.to_string()],
                _ => vec![
                    r#"{"choices":[{"delta":{"content":"done"},"finish_reason":"stop"}]}"#
                        .to_string(),
                ],
            };
            write_sse(&mut s, &evs);
        }
    });
    let mut cfg = Config {
        base_url: format!("http://127.0.0.1:{}/v1", addr.port()),
        workdir: dir.clone(),
        context_window: 32768,
        ..Config::default()
    };
    cfg.oracle.mode = "confirm".into();
    cfg.oracle.max_calls = 1;
    let _env_guard = crate::agent::oracle::tests::OPENCODE_ENV_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    std::env::set_var("FOLK_OPENCODE_BIN", &stub);
    let confirms = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let c_cb = confirms.clone();
    let run_res = run_agent_with_hooks(
        &cfg,
        initial_messages("t.json", "debug".into()),
        &|_| {},
        AgentHooks {
            confirm_oracle: Some(Arc::new(move |_| {
                c_cb.fetch_add(1, Ordering::Relaxed);
                true
            })),
            ..AgentHooks::default()
        },
    );
    std::env::remove_var("FOLK_OPENCODE_BIN");
    drop(_env_guard);
    run_res.unwrap();
    srv.join().unwrap();
    let reqs = requests.lock().unwrap();
    assert_eq!(confirms.load(Ordering::Relaxed), 1);
    assert!(reqs[1].contains("ORACLE_ADVICE"));
    assert!(reqs[2].contains("oracle call budget reached (1/1)"));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn ask_user_tool_roundtrips_answer_via_hook() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let requests = Arc::new(Mutex::new(Vec::<String>::new()));
    let reqs_srv = requests.clone();
    let srv = thread::spawn(move || {
        for turn in 0..2 {
            let (mut s, _) = listener.accept().unwrap();
            reqs_srv.lock().unwrap().push(read_http_body(&mut s));
            let evs = if turn == 0 {
                vec![r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"u1","function":{"name":"ask_user","arguments":"{\"header\":\"Choice\",\"question\":\"Which mode?\",\"options\":[{\"label\":\"Fast\"},{\"label\":\"Safe\"}]}"}}]},"finish_reason":"tool_calls"}]}"#.to_string()]
            } else {
                vec![
                    r#"{"choices":[{"delta":{"content":"picked safe"},"finish_reason":"stop"}]}"#
                        .to_string(),
                ]
            };
            write_sse(&mut s, &evs);
        }
    });
    let cfg = Config {
        base_url: format!("http://127.0.0.1:{}/v1", addr.port()),
        workdir: std::env::temp_dir(),
        context_window: 32768,
        ..Config::default()
    };
    run_agent_with_hooks(
        &cfg,
        initial_messages("t.json", "choose".into()),
        &|_| {},
        AgentHooks {
            ask_user: Some(Arc::new(|req| {
                assert_eq!(req.header, "Choice");
                assert_eq!(req.options.len(), 2);
                Ok("Safe".to_string())
            })),
            ..AgentHooks::default()
        },
    )
    .unwrap();
    srv.join().unwrap();
    let reqs = requests.lock().unwrap();
    assert!(reqs[0].contains("\"ask_user\""));
    assert!(reqs[1].contains("User answered: Safe"));
}

#[test]
fn thinking_only_length_reply_recovers_with_finalize_pass() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let requests = Arc::new(Mutex::new(Vec::<String>::new()));
    let reqs_srv = requests.clone();
    let srv = thread::spawn(move || {
        for turn in 0..2 {
            let (mut s, _) = listener.accept().unwrap();
            reqs_srv.lock().unwrap().push(read_http_body(&mut s));
            let body = if turn == 0 {
                r#"{"choices":[{"message":{"role":"assistant","content":"","reasoning_content":"Step 1: answer is 42."},"finish_reason":"length"}],"usage":{"prompt_tokens":10,"completion_tokens":50}}"#
            } else {
                r#"{"choices":[{"message":{"role":"assistant","content":"The answer is 42."},"finish_reason":"stop"}],"usage":{"prompt_tokens":20,"completion_tokens":6}}"#
            };
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = s.write_all(resp.as_bytes());
        }
    });
    let cfg = Config {
        base_url: format!("http://127.0.0.1:{}/v1", addr.port()),
        workdir: std::env::temp_dir(),
        context_window: 32768,
        stream: false,
        ..Config::default()
    };
    let finals = Arc::new(Mutex::new(Vec::<String>::new()));
    let finals_ev = finals.clone();
    run_agent(
        &cfg,
        initial_messages("t.json", "what is the answer".into()),
        &|ev| {
            if let AgentEvent::Final { text } = ev {
                finals_ev.lock().unwrap().push(text.clone());
            }
        },
    )
    .unwrap();
    srv.join().unwrap();
    assert_eq!(finals.lock().unwrap().as_slice(), &["The answer is 42."]);
    let reqs = requests.lock().unwrap();
    assert_eq!(reqs.len(), 2);
    assert!(reqs[1].contains(r#""reasoning_effort":"low""#));
    assert!(reqs[1].contains("Step 1: answer is 42."));
}

#[test]
fn adaptive_effort_uses_low_floor_and_never_none() {
    assert_eq!(effective_turn_effort("high", 1, false, false), "high");
    assert_eq!(effective_turn_effort("high", 2, true, false), "low");
    assert_eq!(effective_turn_effort("xhigh", 3, true, false), "low");
    assert_eq!(effective_turn_effort("high", 2, true, true), "high");
    assert_eq!(effective_turn_effort("high", 2, false, false), "high");
    assert_eq!(effective_turn_effort("none", 1, false, false), "low");
    assert_eq!(effective_turn_effort("", 2, true, false), "");

    assert!(is_readonly_inspection_cmd("ls -la"));
    assert!(is_readonly_inspection_cmd("git status --short"));
    assert!(is_readonly_inspection_cmd("sed -n '1,20p' src/lib.rs"));
    assert!(!is_readonly_inspection_cmd("sed -i 's/a/b/' src/lib.rs"));
    assert!(!is_readonly_inspection_cmd("echo x > a.txt"));
    assert!(!is_readonly_inspection_cmd("cargo test"));
}

#[test]
fn destructive_bash_gate_blocks_when_declined_and_runs_when_approved() {
    let dir = std::env::temp_dir().join(format!(
        "folk-bash-gate-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let cmd = "git push --dry-run origin main";
    let run_case = |approve: bool| -> (String, usize) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let srv = thread::spawn(move || {
            for step in 0..2 {
                let (mut s, _) = listener.accept().unwrap();
                let _ = read_http_body(&mut s);
                let body = if step == 0 {
                    format!(
                        r#"{{"choices":[{{"message":{{"role":"assistant","content":"","tool_calls":[{{"id":"b1","type":"function","function":{{"name":"bash","arguments":"{{\"command\":\"{cmd}\"}}"}}}}]}},"finish_reason":"tool_calls"}}]}}"#
                    )
                } else {
                    r#"{"choices":[{"message":{"role":"assistant","content":"done"},"finish_reason":"stop"}]}"#
                        .to_string()
                };
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = s.write_all(resp.as_bytes());
            }
        });
        let cfg = Config {
            base_url: format!("http://127.0.0.1:{}/v1", addr.port()),
            workdir: dir.clone(),
            context_window: 32768,
            stream: false,
            ..Config::default()
        };
        let asked = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let asked_c = asked.clone();
        let seen_out = Arc::new(Mutex::new(String::new()));
        let se_c = seen_out.clone();
        run_agent_with_hooks(
            &cfg,
            initial_messages("t.json", "test".into()),
            &|ev| {
                if let AgentEvent::ToolResult { output, .. } = ev {
                    *se_c.lock().unwrap() = output.clone();
                }
            },
            AgentHooks {
                confirm_bash: Some(Arc::new(move |req| {
                    asked_c.fetch_add(1, Ordering::Relaxed);
                    assert!(req.reason.contains("git push"));
                    approve
                })),
                ..AgentHooks::default()
            },
        )
        .unwrap();
        srv.join().unwrap();
        let out = seen_out.lock().unwrap().clone();
        (out, asked.load(Ordering::Relaxed))
    };

    let (out_decline, count_decline) = run_case(false);
    assert!(
        out_decline.contains("command declined by user"),
        "got: {out_decline}"
    );
    assert_eq!(count_decline, 1);

    let (out_allow, count_allow) = run_case(true);
    assert!(
        !out_allow.contains("command declined by user"),
        "got: {out_allow}"
    );
    assert!(
        out_allow.contains("not a git repository") || out_allow.contains("exit code:"),
        "got: {out_allow}"
    );
    assert_eq!(count_allow, 1);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn readonly_and_transient_error_classifiers_work() {
    assert!(is_readonly_inspection_cmd("ls -la && head -40 README.md"));
    assert!(!is_readonly_inspection_cmd("find . -name '*.tmp' -delete"));
    assert!(!is_readonly_inspection_cmd("rg foo | xargs rm"));
    assert!(!is_readonly_inspection_cmd("echo $(rm -rf tmp)"));
    assert!(is_transient_chat_err("HTTP 503: server loading"));
    assert!(is_transient_chat_err("Connection refused (os error 111)"));
    assert!(!is_transient_chat_err("HTTP 400: invalid request"));
    assert!(!is_transient_chat_err("model entered a degenerate repetition loop"));
}

#[test]
fn e2e_web_search_and_fetch_tool_loop() {
    // Mock web server serving both a SearXNG search endpoint and a documentation HTML page.
    let web_listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let web_port = web_listener.local_addr().unwrap().port();
    let web_srv = thread::spawn(move || {
        for _ in 0..2 {
            let (mut s, _) = web_listener.accept().unwrap();
            let mut req_buf = [0u8; 4096];
            let n = s.read(&mut req_buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&req_buf[..n]);
            let (ct, body) = if req.starts_with("GET /search?") {
                (
                    "application/json",
                    format!(
                        r#"{{"results":[{{"title":"Folk Spec","url":"http://127.0.0.1:{web_port}/docs/spec.html","content":"Native agent spec","engine":"searxng"}}]}}"#
                    ),
                )
            } else {
                (
                    "text/html; charset=utf-8",
                    "<!doctype html><html><head><title>Folk Spec</title></head><body><main><h1>Architecture</h1><p>Core uses <code>std</code> only with zero runtime crates.</p></main></body></html>"
                        .to_string(),
                )
            };
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: {ct}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = s.write_all(resp.as_bytes());
        }
    });

    // Mock LLM server that calls web_search, then web_fetch, then answers.
    let llm_listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let llm_port = llm_listener.local_addr().unwrap().port();
    let seen_bodies = Arc::new(Mutex::new(Vec::<String>::new()));
    let seen_srv = seen_bodies.clone();
    let llm_srv = thread::spawn(move || {
        for turn in 0..3 {
            let (mut s, _) = llm_listener.accept().unwrap();
            let body = read_http_body(&mut s);
            seen_srv.lock().unwrap().push(body);
            let ev = match turn {
                0 => r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"ws1","function":{"name":"web_search","arguments":"{\"query\":\"folk spec\"}"}}]},"finish_reason":"tool_calls"}]}"#.to_string(),
                1 => format!(
                    r#"{{"choices":[{{"delta":{{"tool_calls":[{{"index":0,"id":"wf1","function":{{"name":"web_fetch","arguments":"{{\"url\":\"http://127.0.0.1:{web_port}/docs/spec.html\"}}"}}}}]}},"finish_reason":"tool_calls"}}]}}"#
                ),
                _ => r#"{"choices":[{"delta":{"content":"Core uses std only."},"finish_reason":"stop"}]}"#.to_string(),
            };
            write_sse(&mut s, &[ev]);
        }
    });

    let cfg = Config {
        base_url: format!("http://127.0.0.1:{llm_port}/v1"),
        workdir: std::env::temp_dir(),
        context_window: 32768,
        search_provider: "searxng".to_string(),
        search_url: format!("http://127.0.0.1:{web_port}"),
        ..Config::default()
    };
    let tool_calls = Arc::new(Mutex::new(Vec::<String>::new()));
    let tc_cb = tool_calls.clone();
    let initial = initial_messages("t.json", "Research folk spec".into());
    run_agent(&cfg, initial, &|ev| {
        if let AgentEvent::ToolCall { name, .. } = ev {
            tc_cb.lock().unwrap().push(name.clone());
        }
    })
    .unwrap();
    llm_srv.join().unwrap();
    web_srv.join().unwrap();

    assert_eq!(*tool_calls.lock().unwrap(), vec!["web_search", "web_fetch"]);
    let bodies = seen_bodies.lock().unwrap();
    assert!(bodies[1].contains("Folk Spec"));
    assert!(bodies[1].contains(&format!("http://127.0.0.1:{web_port}/docs/spec.html")));
    assert!(bodies[2].contains("Core uses `std` only"));
    assert!(bodies[2].contains("<untrusted_web_content"));
}

#[test]
fn e2e_refuses_run_when_session_transcript_cannot_be_saved() {
    let blocker = std::env::temp_dir().join(format!(
        "folk-tx-blocker-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    ));
    fs::write(&blocker, b"not a directory").unwrap();
    let cfg = Config {
        base_url: "http://127.0.0.1:1/v1".into(),
        workdir: std::env::temp_dir(),
        context_window: 32768,
        session_dir: Some(blocker.clone()),
        ..Config::default()
    };
    let result = run_agent(&cfg, initial_messages("t.json", "hi".into()), &|_| {});
    assert!(result.unwrap_err().contains("Cannot prepare session"));
    let _ = fs::remove_file(&blocker);
}

#[test]
fn e2e_recovers_from_exact_basalt_http_400_context_overflow() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let seen_max_tokens = Arc::new(Mutex::new(Vec::<usize>::new()));
    let seen_srv = seen_max_tokens.clone();
    let srv = thread::spawn(move || {
        for attempt in 0..2 {
            let (mut s, _) = listener.accept().unwrap();
            let body = read_http_body(&mut s);
            let parsed = crate::json::parse(&body).unwrap();
            let mt = parsed.get_num("max_tokens").unwrap_or(0.0) as usize;
            seen_srv.lock().unwrap().push(mt);
            if attempt == 0 {
                // Exact HTTP 400 error reported by Basalt on 262,144 window.
                let err_body = r#"{"error": {"type": "invalid_request_error", "message": "request exceeds the context window: prompt (249029 tokens) + max tokens (16384) exceeds the context (262144); requests are never truncated. Send a smaller max_tokens (at most 13107 here), or start the server with --fit-max-tokens (or set \"fit-max-tokens\": true in the \"engine\" section or a model entry of the --config file) to shorten it to the room left"}}"#;
                let resp = format!(
                    "HTTP/1.1 400 Bad Request\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    err_body.len(),
                    err_body
                );
                let _ = s.write_all(resp.as_bytes());
            } else {
                write_sse(
                    &mut s,
                    &[r#"{"choices":[{"delta":{"content":"Recovered cleanly!"},"finish_reason":"stop"}],"usage":{"prompt_tokens":249029,"completion_tokens":12}}"#.to_string()],
                );
            }
        }
    });

    let cfg = Config {
        base_url: format!("http://127.0.0.1:{}/v1", addr.port()),
        workdir: std::env::temp_dir(),
        context_window: 262_144,
        max_tokens: 16_384,
        ..Config::default()
    };
    let final_reply = Arc::new(Mutex::new(String::new()));
    let fr_cb = final_reply.clone();
    let notices = Arc::new(Mutex::new(Vec::<String>::new()));
    let n_cb = notices.clone();
    run_agent(
        &cfg,
        initial_messages("t.json", "Continue implementing feature".into()),
        &|ev| match ev {
            AgentEvent::Final { text } => *fr_cb.lock().unwrap() = text.clone(),
            AgentEvent::Notice { detail } => n_cb.lock().unwrap().push(detail.clone()),
            _ => {}
        },
    )
    .unwrap();
    srv.join().unwrap();

    let mts = seen_max_tokens.lock().unwrap();
    assert_eq!(mts.len(), 2, "expected 1 automatic recovery retry, got {mts:?}");
    assert_eq!(mts[0], 16_384);
    assert!(
        mts[1] <= 13_107 && mts[1] >= 12_000,
        "retry max_tokens should fit safely inside 13107 room, got {}",
        mts[1]
    );
    assert_eq!(*final_reply.lock().unwrap(), "Recovered cleanly!");
    assert!(
        notices
            .lock()
            .unwrap()
            .iter()
            .any(|n| n.contains("context overflow recovered")),
        "expected recovery notice, got {:?}",
        *notices.lock().unwrap()
    );
}

#[test]
fn e2e_overflow_recovery_compacts_when_generation_room_too_small() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let req_bodies = Arc::new(Mutex::new(Vec::<String>::new()));
    let rb_srv = req_bodies.clone();
    let srv = thread::spawn(move || {
        // 1: initial inference -> HTTP 400 (only 336 tokens left — too small to fit)
        // 2: structured compaction request -> 200 checkpoint summary
        // 3: retried inference with compacted history -> 200 final answer
        for step in 0..3 {
            let (mut s, _) = listener.accept().unwrap();
            let body = read_http_body(&mut s);
            rb_srv.lock().unwrap().push(body.clone());
            if step == 0 {
                let err_body = r#"{"error": {"type": "invalid_request_error", "message": "request exceeds the context window: prompt (261800 tokens) + max tokens (16384) exceeds the context (262144); requests are never truncated. Send a smaller max_tokens (at most 336 here)"}}"#;
                let resp = format!(
                    "HTTP/1.1 400 Bad Request\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    err_body.len(),
                    err_body
                );
                let _ = s.write_all(resp.as_bytes());
            } else if step == 1 {
                write_sse(
                    &mut s,
                    &[r###"{"choices":[{"delta":{"content":"## Original Objective & User Corrections\nShip compact recovery"},"finish_reason":"stop"}]}"###.to_string()],
                );
            } else {
                write_sse(
                    &mut s,
                    &[r#"{"choices":[{"delta":{"content":"Done after compaction!"},"finish_reason":"stop"}],"usage":{"prompt_tokens":4200,"completion_tokens":18}}"#.to_string()],
                );
            }
        }
    });

    let cfg = Config {
        base_url: format!("http://127.0.0.1:{}/v1", addr.port()),
        workdir: std::env::temp_dir(),
        context_window: 262_144,
        max_tokens: 16_384,
        ..Config::default()
    };
    let initial = vec![
        msg("system", "You are a helpful coding agent."),
        msg("user", "Earlier task"),
        msg("assistant", &"Earlier detailed answer.".repeat(100)),
        msg("user", "Follow-up task"),
    ];
    let final_reply = Arc::new(Mutex::new(String::new()));
    let fr_cb = final_reply.clone();
    run_agent(&cfg, initial, &|ev| {
        if let AgentEvent::Final { text } = ev {
            *fr_cb.lock().unwrap() = text.clone();
        }
    })
    .unwrap();
    srv.join().unwrap();

    let bodies = req_bodies.lock().unwrap();
    assert_eq!(bodies.len(), 3);
    assert!(bodies[1].contains("Original Objective & User Corrections"));
    assert!(bodies[2].contains("<context_summary>"));
    assert_eq!(*final_reply.lock().unwrap(), "Done after compaction!");
}

#[test]
fn e2e_high_pressure_probes_server_tokenizer_and_clamps_max_tokens() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let seen_paths = Arc::new(Mutex::new(Vec::<String>::new()));
    let seen_max = Arc::new(Mutex::new(0usize));
    let sp_srv = seen_paths.clone();
    let sm_srv = seen_max.clone();
    let srv = thread::spawn(move || {
        for _ in 0..3 {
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
            let text = String::from_utf8_lossy(&raw);
            let path = text
                .lines()
                .next()
                .and_then(|l| l.split_whitespace().nth(1))
                .unwrap_or("")
                .to_string();
            sp_srv.lock().unwrap().push(path.clone());
            let body = text.split_once("\r\n\r\n").map(|(_, b)| b).unwrap_or("");
            if path == "/apply-template" {
                let json = r#"{"prompt":"rendered prompt"}"#;
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    json.len(),
                    json
                );
                let _ = s.write_all(resp.as_bytes());
            } else if path == "/tokenize" {
                // Report exact 7,200 tokens inside an 8,192 window (leaving 992 tokens).
                let json = r#"{"count":7200}"#;
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    json.len(),
                    json
                );
                let _ = s.write_all(resp.as_bytes());
            } else {
                let parsed = crate::json::parse(body).unwrap();
                *sm_srv.lock().unwrap() = parsed.get_num("max_tokens").unwrap_or(0.0) as usize;
                write_sse(
                    &mut s,
                    &[r#"{"choices":[{"delta":{"content":"fit ok"},"finish_reason":"stop"}],"usage":{"prompt_tokens":7200,"completion_tokens":8}}"#.to_string()],
                );
            }
        }
    });

    let cfg = Config {
        base_url: format!("http://127.0.0.1:{}/v1", addr.port()),
        workdir: std::env::temp_dir(),
        context_window: 8_192,
        max_tokens: 4_096,
        compact: false, // disable compaction to force >90% HardValidate path directly
        ..Config::default()
    };
    let big_user = "code_token_alpha ".repeat(1_500);
    let initial = vec![msg("system", "sys"), msg("user", &big_user)];
    run_agent(&cfg, initial, &|_| {}).unwrap();
    srv.join().unwrap();

    let paths = seen_paths.lock().unwrap();
    assert_eq!(
        *paths,
        vec!["/apply-template", "/tokenize", "/v1/chat/completions"]
    );
    let sent_max = *seen_max.lock().unwrap();
    assert!(
        sent_max > 0 && 7_200 + sent_max <= 8_192,
        "clamped max_tokens must fit inside 8192 window, got {sent_max}"
    );
}
