// Settings: Appearance page (Theme section with mode, uniform miniature-swatch theme cards,
// custom themes; Interface section with single clean segmented UI scale, chat width & density).
use super::{section_card, seg_pill, seg_track, settings_row};
use crate::gui::root::FolkRoot;
use crate::gui::theme::{
    all_themes, icon, spx as px, themes_dir, with_alpha, Appearance, Ico, Theme, T_CAPTION, T_SMALL,
};
use crate::gui::ui_kit::{btn, hairline_h};
use gpui::{div, prelude::*, AnyElement, Context, FontWeight, SharedString};
use std::fs;

const SCALES: [(&str, f32); 5] = [
    ("90%", 0.90),
    ("100%", 1.00),
    ("110%", 1.10),
    ("120%", 1.20),
    ("125%", 1.25),
];

const WIDTHS: [(&str, f32); 3] = [("736px", 736.0), ("880px", 880.0), ("1000px", 1000.0)];

impl FolkRoot {
    pub(super) fn render_settings_appearance(
        &self,
        content_w: f32,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let app_mode = self.app.theme_ui.appearance;
        let cur_id = self.app.theme_ui.theme_id.clone();
        let themes = self.app.theme_ui.themes.clone();
        let compact = self.app.theme_ui.density_compact;
        let cur_scale = self.app.theme_ui.ui_scale;
        let chat_w = self.app.theme_ui.chat_max_w;

        // Section 1: Theme
        let mode_ctrl = seg_track(t)
            .child(
                seg_pill("set-app-dark", "Dark", app_mode == Appearance::Dark, Some(68.0), t)
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            let id = this.app.theme_ui.theme_id.clone();
                            this.app.apply_theme(&id, Appearance::Dark, true);
                            cx.notify();
                        }),
                    ),
            )
            .child(
                seg_pill("set-app-light", "Light", app_mode == Appearance::Light, Some(68.0), t)
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            let id = this.app.theme_ui.theme_id.clone();
                            this.app.apply_theme(&id, Appearance::Light, true);
                            cx.notify();
                        }),
                    ),
            );

        let cols = if content_w >= 460.0 { 2usize } else { 1usize };
        let mut theme_grid = div().w_full().grid().grid_cols(cols as u16).gap(px(10.0));
        for th in &themes {
            let active = th.id == cur_id;
            let preview = th.for_appearance(app_mode);
            let tid = th.id.clone();
            let title = if th.is_custom {
                format!("{} · Custom", th.display_name(app_mode))
            } else {
                th.display_name(app_mode).to_string()
            };

            // Miniature 3-band workspace swatch (side + canvas + raised card + uniform accent dots)
            let swatch = div()
                .w_full()
                .h(px(28.0))
                .rounded(px(t.r_chip))
                .bg(preview.bg)
                .overflow_hidden()
                .flex()
                .items_center()
                .child(
                    div()
                        .w(px(48.0))
                        .h_full()
                        .flex_shrink_0()
                        .rounded_tl(px(t.r_chip))
                        .rounded_bl(px(t.r_chip))
                        .bg(preview.side),
                )
                .child(
                    div()
                        .flex_1()
                        .h_full()
                        .px(px(10.0))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(10.0))
                        .child(
                            div()
                                .flex_1()
                                .h(px(14.0))
                                .rounded(px(3.0))
                                .bg(preview.raised),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .gap(px(5.0))
                                .child(div().size(px(9.0)).rounded_full().bg(preview.link))
                                .child(
                                    div()
                                        .size(px(9.0))
                                        .rounded_full()
                                        .bg(preview.badge_accent),
                                ),
                        ),
                );

            theme_grid = theme_grid.child(
                div()
                    .id(SharedString::from(format!("set-th-{}", th.id)))
                    .w_full()
                    .min_w_0()
                    .p(px(12.0))
                    .rounded(px(t.r_card))
                    .bg(if active {
                        with_alpha(t.link, if t.is_light { 14 } else { 18 })
                    } else {
                        t.bg
                    })
                    .border_1()
                    .border_color(if active {
                        t.link
                    } else {
                        with_alpha(t.hair, if t.is_light { 170 } else { 120 })
                    })
                    .cursor_pointer()
                    .hover(move |s| {
                        s.bg(if active {
                            with_alpha(t.link, if t.is_light { 18 } else { 24 })
                        } else {
                            t.hover_side
                        })
                    })
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            let mode = this.app.theme_ui.appearance;
                            this.app.apply_theme(&tid, mode, true);
                            cx.notify();
                        }),
                    )
                    .child(swatch)
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(6.0))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .text_size(px(T_SMALL))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(t.ink)
                                            .child(SharedString::from(title)),
                                    )
                                    .when(active, |d| d.child(icon(Ico::Check, 13.5, t.link_prose))),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(T_CAPTION))
                                    .text_color(if active { t.soft } else { t.muted })
                                    .child(SharedString::from(th.subtitle.clone())),
                            ),
                    ),
            );
        }

        let color_theme_block = div()
            .w_full()
            .py(px(14.0))
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(
                        div()
                            .text_size(px(T_SMALL))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.ink)
                            .child("Color theme"),
                    )
                    .child(
                        div()
                            .text_size(px(T_CAPTION))
                            .text_color(t.muted)
                            .child("Dual-mode palettes tuned for long sessions"),
                    ),
            )
            .child(theme_grid);

        let custom_themes_ctrl = div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(
                btn("set-reload-themes", "Reload", Some(Ico::Refresh), false, true, t)
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.app.theme_ui.themes = all_themes();
                            let id = this.app.theme_ui.theme_id.clone();
                            let app = this.app.theme_ui.appearance;
                            this.app.apply_theme(&id, app, false);
                            let custom_n = this
                                .app
                                .theme_ui
                                .themes
                                .iter()
                                .filter(|th| th.is_custom)
                                .count();
                            this.app
                                .toast(&format!("Themes reloaded ({custom_n} custom)"), false);
                            cx.notify();
                        }),
                    ),
            )
            .child(
                btn("set-open-themes", "Open folder", Some(Ico::FolderOpen), false, true, t)
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            let dir = themes_dir();
                            let _ = fs::create_dir_all(&dir);
                            if let Err(e) = super::open_in_file_manager(&dir) {
                                this.app.toast(&e, true);
                            }
                            cx.notify();
                        }),
                    ),
            )
            .into_any_element();

        let theme_section = section_card(
            "Theme",
            "",
            div()
                .child(settings_row(
                    "Appearance",
                    "Switch between dark and light palettes",
                    mode_ctrl.into_any_element(),
                    t,
                ))
                .child(hairline_h(t))
                .child(color_theme_block)
                .child(hairline_h(t))
                .child(settings_row(
                    "Custom themes",
                    "Drop JSON files in ~/.folk/themes",
                    custom_themes_ctrl,
                    t,
                )),
            t,
        );

        // Section 2: Interface (single clean segmented control per setting)
        let matches_preset = SCALES.iter().any(|(_, v)| (cur_scale - *v).abs() < 0.02);
        let scale_desc = if matches_preset {
            "Ctrl++ / Ctrl+- / Ctrl+0".to_string()
        } else {
            format!(
                "Current: {}% · Ctrl++ / Ctrl+- / Ctrl+0",
                (cur_scale * 100.0).round() as i32
            )
        };
        let mut scale_ctrl = seg_track(t);
        for (lbl, val) in SCALES {
            let active = (cur_scale - val).abs() < 0.02;
            scale_ctrl = scale_ctrl.child(
                seg_pill(
                    SharedString::from(format!("set-sc-{lbl}")),
                    lbl,
                    active,
                    Some(48.0),
                    t,
                )
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        this.app.set_ui_scale_exact(val);
                        cx.notify();
                    }),
                ),
            );
        }

        let mut width_ctrl = seg_track(t);
        for (lbl, val) in WIDTHS {
            let active = (chat_w - val).abs() < 45.0;
            width_ctrl = width_ctrl.child(
                seg_pill(
                    SharedString::from(format!("set-cw-{lbl}")),
                    lbl,
                    active,
                    Some(64.0),
                    t,
                )
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        this.app.theme_ui.chat_max_w = val;
                        this.app.save_settings_live();
                        cx.notify();
                    }),
                ),
            );
        }

        let density_ctrl = seg_track(t)
            .child(
                seg_pill("set-dens-comf", "Comfortable", !compact, Some(92.0), t).on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.app.theme_ui.density_compact = false;
                        this.app.save_settings_live();
                        cx.notify();
                    }),
                ),
            )
            .child(
                seg_pill("set-dens-comp", "Compact", compact, Some(92.0), t).on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.app.theme_ui.density_compact = true;
                        this.app.save_settings_live();
                        cx.notify();
                    }),
                ),
            );

        let interface_section = section_card(
            "Interface",
            "",
            div()
                .child(settings_row(
                    "UI scale",
                    scale_desc,
                    scale_ctrl.into_any_element(),
                    t,
                ))
                .child(hairline_h(t))
                .child(settings_row(
                    "Chat width",
                    "Max transcript lane width",
                    width_ctrl.into_any_element(),
                    t,
                ))
                .child(hairline_h(t))
                .child(settings_row(
                    "Density",
                    "Vertical spacing in chat and panels",
                    density_ctrl.into_any_element(),
                    t,
                )),
            t,
        );

        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(22.0))
            .child(theme_section)
            .child(interface_section)
            .into_any_element()
    }
}
