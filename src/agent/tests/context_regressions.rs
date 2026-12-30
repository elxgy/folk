use super::*;

#[test]
fn steering_during_final_stream_supersedes_the_draft_once() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let cfg = Config {
        base_url: format!("http://{}/v1", listener.local_addr().unwrap()),
        context_window: 32_768,
        workdir: std::env::temp_dir(),
        ..Config::default()
    };
    let server = thread::spawn(move || {
        for answer in ["draft", "revised"] {
            let (mut stream, _) = listener.accept().unwrap();
            let req = read_http_body(&mut stream);
            if answer == "revised" {
                assert_eq!(req.matches("[User steering]: revise this").count(), 1);
            }
            write_sse(
                &mut stream,
                &[format!(
                    r#"{{"choices":[{{"delta":{{"content":"{answer}"}},"finish_reason":"stop"}}]}}"#
                )],
            );
        }
    });
    let (tx, rx) = std::sync::mpsc::channel();
    let seen = Mutex::new(Vec::new());
    run_agent_with_hooks(
        &cfg,
        initial_messages("test.json", "go".into()),
        &|ev| match ev {
            AgentEvent::Delta { text } if text == "draft" => tx.send("revise this".into()).unwrap(),
            AgentEvent::Steer { text } | AgentEvent::Final { text } => {
                seen.lock().unwrap().push(text.clone());
            }
            _ => {}
        },
        AgentHooks {
            steer_rx: Some(rx),
            ..AgentHooks::default()
        },
    )
    .unwrap();
    assert_eq!(*seen.lock().unwrap(), ["revise this", "revised"]);
    server.join().unwrap();
}

#[test]
fn exact_prompt_survives_noop_compaction_and_reasoning_cutoff() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let cfg = Config {
        base_url: format!("http://{}/v1", listener.local_addr().unwrap()),
        context_window: 262_144,
        max_tokens: 16_384,
        compact: true,
        workdir: std::env::temp_dir(),
        ..Config::default()
    };
    let server = thread::spawn(move || {
        for body in [r#"{"prompt":"rendered prompt"}"#, r#"{"count":249029}"#] {
            let (mut stream, _) = listener.accept().unwrap();
            read_http_body(&mut stream);
            write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
        }
        let (mut stream, _) = listener.accept().unwrap();
        let req = crate::json::parse(&read_http_body(&mut stream)).unwrap();
        let cap = req.get_num("max_tokens").unwrap() as usize;
        assert!((1..=262_144 - 249_029).contains(&cap));
        write_sse(&mut stream, &[
            r#"{"choices":[{"delta":{"content":"fits"},"finish_reason":"stop"}],"usage":{"prompt_tokens":249029,"completion_tokens":1}}"#.into()
        ]);
    });
    let measured = Mutex::new(None);
    run_agent(
        &cfg,
        vec![
            msg("system", "test"),
            user_message("code_token_alpha ".repeat(76_000)),
        ],
        &|event| match event {
            AgentEvent::Compaction { .. } => panic!("no checkpoint was possible"),
            AgentEvent::Turn {
                last_prompt_tokens, ..
            } => *measured.lock().unwrap() = *last_prompt_tokens,
            _ => {}
        },
    )
    .unwrap();
    assert_eq!(*measured.lock().unwrap(), Some(249_029));
    server.join().unwrap();
}
