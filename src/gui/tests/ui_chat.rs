use super::find_composer_card_rect;
use crate::gui::*;
use eframe::egui;
use folk::agent::{self, Config};
use std::fs;

#[test]
fn expanding_large_work_group_keeps_chat_visible_and_bounded() {
    let mut cfg = Config::default();
    cfg.workdir = std::env::temp_dir().join(format!(
        "folk-workgroup-test-{}",
        std::process::id()
    ));
    let _ = fs::create_dir_all(&cfg.workdir);
    let mut app = FolkApp::new(cfg);
    app.side.open = false;
    app.rp.open = false;
    let long_thought = "Checking architecture, files, tools, and tests. ".repeat(180);
    let long_out = (0..40)
        .map(|i| format!("src/module_{i}.rs: fn handle_step_{i}() -> Result<(), String>"))
        .collect::<Vec<_>>()
        .join("\n");
    app.lines = vec![
        "You: can u look at this project and tell me what it is?".to_string(),
        format!("thinking: {long_thought}"),
        "$ bash ls -la && cat Cargo.toml".to_string(),
        format!("> exit code: 0\n{long_out}"),
        "--- final ---\nThis is folk, a Rust coding agent for local models.".to_string(),
    ];
    app.expanded_tools.insert(1);

    let ctx = egui::Context::default();
    let mut raw = egui::RawInput::default();
    raw.screen_rect = Some(egui::Rect::from_min_size(
        egui::pos2(0.0, 0.0),
        egui::vec2(1280.0, 900.0),
    ));
    let mut shapes_count = 0usize;
    let mut max_y = 0.0f32;
    for _ in 0..3 {
        let mut out = ctx.run_ui(raw.clone(), |ui| {
            app.transcript(ui);
        });
        shapes_count = out.shapes.len();
        for s in &out.shapes {
            let b = s.shape.visual_bounding_rect();
            if b.max.y.is_finite() {
                max_y = max_y.max(b.max.y);
            }
        }
        out.textures_delta.clear();
    }
    assert!(shapes_count > 5, "expanded transcript rendered no shapes");
    assert!(
        max_y > 100.0 && max_y < 4000.0,
        "expanded work group exploded vertically: max_y={max_y}"
    );
    let _ = fs::remove_dir_all(&app.cfg.workdir);
}


#[test]
fn timeline_minimap_click_jumps_to_user_turn() {
    let mut cfg = Config::default();
    cfg.workdir = std::env::temp_dir().join(format!(
        "folk-minimap-test-{}",
        std::process::id()
    ));
    let _ = fs::create_dir_all(&cfg.workdir);
    let mut app = FolkApp::new(cfg);
    app.side.open = false;
    app.rp.open = false;
    app.lines = (0..8)
        .flat_map(|i| {
            vec![
                format!("You: user prompt number {i}"),
                format!("--- final ---\nAssistant response for turn {i}."),
            ]
        })
        .collect();

    let ctx = egui::Context::default();
    let screen = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1280.0, 800.0));
    // Warm up layout so the minimap area registers its rect.
    for _ in 0..2 {
        let mut raw = egui::RawInput::default();
        raw.screen_rect = Some(screen);
        let mut out = ctx.run_ui(raw, |ui| {
            app.transcript(ui);
        });
        out.textures_delta.clear();
    }
    // CentralPanel margins (top 16, bottom 24) center the 56px rail at y=396 -> y0=368..424.
    let click_pos = egui::pos2(20.0, 368.0);
    for (pressed, moved) in [(false, true), (true, false), (false, false)] {
        let mut raw = egui::RawInput::default();
        raw.screen_rect = Some(screen);
        if moved {
            raw.events.push(egui::Event::PointerMoved(click_pos));
        } else {
            raw.events.push(egui::Event::PointerMoved(click_pos));
            raw.events.push(egui::Event::PointerButton {
                pos: click_pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
        }
        let mut out = ctx.run_ui(raw, |ui| {
            app.transcript(ui);
        });
        out.textures_delta.clear();
    }
    assert_eq!(app.thread_find.scroll_to_line_idx, Some(0));
    assert!(!app.follow);
    let _ = fs::remove_dir_all(&app.cfg.workdir);
}

#[test]
fn composer_and_transcript_share_exact_center_on_wide_screens() {
    let mut cfg = Config::default();
    cfg.workdir = std::env::temp_dir().join(format!(
        "folk-center-test-{}",
        std::process::id()
    ));
    let _ = fs::create_dir_all(&cfg.workdir);
    let mut app = FolkApp::new(cfg);
    app.side.open = true;
    app.side.width = 272.0;
    app.rp.open = true;
    app.rp.width = Some(360.0);
    app.theme_ui.chat_max_w = 820.0;
    app.lines = vec![
        "You: check horizontal alignment".to_string(),
        "--- final ---\nParagraph aligned to the left edge of the chat lane.".to_string(),
    ];

    for screen_w in [1920.0_f32, 2560.0_f32] {
        let ctx = egui::Context::default();
        let mut raw = egui::RawInput::default();
        raw.screen_rect = Some(egui::Rect::from_min_size(
            egui::pos2(0.0, 0.0),
            egui::vec2(screen_w, 1080.0),
        ));
        let mut composer_rect: Option<egui::Rect> = None;
        let mut chat_text_min_x = f32::INFINITY;
        let mut user_bubble_max_x = f32::NEG_INFINITY;
        let center_left = app.side.width;
        let center_right = screen_w - 360.0;
        let expected_center = (center_left + center_right) * 0.5;
        let expected_left = expected_center - app.theme_ui.chat_max_w * 0.5;
        let expected_right = expected_center + app.theme_ui.chat_max_w * 0.5;

        for _ in 0..3 {
            let mut out = ctx.run_ui(raw.clone(), |ui| {
                app.sidebar(ui);
                app.right_panel(ui, 320.0, 600.0, 360.0);
                app.header(ui, true);
                app.dock(ui);
                app.transcript(ui);
            });
            composer_rect = None;
            chat_text_min_x = f32::INFINITY;
            user_bubble_max_x = f32::NEG_INFINITY;
            for s in &out.shapes {
                let b = s.shape.visual_bounding_rect();
                if b.min.x >= center_left && b.max.x <= center_right {
                    if let egui::Shape::Rect(ref r) = s.shape {
                        if b.min.y > 900.0
                            && b.width() > 600.0
                            && r.corner_radius != egui::CornerRadius::ZERO
                        {
                            composer_rect = Some(match composer_rect {
                                Some(prev) if prev.width() >= b.width() => prev,
                                _ => b,
                            });
                        }
                    }
                    if b.min.y > 60.0 && b.max.y < 880.0 {
                        if matches!(s.shape, egui::Shape::Text(_)) && b.min.x > center_left + 80.0 {
                            chat_text_min_x = chat_text_min_x.min(b.min.x);
                        }
                        if let egui::Shape::Rect(ref r) = s.shape {
                            if r.corner_radius != egui::CornerRadius::ZERO
                                && b.width() > 140.0
                                && b.height() > 24.0
                                && b.height() < 90.0
                            {
                                user_bubble_max_x = user_bubble_max_x.max(b.max.x);
                            }
                        }
                    }
                }
            }
            out.textures_delta.clear();
        }
        let cr = composer_rect.expect("composer card not found");
        assert!(
            (cr.center().x - expected_center).abs() <= 2.0,
            "screen_w={screen_w}: composer center {} != expected {}",
            cr.center().x,
            expected_center
        );
        assert!(
            (cr.min.x - expected_left).abs() <= 2.0,
            "screen_w={screen_w}: composer left {} != expected {}",
            cr.min.x,
            expected_left
        );
        assert!(
            (chat_text_min_x - expected_left).abs() <= 2.0,
            "screen_w={screen_w}: chat text left {} != expected {}",
            chat_text_min_x,
            expected_left
        );
        assert!(
            (user_bubble_max_x - expected_right).abs() <= 2.0,
            "screen_w={screen_w}: user bubble right {} != expected {}",
            user_bubble_max_x,
            expected_right
        );
    }
    let _ = fs::remove_dir_all(&app.cfg.workdir);
}

#[test]
fn scroll_to_end_button_actually_scrolls_to_bottom() {
    let mut cfg = Config::default();
    cfg.workdir = std::env::temp_dir().join(format!("folk-scroll-end-{}", std::process::id()));
    let _ = fs::create_dir_all(&cfg.workdir);
    let mut app = FolkApp::new(cfg);
    app.side.open = false;
    app.rp.open = false;
    app.lines = (0..25)
        .flat_map(|i| {
            vec![
                format!("You: question number {i}"),
                format!("--- final ---\nLong assistant answer {i}.\n\n{}", "Line of detail.\n".repeat(4)),
            ]
        })
        .collect();
    app.follow = false;
    app.scroll_to_bottom_now = false;
    app.thread_find.scroll_to_line_idx = Some(0);

    let ctx = egui::Context::default();
    let screen = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1280.0, 720.0));
    let mut pill_center: Option<egui::Pos2> = None;
    for _ in 0..4 {
        let mut raw = egui::RawInput::default();
        raw.screen_rect = Some(screen);
        let mut out = ctx.run_ui(raw, |ui| {
            app.dock(ui);
            app.transcript(ui);
        });
        for s in &out.shapes {
            if let egui::Shape::Text(ref t) = s.shape {
                if t.galley.text() == "Scroll to end" {
                    pill_center = Some(s.shape.visual_bounding_rect().center());
                }
            }
        }
        out.textures_delta.clear();
    }
    let pos = pill_center.expect("Scroll to end button should be visible when scrolled up");
    // Click the Scroll to end pill
    for pressed in [true, false] {
        let mut raw = egui::RawInput::default();
        raw.screen_rect = Some(screen);
        raw.events.push(egui::Event::PointerMoved(pos));
        raw.events.push(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
        let mut out = ctx.run_ui(raw, |ui| {
            app.dock(ui);
            app.transcript(ui);
        });
        out.textures_delta.clear();
    }
    assert!(app.follow, "clicking Scroll to end must re-enable follow");
    // Run follow-up frames so scroll_to_rect commits and the pill disappears.
    let mut pill_still_shown = false;
    for _ in 0..3 {
        let mut raw = egui::RawInput::default();
        raw.screen_rect = Some(screen);
        let mut out = ctx.run_ui(raw, |ui| {
            app.dock(ui);
            app.transcript(ui);
        });
        pill_still_shown = out.shapes.iter().any(|s| {
            matches!(&s.shape, egui::Shape::Text(t) if t.galley.text() == "Scroll to end")
        });
        out.textures_delta.clear();
    }
    assert!(
        !pill_still_shown,
        "Scroll to end pill should vanish after jumping to the bottom"
    );
    let _ = fs::remove_dir_all(&app.cfg.workdir);
}

#[test]
fn slash_popup_bounds_highlight_strictly_inside_card() {
    let mut cfg = Config::default();
    cfg.workdir = std::env::temp_dir().join(format!("folk-slash-bounds-{}", std::process::id()));
    let _ = fs::create_dir_all(&cfg.workdir);
    let mut app = FolkApp::new(cfg);
    app.side.open = false;
    app.rp.open = false;
    app.lines = vec!["You: hi".into(), "--- final ---\nhello".into()];
    app.composer.input = "/".into();
    app.composer.slash_sel = 0;

    let ctx = egui::Context::default();
    let screen = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1280.0, 720.0));
    let mut card_rect: Option<egui::Rect> = None;
    let mut sel_rect: Option<egui::Rect> = None;
    let mut saw_passes = false;
    let sel_col = theme::theme().sel_side;
    fn walk_shape(
        sh: &egui::Shape,
        raised: egui::Color32,
        sel_col: egui::Color32,
        card_rect: &mut Option<egui::Rect>,
        sel_rect: &mut Option<egui::Rect>,
        saw_passes: &mut bool,
    ) {
        match sh {
            egui::Shape::Vec(v) => {
                for c in v {
                    walk_shape(c, raised, sel_col, card_rect, sel_rect, saw_passes);
                }
            }
            egui::Shape::Rect(r) => {
                let b = r.rect;
                if r.fill == raised && b.height() > 140.0 && b.width() > 300.0 {
                    *card_rect = Some(b);
                }
                if r.fill == sel_col && (b.height() - 32.0).abs() <= 2.0 {
                    *sel_rect = Some(b);
                }
            }
            egui::Shape::Text(t) => {
                if t.galley.text() == "/passes" {
                    *saw_passes = true;
                }
            }
            _ => {}
        }
    }
    for _ in 0..3 {
        let mut raw = egui::RawInput::default();
        raw.screen_rect = Some(screen);
        let mut out = ctx.run_ui(raw, |ui| {
            app.dock(ui);
            app.transcript(ui);
        });
        card_rect = None;
        sel_rect = None;
        saw_passes = false;
        for s in &out.shapes {
            walk_shape(
                &s.shape,
                theme::theme().raised,
                sel_col,
                &mut card_rect,
                &mut sel_rect,
                &mut saw_passes,
            );
        }
        out.textures_delta.clear();
    }
    assert!(saw_passes, "slash popup should render commands");
    let card = card_rect.expect("slash popup card should render");
    let sel = sel_rect.expect("selected slash command row should render");
    assert!(
        card.min.y >= 0.0 && card.max.y <= screen.max.y,
        "slash popup card out of viewport: {card:?}"
    );
    assert!(
        sel.min.x >= card.min.x
            && sel.max.x <= card.max.x + 0.5
            && sel.min.y >= card.min.y
            && sel.max.y <= card.max.y + 0.5,
        "slash highlight out of card bounds: sel={sel:?} card={card:?}"
    );
    let _ = fs::remove_dir_all(&app.cfg.workdir);
}


#[test]
fn confirm_command_banner_stays_compact_and_shift_enter_adds_newline() {
    let mut cfg = Config::default();
    cfg.workdir = std::env::temp_dir().join(format!("folk-banner-se-{}", std::process::id()));
    let _ = fs::create_dir_all(&cfg.workdir);
    let mut app = FolkApp::new(cfg);
    app.side.open = false;
    app.rp.open = false;
    app.lines = vec!["You: push repo".into(), "--- final ---\nReady.".into()];
    app.demo.bash_confirm = Some(agent::DestructiveCommand {
        command: "git push -u origin main".into(),
        reason: "remote git push".into(),
    });

    let ctx = egui::Context::default();
    let screen = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1280.0, 800.0));
    let mut confirm_y: Option<f32> = None;
    let mut run_btn_y: Option<f32> = None;
    for _ in 0..3 {
        let mut raw = egui::RawInput::default();
        raw.screen_rect = Some(screen);
        let mut out = ctx.run_ui(raw, |ui| {
            app.dock(ui);
            app.transcript(ui);
        });
        confirm_y = None;
        run_btn_y = None;
        for s in &out.shapes {
            if let egui::Shape::Text(ref t) = s.shape {
                let txt = t.galley.text();
                if txt == "Confirm command" {
                    confirm_y = Some(s.shape.visual_bounding_rect().min.y);
                } else if txt == "Run command" {
                    run_btn_y = Some(s.shape.visual_bounding_rect().max.y);
                }
            }
        }
        out.textures_delta.clear();
    }
    let cy = confirm_y.expect("Confirm command heading must be visible");
    let by = run_btn_y.expect("Run command button must be visible");
    assert!(
        cy >= 0.0 && by <= screen.max.y && (by - cy) < 220.0,
        "Confirm command card blew up vertically: head_y={cy}, btn_y={by}"
    );

    // Shift+Enter in focused composer inserts a newline without submitting.
    app.demo.bash_confirm = None;
    app.composer.input = "line one".into();
    app.composer.want_focus = true;
    for _ in 0..2 {
        let mut raw = egui::RawInput::default();
        raw.screen_rect = Some(screen);
        let mut out = ctx.run_ui(raw, |ui| {
            app.dock(ui);
            app.transcript(ui);
        });
        out.textures_delta.clear();
    }
    let mut raw = egui::RawInput::default();
    raw.screen_rect = Some(screen);
    raw.events.push(egui::Event::Key {
        key: egui::Key::Enter,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::SHIFT,
    });
    let mut out = ctx.run_ui(raw, |ui| {
        app.dock(ui);
        app.transcript(ui);
    });
    out.textures_delta.clear();
    assert!(
        app.composer.input.contains('\n'),
        "Shift+Enter should insert newline in composer, got {:?}",
        app.composer.input
    );
    let _ = fs::remove_dir_all(&app.cfg.workdir);
}


#[test]
fn shift_enter_expands_dock_single_frame_with_zero_clipping_or_jump() {
    let mut cfg = Config::default();
    cfg.workdir = std::env::temp_dir().join(format!("folk-se-noflicker-{}", std::process::id()));
    let _ = fs::create_dir_all(&cfg.workdir);
    let mut app = FolkApp::new(cfg);
    app.side.open = false;
    app.rp.open = false;
    app.lines = vec!["You: hi".into(), "--- final ---\nHello!".into()];
    app.composer.input = "line one".into();
    app.composer.want_focus = true;

    let ctx = egui::Context::default();
    app.style(&ctx);
    let screen = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1280.0, 800.0));

    // Warm up 2 frames to reach steady single-line state.
    let mut card_before = egui::Rect::NOTHING;
    for _ in 0..2 {
        let mut raw = egui::RawInput::default();
        raw.screen_rect = Some(screen);
        let mut out = ctx.run_ui(raw, |ui| {
            app.dock(ui);
            app.transcript(ui);
        });
        card_before = find_composer_card_rect(&out.shapes).expect("composer card");
        out.textures_delta.clear();
    }
    assert!(
        card_before.max.y <= screen.max.y + 0.5,
        "initial composer clipped: {card_before:?}"
    );

    // Press Shift+Enter: dock MUST settle in THIS SINGLE frame with zero bottom clipping.
    let mut raw = egui::RawInput::default();
    raw.screen_rect = Some(screen);
    raw.events.push(egui::Event::Key {
        key: egui::Key::Enter,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::SHIFT,
    });
    let mut out = ctx.run_ui(raw, |ui| {
        app.dock(ui);
        app.transcript(ui);
    });
    assert!(
        app.composer.input.contains('\n'),
        "Shift+Enter must insert newline, got {:?}",
        app.composer.input
    );
    let card_keystroke =
        find_composer_card_rect(&out.shapes).expect("composer card on Shift+Enter frame");
    out.textures_delta.clear();
    assert!(
        card_keystroke.max.y <= screen.max.y + 0.5,
        "composer clipped bottom on Shift+Enter frame: {card_keystroke:?} vs screen {screen:?}"
    );
    assert!(
        card_keystroke.height() >= card_before.height() + 8.0,
        "composer must expand immediately on Shift+Enter frame: before={} after={}",
        card_before.height(),
        card_keystroke.height()
    );

    // Next idle frame MUST have identical bounds (zero 1-frame jump/settle lag).
    let mut raw_idle = egui::RawInput::default();
    raw_idle.screen_rect = Some(screen);
    let mut out_next = ctx.run_ui(raw_idle, |ui| {
        app.dock(ui);
        app.transcript(ui);
    });
    let card_next = find_composer_card_rect(&out_next.shapes).expect("composer card next frame");
    out_next.textures_delta.clear();
    assert!(
        (card_next.min.y - card_keystroke.min.y).abs() <= 0.5
            && (card_next.max.y - card_keystroke.max.y).abs() <= 0.5,
        "composer jumped between Shift+Enter frame ({card_keystroke:?}) and next frame ({card_next:?})"
    );

    // Backspace back to 1 line: shrinks immediately on THAT frame with zero blank void.
    let mut raw_bs = egui::RawInput::default();
    raw_bs.screen_rect = Some(screen);
    raw_bs.events.push(egui::Event::Key {
        key: egui::Key::Backspace,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    });
    let mut out_bs = ctx.run_ui(raw_bs, |ui| {
        app.dock(ui);
        app.transcript(ui);
    });
    let card_bs = find_composer_card_rect(&out_bs.shapes).expect("composer card on Backspace");
    out_bs.textures_delta.clear();
    assert!(
        !app.composer.input.contains('\n'),
        "Backspace should remove newline, got {:?}",
        app.composer.input
    );
    assert!(
        (card_bs.height() - card_before.height()).abs() <= 1.0
            && (card_bs.max.y - card_before.max.y).abs() <= 1.0,
        "composer must shrink back on Backspace frame without blank void: before={card_before:?} bs={card_bs:?}"
    );
    let _ = fs::remove_dir_all(&app.cfg.workdir);
}

#[test]
fn slash_popup_tracks_composer_without_midair_gap_on_filter() {
    let mut cfg = Config::default();
    cfg.workdir = std::env::temp_dir().join(format!("folk-slash-gap-{}", std::process::id()));
    let _ = fs::create_dir_all(&cfg.workdir);
    let mut app = FolkApp::new(cfg);
    app.side.open = false;
    app.rp.open = false;
    app.lines = vec!["You: hi".into(), "--- final ---\nhello".into()];
    app.composer.input = "/".into();

    let ctx = egui::Context::default();
    app.style(&ctx);
    let screen = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1280.0, 720.0));
    let raised = theme::theme().raised;

    let find_popup_and_composer =
        |shapes: &[egui::epaint::ClippedShape]| -> (egui::Rect, egui::Rect) {
            let composer = find_composer_card_rect(shapes).expect("composer rect");
            let mut popup: Option<egui::Rect> = None;
            fn walk(
                sh: &egui::Shape,
                raised: egui::Color32,
                composer_top: f32,
                popup: &mut Option<egui::Rect>,
            ) {
                match sh {
                    egui::Shape::Vec(v) => {
                        for c in v {
                            walk(c, raised, composer_top, popup);
                        }
                    }
                    egui::Shape::Rect(r) => {
                        let b = r.rect;
                        if r.fill == raised
                            && b.width() > 300.0
                            && b.max.y <= composer_top + 1.0
                            && b.height() >= 36.0
                        {
                            *popup = Some(match *popup {
                                Some(prev) if prev.height() >= b.height() => prev,
                                _ => b,
                            });
                        }
                    }
                    _ => {}
                }
            }
            for s in shapes {
                walk(&s.shape, raised, composer.min.y, &mut popup);
            }
            (composer, popup.expect("slash popup rect"))
        };

    for _ in 0..2 {
        let mut raw = egui::RawInput::default();
        raw.screen_rect = Some(screen);
        let mut out = ctx.run_ui(raw, |ui| {
            app.dock(ui);
            app.transcript(ui);
        });
        let (comp, pop) = find_popup_and_composer(&out.shapes);
        let gap = comp.min.y - pop.max.y;
        assert!(
            (3.0..=14.0).contains(&gap),
            "slash popup gap out of range on '/': gap={gap} comp={comp:?} pop={pop:?}"
        );
        out.textures_delta.clear();
    }

    // Narrow query dramatically (from full list to 1 item): must stay anchored right above composer on THIS EXACT frame!
    app.composer.input = "/comp".into();
    let mut raw = egui::RawInput::default();
    raw.screen_rect = Some(screen);
    let mut out = ctx.run_ui(raw, |ui| {
        app.dock(ui);
        app.transcript(ui);
    });
    // Clear textures_delta BEFORE asserting so any failure prints cleanly instead of aborting in Drop.
    let (comp, pop) = find_popup_and_composer(&out.shapes);
    out.textures_delta.clear();
    let gap = comp.min.y - pop.max.y;
    assert!(
        (3.0..=14.0).contains(&gap),
        "slash popup hovered mid-air after filter shrink: gap={gap} comp={comp:?} pop={pop:?}"
    );
    let _ = fs::remove_dir_all(&app.cfg.workdir);
}


#[test]
fn slash_completion_moves_cursor_to_end() {
    let mut cfg = Config::default();
    cfg.workdir = std::env::temp_dir().join(format!("folk-cursor-end-{}", std::process::id()));
    let _ = fs::create_dir_all(&cfg.workdir);
    let mut app = FolkApp::new(cfg);
    app.side.open = false;
    app.rp.open = false;
    app.composer.input = "/co".into();
    app.composer.want_focus = true;

    let ctx = egui::Context::default();
    app.style(&ctx);
    let screen = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1280.0, 800.0));
    for _ in 0..2 {
        let mut raw = egui::RawInput::default();
        raw.screen_rect = Some(screen);
        let mut out = ctx.run_ui(raw, |ui| {
            app.dock(ui);
            app.transcript(ui);
        });
        out.textures_delta.clear();
    }
    // Press Tab to accept `/compact` completion
    let mut raw_tab = egui::RawInput::default();
    raw_tab.screen_rect = Some(screen);
    raw_tab.events.push(egui::Event::Key {
        key: egui::Key::Tab,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    });
    let mut out = ctx.run_ui(raw_tab, |ui| {
        app.dock(ui);
        app.transcript(ui);
    });
    out.textures_delta.clear();
    // Run one more frame so composer_cursor_end applies to TextEditState.
    let mut raw_next = egui::RawInput::default();
    raw_next.screen_rect = Some(screen);
    let mut out_next = ctx.run_ui(raw_next, |ui| {
        app.dock(ui);
        app.transcript(ui);
    });
    out_next.textures_delta.clear();
    assert_eq!(app.composer.input, "/compact ");
    let focused_id = ctx
        .memory(|m| m.focused())
        .expect("composer should remain focused after Tab completion");
    let state = egui::TextEdit::load_state(&ctx, focused_id)
        .expect("composer TextEditState should exist");
    let range = state
        .cursor
        .char_range()
        .expect("composer cursor range should exist");
    assert_eq!(
        range.primary.index,
        egui::text::CharIndex(app.composer.input.chars().count()),
        "cursor must be at end of completed slash command"
    );
    let _ = fs::remove_dir_all(&app.cfg.workdir);
}

