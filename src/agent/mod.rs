mod attachments;
mod bash;
mod budget;
mod chat;
mod config;
mod edit;
mod events;
mod leases;
pub use leases::{session_writer, SessionWriterGuard};
mod loops;
mod models;
mod oracle;
mod plan;
mod project;
mod prompt;
mod repomap;
mod resources;
pub use resources::{bounded_output, bounded_output_truncated, configure_child, widget_shell};
mod runner;
mod session;
mod subagent;
#[cfg(test)]
mod tests;
mod tool_dispatch;
mod tools;
mod transcript;

pub use attachments::{
    base64_encode, build_user_message, content_text_only, count_message_images, detect_image_mime,
    expand_file_mentions, extract_display_parts, message_display_line, png_dimensions,
    prepare_file_attachment, save_image_bytes, Attachment, AttachmentKind,
};
pub use bash::{detect_destructive_bash, run_bash_streaming, run_bash_with_code, DestructiveCommand};
pub use budget::{estimate_str_tokens, estimate_value_tokens, ContextBudget, ContextPressure};
pub use chat::{active_tool_schema_tokens, is_local_url, TurnTimings};
pub use config::{Config, DEFAULT_BASE_URL, DEFAULT_MAX_TOKENS, DEFAULT_MAX_TURNS, DEFAULT_MODEL};
pub use edit::{apply_edit_file, apply_edit_file_checked, edit_file_tool_def, file_revision_token};
pub use events::{AgentEvent, AgentHooks, UserQuestionOption, UserQuestionRequest};
pub use loops::{
    apply_goal_worktree, cleanup_goal_pass_dirs, command_exists, detect_project_check_label,
    detect_verify_cmd, detect_verify_spec, detect_verify_specs, discard_goal,
    effective_verify_summary, format_check_labels, goal_state_path, load_goal_state,
    parse_goal_command, read_goal_worktree_patch, remove_goal_state, remove_goal_worktree,
    try_read_goal_worktree_patch, worktree_changed_files,
    run_agent_with_loop, run_goal_loop, save_goal_state, CriterionStatus, GoalCommand,
    GoalCriterion, GoalLedgerEntry, GoalRunMode, GoalState, GoalStatus, LoopConfig, LoopMode,
    VerifySpec, GOAL_WORKTREE_NAME,
};
pub use models::{
    basalt_control, detect_model, fetch_health_timeout, fetch_models, fetch_models_timeout,
    fetch_models_with_key, fetch_slot_status_timeout, fetch_slots_timeout, find_basalt_bin,
    parse_health, parse_models, parse_slot_status, start_local_basalt, stop_local_basalt,
    ModelInfo, ServerHealth, SlotStatus,
};
pub use oracle::{
    append_oracle_exchange, build_oracle_plan_question, format_oracle_model_variant,
    parse_oracle_plan_steps, probe_opencode, run_oracle, split_oracle_model_variant,
    OpenCodeAgentInfo, OpenCodeCatalog, OpenCodeModelInfo, OracleConfig, OracleRequest,
};
pub use plan::{
    clear_completed_plan, load_plan, load_roles, plan_path, plan_summary_line, save_plan,
};
pub use project::{
    apply_project_config, expand_custom_command, load_custom_commands, load_custom_commands_from,
    load_project_config, normalize_reasoning_effort, parse_verify_cmd_value, short_verify_label,
    CustomCommand, ProjectConfig, PROJECT_CONFIG_FILE,
};
pub use prompt::{
    estimate_tokens, estimate_wire_tokens, initial_messages, load_or_init_messages,
    load_or_init_messages_for_config, load_or_init_messages_with_attachments,
    load_project_instructions, load_transcript_file, system_message, system_message_for_workdir,
    system_message_with_options, system_prompt, system_prompt_with_options, user_message,
    COMPACTION_BRIDGE_ACK,
};
pub use repomap::{
    build_repo_map, read_workspace_range, read_workspace_range_with_session,
    search_workspace_literal,
};
pub use runner::{run_agent, run_agent_with_cancel, run_agent_with_hooks};
pub(crate) use runner::one_line;
pub use session::{
    append_run_metric, append_run_metric_to, env_var, folk_home_dir, new_session_dir,
    resolve_server_caps, resolve_slots, resolve_window, RunMetric,
};
pub use subagent::{subagent_concurrency, MAX_DELEGATE_BATCH};
pub(crate) use tools::is_managed_runtime;
pub use tools::{
    context_breakdown, decode_html_entities, ensure_searxng_running, extract_relevant_sections,
    global_widgets_dir, handle_web_fetch, handle_web_search, handle_widget_tool,
    handle_widget_tool_for_project, html_to_markdown, install_searxng, is_global_widget,
    is_local_searxng_url, load_custom_widgets, managed_searxng_pid, normalize_widget_file_spec,
    normalized_searxng_url, parse_local_port, parse_tool_args_lenient,
    parse_tool_args_lenient_tracked, probe_searxng_health, remove_searxng_data,
    resolve_widget_asset_file, save_custom_widgets, searxng_dir, searxng_installed,
    searxng_pid_path, searxng_status, smart_prune_messages, start_searxng, stop_searxng,
    stop_searxng_if_owned, validate_web_url, validate_widget_view, widget_design_sheet,
    widget_slug, widgets_for_project, widgets_path, wire_context_breakdown,
    write_searxng_settings, ContextBreakdown, PruneLevel, PruneReport, SearchResult,
    SearxngStatus, DEFAULT_SEARXNG_PORT, DEFAULT_SEARXNG_URL,
};
pub use transcript::{compact_messages, compact_messages_if_needed};
pub use transcript::write_transcript;
