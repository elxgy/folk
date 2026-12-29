use crate::gui::persistence::TEST_SETTINGS_LOCK;
use crate::gui::*;
use eframe::egui;
use folk::agent::Config;
use std::fs;

#[test]
fn right_panel_resize_persists_after_drag_release() {
    let _g = TEST_SETTINGS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut cfg = Config::default();
    cfg.base_url = "http://127.0.0.1:1/v1".to_string();
    cfg.workdir = std::env::temp_dir().join("folk-rp-resize-test");
    let _ = fs::create_dir_all(&cfg.workdir);
    let mut app = FolkApp::new(cfg);
    app.side.open = true;
    app.side.width = 300.0;
    app.rp.open = true;
    app.rp.width = Some(384.0);

    let ctx = egui::Context::default();
    let screen = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1920.0, 1080.0));
    let run_frame = |app: &mut FolkApp, events: Vec<egui::Event>| {
        let mut raw = egui::RawInput::default();
        raw.screen_rect = Some(screen);
        raw.events = events;
        let mut out = ctx.run_ui(raw, |ui| {
            let (shown, lo, hi, want) = app.rp_layout(1920.0);
            assert!(shown);
            app.sidebar(ui);
            app.right_panel(ui, lo, hi, want);
            egui::CentralPanel::default().show(ui, |_| {});
        });
        out.textures_delta.clear();
    };

    // Frame 0: establish panel at 384px (left edge at 1536.0)
    run_frame(&mut app, vec![]);
    assert!((app.rp.left - 1536.0).abs() < 2.0);

    // Press on right panel's left border and drag wider to x = 1400 (width = 520px)
    run_frame(
        &mut app,
        vec![
            egui::Event::PointerMoved(egui::pos2(1536.0, 400.0)),
            egui::Event::PointerButton {
                pos: egui::pos2(1536.0, 400.0),
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
    run_frame(
        &mut app,
        vec![egui::Event::PointerMoved(egui::pos2(1400.0, 400.0))],
    );
    run_frame(
        &mut app,
        vec![egui::Event::PointerMoved(egui::pos2(1400.0, 400.0))],
    );
    // Release mouse button
    run_frame(
        &mut app,
        vec![egui::Event::PointerButton {
            pos: egui::pos2(1400.0, 400.0),
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        }],
    );
    // 3 post-release frames with mouse moved away — width MUST NOT snap back!
    for _ in 0..3 {
        run_frame(
            &mut app,
            vec![egui::Event::PointerMoved(egui::pos2(900.0, 400.0))],
        );
    }
    assert!(
        (app.rp.width.unwrap_or(0.0) - 520.0).abs() < 2.0,
        "right panel snapped back after release: right_panel_w={:?}, left={}",
        app.rp.width,
        app.rp.left
    );
    assert!(
        (app.rp.left - 1400.0).abs() < 2.0,
        "right panel rect snapped back: left={}",
        app.rp.left
    );
    let _ = fs::remove_dir_all(&app.cfg.workdir);
}


#[test]
fn modal_open_hides_scroll_to_end_and_slash_popup() {
    let mut cfg = Config::default();
    cfg.workdir = std::env::temp_dir().join(format!("folk-modal-gate-{}", std::process::id()));
    let _ = fs::create_dir_all(&cfg.workdir);
    let mut app = FolkApp::new(cfg);
    app.side.open = false;
    app.rp.open = false;
    app.lines = (0..20)
        .flat_map(|i| vec![format!("You: q {i}"), format!("--- final ---\nAnswer {i}\n\nMore detail.")])
        .collect();
    app.follow = false;
    app.thread_find.scroll_to_line_idx = Some(0);
    app.composer.input = "/".into();
    app.settings.open = true;
    app.any_modal_open = true;

    let ctx = egui::Context::default();
    let screen = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1280.0, 720.0));
    for _ in 0..2 {
        let mut raw = egui::RawInput::default();
        raw.screen_rect = Some(screen);
        let mut out = ctx.run_ui(raw, |ui| {
            app.dock(ui);
            app.transcript(ui);
        });
        let leaked = out.shapes.iter().any(|s| {
            matches!(
                &s.shape,
                egui::Shape::Text(t)
                    if t.galley.text() == "Scroll to end" || t.galley.text() == "/passes"
            )
        });
        assert!(
            !leaked,
            "Scroll to end and slash popup must not render when any_modal_open is true"
        );
        out.textures_delta.clear();
    }
    let _ = fs::remove_dir_all(&app.cfg.workdir);
}

#[test]
fn destructive_delete_modal_does_not_confirm_on_bare_enter() {
    let workdir = std::env::temp_dir().join(format!("folk-del-safe-{}", std::process::id()));
    let sess_dir = workdir.join("fake-session");
    let _ = fs::create_dir_all(&sess_dir);
    let mut cfg = Config::default();
    cfg.workdir = workdir.clone();
    let mut app = FolkApp::new(cfg);
    app.dialogs.confirm_delete = Some(sess_dir.clone());

    let ctx = egui::Context::default();
    let screen = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1280.0, 800.0));
    // Warm up modal
    let mut raw = egui::RawInput::default();
    raw.screen_rect = Some(screen);
    let mut out = ctx.run_ui(raw, |ui| {
        app.thread_dialogs(ui.ctx());
    });
    out.textures_delta.clear();

    // Bare Enter with nothing focused must NOT delete the thread.
    let mut raw_enter = egui::RawInput::default();
    raw_enter.screen_rect = Some(screen);
    raw_enter.events.push(egui::Event::Key {
        key: egui::Key::Enter,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    });
    let mut out2 = ctx.run_ui(raw_enter, |ui| {
        app.thread_dialogs(ui.ctx());
    });
    out2.textures_delta.clear();
    assert!(
        sess_dir.exists(),
        "bare Enter must not silently confirm thread deletion"
    );
    assert!(
        app.dialogs.confirm_delete.is_some(),
        "delete confirmation modal should stay open on bare unfocused Enter"
    );
    let _ = fs::remove_dir_all(&workdir);
}


#[test]
fn modal_scrim_and_settings_cover_full_viewport_with_asymmetric_panels() {
    let mut cfg = Config::default();
    cfg.workdir = std::env::temp_dir().join(format!("folk-scrim-full-{}", std::process::id()));
    let _ = fs::create_dir_all(&cfg.workdir);
    let mut app = FolkApp::new(cfg);
    app.side.open = true;
    app.side.width = 280.0;
    app.rp.open = false;
    app.settings.open = true;

    let ctx = egui::Context::default();
    let screen = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1400.0, 900.0));
    let mut raw = egui::RawInput::default();
    raw.screen_rect = Some(screen);
    let mut out = ctx.run_ui(raw, |ui| {
        app.update_ui(ui);
    });
    out.textures_delta.clear();

    let scrim = theme::theme().scrim;
    let mut scrim_rect: Option<egui::Rect> = None;
    let mut settings_rect: Option<egui::Rect> = None;
    fn walk(
        sh: &egui::Shape,
        scrim: egui::Color32,
        scrim_rect: &mut Option<egui::Rect>,
        settings_rect: &mut Option<egui::Rect>,
    ) {
        match sh {
            egui::Shape::Vec(v) => {
                for c in v {
                    walk(c, scrim, scrim_rect, settings_rect);
                }
            }
            egui::Shape::Rect(r) => {
                if r.fill == scrim && r.rect.width() > 1000.0 && r.rect.height() > 700.0 {
                    *scrim_rect = Some(r.rect);
                }
                if r.corner_radius != egui::CornerRadius::ZERO
                    && r.rect.width() > 900.0
                    && r.rect.height() > 600.0
                {
                    *settings_rect = Some(r.rect);
                }
            }
            _ => {}
        }
    }
    for s in &out.shapes {
        walk(&s.shape, scrim, &mut scrim_rect, &mut settings_rect);
    }
    let sr = scrim_rect.expect("modal-scrim rect should render");
    assert!(
        sr.min.x <= 0.5 && sr.min.y <= 0.5 && sr.max.x >= 1399.5 && sr.max.y >= 899.5,
        "modal-scrim must cover full viewport (not just content_rect): {sr:?}"
    );
    let set_r = settings_rect.expect("settings-modal rect should render");
    assert!(
        (set_r.center().x - screen.center().x).abs() <= 2.0
            && (set_r.center().y - screen.center().y).abs() <= 2.0,
        "settings-modal must center in full viewport even with sidebar open: {set_r:?}"
    );
    let _ = fs::remove_dir_all(&app.cfg.workdir);
}
