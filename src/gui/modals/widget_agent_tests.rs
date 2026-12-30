use super::*;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[test]
fn widget_command_resolves_quoted_names_and_keeps_request_text() {
    assert_eq!(parse_widget_command(""), Ok(WidgetCommand::Open));
    assert_eq!(
        parse_widget_command("new Show memory"),
        Ok(WidgetCommand::New("Show memory"))
    );
    assert_eq!(
        parse_widget_command("edit \"System monitor\" Show disk\nMake the title smaller"),
        Ok(WidgetCommand::Edit {
            target: "System monitor",
            instructions: "Show disk\nMake the title smaller",
        })
    );
    assert_eq!(
        parse_widget_command("edit system-monitor"),
        Ok(WidgetCommand::Edit {
            target: "system-monitor",
            instructions: ""
        })
    );
    assert!(parse_widget_command("edit \"System monitor").is_err());
    let build = widget_agent_prompt(None, "Show disk usage");
    assert!(build.contains("replace_existing false"));
    assert!(build.contains("<widget_design_sheet>"));
    assert!(build.contains("var(--accent)"));
    assert_eq!(
        format_widget_request_display(&build).as_deref(),
        Some("Build widget: Show disk usage")
    );
    let edit = widget_agent_prompt(Some("system-monitor"), "Show disk usage");
    assert!(edit.contains("action \"update\""));
    assert!(edit.contains("\"system-monitor\""));
    assert!(edit.contains("<widget_design_sheet>"));
    assert_eq!(
        format_widget_request_display(&edit).as_deref(),
        Some("Edit widget \"system-monitor\": Show disk usage")
    );
    // Normal coding system prompt stays compact and does not inline the full design sheet.
    let base_sys = agent::system_prompt("/tmp/transcript.json");
    assert!(!base_sys.contains("## 5. Gold-standard recipes"));
    assert!(base_sys.contains("Read widget schema before authoring"));
}

#[test]
fn edit_request_uses_the_agent_and_updates_the_sidebar() {
    const CHILD_STATE: &str = "FOLK_TEST_WIDGET_AGENT_STATE";
    if let Some(state) = std::env::var_os(CHILD_STATE) {
        assert_eq!(std::env::var_os("FOLK_HOME"), Some(state.clone()));
        exercise_widget_edit(PathBuf::from(state));
        return;
    }

    let root = std::env::temp_dir().join(format!(
        "folk-widget-agent-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir(&root).unwrap();
    let child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "gui::modals::widget_agent::tests::edit_request_uses_the_agent_and_updates_the_sidebar",
            "--nocapture",
        ])
        .env("FOLK_HOME", &root)
        .env(CHILD_STATE, &root)
        .output()
        .unwrap();
    std::fs::remove_dir_all(&root).unwrap();
    assert!(
        child.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&child.stdout),
        String::from_utf8_lossy(&child.stderr)
    );
    assert!(String::from_utf8_lossy(&child.stdout).contains("1 passed"));
}

fn exercise_widget_edit(state: PathBuf) {
    let workspace = state.join("project");
    std::fs::create_dir(&workspace).unwrap();
    let workspace = workspace.canonicalize().unwrap();
    let existing = folk::json::parse(
        r#"{"action":"create","name":"System monitor","kind":"ui","view":{"version":1,"type":"text","text":"CPU only"},"cmd":"printf '{}'","refresh_secs":15}"#,
    ).unwrap();
    let created = agent::handle_widget_tool_for_project(&existing, workspace.to_str());
    assert!(created.starts_with("widget created:"), "{created}");

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let addr = listener.local_addr().unwrap();
    let server = thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(8);
        let mut step = 0;
        while step < 3 {
            let mut stream = loop {
                match listener.accept() {
                    Ok((stream, _)) => break stream,
                    Err(error)
                        if error.kind() == std::io::ErrorKind::WouldBlock
                            && Instant::now() < deadline =>
                    {
                        thread::sleep(Duration::from_millis(8))
                    }
                    Err(error) => panic!("Waiting for agent request {step}: {error}"),
                }
            };
            let body = read_request_body(&mut stream);
            stream
                .set_write_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let Some(body) = body else {
                stream
                    .write_all(
                        b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                    )
                    .unwrap();
                continue;
            };
            let event = match step {
                0 => {
                    assert!(body.contains("Add disk usage"));
                    assert!(body.contains("system-monitor"));
                    assert!(body.contains("widget"));
                    assert!(!body.contains("Unsent draft") && !body.contains("Unsent attachment"));
                    r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"inspect-1","function":{"name":"widget","arguments":"{\"action\":\"inspect\",\"name\":\"system-monitor\"}"}}]},"finish_reason":"tool_calls"}]}"#
                }
                1 => {
                    assert!(
                        body.contains("CPU only"),
                        "agent did not receive the existing layout"
                    );
                    r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"update-1","function":{"name":"widget","arguments":"{\"action\":\"update\",\"name\":\"system-monitor\",\"view\":{\"version\":1,\"type\":\"text\",\"text\":\"CPU and disk usage\"}}"}}]},"finish_reason":"tool_calls"}]}"#
                }
                _ => {
                    assert!(body.contains("widget updated: system-monitor (ui)"));
                    r#"{"choices":[{"delta":{"content":"Added disk usage to System monitor."},"finish_reason":"stop"}]}"#
                }
            };
            let reply = format!("data: {event}\n\ndata: [DONE]\n\n");
            step += 1;
            write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}", reply.len()).unwrap();
        }
    });

    let mut cfg = agent::Config {
        workdir: workspace,
        base_url: format!("http://{addr}/v1"),
        context_window: 32_768,
        max_turns: 8,
        compact: false,
        ..Default::default()
    };
    cfg.loop_cfg.mode = agent::LoopMode::Race;
    let mut app = FolkApp::new(cfg);
    app.composer.input = "Unsent draft".to_string();
    app.composer.pending_attachments.push(agent::Attachment {
        name: "Unsent attachment.txt".to_string(),
        saved_path: state.join("unsent.txt"),
        bytes: 17,
        kind: agent::AttachmentKind::File,
        inline_text: Some("Unsent attachment".to_string()),
    });
    std::fs::write(state.join("unsent.txt"), "Unsent attachment").unwrap();
    assert!(app.run_slash_command("/widget edit \"System monitor\""));
    assert_eq!(
        app.dialogs.widget_agent_request.as_ref().unwrap().target.as_deref(),
        Some("system-monitor")
    );
    app.send_widget_agent_request(Some("system-monitor"), "Add disk usage")
        .unwrap();
    app.close_widget_agent_request();
    server.join().unwrap();
    let deadline = Instant::now() + Duration::from_secs(8);
    while app.active_is_running() && Instant::now() < deadline {
        app.drain_events();
        thread::sleep(Duration::from_millis(10));
    }
    assert!(!app.active_is_running(), "agent did not finish");
    assert_eq!(app.composer.input, "Unsent draft");
    assert_eq!(app.composer.pending_attachments.len(), 1);
    let widget = &app.rp.custom[0];
    assert_eq!(widget.get_str("id"), Some("system-monitor"));
    assert_eq!(widget.get_num("refresh_secs"), Some(15.0));
    assert_eq!(widget.get_str("cmd"), Some("printf '{}'"));
    assert_eq!(
        widget.get("view").unwrap().get_str("text"),
        Some("CPU and disk usage")
    );
    assert!(app
        .lines
        .iter()
        .any(|line| line.contains("Added disk usage to System monitor.")));
}

fn read_request_body(stream: &mut TcpStream) -> Option<String> {
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    if !line.starts_with("POST ") {
        return None;
    }
    let mut length = None;
    loop {
        line.clear();
        assert!(reader.read_line(&mut line).unwrap() > 0);
        if line == "\r\n" {
            break;
        }
        if let Some((key, value)) = line.split_once(':') {
            if key.eq_ignore_ascii_case("content-length") {
                length = Some(value.trim().parse().unwrap());
            }
        }
    }
    let mut body = vec![0; length.expect("POST content length")];
    reader.read_exact(&mut body).unwrap();
    Some(String::from_utf8(body).unwrap())
}
