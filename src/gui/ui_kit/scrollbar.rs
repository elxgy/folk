// Slim T3-style floating pill vertical scrollbar + native 144 Hz smooth wheel scrolling
// for GPUI ScrollHandle and UniformListScrollHandle containers.
use crate::gui::app::RpTab;
use crate::gui::root::FolkRoot;
use crate::gui::theme::{sc, spx as px, with_alpha, Theme};
use gpui::{
    canvas, div, point, prelude::*, AnyElement, Context, DispatchPhase, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, ScrollDelta, ScrollEvent,
    ScrollHandle, SharedString, Window,
};
use std::time::Instant;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum ScrollbarTarget {
    Transcript,
    Sidebar,
    RightPanel,
    RightPanelChanges,
    RightPanelFiles,
    FileViewer,
    Settings,
    OraclePicker,
    Palette,
    AttachPicker,
    ProjectPicker,
    ModelModels,
    ModelPresets,
}

impl ScrollbarTarget {
    pub(crate) fn id_str(self) -> &'static str {
        match self {
            ScrollbarTarget::Transcript => "vscroll-transcript",
            ScrollbarTarget::Sidebar => "vscroll-sidebar",
            ScrollbarTarget::RightPanel => "vscroll-rp",
            ScrollbarTarget::RightPanelChanges => "vscroll-rp-changes",
            ScrollbarTarget::RightPanelFiles => "vscroll-rp-files",
            ScrollbarTarget::FileViewer => "vscroll-file",
            ScrollbarTarget::Settings => "vscroll-settings",
            ScrollbarTarget::OraclePicker => "vscroll-oracle-picker",
            ScrollbarTarget::Palette => "vscroll-palette",
            ScrollbarTarget::AttachPicker => "vscroll-attach-picker",
            ScrollbarTarget::ProjectPicker => "vscroll-picker",
            ScrollbarTarget::ModelModels => "vscroll-model-models",
            ScrollbarTarget::ModelPresets => "vscroll-model-presets",
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct SmoothScrollState {
    pub(crate) target_y: f32,
    pub(crate) last_step: Instant,
}

pub(crate) struct ScrollMetrics {
    pub(crate) max_y: f32,
    pub(crate) cur_y: f32,
    pub(crate) track_top: f32,
    pub(crate) thumb_h: f32,
    pub(crate) travel: f32,
    pub(crate) thumb_top: f32,
}

pub(crate) fn scroll_metrics(handle: &ScrollHandle) -> Option<ScrollMetrics> {
    let max_y: f32 = handle.max_offset().y.into();
    if max_y <= 2.0 {
        return None;
    }
    let bounds = handle.bounds();
    let vp_h: f32 = bounds.size.height.into();
    if vp_h <= 24.0 {
        return None;
    }
    let cur_y: f32 = (-f32::from(handle.offset().y)).clamp(0.0, max_y);
    let pad = sc(4.0);
    let track_h = vp_h - pad * 2.0;
    let total_h = vp_h + max_y;
    let thumb_h = ((vp_h / total_h) * track_h).clamp(sc(28.0).min(track_h), track_h);
    let travel = track_h - thumb_h;
    let thumb_top = (cur_y / max_y) * travel;
    Some(ScrollMetrics {
        max_y,
        cur_y,
        track_top: f32::from(bounds.top()) + pad,
        thumb_h,
        travel,
        thumb_top,
    })
}

impl FolkRoot {
    pub(crate) fn scroll_handle_for(&self, target: ScrollbarTarget) -> ScrollHandle {
        match target {
            ScrollbarTarget::Transcript => self.scroll_transcript.clone(),
            ScrollbarTarget::Sidebar => self.scroll_sidebar.clone(),
            ScrollbarTarget::RightPanel => self.scroll_rp.clone(),
            ScrollbarTarget::RightPanelChanges => self.scroll_rp_changes.clone(),
            ScrollbarTarget::RightPanelFiles => self.scroll_rp_files.0.borrow().base_handle.clone(),
            ScrollbarTarget::FileViewer => self.scroll_file.0.borrow().base_handle.clone(),
            ScrollbarTarget::Settings => self.scroll_settings.clone(),
            ScrollbarTarget::OraclePicker => self.scroll_oracle_picker.clone(),
            ScrollbarTarget::Palette => self.scroll_palette.clone(),
            ScrollbarTarget::AttachPicker => self.scroll_attach_picker.clone(),
            ScrollbarTarget::ProjectPicker => self.scroll_picker.clone(),
            ScrollbarTarget::ModelModels => self.scroll_model_models.clone(),
            ScrollbarTarget::ModelPresets => self.scroll_model_presets.clone(),
        }
    }

    pub(crate) fn cancel_smooth_scroll(&mut self, target: ScrollbarTarget) {
        self.smooth_scrolls.remove(&target);
    }

    pub(crate) fn cancel_all_smooth_scrolls(&mut self) {
        self.smooth_scrolls.clear();
    }

    pub(crate) fn apply_scrollbar_drag(
        &mut self,
        target: ScrollbarTarget,
        grab_off: f32,
        mouse_y: f32,
    ) {
        self.cancel_smooth_scroll(target);
        let handle = self.scroll_handle_for(target);
        if let Some(m) = scroll_metrics(&handle).filter(|m| m.travel > 0.0) {
            let new_top = (mouse_y - m.track_top - grab_off).clamp(0.0, m.travel);
            let new_scroll = (new_top / m.travel) * m.max_y;
            handle.set_offset(point(handle.offset().x, gpui::px(-new_scroll)));
            if target == ScrollbarTarget::Transcript {
                self.app.follow = new_scroll >= m.max_y - 4.0;
            }
        }
    }

    /// Add a discrete mouse-wheel notch to the smooth-scroll target and drive interpolation
    /// via GPUI's native compositor-vsynced `request_animation_frame()` (144 Hz on 144 Hz displays).
    pub(crate) fn nudge_smooth_scroll(
        &mut self,
        target: ScrollbarTarget,
        delta_lines_y: f32,
        cx: &mut Context<Self>,
    ) -> bool {
        let handle = self.scroll_handle_for(target);
        let max_y: f32 = handle.max_offset().y.into();
        if max_y <= 1.0 {
            return false;
        }
        let cur_y = (-f32::from(handle.offset().y)).clamp(0.0, max_y);
        let base_y = self
            .smooth_scrolls
            .get(&target)
            .map(|s| s.target_y)
            .unwrap_or(cur_y);
        // 32px per line * 3 lines/notch = 96px smooth glide per wheel click (matching Chromium/T3).
        let step = -delta_lines_y * sc(32.0);
        let next_target = (base_y + step).clamp(0.0, max_y);

        if target == ScrollbarTarget::Transcript {
            if delta_lines_y > 0.0 {
                self.app.follow = false;
            } else if next_target >= max_y - 8.0 {
                self.app.follow = true;
            }
        }

        if (next_target - cur_y).abs() < 0.25 && (next_target - base_y).abs() < 0.25 {
            self.smooth_scrolls.remove(&target);
            return true;
        }

        self.smooth_scrolls.insert(
            target,
            SmoothScrollState {
                target_y: next_target,
                last_step: Instant::now(),
            },
        );
        cx.notify();
        true
    }

    /// Resolve which scrollable container owns `pos` (respecting modal & popover z-order)
    /// and apply smooth wheel scrolling.
    pub(crate) fn handle_wheel_smooth_scroll(
        &mut self,
        pos: Point<Pixels>,
        delta_lines_y: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.app.settings.open {
            if self.app.oracle.picker_open {
                if self.scroll_oracle_picker.bounds().contains(&pos) {
                    return self.nudge_smooth_scroll(
                        ScrollbarTarget::OraclePicker,
                        delta_lines_y,
                        cx,
                    );
                }
                // Keep Settings from scrolling out from underneath the anchored Oracle dropdown.
                return true;
            }
            if self.scroll_settings.bounds().contains(&pos) {
                return self.nudge_smooth_scroll(ScrollbarTarget::Settings, delta_lines_y, cx);
            }
            return false;
        }

        if self.app.palette.open {
            if self.scroll_palette.bounds().contains(&pos) {
                return self.nudge_smooth_scroll(ScrollbarTarget::Palette, delta_lines_y, cx);
            }
            return true;
        }
        if self.app.attach_picker.open {
            if self.scroll_attach_picker.bounds().contains(&pos) {
                return self.nudge_smooth_scroll(ScrollbarTarget::AttachPicker, delta_lines_y, cx);
            }
            return true;
        }
        if self.app.picker.open {
            if self.scroll_picker.bounds().contains(&pos) {
                return self.nudge_smooth_scroll(ScrollbarTarget::ProjectPicker, delta_lines_y, cx);
            }
            return true;
        }
        if self.app.composer.model_menu_open {
            if self.scroll_model_models.bounds().contains(&pos) {
                return self.nudge_smooth_scroll(ScrollbarTarget::ModelModels, delta_lines_y, cx);
            }
            if self.scroll_model_presets.bounds().contains(&pos) {
                return self.nudge_smooth_scroll(ScrollbarTarget::ModelPresets, delta_lines_y, cx);
            }
            return true;
        }

        if self.app.has_any_modal()
            || self.app.composer.loop_menu_open
            || self.app.composer.stash_popup_open
            || self.app.composer_popup_active()
        {
            return false;
        }

        // Let an overflowing multiline composer scroll itself instead of scrolling the transcript.
        if self
            .composer_input
            .read(cx)
            .scrollable_bounds()
            .is_some_and(|b| b.contains(&pos))
        {
            return false;
        }

        if self.point_in_floating_widget(pos) {
            self.cancel_all_smooth_scrolls();
            return false;
        }

        let term_key = self.app.active_terminal_key();
        if self.app.terminal.is_open(&term_key)
            && self
                .terminal_grid_bounds
                .get()
                .is_some_and(|b| b.contains(&pos))
        {
            self.cancel_all_smooth_scrolls();
            return false;
        }

        let nested_scroll = self
            .inline_scroll_regions
            .borrow()
            .iter()
            .any(|hitbox| hitbox.should_handle_scroll(window));
        if nested_scroll {
            self.cancel_all_smooth_scrolls();
            return false;
        }

        if self.app.sidebar_width(self.last_vw) > 0.0 && self.scroll_sidebar.bounds().contains(&pos) {
            return self.nudge_smooth_scroll(ScrollbarTarget::Sidebar, delta_lines_y, cx);
        }
        if self.app.rp_layout(self.last_vw).0 {
            let target = match self.app.rp.tab {
                RpTab::Overview => ScrollbarTarget::RightPanel,
                RpTab::Changes => ScrollbarTarget::RightPanelChanges,
                RpTab::Files => ScrollbarTarget::RightPanelFiles,
            };
            if self.scroll_handle_for(target).bounds().contains(&pos) {
                return self.nudge_smooth_scroll(target, delta_lines_y, cx);
            }
        }
        if self.app.open_file.is_some()
            && self
                .scroll_handle_for(ScrollbarTarget::FileViewer)
                .bounds()
                .contains(&pos)
        {
            return self.nudge_smooth_scroll(ScrollbarTarget::FileViewer, delta_lines_y, cx);
        }
        if self.scroll_transcript.bounds().contains(&pos) {
            return self.nudge_smooth_scroll(ScrollbarTarget::Transcript, delta_lines_y, cx);
        }
        false
    }

    /// Advance all active smooth-scroll animations by one compositor vsync step.
    /// Zero work and zero animation frames requested once targets settle.
    pub(crate) fn step_smooth_scrolls(&mut self, window: &mut Window) {
        if self.smooth_scrolls.is_empty() {
            return;
        }
        let now = Instant::now();
        let targets: Vec<ScrollbarTarget> = self.smooth_scrolls.keys().copied().collect();
        let mut keep_animating = false;
        for target in targets {
            let handle = self.scroll_handle_for(target);
            let max_y: f32 = handle.max_offset().y.into();
            if max_y <= 0.5 {
                self.smooth_scrolls.remove(&target);
                continue;
            }
            let Some(st) = self.smooth_scrolls.get_mut(&target) else {
                continue;
            };
            let dt = now
                .duration_since(st.last_step)
                .as_secs_f32()
                .clamp(0.001, 0.05);
            st.last_step = now;
            let goal = st.target_y.clamp(0.0, max_y);
            let cur_y = (-f32::from(handle.offset().y)).clamp(0.0, max_y);
            let diff = goal - cur_y;
            if diff.abs() <= 0.35 {
                handle.set_offset(point(handle.offset().x, gpui::px(-goal)));
                self.smooth_scrolls.remove(&target);
            } else {
                // Framerate-independent critically-damped ease-out (~140ms settle at any Hz).
                let factor = 1.0 - (-dt * 18.0).exp();
                let next_y = (cur_y + diff * factor).clamp(0.0, max_y);
                handle.set_offset(point(handle.offset().x, gpui::px(-next_y)));
                keep_animating = true;
            }
        }
        if keep_animating {
            window.request_animation_frame();
        }
    }

    /// Invisible capture-phase scroll interceptor converting discrete mouse-wheel ticks into
    /// native display-refresh smooth scroll while keeping touchpad pixel scrolling 1:1.
    pub(crate) fn render_smooth_scroll_capture(&self, cx: &mut Context<Self>) -> AnyElement {
        let root_entity = cx.entity().clone();
        canvas(
            |_, _, _| {},
            move |_, _, window, _| {
                let entity = root_entity.clone();
                window.on_mouse_event(move |ev: &ScrollEvent, phase, window, cx| {
                    if phase != DispatchPhase::Capture {
                        return;
                    }
                    match ev.delta {
                        ScrollDelta::Lines(lines)
                            if !ev.modifiers.shift && lines.y.abs() > 0.001 =>
                        {
                            let handled = entity.update(cx, |this, cx| {
                                this.handle_wheel_smooth_scroll(ev.position, lines.y, window, cx)
                            });
                            if handled {
                                cx.stop_propagation();
                            }
                        }
                        ScrollDelta::Pixels(_) => {
                            entity.update(cx, |this, _| {
                                this.cancel_all_smooth_scrolls();
                            });
                        }
                        _ => {}
                    }
                });
                // Window-wide capture-phase drag & release handling for text selection, scrollbars,
                // floating widgets, terminal selection, and panel resizers so drags stay smooth
                // even across occluded backdrops, floating cards, or block gaps.
                let drag_move_ent = root_entity.clone();
                window.on_mouse_event(move |ev: &MouseMoveEvent, phase, _, cx| {
                    if phase != DispatchPhase::Capture {
                        return;
                    }
                    let (sel_drag, any_drag) = {
                        let r = drag_move_ent.read(cx);
                        (
                            r.text_selection.borrow().dragging,
                            r.dragging_scrollbar.is_some()
                                || r.app.terminal.selecting
                                || r.dragging_widget.is_some()
                                || r.dragging_sidebar
                                || r.dragging_terminal
                                || r.dragging_rp,
                        )
                    };
                    if sel_drag || any_drag {
                        drag_move_ent.update(cx, |this, cx| {
                            if sel_drag && this.text_selection.borrow_mut().update_drag(ev.position) {
                                cx.notify();
                            }
                            if any_drag {
                                this.handle_global_mouse_move(ev.position, cx);
                            }
                        });
                    }
                });
                let drag_up_ent = root_entity.clone();
                window.on_mouse_event(move |ev: &MouseUpEvent, phase, window, cx| {
                    if phase != DispatchPhase::Capture || ev.button != MouseButton::Left {
                        return;
                    }
                    let (sel_drag, any_drag) = {
                        let r = drag_up_ent.read(cx);
                        (
                            r.text_selection.borrow().dragging,
                            r.dragging_scrollbar.is_some()
                                || r.app.terminal.selecting
                                || r.dragging_widget.is_some()
                                || r.dragging_sidebar
                                || r.dragging_terminal
                                || r.dragging_rp,
                        )
                    };
                    if sel_drag {
                        let pending_link = drag_up_ent.update(cx, |this, cx| {
                            let res = this.text_selection.borrow_mut().finish_drag(ev.position);
                            cx.notify();
                            res
                        });
                        if let Some((url, on_link)) = pending_link {
                            (on_link)(url, window, cx);
                        }
                    }
                    if any_drag {
                        drag_up_ent.update(cx, |this, cx| {
                            this.finish_global_drags(cx);
                        });
                    }
                });
            },
        )
        .absolute()
        .size_0()
        .into_any_element()
    }

    /// Render a slim floating 6px pill scrollbar overlaid along the right edge of a `.relative()`
    /// scroll wrapper. Returns `None` when content fits without overflow.
    pub(crate) fn render_vscrollbar(
        &self,
        target: ScrollbarTarget,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let handle = self.scroll_handle_for(target);
        let m = scroll_metrics(&handle).filter(|m| m.travel > 0.0)?;
        let is_dragging = self.dragging_scrollbar.is_some_and(|(tg, _)| tg == target);
        let base_col = with_alpha(t.muted, if t.is_light { 92 } else { 88 });
        let active_col = with_alpha(t.soft, if t.is_light { 168 } else { 160 });
        let grp = SharedString::from(format!("{}-grp", target.id_str()));

        Some(
            div()
                .id(target.id_str())
                .group(grp.clone())
                .absolute()
                .top(px(4.0))
                .bottom(px(4.0))
                .right(px(2.0))
                .w(px(12.0))
                .cursor_pointer()
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        this.cancel_smooth_scroll(target);
                        let h = this.scroll_handle_for(target);
                        if let Some(met) = scroll_metrics(&h) {
                            let my: f32 = ev.position.y.into();
                            let local_y = my - met.track_top;
                            if local_y >= met.thumb_top && local_y <= met.thumb_top + met.thumb_h {
                                this.dragging_scrollbar = Some((target, local_y - met.thumb_top));
                            } else {
                                let grab = met.thumb_h * 0.5;
                                this.dragging_scrollbar = Some((target, grab));
                                this.apply_scrollbar_drag(target, grab, my);
                            }
                            cx.notify();
                        }
                    }),
                )
                .child(
                    div()
                        .absolute()
                        .right(px(2.0))
                        .top(gpui::px(m.thumb_top))
                        .w(px(6.0))
                        .h(gpui::px(m.thumb_h))
                        .rounded_full()
                        .bg(if is_dragging { active_col } else { base_col })
                        .group_hover(grp, move |s| s.bg(active_col)),
                )
                .into_any_element(),
        )
    }
}
