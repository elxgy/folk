mod context;
mod defs;
mod lenient_json;
#[cfg(test)]
mod tests;
mod web;
mod widget_view;
mod widgets;

pub use context::{
    context_breakdown, smart_prune_messages, wire_context_breakdown, ContextBreakdown, PruneLevel,
    PruneReport,
};
#[cfg(test)]
pub(crate) use context::auto_prune_stale_tool_outputs;
pub(crate) use context::{handle_context_prune, prunable_stats};
pub use defs::widget_tool_def;
pub(crate) use defs::{
    ask_oracle_tool_def, ask_user_tool_def, bash_tool_def, context_prune_tool_def,
    delegate_tool_def, plan_tool_def, repo_map_tool_def, web_fetch_tool_def, web_search_tool_def,
};
pub use lenient_json::{parse_tool_args_lenient, parse_tool_args_lenient_tracked};
pub(crate) use web::searxng::is_managed_runtime;
pub use web::{
    decode_html_entities, ensure_searxng_running, extract_relevant_sections, handle_web_fetch,
    handle_web_search, html_to_markdown, install_searxng, is_local_searxng_url,
    managed_searxng_pid, normalized_searxng_url, parse_local_port, probe_searxng_health,
    remove_searxng_data, searxng_dir, searxng_installed, searxng_pid_path, searxng_status,
    start_searxng, stop_searxng, stop_searxng_if_owned, validate_web_url, write_searxng_settings,
    SearchResult, SearxngStatus, DEFAULT_SEARXNG_PORT, DEFAULT_SEARXNG_URL,
};
pub use widgets::{
    global_widgets_dir, handle_widget_tool, handle_widget_tool_for_project, is_global_widget,
    load_custom_widgets, normalize_widget_file_spec, resolve_widget_asset_file,
    save_custom_widgets, widget_design_sheet, widget_slug, widgets_for_project, widgets_path,
};
pub use widget_view::validate_widget_view;
