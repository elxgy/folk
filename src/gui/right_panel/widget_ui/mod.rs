// Native declarative widget data resolution, runtime, and GPU rendering.
pub(crate) mod charts;
pub(crate) mod data;
pub(crate) mod render;
pub(crate) mod runtime;
pub(crate) mod svg;

#[allow(unused_imports)]
pub(crate) use render::{render_native_view, NativeAction};
#[allow(unused_imports)]
pub(crate) use runtime::{
    command_workdir, test_data_command_for_scope, web_url, workspace_file, workspace_layout,
    NativeWidgets, ProviderStatus,
};
