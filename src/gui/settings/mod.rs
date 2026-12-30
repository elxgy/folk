// T3-style spacious Settings overlay: grouped left sidebar nav with live search,
// clickable breadcrumb header, centered readable section-card layout, and shared
// borderless whole-block-highlight setting primitives.
mod appearance;
mod info;
mod model_server;
mod oracle_picker;
mod projects;

#[cfg(test)]
pub(crate) use oracle_picker::{
    build_oracle_picker_entries, oracle_picker_index_for, OraclePickEntry,
};
pub(crate) use oracle_picker::oracle_variant_label;

use crate::gui::persistence::project_name;
use crate::gui::root::FolkRoot;
use crate::gui::theme::{
    icon, spx as px, with_alpha, Ico, Theme, MONO_FONT, T_CAPTION, T_MICRO, T_SMALL, T_UI, UI_FONT,
};
use crate::gui::ui_kit::{icon_btn, modal_shadows, ScrollbarTarget, TextInput};
use gpui::{
    div, prelude::*, AnyElement, Context, Div, ElementId, Entity, FontWeight, SharedString,
    Stateful,
};
use std::path::Path;

pub(super) const SETTINGS_PAGES: [(&str, &str, Ico); 5] = [
    ("Model & server", "Agent", Ico::Server),
    ("Projects", "Code", Ico::Folder),
    ("Appearance", "Interface", Ico::Sliders),
    ("Keyboard", "More", Ico::Keyboard),
    ("About", "More", Ico::Info),
];

// (tab, section, title, adv_key_to_open, search_keywords)
const SETTINGS_INDEX: &[(u8, &str, &str, Option<&str>, &str)] = &[
    (0, "Server", "Base URL", None, "server endpoint url local model http connection"),
    (0, "Server", "Model", None, "model id loaded detect picker"),
    (0, "Server", "Reasoning effort", None, "reasoning effort thinking qwen low high max"),
    (0, "Server", "Connection", None, "connection status basalt start wake load sleep detect probe"),
    (0, "Server", "Presets", None, "preset save import pi local server"),
    (0, "Server", "API key", Some("server-adv"), "api key bearer token auth authorization"),
    (0, "Server", "Max tokens", Some("server-adv"), "max tokens output length generation"),
    (0, "Server", "Max turns", Some("server-adv"), "max turns loop limit generation"),
    (0, "Server", "Temperature", Some("server-adv"), "temperature sampling generation"),
    (0, "Server", "Auto-compact", Some("server-adv"), "auto compact compaction summary context"),
    (0, "Server", "Compact threshold", Some("server-adv"), "compact threshold trigger tokens context"),
    (0, "Multi-pass", "Pass mode", None, "multi pass loop mode single auto critique deep parallel race"),
    (0, "Multi-pass", "Max passes", None, "multi pass loop max passes 2 3 4"),
    (0, "Oracle", "Oracle mode", None, "oracle opencode bigger model advisor confirm auto off"),
    (0, "Oracle", "OpenCode", None, "oracle opencode cli status detect models"),
    (0, "Oracle", "Oracle model", None, "oracle model opencode provider"),
    (0, "Oracle", "Read-only agent", None, "oracle opencode agent plan readonly"),
    (0, "Oracle", "Max calls / run", None, "oracle budget limit max calls"),
    (0, "Web research", "Search provider", None, "web search fetch research searxng brave tavily exa"),
    (0, "Web research", "Managed SearXNG", None, "web search searxng managed local install start stop remove"),
    (0, "Web research", "SearXNG URL", None, "web search searxng endpoint url localhost"),
    (0, "Web research", "Search API key", None, "web search brave tavily exa api key"),
    (1, "Your projects", "Add project", None, "add project folder workspace"),
    (1, "Your projects", "Projects", None, "projects list default configure remove"),
    (1, "Defaults", "Static check", None, "project static check verify command auto custom off"),
    (1, "Defaults", "Pass mode", None, "project multi pass loop mode override"),
    (1, "Defaults", "Reasoning effort", None, "project reasoning effort override"),
    (1, "Project files", "AGENTS.md & folk.json", None, "agents md folk json project files"),
    (2, "Theme", "Appearance", None, "appearance dark light mode theme"),
    (2, "Theme", "Color theme", None, "theme storm slate elbe nocturne dresden lantern obsidian palette"),
    (2, "Theme", "Custom themes", None, "custom theme json folder reload ~/.folk/themes"),
    (2, "Interface", "UI scale", None, "appearance interface scale zoom font size ui size"),
    (2, "Interface", "Chat width", None, "chat reading lane width column 760 880 1000"),
    (2, "Interface", "Density", None, "density comfortable compact spacing"),
    (3, "Shortcuts", "Keyboard shortcuts", None, "keyboard shortcuts keybindings ctrl enter esc zoom"),
    (3, "Slash commands", "Slash commands", None, "slash commands compact effort loop goal verify oracle"),
    (4, "About", "Version & active model", None, "about version folk model status"),
    (4, "Data", "Settings, Sessions, Widgets & Themes paths", None, "data storage path sessions widgets themes"),
];

pub(super) fn section_card(heading: &str, subtitle: &str, card_body: Div, t: Theme) -> Div {
    let mut wrap = div().w_full().flex().flex_col().gap(px(8.0));
    if !heading.is_empty() {
        let mut hdr = div().px(px(2.0)).flex().flex_col().gap(px(2.0)).child(
            div()
                .text_size(px(T_SMALL))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(t.ink)
                .child(SharedString::from(heading.to_string())),
        );
        if !subtitle.is_empty() {
            hdr = hdr.child(
                div()
                    .text_size(px(T_CAPTION))
                    .text_color(t.muted)
                    .child(SharedString::from(subtitle.to_string())),
            );
        }
        wrap = wrap.child(hdr);
    }
    wrap.child(
        card_body
            .w_full()
            .rounded(px(t.r_card))
            .bg(t.raised)
            .border_1()
            .border_color(with_alpha(t.hair, if t.is_light { 185 } else { 125 }))
            .px(px(20.0))
            .py(px(2.0))
            .flex()
            .flex_col(),
    )
}

pub(super) fn settings_row(
    title: impl Into<SharedString>,
    description: impl Into<SharedString>,
    control: AnyElement,
    t: Theme,
) -> Div {
    let desc: SharedString = description.into();
    let mut left = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(2.0))
        .child(
            div()
                .text_size(px(T_SMALL))
                .font_weight(FontWeight::MEDIUM)
                .text_color(t.ink)
                .child(title.into()),
        );
    if !desc.is_empty() {
        left = left.child(
            div()
                .text_size(px(T_CAPTION))
                .line_height(px(16.5))
                .text_color(t.muted)
                .child(desc),
        );
    }
    div()
        .w_full()
        .py(px(13.0))
        .flex()
        .items_center()
        .justify_between()
        .gap(px(20.0))
        .child(left)
        .child(div().flex_shrink_0().flex().items_center().gap(px(8.0)).child(control))
}

pub(super) fn seg_track(t: Theme) -> Div {
    div()
        .h(px(32.0))
        .p(px(3.0))
        .rounded(px(t.r_ctrl))
        .bg(t.bg)
        .flex()
        .items_center()
        .gap(px(2.0))
        .flex_shrink_0()
}

pub(super) fn seg_pill(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    active: bool,
    min_w: Option<f32>,
    t: Theme,
) -> Stateful<Div> {
    let mut el = div()
        .id(id)
        .h_full()
        .px(px(11.0))
        .rounded(px(t.r_chip))
        .cursor_pointer()
        .bg(if active {
            t.sel_side
        } else {
            gpui::transparent_black()
        })
        .hover(move |s| s.bg(if active { t.sel_side } else { t.hover_side }))
        .flex()
        .items_center()
        .justify_center()
        .child(
            div()
                .text_size(px(T_MICRO))
                .font_weight(if active {
                    FontWeight::MEDIUM
                } else {
                    FontWeight::NORMAL
                })
                .text_color(if active { t.ink } else { t.muted })
                .child(label.into()),
        );
    if let Some(w) = min_w {
        el = el.min_w(px(w));
    }
    el
}

pub(super) fn field_box(input: Entity<TextInput>, width: f32, t: Theme) -> Div {
    div()
        .w(px(width))
        .h(px(32.0))
        .px(px(10.0))
        .rounded(px(t.r_ctrl))
        .bg(t.bg)
        .border_1()
        .border_color(with_alpha(
            t.input_border,
            if t.is_light { 135 } else { 90 },
        ))
        .flex()
        .items_center()
        .flex_shrink_0()
        .child(input)
}

pub(super) fn kbd_pill(label: impl Into<SharedString>, t: Theme) -> Div {
    div()
        .px(px(8.0))
        .py(px(3.0))
        .rounded(px(t.r_chip))
        .bg(t.bg)
        .font_family(MONO_FONT)
        .text_size(px(T_CAPTION))
        .text_color(t.soft)
        .flex_shrink_0()
        .child(label.into())
}

pub(super) fn subtle_pill(label: impl Into<SharedString>, t: Theme) -> Div {
    div()
        .px(px(8.0))
        .py(px(3.0))
        .rounded(px(t.r_chip))
        .bg(t.bg)
        .text_size(px(T_CAPTION))
        .font_weight(FontWeight::MEDIUM)
        .text_color(t.muted)
        .flex_shrink_0()
        .child(label.into())
}

pub(super) fn open_in_file_manager(path: &Path) -> Result<(), String> {
    std::process::Command::new("xdg-open")
        .arg(path)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Cannot open folder: {e}"))
}

impl FolkRoot {
    pub(crate) fn render_settings_modal(
        &mut self,
        vw: f32,
        vh: f32,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let tab = self.app.settings.tab;
        let search_q = self.app.settings.search.trim().to_lowercase();
        let searching = !search_q.is_empty();

        // Large T3 AppRouteModal geometry (comfortable outer inset, generous workspace feel)
        let modal_w = (vw - 48.0).min(1180.0).max(320.0);
        let modal_h = (vh - 48.0).min(820.0).max(280.0);
        let narrow = modal_w < 720.0;
        let rail_w = if narrow { 58.0 } else { 236.0 };
        let content_w = (modal_w - rail_w - 56.0).clamp(260.0, 820.0);

        let rail = self.render_settings_rail(rail_w, narrow, tab, &search_q, searching, t, cx);
        let header = self.render_settings_header(tab, t, cx);

        let body = match tab {
            0 => self.render_settings_model(content_w, t, cx),
            1 => self.render_settings_projects(content_w, t, cx),
            2 => self.render_settings_appearance(content_w, t, cx),
            3 => self.render_settings_keyboard(t),
            _ => self.render_settings_about(t, cx),
        };

        let content_pane = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .bg(t.bg)
            .rounded_tr(px(t.r_modal))
            .rounded_br(px(t.r_modal))
            .flex()
            .flex_col()
            .child(header)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .child(
                        div()
                            .id("set-body-scroll")
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&self.scroll_settings)
                            .child(
                                div()
                                    .w_full()
                                    .flex()
                                    .justify_center()
                                    .child(
                                        div()
                                            .w_full()
                                            .max_w(px(820.0))
                                            .px(px(if narrow { 18.0 } else { 32.0 }))
                                            .pt(px(22.0))
                                            .pb(px(36.0))
                                            .flex()
                                            .flex_col()
                                            .gap(px(22.0))
                                            .child(body),
                                    ),
                            ),
                    )
                    .when_some(
                        self.render_vscrollbar(ScrollbarTarget::Settings, t, cx),
                        |d, sb| d.child(sb),
                    ),
            );

        div()
            .id("settings-modal")
            .w(px(modal_w))
            .h(px(modal_h))
            .max_w_full()
            .max_h_full()
            .rounded(px(t.r_modal))
            .bg(t.bg)
            .border_1()
            .border_color(with_alpha(
                t.input_border,
                if t.is_light { 150 } else { 110 },
            ))
            .overflow_hidden()
            .shadow(modal_shadows(t))
            .font_family(UI_FONT)
            .text_color(t.ink)
            .flex()
            .flex_row()
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(rail)
            .child(div().w(gpui::px(1.0)).h_full().flex_shrink_0().bg(t.hair))
            .child(content_pane)
            .into_any_element()
    }

    fn render_settings_rail(
        &self,
        rail_w: f32,
        narrow: bool,
        tab: u8,
        search_q: &str,
        searching: bool,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut rail = div()
            .w(px(rail_w))
            .h_full()
            .flex_shrink_0()
            .bg(t.side)
            .rounded_tl(px(t.r_modal))
            .rounded_bl(px(t.r_modal))
            .px(px(if narrow { 9.0 } else { 14.0 }))
            .py(px(14.0))
            .flex()
            .flex_col()
            .gap(px(10.0));

        if !narrow {
            rail = rail.child(
                div()
                    .w_full()
                    .h(px(34.0))
                    .px(px(10.0))
                    .rounded(px(t.r_ctrl))
                    .bg(t.bg)
                    .border_1()
                    .border_color(with_alpha(
                        t.input_border,
                        if t.is_light { 135 } else { 90 },
                    ))
                    .flex()
                    .items_center()
                    .gap(px(7.0))
                    .child(icon(Ico::Search, 13.5, t.faint))
                    .child(div().flex_1().min_w_0().child(self.settings_search_input.clone()))
                    .when(searching, |d| {
                        d.child(
                            div()
                                .id("set-search-clear")
                                .size(px(18.0))
                                .rounded(px(t.r_chip))
                                .cursor_pointer()
                                .hover(|s| s.bg(t.hover_side))
                                .flex()
                                .items_center()
                                .justify_center()
                                .on_mouse_down(
                                    gpui::MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.app.settings.search.clear();
                                        cx.notify();
                                    }),
                                )
                                .child(icon(Ico::X, 11.0, t.muted)),
                        )
                    }),
            );
        }

        if searching && !narrow {
            let terms: Vec<&str> = search_q.split_whitespace().collect();
            let hits: Vec<_> = SETTINGS_INDEX
                .iter()
                .filter(|(page, section, title, _, keys)| {
                    let page_lbl = SETTINGS_PAGES[(*page as usize).min(SETTINGS_PAGES.len() - 1)].0;
                    let hay = format!("{page_lbl} {section} {title} {keys}").to_lowercase();
                    terms.iter().all(|term| hay.contains(term))
                })
                .copied()
                .collect();

            let mut list = div()
                .id("set-search-scroll")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap(px(3.0));

            if hits.is_empty() {
                list = list.child(
                    div()
                        .py(px(24.0))
                        .flex()
                        .justify_center()
                        .text_size(px(T_CAPTION))
                        .text_color(t.muted)
                        .child("No settings found"),
                );
            } else {
                for (i, (page, section, title, adv_key, _)) in hits.into_iter().enumerate() {
                    let (page_lbl, _, page_ico) =
                        SETTINGS_PAGES[(page as usize).min(SETTINGS_PAGES.len() - 1)];
                    list = list.child(
                        div()
                            .id(SharedString::from(format!("set-sr-{i}")))
                            .w_full()
                            .px(px(9.0))
                            .py(px(7.0))
                            .rounded(px(t.r_ctrl))
                            .cursor_pointer()
                            .hover(|s| s.bg(t.hover_side))
                            .flex()
                            .items_center()
                            .gap(px(9.0))
                            .on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    this.app.commit_settings_fields();
                                    this.app.settings.tab = page;
                                    if page != 1 {
                                        this.app.settings.project = None;
                                    }
                                    if let Some(k) = adv_key {
                                        this.app.settings.advanced_open.insert(k.to_string());
                                    }
                                    this.app.settings.search.clear();
                                    cx.notify();
                                }),
                            )
                            .child(icon(page_ico, 14.0, t.muted))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(px(1.0))
                                    .child(
                                        div()
                                            .truncate()
                                            .text_size(px(T_MICRO))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(t.ink)
                                            .child(title),
                                    )
                                    .child(
                                        div()
                                            .truncate()
                                            .text_size(px(11.0))
                                            .text_color(t.faint)
                                            .child(SharedString::from(format!(
                                                "{page_lbl} · {section}"
                                            ))),
                                    ),
                            ),
                    );
                }
            }
            return rail.child(list);
        }

        let mut nav = div().flex_1().min_h_0().flex().flex_col().gap(px(2.0));
        let mut last_group = "";
        for (i, (label, group, ico)) in SETTINGS_PAGES.iter().enumerate() {
            let idx = i as u8;
            if *group != last_group {
                if !last_group.is_empty() {
                    nav = nav.child(div().h(px(12.0)));
                }
                last_group = group;
                if !narrow {
                    nav = nav.child(
                        div()
                            .px(px(10.0))
                            .pb(px(4.0))
                            .text_size(px(T_CAPTION))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.faint)
                            .child(*group),
                    );
                }
            }
            let active = tab == idx;
            let row = div()
                .id(SharedString::from(format!("set-tab-{idx}")))
                .w_full()
                .h(px(34.0))
                .px(px(if narrow { 0.0 } else { 10.0 }))
                .rounded(px(t.r_ctrl))
                .cursor_pointer()
                .bg(if active {
                    t.sel_side
                } else {
                    gpui::transparent_black()
                })
                .hover(move |s| s.bg(if active { t.sel_side } else { t.hover_side }))
                .flex()
                .items_center()
                .when(narrow, |d| d.justify_center())
                .gap(px(9.0))
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        if this.app.settings.tab != idx {
                            this.app.commit_settings_fields();
                            this.app.oracle.picker_open = false;
                            this.app.oracle.filter.clear();
                            this.app.settings.tab = idx;
                        }
                        this.app.settings.search.clear();
                        cx.notify();
                    }),
                )
                .child(icon(*ico, 15.0, if active { t.ink } else { t.muted }))
                .when(!narrow, |d| {
                    d.child(
                        div()
                            .truncate()
                            .text_size(px(T_SMALL))
                            .font_weight(if active {
                                FontWeight::MEDIUM
                            } else {
                                FontWeight::NORMAL
                            })
                            .text_color(if active { t.ink } else { t.soft })
                            .child(*label),
                    )
                });
            nav = nav.child(row);
        }

        rail.child(nav)
    }

    fn render_settings_header(&self, tab: u8, t: Theme, cx: &mut Context<Self>) -> Div {
        let page_label = SETTINGS_PAGES[(tab as usize).min(SETTINGS_PAGES.len() - 1)].0;
        let selected_proj = if tab == 1 {
            self.app.settings.project.clone()
        } else {
            None
        };

        let mut crumb = div()
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(7.0))
            .child(
                div()
                    .text_size(px(T_UI))
                    .text_color(t.muted)
                    .child("Settings"),
            )
            .child(icon(Ico::ChevRight, 13.0, t.faint));

        if let Some(proj_path) = selected_proj {
            let pname = project_name(Some(&proj_path));
            crumb = crumb
                .child(
                    div()
                        .id("set-crumb-projects")
                        .px(px(5.0))
                        .py(px(2.0))
                        .rounded(px(t.r_chip))
                        .cursor_pointer()
                        .hover(|s| s.bg(t.hover_side).text_color(t.ink))
                        .text_size(px(T_UI))
                        .text_color(t.muted)
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.app.commit_settings_fields();
                                this.app.select_settings_project(None);
                                cx.notify();
                            }),
                        )
                        .child(page_label),
                )
                .child(icon(Ico::ChevRight, 13.0, t.faint))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(T_UI))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(t.ink)
                        .child(SharedString::from(pname)),
                );
        } else {
            crumb = crumb.child(
                div()
                    .text_size(px(T_UI))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(t.ink)
                    .child(page_label),
            );
        }

        div()
            .w_full()
            .h(px(52.0))
            .flex_shrink_0()
            .px(px(24.0))
            .border_b_1()
            .border_color(t.hair)
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .child(crumb)
            .child(
                icon_btn("set-close", Ico::X, 28.0, 14.5, false, false, t).on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.app.close_settings();
                        cx.notify();
                    }),
                ),
            )
    }
}
