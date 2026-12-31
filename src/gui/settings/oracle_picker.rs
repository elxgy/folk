// Searchable, provider-grouped Oracle model dropdown list anchored directly to the
// Settings › Oracle model selector button, with keyboard Up/Down/Enter/Esc navigation.
use crate::gui::root::FolkRoot;
use crate::gui::theme::{
    icon, spx as px, Ico, Theme, MONO_FONT, T_CAPTION, T_MICRO, T_SMALL, UI_FONT,
};
use crate::gui::ui_kit::{arc_spinner, btn_compact, popover_card, scroll_metrics, ScrollbarTarget};
use folk::agent;
use gpui::{
    anchored, div, point, prelude::*, Anchor, AnyElement, Context, Edges, FontWeight, SharedString,
};
use std::collections::HashMap;

#[derive(Clone, Debug)]
pub(crate) enum OraclePickEntry {
    Default { default_slug: Option<String> },
    Model(agent::OpenCodeModelInfo),
    Custom(String),
}

pub(crate) fn oracle_variant_label(raw: &str) -> String {
    let t = raw.trim();
    if t.eq_ignore_ascii_case("xhigh") {
        return "Max".to_string();
    }
    t.split(['-', '_', '/'])
        .filter(|seg| !seg.is_empty())
        .map(|seg| {
            let mut chs = seg.chars();
            match chs.next() {
                Some(first) => first.to_uppercase().collect::<String>() + chs.as_str(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

pub(crate) type OraclePickerEntries = (
    Vec<OraclePickEntry>,
    Vec<(String, Vec<(usize, agent::OpenCodeModelInfo)>)>,
    Option<usize>,
    Option<usize>,
);

/// Build the filtered, provider-grouped Oracle picker list used by mouse, keyboard, and tests.
pub(crate) fn build_oracle_picker_entries(
    catalog: Option<&agent::OpenCodeCatalog>,
    filter: &str,
) -> OraclePickerEntries {
    let query_raw = filter.trim().to_string();
    let query_low = query_raw.to_lowercase();
    let terms: Vec<&str> = query_low.split_whitespace().collect();

    let default_slug = catalog.and_then(|c| c.default_model.clone());
    let all_models: Vec<agent::OpenCodeModelInfo> =
        catalog.map(|c| c.models.clone()).unwrap_or_default();

    let default_info = default_slug
        .as_deref()
        .and_then(|ds| all_models.iter().find(|m| m.slug == ds));
    let show_default = terms.is_empty() || {
        let hay = format!(
            "opencode default {} {}",
            default_slug.as_deref().unwrap_or(""),
            default_info.map(|m| m.name.as_str()).unwrap_or("")
        )
        .to_lowercase();
        terms.iter().all(|t| hay.contains(t))
    };

    let filtered: Vec<agent::OpenCodeModelInfo> = all_models
        .iter()
        .filter(|m| {
            if terms.is_empty() {
                return true;
            }
            let hay = format!("{} {} {}", m.name, m.slug, m.provider).to_lowercase();
            terms.iter().all(|t| hay.contains(t))
        })
        .cloned()
        .collect();

    let mut raw_groups: Vec<(String, Vec<agent::OpenCodeModelInfo>)> = Vec::new();
    let mut group_idx: HashMap<String, usize> = HashMap::new();
    for m in filtered {
        if let Some(&idx) = group_idx.get(&m.provider) {
            raw_groups[idx].1.push(m);
        } else {
            let idx = raw_groups.len();
            group_idx.insert(m.provider.clone(), idx);
            raw_groups.push((m.provider.clone(), vec![m]));
        }
    }
    raw_groups.sort_by(|a, b| a.0.to_lowercase().cmp(&b.0.to_lowercase()));
    for (_, list) in &mut raw_groups {
        list.sort_by(|a, b| {
            a.deprecated
                .cmp(&b.deprecated)
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
    }

    let show_custom = !query_raw.is_empty()
        && query_raw.contains('/')
        && !query_raw.chars().any(char::is_whitespace)
        && !all_models.iter().any(|m| m.slug == query_raw);

    let mut flat: Vec<OraclePickEntry> = Vec::new();
    let default_idx = if show_default {
        let idx = flat.len();
        flat.push(OraclePickEntry::Default {
            default_slug: default_slug.clone(),
        });
        Some(idx)
    } else {
        None
    };

    let mut indexed_groups: Vec<(String, Vec<(usize, agent::OpenCodeModelInfo)>)> =
        Vec::with_capacity(raw_groups.len());
    for (prov, models) in raw_groups {
        let mut items = Vec::with_capacity(models.len());
        for m in models {
            let idx = flat.len();
            flat.push(OraclePickEntry::Model(m.clone()));
            items.push((idx, m));
        }
        indexed_groups.push((prov, items));
    }

    let custom_idx = if show_custom {
        let idx = flat.len();
        flat.push(OraclePickEntry::Custom(query_raw));
        Some(idx)
    } else {
        None
    };

    (flat, indexed_groups, default_idx, custom_idx)
}

/// Find the flat list index corresponding to the currently configured Oracle model spec.
pub(crate) fn oracle_picker_index_for(flat: &[OraclePickEntry], current_model_spec: &str) -> usize {
    let (cur_base, _) = agent::split_oracle_model_variant(current_model_spec);
    if cur_base.is_empty() {
        return flat
            .iter()
            .position(|e| matches!(e, OraclePickEntry::Default { .. }))
            .unwrap_or(0);
    }
    flat.iter()
        .position(|e| matches!(e, OraclePickEntry::Model(m) if m.slug == cur_base))
        .unwrap_or(0)
}

impl FolkRoot {
    /// Build the filtered, provider-grouped Oracle picker list used by both mouse and keyboard.
    pub(crate) fn filtered_oracle_picker_entries(&self) -> OraclePickerEntries {
        build_oracle_picker_entries(self.app.oracle.catalog.as_ref(), &self.app.oracle.filter)
    }

    /// Initial keyboard highlight index matching the active Oracle model when opening the picker.
    pub(crate) fn initial_oracle_picker_sel(&self) -> usize {
        let (flat, _, _, _) = self.filtered_oracle_picker_entries();
        oracle_picker_index_for(&flat, &self.app.cfg.oracle.model)
    }

    pub(crate) fn apply_oracle_pick(&mut self, entry: OraclePickEntry) {
        let cur_full = self.app.cfg.oracle.model.clone();
        let (_, cur_var) = agent::split_oracle_model_variant(&cur_full);
        let cur_var_owned = cur_var.map(str::to_string);

        let next_spec = match entry {
            OraclePickEntry::Default { .. } => String::new(),
            OraclePickEntry::Model(m) => {
                let keep_var = cur_var_owned
                    .as_deref()
                    .filter(|v| m.variants.iter().any(|mv| mv == v));
                agent::format_oracle_model_variant(&m.slug, keep_var)
            }
            OraclePickEntry::Custom(slug) => slug,
        };
        self.app.cfg.oracle.model = next_spec.clone();
        self.app.oracle.model_field = next_spec;
        self.app.oracle.picker_open = false;
        self.app.oracle.picker_sel = 0;
        self.app.oracle.filter.clear();
        self.cancel_smooth_scroll(ScrollbarTarget::OraclePicker);
        self.app.save_settings_live();
    }

    /// Floating searchable dropdown rendered above the Settings modal so outside clicks dismiss
    /// only the dropdown while keeping Settings open.
    pub(crate) fn render_oracle_picker_overlay(
        &mut self,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.app.settings.open || !self.app.oracle.picker_open {
            return None;
        }

        let (flat, groups, default_idx, custom_idx) = self.filtered_oracle_picker_entries();
        let sel = if flat.is_empty() {
            0
        } else {
            self.app.oracle.picker_sel.min(flat.len() - 1)
        };
        let cur_full = self.app.cfg.oracle.model.clone();
        let (cur_base, _) = agent::split_oracle_model_variant(&cur_full);
        let cur_base_owned = cur_base.to_string();
        let has_filter = !self.app.oracle.filter.is_empty();
        let pending = self.app.oracle.probe_pending;
        let probe_err = self.app.oracle.probe_error.clone();
        let has_models = self
            .app
            .oracle
            .catalog
            .as_ref()
            .is_some_and(|c| !c.models.is_empty());
        let phase = self.spinner_phase();

        let list_pr = if scroll_metrics(&self.scroll_oracle_picker).is_some() {
            12.0
        } else {
            0.0
        };
        let mut list = div().w_full().pr(px(list_pr)).flex().flex_col().gap(px(2.0));

        if pending && !has_models {
            list = list.child(
                div()
                    .px(px(10.0))
                    .py(px(14.0))
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(arc_spinner(13.0, 1.6, phase, t.muted))
                    .child(
                        div()
                            .text_size(px(T_SMALL))
                            .text_color(t.muted)
                            .child("Probing OpenCode models…"),
                    ),
            );
        } else if !has_models {
            if let Some(err) = probe_err {
                let first = err
                    .lines()
                    .next()
                    .unwrap_or("Failed to probe OpenCode")
                    .to_string();
                list = list.child(
                    div()
                        .px(px(10.0))
                        .py(px(10.0))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(px(T_CAPTION))
                                .text_color(t.red)
                                .child(SharedString::from(first)),
                        )
                        .child(
                            btn_compact("omp-retry", "Retry", None, false, t).on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.app.start_oracle_probe(true);
                                    cx.notify();
                                }),
                            ),
                        ),
                );
            }
        }

        if let Some(didx) = default_idx {
            let selected = cur_base_owned.is_empty();
            let highlighted = sel == didx;
            let entry = flat[didx].clone();
            let sub = match &entry {
                OraclePickEntry::Default { default_slug } => default_slug
                    .as_deref()
                    .map(|s| format!("Default · {s}"))
                    .unwrap_or_else(|| "Follow OpenCode config".to_string()),
                _ => String::new(),
            };
            list = list.child(
                div()
                    .id("omp-default")
                    .w_full()
                    .px(px(10.0))
                    .py(px(7.0))
                    .rounded(px(t.r_ctrl))
                    .cursor_pointer()
                    .bg(if highlighted {
                        t.sel_side
                    } else {
                        gpui::transparent_black()
                    })
                    .hover(move |s| {
                        s.bg(if highlighted {
                            t.sel_side
                        } else {
                            t.hover_side
                        })
                    })
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.apply_oracle_pick(entry.clone());
                            cx.notify();
                        }),
                    )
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
                                    .text_size(px(T_SMALL))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(t.ink)
                                    .child("OpenCode default"),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .font_family(MONO_FONT)
                                    .text_size(px(10.5))
                                    .text_color(t.faint)
                                    .child(SharedString::from(sub)),
                            ),
                    )
                    .when(selected, |d| d.child(icon(Ico::Check, 13.5, t.link_prose))),
            );
        }

        for (gi, (prov, items)) in groups.into_iter().enumerate() {
            list = list.child(
                div()
                    .px(px(10.0))
                    .pt(px(if gi == 0 && default_idx.is_none() {
                        2.0
                    } else {
                        10.0
                    }))
                    .pb(px(3.0))
                    .text_size(px(T_CAPTION))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(t.faint)
                    .child(SharedString::from(prov)),
            );

            for (idx, m) in items {
                let selected = !cur_base_owned.is_empty() && cur_base_owned == m.slug;
                let highlighted = sel == idx;
                let deprecated = m.deprecated;
                let name = m.name.clone();
                let slug = m.slug.clone();
                let entry = OraclePickEntry::Model(m);

                list = list.child(
                    div()
                        .id(SharedString::from(format!("omp-row-{idx}")))
                        .w_full()
                        .px(px(10.0))
                        .py(px(6.5))
                        .rounded(px(t.r_ctrl))
                        .cursor_pointer()
                        .bg(if highlighted {
                            t.sel_side
                        } else {
                            gpui::transparent_black()
                        })
                        .hover(move |s| {
                            s.bg(if highlighted {
                                t.sel_side
                            } else {
                                t.hover_side
                            })
                        })
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.apply_oracle_pick(entry.clone());
                                cx.notify();
                            }),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(1.0))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(6.0))
                                        .child(
                                            div()
                                                .truncate()
                                                .text_size(px(T_SMALL))
                                                .font_weight(if selected {
                                                    FontWeight::MEDIUM
                                                } else {
                                                    FontWeight::NORMAL
                                                })
                                                .text_color(if deprecated {
                                                    t.muted
                                                } else if selected || highlighted {
                                                    t.ink
                                                } else {
                                                    t.soft
                                                })
                                                .child(SharedString::from(name)),
                                        )
                                        .when(deprecated, |d| {
                                            d.child(
                                                div()
                                                    .px(px(5.0))
                                                    .py(px(0.5))
                                                    .rounded(px(3.0))
                                                    .bg(t.bg)
                                                    .text_size(px(9.5))
                                                    .text_color(t.faint)
                                                    .child("Deprecated"),
                                            )
                                        }),
                                )
                                .child(
                                    div()
                                        .truncate()
                                        .font_family(MONO_FONT)
                                        .text_size(px(10.5))
                                        .text_color(t.faint)
                                        .child(SharedString::from(slug)),
                                ),
                        )
                        .when(selected, |d| d.child(icon(Ico::Check, 13.5, t.link_prose))),
                );
            }
        }

        if let Some(cidx) = custom_idx {
            let highlighted = sel == cidx;
            let entry = flat[cidx].clone();
            let slug = match &entry {
                OraclePickEntry::Custom(s) => s.clone(),
                _ => String::new(),
            };
            list = list.child(
                div()
                    .id("omp-custom")
                    .mt(px(4.0))
                    .w_full()
                    .px(px(10.0))
                    .py(px(7.0))
                    .rounded(px(t.r_ctrl))
                    .cursor_pointer()
                    .bg(if highlighted {
                        t.sel_side
                    } else {
                        gpui::transparent_black()
                    })
                    .hover(move |s| s.bg(if highlighted { t.sel_side } else { t.hover_side }))
                    .flex()
                    .items_center()
                    .gap(px(7.0))
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.apply_oracle_pick(entry.clone());
                            cx.notify();
                        }),
                    )
                    .child(icon(Ico::Plus, 13.0, t.link_prose))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(T_MICRO))
                            .text_color(t.ink)
                            .child(SharedString::from(format!("Use custom: {slug}"))),
                    ),
            );
        }

        if flat.is_empty() && !pending && has_models {
            list = list.child(
                div()
                    .py(px(18.0))
                    .flex()
                    .justify_center()
                    .text_size(px(T_CAPTION))
                    .text_color(t.faint)
                    .child("No matching models"),
            );
        }

        let search_bar = div()
            .h(px(32.0))
            .px(px(9.0))
            .rounded(px(t.r_ctrl))
            .bg(t.bg)
            .flex()
            .items_center()
            .gap(px(7.0))
            .child(icon(Ico::Search, 13.0, t.faint))
            .child(div().flex_1().min_w_0().child(self.set_oracle_filter.clone()))
            .when(has_filter, |d| {
                d.child(
                    div()
                        .id("omp-filter-clear")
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
                                cx.stop_propagation();
                                this.app.oracle.filter.clear();
                                this.app.oracle.picker_sel = 0;
                                cx.notify();
                            }),
                        )
                        .child(icon(Ico::X, 11.0, t.muted)),
                )
            });

        let scroll_area = div()
            .relative()
            .w_full()
            .child(
                div()
                    .id("oracle-picker-scroll")
                    .w_full()
                    .max_h(px(300.0))
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll_oracle_picker)
                    .child(list),
            )
            .when_some(
                self.render_vscrollbar(ScrollbarTarget::OraclePicker, t, cx),
                |d, sb| d.child(sb),
            );

        let card = popover_card(384.0, t)
            .id("oracle-picker-card")
            .p(px(8.0))
            .font_family(UI_FONT)
            .gap(px(8.0))
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(search_bar)
            .child(scroll_area);

        let placed: AnyElement = if let Some(target) = self.oracle_btn_bounds.get() {
            anchored()
                .attach(target, Anchor::BottomRight)
                .anchor(Anchor::TopRight)
                .offset(point(px(0.0), px(6.0)))
                .snap_to_window_with_margin(Edges::all(px(12.0)))
                .child(card)
                .into_any_element()
        } else {
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(card)
                .into_any_element()
        };

        Some(
            div()
                .id("oracle-picker-backdrop")
                .absolute()
                .inset_0()
                .occlude()
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.app.oracle.picker_open = false;
                        this.app.oracle.filter.clear();
                        this.cancel_smooth_scroll(ScrollbarTarget::OraclePicker);
                        cx.notify();
                    }),
                )
                .child(placed)
                .into_any_element(),
        )
    }
}
