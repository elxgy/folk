mod context;
mod defs;
mod lenient_json;
#[cfg(test)]
mod tests;
mod web;
mod widget_view;
mod widgets;

pub use context::{context_breakdown, wire_context_breakdown, ContextBreakdown};
pub(crate) use context::{auto_prune_stale_tool_outputs, handle_context_prune, prunable_stats};
pub use defs::widget_tool_def;
pub(crate) use defs::{
    ask_oracle_tool_def, ask_user_tool_def, bash_tool_def, context_prune_tool_def,
    delegate_tool_def, plan_tool_def, repo_map_tool_def, web_fetch_tool_def, web_search_tool_def,
};
pub use lenient_json::{parse_tool_args_lenient, parse_tool_args_lenient_tracked};
pub use web::{
    decode_html_entities, extract_relevant_sections, handle_web_fetch, handle_web_search,
    html_to_markdown, validate_web_url, SearchResult,
};
pub use widgets::{
    global_widgets_dir, handle_widget_tool, handle_widget_tool_for_project, is_global_widget,
    load_custom_widgets, normalize_widget_file_spec, resolve_widget_asset_file,
    save_custom_widgets, widget_design_sheet, widget_slug, widgets_for_project, widgets_path,
};
pub use widget_view::validate_widget_view;
