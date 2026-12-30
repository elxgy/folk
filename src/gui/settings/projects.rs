// Settings: Projects overview and per-project detail pages (separated into section cards).
use super::{
    field_box, open_in_file_manager, section_card, seg_pill, seg_track, settings_row, subtle_pill,
};
use crate::gui::app::AddProjectOrigin;
use crate::gui::persistence::project_name;
use crate::gui::root::FolkRoot;
use crate::gui::theme::{icon, spx as px, Ico, Theme, MONO_FONT, T_CAPTION, T_MICRO, T_SMALL};
use crate::gui::ui_kit::{btn, btn_destructive, hairline_h, monogram_tile};
use folk::agent;
use gpui::{div, prelude::*, AnyElement, ClipboardItem, Context, Focusable, FontWeight, SharedString};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

impl FolkRoot {
    pub(super) fn render_settings_projects(
        &mut self,
        content_w: f32,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if let Some(proj) = self.app.settings.project.clone() {
            return self.render_settings_project_detail(&proj, content_w, t, cx);
        }

        let default = self.app.default_project.clone();
        let projects = self.app.projects.clone();
        let session_dirs: Vec<PathBuf> = self
            .app
            .sessions
            .iter()
            .map(|(d, _, _)| d.clone())
            .collect();
        let mut session_counts: HashMap<String, usize> = HashMap::new();
        for dir in &session_dirs {
            if let Some(cwd) = self.app.cached_session_cwd(dir) {
                *session_counts.entry(cwd).or_insert(0) += 1;
            }
        }
        let proj_rows: Vec<(String, Option<String>, &'static str, usize)> = projects
            .iter()
            .map(|p| {
                let (lbl, src) = self.app.effective_verify_for(Path::new(p));
                let cnt = session_counts.get(p).copied().unwrap_or(0);
                (p.clone(), lbl, src, cnt)
            })
            .collect();

        let mut list_card = div().child(settings_row(
            "Add project",
            "Register a local folder in your workspace list",
            btn("set-add-p", "Add", Some(Ico::FolderPlus), false, true, t)
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(|this, _, window, cx| {
                        this.app.open_add_project(AddProjectOrigin::Settings);
                        let fh = this.add_project_input.read(cx).focus_handle(cx);
                        window.focus(&fh, cx);
                        cx.notify();
                    }),
                )
                .into_any_element(),
            t,
        ));

        for (i, (p, check_lbl, check_src, count)) in proj_rows.into_iter().enumerate() {
            let name = project_name(Some(&p));
            let is_default = p == default;
            let threads_part = if count == 1 {
                "1 thread".to_string()
            } else {
                format!("{count} threads")
            };
            let check_part = if check_src == "off" {
                " · checks off".to_string()
            } else if let Some(lbl) = check_lbl {
                format!(" · {lbl}")
            } else {
                String::new()
            };
            let desc = format!("{p} · {threads_part}{check_part}");
            let p_open = p.clone();
            let p_new = p.clone();
            let p_cfg = p.clone();

            list_card = list_card.child(hairline_h(t)).child(
                div()
                    .w_full()
                    .py(px(13.0))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(14.0))
                    .child(
                        div()
                            .id(SharedString::from(format!("set-proj-{i}")))
                            .group(SharedString::from(format!("set-proj-g-{i}")))
                            .flex_1()
                            .min_w_0()
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap(px(10.0))
                            .on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    this.app.select_settings_project(Some(p_open.clone()));
                                    cx.notify();
                                }),
                            )
                            .child(monogram_tile(&name, 28.0, t))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(6.0))
                                            .child(
                                                div()
                                                    .truncate()
                                                    .text_size(px(T_SMALL))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(t.ink)
                                                    .group_hover(
                                                        SharedString::from(format!(
                                                            "set-proj-g-{i}"
                                                        )),
                                                        move |s| s.text_color(t.link_prose),
                                                    )
                                                    .child(SharedString::from(name)),
                                            )
                                            .when(is_default, |d| d.child(subtle_pill("Default", t))),
                                    )
                                    .child(
                                        div()
                                            .truncate()
                                            .text_size(px(T_CAPTION))
                                            .text_color(t.muted)
                                            .child(SharedString::from(desc)),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                btn(
                                    SharedString::from(format!("set-p-new-{i}")),
                                    "New thread",
                                    None,
                                    false,
                                    true,
                                    t,
                                )
                                .on_mouse_down(
                                    gpui::MouseButton::Left,
                                    cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.app.close_settings();
                                        let _ = this.app.open_new_thread(&p_new);
                                        cx.notify();
                                    }),
                                ),
                            )
                            .child(
                                btn(
                                    SharedString::from(format!("set-p-cfg-{i}")),
                                    "Configure",
                                    None,
                                    false,
                                    true,
                                    t,
                                )
                                .on_mouse_down(
                                    gpui::MouseButton::Left,
                                    cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.app.select_settings_project(Some(p_cfg.clone()));
                                        cx.notify();
                                    }),
                                ),
                            ),
                    ),
            );
        }

        let mut col = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(22.0))
            .child(section_card(
                "Your projects",
                "Select a project to configure static checks, defaults, and repo files",
                list_card,
                t,
            ));

        if !default.is_empty() {
            let def_name = project_name(Some(&default));
            let def_open = default.clone();
            let def_copy = default.clone();
            col = col.child(section_card(
                "Default project",
                "Used when opening Folk without a specific thread",
                div().child(settings_row(
                    def_name,
                    default,
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            btn("set-def-open", "Open", Some(Ico::FolderOpen), false, true, t)
                                .on_mouse_down(
                                    gpui::MouseButton::Left,
                                    cx.listener(move |this, _, _, cx| {
                                        if let Err(e) = open_in_file_manager(Path::new(&def_open)) {
                                            this.app.toast(&e, true);
                                        }
                                        cx.notify();
                                    }),
                                ),
                        )
                        .child(
                            btn("set-def-copy", "Copy", Some(Ico::Copy), false, true, t)
                                .on_mouse_down(
                                    gpui::MouseButton::Left,
                                    cx.listener(move |this, _, _, cx| {
                                        cx.write_to_clipboard(ClipboardItem::new_string(
                                            def_copy.clone(),
                                        ));
                                        this.app.toast("Copied", false);
                                        cx.notify();
                                    }),
                                ),
                        )
                        .into_any_element(),
                    t,
                )),
                t,
            ));
        }

        col.into_any_element()
    }

    fn render_settings_project_detail(
        &mut self,
        proj: &str,
        content_w: f32,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let input_w = if content_w < 580.0 { 220.0 } else { 290.0 };
        let name = project_name(Some(proj));
        let proj_path = Path::new(proj);
        let is_default = self.app.default_project == proj;
        let is_active = self.app.cfg.workdir.to_string_lossy() == proj;
        let local_cfg = self
            .app
            .project_settings
            .get(proj)
            .cloned()
            .unwrap_or_default();
        let pf = self.app.cached_project_file(proj_path);
        let (eff_verify, eff_src) = self.app.effective_verify_for(proj_path);

        let verify_mode = if self.app.settings.project_custom_verify {
            "custom"
        } else if local_cfg.verify_cmd.as_deref() == Some("off") {
            "off"
        } else {
            "auto"
        };
        let verify_desc = match eff_src {
            "off" => {
                if local_cfg.verify_cmd.as_deref() == Some("off") {
                    "Disabled for this project (local override)".to_string()
                } else {
                    "Disabled by folk.json".to_string()
                }
            }
            "override" => format!(
                "Custom override: {}",
                local_cfg.verify_cmd.as_deref().unwrap_or("")
            ),
            "folk.json" => format!(
                "From folk.json: {}",
                pf.as_ref()
                    .and_then(|p| p.verify_cmd.as_deref())
                    .unwrap_or("")
            ),
            _ => match eff_verify {
                Some(ref lbl) => format!("Auto-detected: {lbl}"),
                None => "No static check detected for this folder".to_string(),
            },
        };

        // Back row
        let back_row = div()
            .id("set-pd-back")
            .h(px(28.0))
            .px(px(8.0))
            .ml(px(-8.0))
            .rounded(px(t.r_ctrl))
            .cursor_pointer()
            .hover(|s| s.bg(t.hover_side))
            .flex()
            .items_center()
            .gap(px(5.0))
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.app.commit_settings_fields();
                    this.app.select_settings_project(None);
                    cx.notify();
                }),
            )
            .child(icon(Ico::ChevLeft, 14.0, t.muted))
            .child(
                div()
                    .text_size(px(T_MICRO))
                    .text_color(t.muted)
                    .child("All projects"),
            );

        // Section 1: Project overview
        let p_new = proj.to_string();
        let p_open = proj.to_string();
        let p_copy = proj.to_string();
        let p_def = proj.to_string();
        let overview_card = div()
            .child(
                div()
                    .w_full()
                    .py(px(14.0))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(14.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap(px(10.0))
                            .child(monogram_tile(&name, 30.0, t))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .child(
                                        div()
                                            .truncate()
                                            .text_size(px(T_SMALL))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(t.ink)
                                            .child(SharedString::from(name)),
                                    )
                                    .child(
                                        div()
                                            .truncate()
                                            .font_family(MONO_FONT)
                                            .text_size(px(T_CAPTION))
                                            .text_color(t.muted)
                                            .child(SharedString::from(proj.to_string())),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                btn("pd-copy", "Copy", Some(Ico::Copy), false, true, t)
                                    .on_mouse_down(
                                        gpui::MouseButton::Left,
                                        cx.listener(move |this, _, _, cx| {
                                            cx.write_to_clipboard(ClipboardItem::new_string(
                                                p_copy.clone(),
                                            ));
                                            this.app.toast("Copied", false);
                                            cx.notify();
                                        }),
                                    ),
                            )
                            .child(
                                btn("pd-open", "Open", Some(Ico::FolderOpen), false, true, t)
                                    .on_mouse_down(
                                        gpui::MouseButton::Left,
                                        cx.listener(move |this, _, _, cx| {
                                            if let Err(e) = open_in_file_manager(Path::new(&p_open))
                                            {
                                                this.app.toast(&e, true);
                                            }
                                            cx.notify();
                                        }),
                                    ),
                            )
                            .child(
                                btn("pd-new", "New thread", None, false, true, t).on_mouse_down(
                                    gpui::MouseButton::Left,
                                    cx.listener(move |this, _, _, cx| {
                                        this.app.close_settings();
                                        let _ = this.app.open_new_thread(&p_new);
                                        cx.notify();
                                    }),
                                ),
                            ),
                    ),
            )
            .child(hairline_h(t))
            .child(settings_row(
                "Default project",
                "Used when opening Folk without a specific thread",
                if is_default {
                    subtle_pill("Default", t).into_any_element()
                } else {
                    btn("pd-set-def", "Set as default", None, false, true, t)
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                match this.app.set_default_project(&p_def) {
                                    Ok(_) => this.app.toast("Default project updated", false),
                                    Err(e) => this.app.toast(&e, true),
                                }
                                cx.notify();
                            }),
                        )
                        .into_any_element()
                },
                t,
            ));

        // Section 2: Defaults
        let mut verify_seg = seg_track(t);
        for (lbl, key) in [("Auto", "auto"), ("Custom", "custom"), ("Off", "off")] {
            let active = verify_mode == key;
            let pk = proj.to_string();
            verify_seg = verify_seg.child(
                seg_pill(
                    SharedString::from(format!("pd-v-{key}")),
                    lbl,
                    active,
                    Some(62.0),
                    t,
                )
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        match key {
                            "auto" => {
                                this.app.settings.project_custom_verify = false;
                                this.app.settings.project_verify_field.clear();
                                if let Some(entry) = this.app.project_settings.get_mut(&pk) {
                                    entry.verify_cmd = None;
                                    if entry.is_empty() {
                                        this.app.project_settings.remove(&pk);
                                    }
                                }
                            }
                            "off" => {
                                this.app.settings.project_custom_verify = false;
                                this.app.settings.project_verify_field.clear();
                                this.app
                                    .project_settings
                                    .entry(pk.clone())
                                    .or_default()
                                    .verify_cmd = Some("off".into());
                            }
                            _ => {
                                this.app.settings.project_custom_verify = true;
                            }
                        }
                        this.app.invalidate_project_caches();
                        this.app.save_settings_live();
                        cx.notify();
                    }),
                ),
            );
        }

        let cur_loop = local_cfg.loop_mode;
        let mut loop_seg = seg_track(t);
        for (lbl, opt_m) in [
            ("Inherit", None),
            ("Single", Some(agent::LoopMode::Off)),
            ("Auto", Some(agent::LoopMode::Auto)),
            ("Critique", Some(agent::LoopMode::Deep)),
            ("Parallel", Some(agent::LoopMode::Race)),
        ] {
            let active = cur_loop == opt_m;
            let pk = proj.to_string();
            loop_seg = loop_seg.child(
                seg_pill(
                    SharedString::from(format!("pd-lm-{lbl}")),
                    lbl,
                    active,
                    None,
                    t,
                )
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        let entry = this.app.project_settings.entry(pk.clone()).or_default();
                        entry.loop_mode = opt_m;
                        if entry.is_empty() {
                            this.app.project_settings.remove(&pk);
                        }
                        this.app.invalidate_project_caches();
                        this.app.save_settings_live();
                        cx.notify();
                    }),
                ),
            );
        }

        let cur_eff = local_cfg.reasoning_effort.clone();
        let mut eff_seg = seg_track(t);
        for (lbl, opt_e) in [
            ("Inherit", None),
            ("Low", Some("low")),
            ("High", Some("high")),
            ("Max", Some("xhigh")),
        ] {
            let active = cur_eff.as_deref() == opt_e;
            let pk = proj.to_string();
            eff_seg = eff_seg.child(
                seg_pill(
                    SharedString::from(format!("pd-eff-{lbl}")),
                    lbl,
                    active,
                    None,
                    t,
                )
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        let entry = this.app.project_settings.entry(pk.clone()).or_default();
                        entry.reasoning_effort = opt_e.map(str::to_string);
                        if entry.is_empty() {
                            this.app.project_settings.remove(&pk);
                        }
                        this.app.invalidate_project_caches();
                        this.app.save_settings_live();
                        cx.notify();
                    }),
                ),
            );
        }

        let mut defaults_card = div().child(settings_row(
            "Static check",
            verify_desc,
            verify_seg.into_any_element(),
            t,
        ));
        if verify_mode == "custom" {
            let pk = proj.to_string();
            defaults_card = defaults_card.child(hairline_h(t)).child(settings_row(
                "Check command",
                "Run after edits (e.g. cargo check, npm run typecheck)",
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(field_box(self.set_project_verify.clone(), input_w, t))
                    .child(
                        btn("pd-v-save", "Save", None, false, true, t).on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                let vc = this
                                    .app
                                    .settings
                                    .project_verify_field
                                    .trim()
                                    .to_string();
                                let entry =
                                    this.app.project_settings.entry(pk.clone()).or_default();
                                entry.verify_cmd = (!vc.is_empty()).then_some(vc.clone());
                                if entry.is_empty() {
                                    this.app.project_settings.remove(&pk);
                                }
                                this.app.settings.project_custom_verify =
                                    !vc.is_empty() && vc != "auto" && vc != "off";
                                this.app.invalidate_project_caches();
                                this.app.save_settings_live();
                                this.app.toast("Saved", false);
                                cx.notify();
                            }),
                        ),
                    )
                    .into_any_element(),
                t,
            ));
        }
        defaults_card = defaults_card
            .child(hairline_h(t))
            .child(settings_row(
                "Pass mode",
                "",
                loop_seg.into_any_element(),
                t,
            ))
            .child(hairline_h(t))
            .child(settings_row(
                "Reasoning effort",
                "",
                eff_seg.into_any_element(),
                t,
            ));

        // Section 3: Project files
        let agents_path = proj_path.join("AGENTS.md");
        let agents_exists = agents_path.is_file();
        let folk_json_path = proj_path.join(agent::PROJECT_CONFIG_FILE);
        let folk_json_exists = folk_json_path.is_file();
        let cfg_for_json = local_cfg.clone();

        let files_card = div()
            .child(settings_row(
                "AGENTS.md",
                "Repository conventions loaded into the system prompt",
                btn(
                    "pd-agents",
                    if agents_exists { "Open" } else { "Create" },
                    Some(Ico::FileText),
                    false,
                    true,
                    t,
                )
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        if !agents_exists {
                            if let Err(e) = fs::write(&agents_path, "# Project instructions\n\n") {
                                this.app.toast(&format!("Could not create AGENTS.md: {e}"), true);
                                cx.notify();
                                return;
                            }
                            this.app.invalidate_project_caches();
                        }
                        this.app.close_settings();
                        this.app.open_file_view(&agents_path, "AGENTS.md");
                        cx.notify();
                    }),
                )
                .into_any_element(),
                t,
            ))
            .child(hairline_h(t))
            .child(settings_row(
                "folk.json",
                "Checked-in config for verify_cmd, loop_mode, reasoning_effort",
                btn(
                    "pd-folk-json",
                    if folk_json_exists { "Open" } else { "Create" },
                    Some(Ico::FileText),
                    false,
                    true,
                    t,
                )
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        if !folk_json_exists {
                            let starter = if !cfg_for_json.is_empty() {
                                format!("{}\n", cfg_for_json.to_value().to_json())
                            } else {
                                "{\n}\n".to_string()
                            };
                            if let Err(e) = fs::write(&folk_json_path, starter) {
                                this.app
                                    .toast(&format!("Could not create folk.json: {e}"), true);
                                cx.notify();
                                return;
                            }
                            this.app.invalidate_project_caches();
                        }
                        this.app.close_settings();
                        this.app
                            .open_file_view(&folk_json_path, agent::PROJECT_CONFIG_FILE);
                        cx.notify();
                    }),
                )
                .into_any_element(),
                t,
            ));

        let mut col = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(20.0))
            .child(div().flex().items_center().child(back_row))
            .child(section_card("Project", "", overview_card, t))
            .child(section_card(
                "Defaults",
                "Inherits global settings unless overridden here or in folk.json",
                defaults_card,
                t,
            ))
            .child(section_card(
                "Project files",
                "Optional checked-in files the agent reads and can update for you",
                files_card,
                t,
            ));

        if !is_default && !is_active {
            let p_rm = proj.to_string();
            col = col.child(section_card(
                "Danger zone",
                "",
                div().child(settings_row(
                    "Remove project",
                    "Removes from Folk's list; files on disk are untouched",
                    btn_destructive("pd-rm", "Remove", t)
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                this.app.remove_project(&p_rm);
                                this.app.select_settings_project(None);
                                cx.notify();
                            }),
                        )
                        .into_any_element(),
                    t,
                )),
                t,
            ));
        }

        col.into_any_element()
    }
}
