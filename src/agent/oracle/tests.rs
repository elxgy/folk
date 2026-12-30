use super::catalog::{
    parse_opencode_agents, parse_opencode_api_models, parse_opencode_default_model,
    parse_opencode_models_output, parse_opencode_providers, parse_opencode_version,
};
use super::runner::{
    build_opencode_config_content, parse_opencode_output, redact_sensitive_git_diff,
    validate_workspace_files,
};
use super::*;
use crate::agent::Config;
use crate::http::CANCELLED_ERR;
use crate::json::Value;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

pub(crate) static OPENCODE_ENV_LOCK: Mutex<()> = Mutex::new(());

#[test]
fn parse_opencode_output_extracts_text_parts_and_falls_back() {
    let jsonl = r#"{"type":"step_start","part":{"type":"step-start"}}
{"type":"text","part":{"type":"text","text":"First finding."}}
{"type":"text","part":{"type":"text","text":"Second line."}}"#;
    assert_eq!(parse_opencode_output(jsonl), "First finding.\nSecond line.");
    assert_eq!(parse_opencode_output("plain answer"), "plain answer");
    assert_eq!(parse_opencode_output("   "), "");
}

#[test]
fn validate_workspace_files_rejects_traversal_and_absolute() {
    let dir = std::env::temp_dir().join(format!("folk-oracle-ws-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("ok.txt"), "hello").unwrap();
    let ok = validate_workspace_files(&dir, &["ok.txt".to_string()]).unwrap();
    assert_eq!(ok.len(), 1);
    assert!(validate_workspace_files(&dir, &["../etc/passwd".to_string()]).is_err());
    assert!(validate_workspace_files(&dir, &["/etc/passwd".to_string()]).is_err());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn opencode_backend_runs_stub_binary_with_archived_flag() {
    let dir = std::env::temp_dir().join(format!("folk-oracle-bin-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("sample.rs"), "fn main() {}\n").unwrap();
    let stub = dir.join("fake-opencode.sh");
    fs::write(
        &stub,
        "#!/bin/sh\nprintf '{\"type\":\"text\",\"part\":{\"type\":\"text\",\"text\":\"advice for %s\"}}\\n' \"$1\"\n",
    )
    .unwrap();
    let mut perms = fs::metadata(&stub).unwrap().permissions();
    perms.set_mode(0o755);
    fs::set_permissions(&stub, perms).unwrap();
    let _guard = OPENCODE_ENV_LOCK.lock().unwrap();
    std::env::set_var("FOLK_OPENCODE_BIN", &stub);
    let mut cfg = Config {
        workdir: dir.clone(),
        ..Config::default()
    };
    cfg.oracle.mode = "auto".into();
    let req = OracleRequest {
        kind: "debug".into(),
        question: "why fail?".into(),
        files: vec!["sample.rs".into()],
        include_diff: false,
        model_label: "test-model".into(),
    };
    let res = run_oracle(&cfg, &req, None).unwrap();
    std::env::remove_var("FOLK_OPENCODE_BIN");
    drop(_guard);
    assert!(res.contains("advice for run"), "got: {res}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn build_opencode_config_content_disables_background_compaction_and_preserves_user_keys() {
    assert_eq!(
        build_opencode_config_content(None),
        r#"{"compaction":{"background":false}}"#
    );
    assert_eq!(
        build_opencode_config_content(Some("not-json")),
        r#"{"compaction":{"background":false}}"#
    );
    let merged = build_opencode_config_content(Some(
        r#"{"model":"foo","compaction":{"auto":true,"background":true}}"#,
    ));
    let v = crate::json::parse(&merged).unwrap();
    assert_eq!(v.get_str("model"), Some("foo"));
    let comp = v.get("compaction").unwrap();
    assert!(matches!(comp.get("auto"), Some(Value::Bool(true))));
    assert!(matches!(comp.get("background"), Some(Value::Bool(false))));
}

#[test]
fn classify_oracle_error_flags_sqlite_busy_and_redacts_secret() {
    let _guard = OPENCODE_ENV_LOCK.lock().unwrap();
    std::env::set_var("OPENCODE_PASSWORD", "sk-super-secret");
    let msg = classify_oracle_error("Error: SQLITE_BUSY with key sk-super-secret");
    assert!(msg.starts_with("OpenCode database is busy"));
    assert!(!msg.contains("sk-super-secret"));
    assert!(msg.contains("[REDACTED]"));
    let plain = classify_oracle_error("network timeout bearer sk-super-secret");
    std::env::remove_var("OPENCODE_PASSWORD");
    drop(_guard);
    assert!(!plain.starts_with("OpenCode database is busy"));
    assert!(!plain.contains("sk-super-secret"));
}

#[test]
fn opencode_backend_cancel_terminates_cleanly_with_sigterm() {
    let dir = std::env::temp_dir().join(format!("folk-oracle-cancel-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let marker = dir.join("got-sigterm");
    let stub = dir.join("slow-opencode.sh");
    fs::write(
        &stub,
        format!(
            "#!/bin/sh\ntrap 'echo yes > \"{}\"; exit 0' TERM\nsleep 10\n",
            marker.display()
        ),
    )
    .unwrap();
    let mut perms = fs::metadata(&stub).unwrap().permissions();
    perms.set_mode(0o755);
    fs::set_permissions(&stub, perms).unwrap();
    let _guard = OPENCODE_ENV_LOCK.lock().unwrap();
    std::env::set_var("FOLK_OPENCODE_BIN", &stub);
    let cancel = Arc::new(AtomicBool::new(false));
    let cancel_bg = cancel.clone();
    let flipper = thread::spawn(move || {
        thread::sleep(Duration::from_millis(120));
        cancel_bg.store(true, Ordering::Relaxed);
    });
    let mut cfg = Config {
        workdir: dir.clone(),
        ..Config::default()
    };
    cfg.oracle.mode = "auto".into();
    let req = OracleRequest {
        kind: "debug".into(),
        question: "cancel me".into(),
        files: vec![],
        include_diff: false,
        model_label: "test-model".into(),
    };
    let t0 = Instant::now();
    let res = run_oracle(&cfg, &req, Some(&cancel));
    flipper.join().unwrap();
    std::env::remove_var("FOLK_OPENCODE_BIN");
    drop(_guard);
    assert_eq!(res.unwrap_err(), CANCELLED_ERR);
    assert!(t0.elapsed() < Duration::from_secs(2));
    assert!(
        marker.exists(),
        "child should have received SIGTERM before SIGKILL"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn parse_opencode_api_catalog_extracts_providers_variants_default_and_agents() {
    assert_eq!(parse_opencode_version("opencode v2.6.7\n"), "2.6.7");
    assert_eq!(parse_opencode_version("1.4.2"), "1.4.2");
    assert_eq!(parse_opencode_version("opencode v2.6.7 (abc1234)"), "2.6.7");
    assert_eq!(parse_opencode_version("  opencode 2.6.7  extra  "), "2.6.7");

    assert_eq!(
        split_oracle_model_variant("opencode-go/glm-5.4#high"),
        ("opencode-go/glm-5.4", Some("high"))
    );
    assert_eq!(
        split_oracle_model_variant("opencode-go/glm-5.4#"),
        ("opencode-go/glm-5.4", None)
    );
    assert_eq!(
        split_oracle_model_variant("  opencode-go/glm-5.4 "),
        ("opencode-go/glm-5.4", None)
    );
    assert_eq!(
        format_oracle_model_variant("opencode-go/glm-5.4", Some("high")),
        "opencode-go/glm-5.4#high"
    );
    assert_eq!(
        format_oracle_model_variant("opencode-go/glm-5.4", None),
        "opencode-go/glm-5.4"
    );

    let providers = parse_opencode_providers(
        r#"{"data":[{"id":"opencode-go","name":"OpenCode Go"},{"id":"basalt","name":"Basalt"}]}"#,
    );
    let default = parse_opencode_default_model(
        r#"{"data":{"providerID":"opencode-go","id":"glm-5.4"}}"#,
    );
    assert_eq!(default.as_deref(), Some("opencode-go/glm-5.4"));

    let models = parse_opencode_api_models(
        r#"{"data":[
            {"providerID":"opencode-go","id":"glm-5.4","name":"GLM-5.4","status":"active","enabled":true,"variants":[{"id":"low"},{"id":"high"}]},
            {"providerID":"opencode-go","id":"old-m","name":"Old M","status":"deprecated","enabled":true,"variants":[]},
            {"providerID":"basalt","id":"disabled-m","name":"Disabled","status":"active","enabled":false,"variants":[]},
            {"providerID":"opencode-go","id":"glm-5.4","name":"GLM-5.4 dup","status":"active","enabled":true}
        ]}"#,
        &providers,
        default.as_deref(),
    );
    assert_eq!(models.len(), 2);
    assert_eq!(models[0].slug, "opencode-go/glm-5.4");
    assert_eq!(models[0].provider, "OpenCode Go");
    assert_eq!(models[0].variants, vec!["low", "high"]);
    assert!(models[0].is_default);
    assert!(!models[0].deprecated);
    assert_eq!(models[1].slug, "opencode-go/old-m");
    assert!(models[1].deprecated);

    let agents = parse_opencode_agents(
        r#"{"data":[
            {"id":"build","name":"Build","mode":"primary","hidden":false,"permissions":[{"action":"*","resource":"*","effect":"allow"}]},
            {"id":"goal","name":"goal","mode":"primary","hidden":false,"permissions":[{"action":"*","resource":"*","effect":"allow"},{"action":"subagent","resource":"*","effect":"allow"}]},
            {"id":"title","name":"Title","mode":"primary","hidden":true},
            {"id":"explore","name":"Explore","mode":"subagent","hidden":false},
            {"id":"plan","name":"Plan","mode":"primary","hidden":false,"permissions":[{"action":"*","resource":"*","effect":"allow"},{"action":"edit","resource":"*","effect":"deny"},{"action":"edit","resource":"/tmp/plan/*","effect":"allow"}]}
        ]}"#,
    );
    assert_eq!(agents.len(), 3);
    assert_eq!(agents[0].id, "plan");
    assert!(agents[0].read_only);
    assert_eq!(agents[1].id, "build");
    assert!(!agents[1].read_only);
    assert_eq!(agents[2].id, "goal");
    assert!(!agents[2].read_only);
}

#[test]
fn parse_opencode_models_output_handles_plain_slugs_and_noise() {
    let raw = "\n\x1b[32mopencode-go/glm-5.4\x1b[0m\nbasalt/inkling2\nINFO loading\n\nopencode-go/glm-5.4\n--flag\nno-slash\n";
    let models = parse_opencode_models_output(raw);
    assert_eq!(models.len(), 2);
    assert_eq!(models[0].slug, "basalt/inkling2");
    assert_eq!(models[0].provider, "basalt");
    assert_eq!(models[0].name, "inkling2");
    assert_eq!(models[1].slug, "opencode-go/glm-5.4");
}

#[test]
fn probe_opencode_reads_v2_api_and_falls_back_to_models() {
    let dir = std::env::temp_dir().join(format!("folk-oracle-probe-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();

    let stub_v2 = dir.join("fake-opencode-v2.sh");
    fs::write(
        &stub_v2,
        r#"#!/bin/sh
if [ "$1" = "--version" ]; then echo "opencode v2.6.7"; exit 0; fi
if [ "$1" = "api" ] && [ "$2" = "GET" ]; then
  case "$3" in
    /api/model) echo '{"data":[{"providerID":"opencode-go","id":"glm-5.4","name":"GLM-5.4","status":"active","enabled":true,"variants":[{"id":"low"},{"id":"high"}]}]}' ;;
    /api/provider) echo '{"data":[{"id":"opencode-go","name":"OpenCode Go"}]}' ;;
    /api/model/default) echo '{"data":{"providerID":"opencode-go","id":"glm-5.4"}}' ;;
    /api/agent) echo '{"data":[{"id":"build","name":"Build","mode":"primary","hidden":false},{"id":"plan","name":"Plan","mode":"primary","hidden":false}]}' ;;
    *) exit 1 ;;
  esac
  exit 0
fi
exit 1
"#,
    )
    .unwrap();
    let mut perms = fs::metadata(&stub_v2).unwrap().permissions();
    perms.set_mode(0o755);
    fs::set_permissions(&stub_v2, perms).unwrap();

    let stub_fb = dir.join("fake-opencode-fb.sh");
    fs::write(
        &stub_fb,
        r#"#!/bin/sh
if [ "$1" = "--version" ]; then echo "opencode v1.9.0"; exit 0; fi
if [ "$1" = "models" ]; then printf 'opencode-go/kimi-k3\nbasalt/inkling2\n'; exit 0; fi
exit 1
"#,
    )
    .unwrap();
    let mut perms2 = fs::metadata(&stub_fb).unwrap().permissions();
    perms2.set_mode(0o755);
    fs::set_permissions(&stub_fb, perms2).unwrap();

    let _guard = OPENCODE_ENV_LOCK.lock().unwrap();
    std::env::set_var("FOLK_OPENCODE_BIN", &stub_v2);
    let cat_v2 = probe_opencode(&dir);
    std::env::set_var("FOLK_OPENCODE_BIN", &stub_fb);
    let cat_fb = probe_opencode(&dir);
    std::env::remove_var("FOLK_OPENCODE_BIN");
    drop(_guard);

    let cat_v2 = cat_v2.unwrap();
    assert_eq!(cat_v2.version, "2.6.7");
    assert_eq!(cat_v2.default_model.as_deref(), Some("opencode-go/glm-5.4"));
    assert_eq!(cat_v2.models.len(), 1);
    assert_eq!(cat_v2.models[0].provider, "OpenCode Go");
    assert_eq!(cat_v2.models[0].variants, vec!["low", "high"]);
    assert!(cat_v2.models[0].is_default);
    assert_eq!(cat_v2.agents.len(), 2);
    assert_eq!(cat_v2.agents[0].id, "plan");

    let cat_fb = cat_fb.unwrap();
    assert_eq!(cat_fb.version, "1.9.0");
    assert_eq!(cat_fb.models.len(), 2);
    assert_eq!(cat_fb.models[0].slug, "basalt/inkling2");
    assert_eq!(cat_fb.models[1].slug, "opencode-go/kimi-k3");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn oracle_plan_builder_and_step_parser_extract_clean_steps() {
    let q = build_oracle_plan_question("Add dark mode", "src/theme.rs\n  L1: pub struct Theme");
    assert!(q.contains("Add dark mode"));
    assert!(q.contains("## Steps"));
    assert!(q.contains("src/theme.rs"));

    let reply = "Overview paragraph\n\n## Steps\n1. **Update** `src/theme.rs` tokens\n2. Add toggle in `src/settings.rs`\n- [ ] Verify with `cargo test`\n\n## Risks\n- Keep contrast readable\n";
    let steps = parse_oracle_plan_steps(reply);
    assert_eq!(
        steps,
        vec![
            "Update src/theme.rs tokens",
            "Add toggle in src/settings.rs",
            "Verify with cargo test",
        ]
    );

    let fallback = "- First check foo.rs\n- First check foo.rs\n* Run tests\n";
    assert_eq!(
        parse_oracle_plan_steps(fallback),
        vec!["First check foo.rs", "Run tests"]
    );
}

#[test]
fn validate_workspace_files_blocks_secrets_and_symlinks_but_allows_code_and_templates() {
    let dir = std::env::temp_dir().join(format!(
        "folk-oracle-secrets-{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("certs")).unwrap();
    fs::create_dir_all(dir.join("src/auth")).unwrap();
    fs::create_dir_all(dir.join(".ssh")).unwrap();
    fs::create_dir_all(dir.join("config")).unwrap();

    // Sensitive files that MUST be blocked.
    let blocked_files = [
        ".env",
        ".env.local",
        ".env.production",
        ".env.example.local",
        "config/prod.env",
        ".envrc",
        "certs/server.pem",
        "certs/tls.key",
        "certs/keystore.p12",
        "certs/id_ed25519",
        ".ssh/config",
        ".npmrc",
        ".netrc",
        ".git-credentials",
        "config/gcp-credentials.json",
        "config/my-service-account.json",
        "config/client_secret_web.json",
        "config/prod.secrets.yaml",
        "terraform.tfvars",
        "terraform.tfstate",
    ];
    for rel in blocked_files {
        fs::write(dir.join(rel), "TOP_SECRET=123\n").unwrap();
        let err = validate_workspace_files(&dir, &[rel.to_string()])
            .expect_err(&format!("expected '{rel}' to be blocked"));
        assert!(
            err.contains("oracle blocked sensitive file"),
            "unexpected error for {rel}: {err}"
        );
    }

    // Symlink pointing to a secret file MUST be blocked via canonical path.
    std::os::unix::fs::symlink(dir.join(".env"), dir.join("readme.txt")).unwrap();
    let sym_err = validate_workspace_files(&dir, &["readme.txt".to_string()]).unwrap_err();
    assert!(sym_err.contains("oracle blocked sensitive file"), "{sym_err}");

    // Safe templates, public keys, and source code MUST be allowed.
    let allowed_files = [
        ".env.example",
        ".env.sample",
        ".env.template",
        "config/secrets.example.yaml",
        "config/credentials.sample.json",
        "certs/id_ed25519.pub",
        "src/auth/credentials.rs",
        "src/auth/secrets.rs",
        "src/auth/id_rsa_test.rs",
        "Cargo.toml",
    ];
    for rel in allowed_files {
        fs::write(dir.join(rel), "// safe sample\n").unwrap();
        validate_workspace_files(&dir, &[rel.to_string()])
            .expect(&format!("expected '{rel}' to be allowed"));
    }

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn redact_sensitive_git_diff_omits_secret_hunks_and_keeps_source_hunks() {
    let diff = "\
diff --git a/src/lib.rs b/src/lib.rs
index 1111111..2222222 100644
--- a/src/lib.rs
+++ b/src/lib.rs
@@ -1 +1 @@
-old
+new
diff --git a/.env b/.env
new file mode 100644
--- /dev/null
+++ b/.env
@@ -0,0 +1 @@
+OPENAI_API_KEY=sk-secret-value
diff --git a/certs/server.pem b/certs/server.pem
new file mode 100644
Binary files /dev/null and b/certs/server.pem differ
diff --git a/.env.example b/.env.example
--- a/.env.example
+++ b/.env.example
@@ -1 +1 @@
+OPENAI_API_KEY=your-key-here
";
    let redacted = redact_sensitive_git_diff(diff);
    assert!(redacted.contains("+new"), "{redacted}");
    assert!(redacted.contains("OPENAI_API_KEY=your-key-here"), "{redacted}");
    assert!(!redacted.contains("sk-secret-value"), "{redacted}");
    assert!(redacted.contains("[omitted sensitive file from Oracle diff: .env"), "{redacted}");
    assert!(
        redacted.contains("[omitted sensitive file from Oracle diff: certs/server.pem"),
        "{redacted}"
    );
}
