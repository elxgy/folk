// Virtualized code & git-diff viewer module.
pub(crate) mod model;
pub(crate) mod view;

#[allow(unused_imports)]
pub(crate) use model::{
    build_display_lines_mode, count_diff_lines, file_lang, load_diff_view, load_file_view,
    search_match_rows, DisplayLine, FileView,
};
