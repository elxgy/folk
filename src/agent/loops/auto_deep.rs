use super::critic::{
    clone_hooks_without_steer, emit_deferred_final, emit_loop, is_cancelled, last_user_goal,
    load_latest_messages, recent_tool_evidence, run_critic_once, run_pass_with_stats_opts,
    run_single_shot_text,
};
use super::git::{
    changed_files_between_maps, git_diff_summary, git_dirty_fingerprint, is_git_repo,
};
use super::verify::{is_custom_verify_override, resolve_verify_specs, run_verify_step};
use super::LoopMode;
use crate::agent::transcript::write_transcript;
use crate::agent::{one_line, AgentEvent, AgentHooks, Config};
use crate::json::Value;

pub(super) fn run_auto_loop(
    cfg: &Config,
    initial: Vec<Value>,
    on_event: &(dyn Fn(&AgentEvent) + Sync),
    hooks: AgentHooks,
) -> Result<(), String> {
    let max_passes = cfg.loop_cfg.max_passes.clamp(2, 4);
    let max_fix = max_passes.saturating_sub(1);
    let cancel = hooks.cancel.clone();
    let confirm_oracle = hooks.confirm_oracle.clone();
    let confirm_bash = hooks.confirm_bash.clone();
    let ask_user = hooks.ask_user.clone();
    let goal = last_user_goal(&initial);
    let status_before = git_dirty_fingerprint(&cfg.workdir);

    let (res1, tools1, mut last_answer) =
        run_pass_with_stats_opts(cfg, initial.clone(), on_event, hooks, true);
    res1?;
    if is_cancelled(&cancel) {
        return Ok(());
    }

    let status_after = git_dirty_fingerprint(&cfg.workdir);
    let changed = changed_files_between_maps(&status_before, &status_after);
    let has_override = if !cfg.loop_cfg.verify_cmd.trim().is_empty() {
        is_custom_verify_override(&cfg.loop_cfg.verify_cmd)
    } else {
        crate::agent::load_project_config(&cfg.workdir)
            .and_then(|p| p.verify_cmd)
            .map(|v| is_custom_verify_override(&v))
            .unwrap_or(false)
    };
    if changed.is_empty() && !has_override && tools1 < 3 {
        emit_deferred_final(on_event, &last_answer);
        return Ok(());
    }

    let mut verify_status: Option<&'static str> = None;
    if !changed.is_empty() || has_override {
        let specs = resolve_verify_specs(cfg, &changed);
        if !specs.is_empty() {
            verify_status = run_verify_step(
                cfg,
                &initial,
                LoopMode::Auto,
                &specs,
                max_fix,
                2,
                max_passes,
                on_event,
                &cancel,
                &confirm_oracle,
                &confirm_bash,
                &ask_user,
                &mut last_answer,
            )?;
        }
    }

    if is_cancelled(&cancel) {
        return Ok(());
    }

    emit_loop(
        on_event,
        LoopMode::Auto,
        max_passes,
        max_passes,
        "fresh-context review checking result…",
    );
    let diff = if is_git_repo(&cfg.workdir) {
        git_diff_summary(&cfg.workdir, 8000)
    } else {
        String::new()
    };
    let latest_msgs = load_latest_messages(cfg, &initial);
    let evidence = recent_tool_evidence(&latest_msgs, 4000);
    let critique = match run_critic_once(
        cfg,
        &goal,
        &last_answer,
        &diff,
        &evidence,
        verify_status,
        cancel.as_deref(),
    ) {
        Ok(c) => c,
        Err(e) if e == crate::http::CANCELLED_ERR => return Ok(()),
        Err(e) => {
            emit_loop(
                on_event,
                LoopMode::Auto,
                max_passes,
                max_passes,
                format!("review skipped: {e}"),
            );
            emit_deferred_final(on_event, &last_answer);
            return Ok(());
        }
    };
    if critique.trim().is_empty() {
        emit_loop(
            on_event,
            LoopMode::Auto,
            max_passes,
            max_passes,
            "review returned empty; skipping",
        );
        emit_deferred_final(on_event, &last_answer);
        return Ok(());
    }
    if critique.trim().to_ascii_uppercase().starts_with("LGTM") {
        emit_loop(
            on_event,
            LoopMode::Auto,
            max_passes,
            max_passes,
            "review approved (LGTM)",
        );
        emit_deferred_final(on_event, &last_answer);
        return Ok(());
    }
    emit_loop(
        on_event,
        LoopMode::Auto,
        max_passes,
        max_passes,
        format!("refining: {}", one_line(&critique, 72)),
    );
    let pre_refine_status = git_dirty_fingerprint(&cfg.workdir);
    let mut msgs = latest_msgs;
    msgs.push(Value::obj(vec![
        ("role".into(), Value::str("user")),
        (
            "content".into(),
            Value::str(format!(
                "[Second look]:\n{critique}\n\nFix any concrete issues above (verify in the workspace if needed), then write a single, complete, standalone final answer directly to the user. Do not mention this review, say 'Fair points', apologize, or reference an earlier draft."
            )),
        ),
    ]));
    let (res_n, _, ans_n) = run_pass_with_stats_opts(
        cfg,
        msgs,
        on_event,
        clone_hooks_without_steer(&cancel, &confirm_oracle, &confirm_bash, &ask_user),
        true,
    );
    res_n?;
    if !ans_n.trim().is_empty() {
        last_answer = ans_n;
    }
    let post_refine_changed =
        changed_files_between_maps(&pre_refine_status, &git_dirty_fingerprint(&cfg.workdir));
    if !post_refine_changed.is_empty() {
        let specs = resolve_verify_specs(cfg, &post_refine_changed);
        if !specs.is_empty() {
            let _ = run_verify_step(
                cfg,
                &initial,
                LoopMode::Auto,
                &specs,
                0,
                max_passes,
                max_passes,
                on_event,
                &cancel,
                &confirm_oracle,
                &confirm_bash,
                &ask_user,
                &mut last_answer,
            )?;
        }
    }
    emit_deferred_final(on_event, &last_answer);
    Ok(())
}

fn append_to_user_text(msg: &mut Value, suffix: &str) -> Option<String> {
    let Value::Obj(pairs) = msg else {
        return None;
    };
    let (_, content) = pairs.iter_mut().find(|(k, _)| k == "content")?;
    match content {
        Value::Str(s) => {
            let orig = s.clone();
            s.push_str(suffix);
            Some(orig)
        }
        Value::Arr(items) => {
            for item in items.iter_mut() {
                if let Value::Obj(ip) = item {
                    let is_text = ip
                        .iter()
                        .any(|(k, v)| k == "type" && v.as_str() == Some("text"));
                    if is_text {
                        if let Some((_, Value::Str(t))) = ip.iter_mut().find(|(k, _)| k == "text") {
                            let orig = t.clone();
                            t.push_str(suffix);
                            return Some(orig);
                        }
                    }
                }
            }
            None
        }
        _ => None,
    }
}

fn strip_ephemeral_note(msg: &mut Value, orig: &str) -> bool {
    let Value::Obj(pairs) = msg else {
        return false;
    };
    let Some((_, content)) = pairs.iter_mut().find(|(k, _)| k == "content") else {
        return false;
    };
    match content {
        Value::Str(mc) if mc.contains("<recurrent_notes ephemeral=\"true\">") => {
            *mc = orig.to_string();
            true
        }
        Value::Arr(items) => {
            for item in items.iter_mut() {
                if let Value::Obj(ip) = item {
                    let is_text = ip
                        .iter()
                        .any(|(k, v)| k == "type" && v.as_str() == Some("text"));
                    if is_text {
                        if let Some((_, Value::Str(t))) = ip.iter_mut().find(|(k, _)| k == "text") {
                            if t.contains("<recurrent_notes ephemeral=\"true\">") {
                                *t = orig.to_string();
                                return true;
                            }
                        }
                    }
                }
            }
            false
        }
        _ => false,
    }
}

pub(super) fn run_deep_loop(
    cfg: &Config,
    initial: Vec<Value>,
    on_event: &(dyn Fn(&AgentEvent) + Sync),
    hooks: AgentHooks,
) -> Result<(), String> {
    let total = 3usize;
    let cancel = hooks.cancel.clone();
    let confirm_oracle = hooks.confirm_oracle.clone();
    let confirm_bash = hooks.confirm_bash.clone();
    let ask_user = hooks.ask_user.clone();
    let goal = last_user_goal(&initial);
    let status_before = git_dirty_fingerprint(&cfg.workdir);

    emit_loop(
        on_event,
        LoopMode::Deep,
        1,
        total,
        "drafting initial approach…",
    );
    let mut draft_msgs = initial.clone();
    let draft_suffix =
        "\n\nDraft a concise initial plan or solution hypothesis before acting (no tools yet).";
    let appended = draft_msgs
        .iter_mut()
        .rev()
        .find(|m| m.get_str("role") == Some("user"))
        .and_then(|m| append_to_user_text(m, draft_suffix))
        .is_some();
    if !appended {
        draft_msgs.push(Value::obj(vec![
            ("role".into(), Value::str("user")),
            (
                "content".into(),
                Value::str(
                    "Draft a concise initial plan or solution hypothesis before acting (no tools yet).",
                ),
            ),
        ]));
    }
    let draft = match run_single_shot_text(cfg, &draft_msgs, 0.35, 2048, cancel.as_deref()) {
        Ok(d) => d,
        Err(e) if e == crate::http::CANCELLED_ERR => return Ok(()),
        Err(_) => String::new(),
    };
    if is_cancelled(&cancel) {
        return Ok(());
    }

    let critique = if !draft.is_empty() {
        emit_loop(on_event, LoopMode::Deep, 2, total, "adversarial critique…");
        let crit_sys = Value::obj(vec![
            ("role".into(), Value::str("system")),
            (
                "content".into(),
                Value::str(
                    "Challenge the draft approach rigorously: identify hidden assumptions, edge cases, simpler alternatives, and likely failure modes. Be concise.",
                ),
            ),
        ]);
        let crit_user = Value::obj(vec![
            ("role".into(), Value::str("user")),
            (
                "content".into(),
                Value::str(format!("Goal:\n{goal}\n\nDraft:\n{draft}")),
            ),
        ]);
        match run_single_shot_text(cfg, &[crit_sys, crit_user], 0.25, 2048, cancel.as_deref()) {
            Ok(c) => c,
            Err(e) if e == crate::http::CANCELLED_ERR => return Ok(()),
            Err(_) => String::new(),
        }
    } else {
        String::new()
    };
    if is_cancelled(&cancel) {
        return Ok(());
    }

    emit_loop(
        on_event,
        LoopMode::Deep,
        3,
        total,
        "synthesizing & executing…",
    );
    // Ephemeral guidance: injected only for the synthesis run, never polluting saved transcript.
    let mut synth_initial = initial.clone();
    let mut last_answer: String;
    let res = if !draft.is_empty() || !critique.is_empty() {
        let mut note = String::new();
        note.push_str("\n\n<recurrent_notes ephemeral=\"true\">\n");
        if !draft.is_empty() {
            note.push_str(&format!("Initial draft:\n{draft}\n\n"));
        }
        if !critique.is_empty() {
            note.push_str(&format!("Adversarial critique:\n{critique}\n"));
        }
        note.push_str("</recurrent_notes>");
        let orig = synth_initial
            .last_mut()
            .and_then(|m| append_to_user_text(m, &note));
        if let Some(orig) = orig {
            let (r, _, ans) = run_pass_with_stats_opts(cfg, synth_initial, on_event, hooks, true);
            last_answer = ans;
            // Clean ephemeral block out of persisted transcript.json so future KV stays lean.
            if let Some(sd) = cfg.session_dir.as_ref() {
                let mut saved = crate::agent::load_transcript_file(&sd.join("transcript.json"));
                for m in &mut saved {
                    if strip_ephemeral_note(m, &orig) {
                        break;
                    }
                }
                if let Err(err) = write_transcript(cfg, &saved) {
                    on_event(&AgentEvent::Warning { message: err });
                }
            }
            r
        } else {
            let (r, _, ans) = run_pass_with_stats_opts(cfg, initial.clone(), on_event, hooks, true);
            last_answer = ans;
            r
        }
    } else {
        let (r, _, ans) = run_pass_with_stats_opts(cfg, initial.clone(), on_event, hooks, true);
        last_answer = ans;
        r
    };
    res?;
    if is_cancelled(&cancel) {
        return Ok(());
    }
    let changed = changed_files_between_maps(&status_before, &git_dirty_fingerprint(&cfg.workdir));
    if !changed.is_empty() {
        let specs = resolve_verify_specs(cfg, &changed);
        if !specs.is_empty() {
            let _ = run_verify_step(
                cfg,
                &initial,
                LoopMode::Deep,
                &specs,
                1,
                total,
                total,
                on_event,
                &cancel,
                &confirm_oracle,
                &confirm_bash,
                &ask_user,
                &mut last_answer,
            )?;
        }
    }
    emit_deferred_final(on_event, &last_answer);
    Ok(())
}
