// Offscreen software-rasterized visual audit & layout/widget regression tests.
use crate::gui::persistence::TEST_SETTINGS_LOCK;
use crate::gui::right_panel::{ChangedFile, GitStatusSnapshot, RaceCandidateItem, WorktreeItem};
use crate::gui::theme::{ensure_fonts, theme_obsidian_dark, theme_storm_slate_dark, theme_storm_slate_light};
use crate::gui::ui_kit;
use crate::gui::{FolkApp, RpTab};
use eframe::egui;
use folk::agent::Config;
use folk::json::Value;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

#[test]
fn model_menu_fits_without_clipping_or_phantom_scrollbar() {
    let _g = TEST_SETTINGS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = std::env::temp_dir().join(format!("folk-model-menu-test-{}", std::process::id()));
    let _ = fs::create_dir_all(&dir);
    let mut cfg = Config::default();
    cfg.base_url = "http://127.0.0.1:8082/v1".to_string();
    cfg.model = "Qwen4-35B".to_string();
    cfg.workdir = dir.clone();
    let mut app = FolkApp::new(cfg);
    app.server.model = "Qwen4-35B".to_string();
    app.presets = vec![crate::gui::persistence::PresetEntry {
        label: "Qwen4-35B · 8082".to_string(),
        base_url: "http://127.0.0.1:8082/v1".to_string(),
        model: "Qwen4-35B".to_string(),
    }];
    app.server.health = Some(folk::agent::ServerHealth {
        is_basalt: true,
        loaded: false,
        loading: true,
        starting: false,
        asleep: false,
        percent: Some(2),
        model: Some("Qwen4-35B".to_string()),
        max_context: 32768,
    });
    app.composer.model_menu_open = true;
    app.composer.model_menu_anchor = Some(egui::Rect::from_min_size(
        egui::pos2(680.0, 12.0),
        egui::vec2(140.0, 32.0),
    ));

    let ctx = egui::Context::default();
    let screen = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1280.0, 800.0));
    let mut last_shapes = Vec::new();
    for _ in 0..3 {
        let mut raw = egui::RawInput::default();
        raw.screen_rect = Some(screen);
        let mut out = ctx.run_ui(raw, |ui| {
            app.update_ui(ui);
        });
        out.textures_delta.clear();
        last_shapes = out.shapes;
    }
    let reasoning_clip = last_shapes.iter().find_map(|cs| {
        if let egui::Shape::Text(t) = &cs.shape {
            if t.galley.text() == "Reasoning effort" {
                let top = t.pos.y;
                return Some((top, cs.clip_rect.min.y));
            }
        }
        None
    });
    let (top, clip_top) = reasoning_clip.expect("Reasoning effort heading should render");
    assert!(
        top >= clip_top - 0.5,
        "Reasoning effort top ({top}) clipped by clip_rect.min.y ({clip_top})"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn toasts_stack_right_aligned_below_header_without_overlapping_composer() {
    let _g = TEST_SETTINGS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = std::env::temp_dir().join(format!("folk-toast-align-test-{}", std::process::id()));
    let _ = fs::create_dir_all(&dir);
    let mut cfg = Config::default();
    cfg.base_url = "http://127.0.0.1:8082/v1".to_string();
    cfg.workdir = dir.clone();
    let mut app = FolkApp::new(cfg);
    app.rp.open = true;
    app.toast("Saved", false);
    app.toast("Failed to connect to local server on port 8082 — check Base URL in Settings.", true);

    let ctx = egui::Context::default();
    let screen = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1440.0, 900.0));
    let mut last_shapes = Vec::new();
    for _ in 0..3 {
        let mut raw = egui::RawInput::default();
        raw.screen_rect = Some(screen);
        let mut out = ctx.run_ui(raw, |ui| {
            app.update_ui(ui);
        });
        out.textures_delta.clear();
        last_shapes = out.shapes;
    }
    let find_text_y = |needle: &str| {
        last_shapes.iter().find_map(|cs| {
            if let egui::Shape::Text(t) = &cs.shape {
                t.galley.text().contains(needle).then_some(t.pos.y)
            } else {
                None
            }
        })
    };
    let saved_y = find_text_y("Saved").expect("Saved toast must render");
    let err_y = find_text_y("Failed to connect").expect("Error toast must render");
    assert!(saved_y >= 56.0 && saved_y < 140.0, "toast should sit cleanly below 56px header, got y={saved_y}");
    assert!(err_y > saved_y + 20.0, "second toast should stack cleanly below first");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn search_bar_never_overlaps_adjacent_horizontal_button() {
    let ctx = egui::Context::default();
    let screen = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(400.0, 120.0));
    let mut raw = egui::RawInput::default();
    raw.screen_rect = Some(screen);
    let mut buf = String::new();
    let mut focus_req = false;
    let mut search_end_x = 0.0f32;
    let mut btn_start_x = 0.0f32;
    let mut out = ctx.run_ui(raw, |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing = egui::Vec2::new(6.0, 0.0);
                let x0 = ui.cursor().min.x;
                let _ = ui_kit::search_bar(
                    ui,
                    "test-search-gap",
                    &mut buf,
                    "Search",
                    220.0,
                    34.0,
                    &mut focus_req,
                    None,
                    false,
                );
                search_end_x = x0 + 220.0;
                btn_start_x = ui.cursor().min.x;
                let _ = ui_kit::icon_button(
                    ui,
                    "test-btn-after",
                    crate::gui::theme::Ico::SquarePen,
                    34.0,
                    18.0,
                    false,
                    false,
                    true,
                    "New thread",
                );
            });
        });
    });
    out.textures_delta.clear();
    assert!(
        btn_start_x >= search_end_x + 5.5,
        "adjacent button overlapped search_bar: search_end_x={search_end_x}, btn_start_x={btn_start_x}"
    );
}

#[test]
fn paste_image_event_attaches_png_and_avoids_duplicate_on_v_release() {
    let _g = TEST_SETTINGS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = std::env::temp_dir().join(format!("folk-paste-img-test-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let _ = fs::create_dir_all(&dir);

    let mut cfg = Config::default();
    cfg.base_url = "http://127.0.0.1:1/v1".to_string();
    cfg.workdir = dir.clone();
    cfg.session_dir = Some(dir.join("session"));
    let mut app = FolkApp::new(cfg);

    let ctx = egui::Context::default();
    let screen = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1280.0, 800.0));
    let step = |app: &mut FolkApp, raw: egui::RawInput| {
        let mut out = ctx.run_ui(raw, |ui| app.update_ui(ui));
        out.textures_delta.clear();
    };

    // Frame 0: warm up layout without composer focus.
    let mut raw0 = egui::RawInput::default();
    raw0.screen_rect = Some(screen);
    step(&mut app, raw0);

    // Frame 1: egui-winit 0.38 delivers Event::PasteImage when user hits Ctrl+V with a screenshot.
    let px = egui::Color32::from_rgba_unmultiplied(40, 180, 220, 200);
    let color_img = std::sync::Arc::new(egui::ColorImage::new([64, 40], vec![px; 64 * 40]));
    let mut raw1 = egui::RawInput::default();
    raw1.screen_rect = Some(screen);
    raw1.events.push(egui::Event::PasteImage(color_img));
    step(&mut app, raw1);

    // Frame 2: releasing V after Ctrl+V must NOT trigger a second clipboard paste.
    let mut raw2 = egui::RawInput::default();
    raw2.screen_rect = Some(screen);
    raw2.events.push(egui::Event::Key {
        key: egui::Key::V,
        physical_key: None,
        pressed: false,
        repeat: false,
        modifiers: egui::Modifiers::COMMAND,
    });
    step(&mut app, raw2);

    // Wait briefly for the background PNG encoder thread to deliver the attachment.
    for _ in 0..40 {
        if !app.composer.pending_attachments.is_empty() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(15));
        let mut raw = egui::RawInput::default();
        raw.screen_rect = Some(screen);
        step(&mut app, raw);
    }

    assert_eq!(
        app.composer.pending_attachments.len(),
        1,
        "expected exactly one pasted image attachment, got {}",
        app.composer.pending_attachments.len()
    );
    let att = &app.composer.pending_attachments[0];
    assert_eq!(att.name, "clipboard-1.png");
    assert!(att.is_image());
    assert!(
        matches!(
            att.kind,
            folk::agent::AttachmentKind::Image {
                width: Some(64),
                height: Some(40),
                ..
            }
        ),
        "unexpected image metadata: {:?}",
        att.kind
    );
    let decoded = image::open(&att.saved_path)
        .expect("saved clipboard PNG must decode")
        .to_rgba8();
    assert_eq!(decoded.dimensions(), (64, 40));
    let [r, g, b, a] = decoded.get_pixel(0, 0).0;
    assert_eq!(a, 200);
    assert!((r as i32 - 40).abs() <= 2 && (g as i32 - 180).abs() <= 2 && (b as i32 - 220).abs() <= 2);
    assert!(
        app.toasts.iter().any(|t| t.msg.contains("Pasted clipboard-1.png")),
        "expected paste toast, got {:?}",
        app.toasts.iter().map(|t| &t.msg).collect::<Vec<_>>()
    );
    assert!(
        app.composer.focused,
        "pasting a screenshot should focus the composer"
    );

    // Normal 'v' key press + release must never trigger fallback clipboard paste.
    let mut raw3 = egui::RawInput::default();
    raw3.screen_rect = Some(screen);
    raw3.events.push(egui::Event::Key {
        key: egui::Key::V,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    });
    step(&mut app, raw3);
    let mut raw4 = egui::RawInput::default();
    raw4.screen_rect = Some(screen);
    raw4.events.push(egui::Event::Key {
        key: egui::Key::V,
        physical_key: None,
        pressed: false,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    });
    step(&mut app, raw4);
    assert_eq!(app.composer.pending_attachments.len(), 1);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn rich_widgets_render_json_commits_file_line_and_markdown() {
    let _g = TEST_SETTINGS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = std::env::temp_dir().join(format!("folk-rich-widgets-test-{}", std::process::id()));
    let _ = fs::create_dir_all(dir.join("src"));
    let _ = fs::write(
        dir.join("README.md"),
        "# Folk\n\n**Bold** and `inline_code` with [docs](https://example.com).\n\n| Check | Status |\n| --- | --- |\n| Tests | 200 pass |\n\n- [x] Borderless UI\n- [ ] Ship v0.2\n",
    );
    let _ = fs::write(
        dir.join("src/lib.rs"),
        "pub fn greet(name: &str) -> String {\n    format!(\"hi {name}\")\n}\n",
    );

    let mut cfg = Config::default();
    cfg.base_url = "http://127.0.0.1:1/v1".to_string();
    cfg.workdir = dir.clone();
    let mut app = FolkApp::new(cfg);
    app.rp.open = true;
    app.set_rp_tab(RpTab::Overview);
    let canon = FolkApp::canonical_project_key(&dir);
    app.rp.custom = vec![
        Value::obj(vec![
            ("id".into(), Value::str("pulse")),
            ("name".into(), Value::str("Repo pulse")),
            ("kind".into(), Value::str("list")),
            ("cmd".into(), Value::str("echo pulse")),
            ("project".into(), Value::str(canon.clone())),
        ]),
        Value::obj(vec![
            ("id".into(), Value::str("commits")),
            ("name".into(), Value::str("Recent commits")),
            ("kind".into(), Value::str("list")),
            ("cmd".into(), Value::str("git log --oneline -4")),
            ("project".into(), Value::str(canon.clone())),
        ]),
        Value::obj(vec![
            ("id".into(), Value::str("todos")),
            ("name".into(), Value::str("Project TODOs")),
            ("kind".into(), Value::str("list")),
            ("cmd".into(), Value::str("grep -rn TODO .")),
            ("project".into(), Value::str(canon.clone())),
        ]),
        Value::obj(vec![
            ("id".into(), Value::str("readme")),
            ("name".into(), Value::str("README")),
            ("kind".into(), Value::str("text")),
            ("file".into(), Value::str("README.md")),
            ("project".into(), Value::str(canon.clone())),
        ]),
        Value::obj(vec![
            ("id".into(), Value::str("note")),
            ("name".into(), Value::str("Inline note")),
            ("kind".into(), Value::str("text")),
            ("content".into(), Value::str("## Release\n- [x] Verify **widgets**\n")),
            ("project".into(), Value::str(canon)),
        ]),
    ];
    let now = Instant::now();
    app.rp.list_cache.insert(
        "pulse".to_string(),
        (
            now,
            true,
            r#"{"metrics":[{"label":"Branch","value":"main","tone":"accent"},{"label":"Tests","value":"200/200","tone":"ok"}],"progress":{"label":"Coverage","done":84,"total":100}}"#.to_string(),
        ),
    );
    app.rp.list_cache.insert(
        "commits".to_string(),
        (
            now,
            true,
            "08afc8a (HEAD -> main, tag: v0.2) Migrate UI highlights to surface fills\na1b2c3d Refactor GUI into modular submodules\n".to_string(),
        ),
    );
    app.rp.list_cache.insert(
        "todos".to_string(),
        (
            now,
            true,
            "src/lib.rs:2: // TODO: handle unicode greeting\n".to_string(),
        ),
    );

    let ctx = egui::Context::default();
    let screen = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1440.0, 900.0));
    let mut raw = egui::RawInput::default();
    raw.screen_rect = Some(screen);
    let mut out = ctx.run_ui(raw, |ui| {
        app.right_panel(ui, 320.0, 600.0, 384.0);
        egui::CentralPanel::default().show(ui, |_| {});
    });
    let texts: Vec<String> = out
        .shapes
        .iter()
        .filter_map(|s| match &s.shape {
            egui::Shape::Text(t) => Some(t.galley.text().to_string()),
            _ => None,
        })
        .collect();
    for needle in ["200/200", "84/100", "08afc8a", "HEAD · main", ":2", "TODO", "inline_code", "Borderless UI"] {
        assert!(
            texts.iter().any(|t| t.contains(needle)),
            "expected rich widget text containing `{needle}` in {texts:?}"
        );
    }
    assert!(
        texts.iter().any(|t| t.contains("Borderless UI")),
        "expected rich markdown bullet"
    );
    out.textures_delta.clear();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn goal_overview_card_and_modal_render_cleanly() {
    let _g = TEST_SETTINGS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = std::env::temp_dir().join(format!("folk-goal-ui-test-{}", std::process::id()));
    let sd = dir.join("session");
    let wt = sd.join(folk::agent::GOAL_WORKTREE_NAME);
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&wt).unwrap();

    let mut goal = folk::agent::GoalState::new(
        "Implement zero-flicker autonomous goal mode".into(),
        "cargo test --offline".into(),
        true,
    );
    goal.status = folk::agent::GoalStatus::Achieved;
    goal.phase = "done".into();
    goal.iteration = 2;
    goal.isolated = true;
    goal.worktree_path = Some(wt.display().to_string());
    goal.criteria = vec![
        folk::agent::GoalCriterion {
            id: "C1".into(),
            text: "Isolated wt-goal worktree preserves main repo".into(),
            status: folk::agent::CriterionStatus::Pass,
            evidence: "worktree.rs:42 verified via git status".into(),
        },
        folk::agent::GoalCriterion {
            id: "C2".into(),
            text: "Implementation Analyst enforces file:line evidence".into(),
            status: folk::agent::CriterionStatus::Pass,
            evidence: "analyst.rs:451 tested".into(),
        },
    ];
    folk::agent::save_goal_state(&sd, &goal).unwrap();

    let mut cfg = Config::default();
    cfg.base_url = "http://127.0.0.1:1/v1".to_string();
    cfg.workdir = dir.clone();
    cfg.session_dir = Some(sd.clone());
    let mut app = FolkApp::new(cfg);
    app.rp.open = true;
    app.set_rp_tab(RpTab::Overview);

    let ctx = egui::Context::default();
    let screen = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1440.0, 900.0));
    let mut raw = egui::RawInput::default();
    raw.screen_rect = Some(screen);
    let mut out = ctx.run_ui(raw, |ui| {
        app.right_panel(ui, 320.0, 600.0, 384.0);
        egui::CentralPanel::default().show(ui, |_| {});
    });
    let texts: Vec<String> = out
        .shapes
        .iter()
        .filter_map(|s| match &s.shape {
            egui::Shape::Text(t) => Some(t.galley.text().to_string()),
            _ => None,
        })
        .collect();
    for needle in ["Goal", "Verified · 2/2", "View Diff", "Apply"] {
        assert!(
            texts.iter().any(|t| t.contains(needle)),
            "expected Overview Goal card text `{needle}` in {texts:?}"
        );
    }
    out.textures_delta.clear();

    // Bare `/goal` opens the Goal modal cleanly.
    assert!(app.run_slash_command("/goal"));
    assert!(app.dialogs.goal_modal.is_some());
    let mut raw2 = egui::RawInput::default();
    raw2.screen_rect = Some(screen);
    let mut out2 = ctx.run_ui(raw2, |ui| {
        app.goal_window(ui.ctx());
    });
    let mtexts: Vec<String> = out2
        .shapes
        .iter()
        .filter_map(|s| match &s.shape {
            egui::Shape::Text(t) => Some(t.galley.text().to_string()),
            _ => None,
        })
        .collect();
    for needle in ["Autonomous goal", "Goal objective", "Start goal"] {
        assert!(
            mtexts.iter().any(|t| t.contains(needle)),
            "expected Goal modal text `{needle}` in {mtexts:?}"
        );
    }
    out2.textures_delta.clear();
    let _ = fs::remove_dir_all(&dir);
}

// ---------------------------------------------------------------------------
// Headless software rasterizer for visual inspection of real rendered PNGs
// ---------------------------------------------------------------------------

struct SoftTex {
    w: usize,
    h: usize,
    /// Premultiplied RGBA bytes
    pixels: Vec<[u8; 4]>,
}

impl SoftTex {
    fn sample_bilinear(&self, u: f32, v: f32) -> [f32; 4] {
        if self.w == 0 || self.h == 0 {
            return [1.0, 1.0, 1.0, 1.0];
        }
        let fx = (u * self.w as f32 - 0.5).clamp(0.0, (self.w - 1) as f32);
        let fy = (v * self.h as f32 - 0.5).clamp(0.0, (self.h - 1) as f32);
        let x0 = fx.floor() as usize;
        let y0 = fy.floor() as usize;
        let x1 = (x0 + 1).min(self.w - 1);
        let y1 = (y0 + 1).min(self.h - 1);
        let tx = fx - x0 as f32;
        let ty = fy - y0 as f32;
        let p00 = self.pixels[y0 * self.w + x0];
        let p10 = self.pixels[y0 * self.w + x1];
        let p01 = self.pixels[y1 * self.w + x0];
        let p11 = self.pixels[y1 * self.w + x1];
        let mut out = [0.0f32; 4];
        for c in 0..4 {
            let a = p00[c] as f32 * (1.0 - tx) + p10[c] as f32 * tx;
            let b = p01[c] as f32 * (1.0 - tx) + p11[c] as f32 * tx;
            out[c] = (a * (1.0 - ty) + b * ty) / 255.0;
        }
        out
    }
}

struct SoftRenderer {
    textures: HashMap<egui::TextureId, SoftTex>,
}

impl SoftRenderer {
    fn new() -> Self {
        Self {
            textures: HashMap::new(),
        }
    }

    fn apply_delta(&mut self, delta: &egui::TexturesDelta) {
        for (id, deltas) in &delta.set {
            for img_delta in deltas {
                let egui::ImageData::Color(cimg) = &img_delta.image;
                let [dw, dh] = cimg.resolution();
                let new_px: Vec<[u8; 4]> = cimg.pixels().iter().map(|c| c.to_array()).collect();
                if let Some(pos) = img_delta.pos {
                    if let Some(tex) = self.textures.get_mut(id) {
                        for y in 0..dh {
                            let ty = pos[1] + y;
                            if ty >= tex.h {
                                continue;
                            }
                            for x in 0..dw {
                                let tx = pos[0] + x;
                                if tx < tex.w {
                                    tex.pixels[ty * tex.w + tx] = new_px[y * dw + x];
                                }
                            }
                        }
                    }
                } else {
                    self.textures.insert(
                        *id,
                        SoftTex {
                            w: dw,
                            h: dh,
                            pixels: new_px,
                        },
                    );
                }
            }
        }
        for id in &delta.free {
            self.textures.remove(id);
        }
    }

    fn rasterize(
        &self,
        width: u32,
        height: u32,
        clear: egui::Color32,
        primitives: &[egui::ClippedPrimitive],
    ) -> image::RgbaImage {
        let w = width as usize;
        let h = height as usize;
        let mut fb = vec![[clear.r() as f32 / 255.0, clear.g() as f32 / 255.0, clear.b() as f32 / 255.0]; w * h];

        for cp in primitives {
            let egui::epaint::Primitive::Mesh(mesh) = &cp.primitive else {
                continue;
            };
            let cx0 = (cp.clip_rect.min.x.floor() as i32).clamp(0, w as i32);
            let cy0 = (cp.clip_rect.min.y.floor() as i32).clamp(0, h as i32);
            let cx1 = (cp.clip_rect.max.x.ceil() as i32).clamp(0, w as i32);
            let cy1 = (cp.clip_rect.max.y.ceil() as i32).clamp(0, h as i32);
            if cx0 >= cx1 || cy0 >= cy1 {
                continue;
            }
            let tex = self.textures.get(&mesh.texture_id);
            for tri in mesh.indices.chunks_exact(3) {
                let v0 = mesh.vertices[tri[0] as usize];
                let v1 = mesh.vertices[tri[1] as usize];
                let v2 = mesh.vertices[tri[2] as usize];
                let min_x = (v0.pos.x.min(v1.pos.x).min(v2.pos.x).floor() as i32).max(cx0);
                let max_x = (v0.pos.x.max(v1.pos.x).max(v2.pos.x).ceil() as i32).min(cx1);
                let min_y = (v0.pos.y.min(v1.pos.y).min(v2.pos.y).floor() as i32).max(cy0);
                let max_y = (v0.pos.y.max(v1.pos.y).max(v2.pos.y).ceil() as i32).min(cy1);
                if min_x >= max_x || min_y >= max_y {
                    continue;
                }
                let area = (v1.pos.x - v0.pos.x) * (v2.pos.y - v0.pos.y)
                    - (v2.pos.x - v0.pos.x) * (v1.pos.y - v0.pos.y);
                if area.abs() < 1e-6 {
                    continue;
                }
                // Normalize winding to CCW in screen space so top-left fill rule works cleanly
                // and shared edges between adjacent triangles are never double-blended.
                let (v0, v1, v2, area) = if area < 0.0 {
                    (v0, v2, v1, -area)
                } else {
                    (v0, v1, v2, area)
                };
                let is_top_left = |a: egui::Pos2, b: egui::Pos2| -> bool {
                    (b.y < a.y) || ((b.y - a.y).abs() < 1e-6 && b.x > a.x)
                };
                let bias0 = if is_top_left(v1.pos, v2.pos) { 0.0 } else { -1e-6 };
                let bias1 = if is_top_left(v2.pos, v0.pos) { 0.0 } else { -1e-6 };
                let bias2 = if is_top_left(v0.pos, v1.pos) { 0.0 } else { -1e-6 };
                let inv_area = 1.0 / area;
                let c0 = v0.color.to_array().map(|b| b as f32 / 255.0);
                let c1 = v1.color.to_array().map(|b| b as f32 / 255.0);
                let c2 = v2.color.to_array().map(|b| b as f32 / 255.0);
                let untextured = v0.uv.x == 0.0
                    && v0.uv.y == 0.0
                    && v1.uv.x == 0.0
                    && v1.uv.y == 0.0
                    && v2.uv.x == 0.0
                    && v2.uv.y == 0.0;

                for py in min_y..max_y {
                    let y = py as f32 + 0.5;
                    for px in min_x..max_x {
                        let x = px as f32 + 0.5;
                        let e0 = (v1.pos.x - x) * (v2.pos.y - y)
                            - (v2.pos.x - x) * (v1.pos.y - y);
                        if e0 + bias0 < 0.0 {
                            continue;
                        }
                        let e1 = (v2.pos.x - x) * (v0.pos.y - y)
                            - (v0.pos.x - x) * (v2.pos.y - y);
                        if e1 + bias1 < 0.0 {
                            continue;
                        }
                        let e2 = area - e0 - e1;
                        if e2 + bias2 < 0.0 {
                            continue;
                        }
                        let w0 = e0 * inv_area;
                        let w1 = e1 * inv_area;
                        let w2 = e2 * inv_area;
                        let vr = c0[0] * w0 + c1[0] * w1 + c2[0] * w2;
                        let vg = c0[1] * w0 + c1[1] * w1 + c2[1] * w2;
                        let vb = c0[2] * w0 + c1[2] * w1 + c2[2] * w2;
                        let va = c0[3] * w0 + c1[3] * w1 + c2[3] * w2;
                        let (sr, sg, sb, sa) = if untextured {
                            (vr, vg, vb, va)
                        } else if let Some(tx) = tex {
                            let u = v0.uv.x * w0 + v1.uv.x * w1 + v2.uv.x * w2;
                            let v = v0.uv.y * w0 + v1.uv.y * w1 + v2.uv.y * w2;
                            let ts = tx.sample_bilinear(u, v);
                            (vr * ts[0], vg * ts[1], vb * ts[2], va * ts[3])
                        } else {
                            (vr, vg, vb, va)
                        };
                        let idx = py as usize * w + px as usize;
                        let dst = &mut fb[idx];
                        let inv_a = (1.0 - sa).clamp(0.0, 1.0);
                        dst[0] = (sr + dst[0] * inv_a).clamp(0.0, 1.0);
                        dst[1] = (sg + dst[1] * inv_a).clamp(0.0, 1.0);
                        dst[2] = (sb + dst[2] * inv_a).clamp(0.0, 1.0);
                    }
                }
            }
        }

        let mut img = image::RgbaImage::new(width, height);
        for y in 0..h {
            for x in 0..w {
                let p = fb[y * w + x];
                img.put_pixel(
                    x as u32,
                    y as u32,
                    image::Rgba([
                        (p[0] * 255.0).round() as u8,
                        (p[1] * 255.0).round() as u8,
                        (p[2] * 255.0).round() as u8,
                        255,
                    ]),
                );
            }
        }
        img
    }
}

fn capture_app_png(
    app: &mut FolkApp,
    width: u32,
    height: u32,
    hover_pos: Option<egui::Pos2>,
    out_path: &Path,
) -> image::RgbaImage {
    capture_app_png_with_menu(app, width, height, hover_pos, None, out_path)
}

fn capture_app_png_with_menu(
    app: &mut FolkApp,
    width: u32,
    height: u32,
    hover_pos: Option<egui::Pos2>,
    menu_trigger: Option<(&str, &str)>,
    out_path: &Path,
) -> image::RgbaImage {
    let ctx = egui::Context::default();
    ensure_fonts(&ctx);
    app.style(&ctx);
    let mut renderer = SoftRenderer::new();
    let screen = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(width as f32, height as f32));
    let mut last_shapes: Vec<egui::epaint::ClippedShape> = Vec::new();
    let text_rect = |shapes: &[egui::epaint::ClippedShape], label: &str| {
        shapes.iter().find_map(|shape| {
            let egui::Shape::Text(text) = &shape.shape else { return None };
            (text.galley.text() == label).then(|| egui::Rect::from_min_size(text.pos, text.galley.size()))
        })
    };
    let mut trigger_rect = None;
    for frame_idx in 0..if menu_trigger.is_some() { 7 } else { 4 } {
        let mut raw = egui::RawInput::default();
        raw.screen_rect = Some(screen);
        raw.time = Some(frame_idx as f64 * 0.1);
        if let Some(pos) = hover_pos {
            if frame_idx >= 1 {
                raw.events.push(egui::Event::PointerMoved(pos));
            }
        }
        if let Some((trigger, _)) = menu_trigger {
            if frame_idx == 3 {
                let rect = text_rect(&last_shapes, trigger).expect("find menu trigger");
                trigger_rect = Some(rect);
                raw.events.push(egui::Event::PointerMoved(rect.center()));
            }
            if let Some(rect) = trigger_rect.filter(|_| frame_idx == 3 || frame_idx == 4) {
                raw.events.push(egui::Event::PointerButton {
                    pos: rect.center(),
                    button: egui::PointerButton::Primary,
                    pressed: frame_idx == 3,
                    modifiers: egui::Modifiers::NONE,
                });
            }
        }
        let out = ctx.run_ui(raw, |ui| {
            app.update_ui(ui);
        });
        renderer.apply_delta(&out.textures_delta);
        last_shapes = out.shapes;
    }
    if let Some((_, menu_item)) = menu_trigger {
        let item_rect = text_rect(&last_shapes, menu_item).expect("find open menu item");
        let trigger_left = trigger_rect.unwrap().left();
        assert!((item_rect.left() - trigger_left).abs() <= 1.0,
            "menu label at {} did not align with trigger label at {trigger_left}", item_rect.left());
    }
    let primitives = ctx.tessellate(last_shapes, 1.0);
    let img = renderer.rasterize(width, height, app.theme_ui.active_theme.bg, &primitives);
    if let Some(p) = out_path.parent() {
        let _ = fs::create_dir_all(p);
    }
    img.save(out_path).expect("save screenshot png");
    img
}

fn build_demo_app(root: &Path) -> FolkApp {
    let _ = fs::create_dir_all(root.join("src/gui/ui_kit"));
    let _ = fs::create_dir_all(root.join("sessions/s1"));
    let _ = fs::write(
        root.join("README.md"),
        "# Folk\n\nFast native **coding-agent** desktop app.\n\n| Layer | Role |\n| --- | --- |\n| `ui_kit` | Borderless surface controls |\n| `widgets` | Live Markdown, commits & metrics |\n\n- [x] Eliminate UI flicker on `Shift+Enter`\n- [x] Restore pure surface fills\n- [ ] Package release `0.2.0-14`\n\n```rust\nfn main() {\n    println!(\"hello folk\");\n}\n```\n",
    );
    let _ = fs::write(
        root.join("src/lib.rs"),
        "// Core agent entrypoints\npub fn run_session(model: &str, max_steps: usize) -> Result<(), String> {\n    if model.is_empty() {\n        return Err(\"missing model\".into());\n    }\n    let _ = max_steps;\n    Ok(())\n}\n",
    );
    let _ = fs::write(
        root.join("src/gui/ui_kit/inputs.rs"),
        "// Borderless inputs\npub fn search_bar() {}\n",
    );
    let _ = fs::write(
        root.join("sessions/s1/plan.json"),
        r#"[{"goal":"Reproduce the missing selection","status":"completed"},{"goal":"Preserve the active file path","status":"in_progress"},{"goal":"Check search and tree views","status":"pending"}]"#,
    );

    let mut cfg = Config::default();
    cfg.base_url = "http://127.0.0.1:8080/v1".to_string();
    cfg.model = "qwen3-coder-30b".to_string();
    cfg.workdir = root.to_path_buf();
    cfg.session_dir = Some(root.join("sessions/s1"));
    let mut app = FolkApp::new(cfg);
    app.side.open = true;
    app.side.width = 290.0;
    app.rp.open = true;
    app.rp.width = Some(396.0);
    app.projects = vec![root.display().to_string()];
    app.server.ctx_window = 200_000;
    app.rp.ctx_tokens = 64_200;
    app.rp.ctx_measured = true;
    app.rp.ctx_breakdown.system_tokens = 8_400;
    app.rp.ctx_breakdown.chat_tokens = 36_200;
    app.rp.ctx_breakdown.tool_tokens = 19_600;
    app.rp.ctx_breakdown.prunable_count = 3;
    app.rp.ctx_breakdown.prunable_tokens = 9_200;
    app.git.status = Some(GitStatusSnapshot {
        workdir: root.to_path_buf(),
        branch: "main".to_string(),
        changed: vec![
            ChangedFile {
                rel: "src/gui/ui_kit/inputs.rs".into(),
                status: "M".into(),
                added: 42,
                removed: 68,
            },
            ChangedFile {
                rel: "src/gui/right_panel/widget_render.rs".into(),
                status: "A".into(),
                added: 540,
                removed: 0,
            },
            ChangedFile {
                rel: "src/gui/right_panel/widget_md.rs".into(),
                status: "D".into(),
                added: 0,
                removed: 208,
            },
        ],
    });
    app.git.session_artifacts_cache = Some((
        root.join("sessions/s1"),
        Instant::now(),
        vec![WorktreeItem {
            name: "wt-refactor".into(),
            path: root.join("wt-refactor"),
            changed_files: 4,
        }],
        vec![
            RaceCandidateItem {
                idx: 1,
                winner: true,
                check_code: Some(0),
                summary: "Preserve the selected path when clearing search".into(),
                patch_path: None,
            },
            RaceCandidateItem {
                idx: 2,
                winner: false,
                check_code: Some(0),
                summary: "Restore the last open file after filtering".into(),
                patch_path: Some(root.join("cand2.patch")),
            },
        ],
    ));
    app.lines = vec![
        "You: Check why the selected file disappears after I clear the search.".to_string(),
        "• read src/gui/right_panel/files.rs".to_string(),
        "• read src/gui/app/sessions.rs".to_string(),
        "• cargo test --bin folk-gui".to_string(),
        "--- final ---\nThe search filtered the selected row out of the tree. Clearing it rebuilt the visible rows but lost the selection. The file path now stays selected across both views.\n\n```rust\nlet is_selected = open_file.as_ref() == Some(&path);\n```\n\nThe GUI tests passed.".to_string(),
    ];
    app.git.pending = true;
    let canon = FolkApp::canonical_project_key(root);
    app.rp.custom = vec![
        Value::obj(vec![
            ("id".into(), Value::str("pulse")),
            ("name".into(), Value::str("Repo pulse")),
            ("kind".into(), Value::str("list")),
            ("cmd".into(), Value::str("echo pulse")),
            ("project".into(), Value::str(canon.clone())),
        ]),
        Value::obj(vec![
            ("id".into(), Value::str("commits")),
            ("name".into(), Value::str("Recent commits")),
            ("kind".into(), Value::str("list")),
            ("cmd".into(), Value::str("git log --oneline --decorate -4")),
            ("project".into(), Value::str(canon.clone())),
        ]),
        Value::obj(vec![
            ("id".into(), Value::str("todos")),
            ("name".into(), Value::str("Project TODOs")),
            ("kind".into(), Value::str("list")),
            ("cmd".into(), Value::str("grep -rn TODO .")),
            ("project".into(), Value::str(canon.clone())),
        ]),
        Value::obj(vec![
            ("id".into(), Value::str("readme")),
            ("name".into(), Value::str("README")),
            ("kind".into(), Value::str("text")),
            ("file".into(), Value::str("README.md")),
            ("project".into(), Value::str(canon.clone())),
        ]),
        Value::obj(vec![
            ("id".into(), Value::str("lib-rs")),
            ("name".into(), Value::str("src/lib.rs")),
            ("kind".into(), Value::str("text")),
            ("file".into(), Value::str("src/lib.rs")),
            ("project".into(), Value::str(canon)),
        ]),
    ];
    let now = Instant::now();
    app.rp.list_cache.insert(
        "pulse".to_string(),
        (
            now,
            true,
            r#"{"metrics":[{"label":"Branch","value":"main","tone":"accent"},{"label":"Changed","value":"3 files","tone":"warn"},{"label":"Tests","value":"202 pass","tone":"ok"},{"label":"Warnings","value":"0","tone":"ok"}],"progress":{"label":"Polish checklist","done":4,"total":5,"tone":"accent"}}"#.to_string(),
        ),
    );
    app.rp.list_cache.insert(
        "commits".to_string(),
        (
            now,
            true,
            "08afc8a (HEAD -> main, tag: v0.2) Migrate UI highlights, buttons, inputs to surface fills\n9f4e21b Fix Shift+Enter composer flicker and zero-jump modals\n4c8a10d Modularize GUI panels, renderers, and agent loops\n".to_string(),
        ),
    );
    app.rp.list_cache.insert(
        "todos".to_string(),
        (
            now,
            true,
            "src/gui/ui_kit/inputs.rs:152: // FIXME: prevent scope_builder cursor shift\nsrc/lib.rs:3: // TODO: add streaming retry jitter\n".to_string(),
        ),
    );
    app
}

#[test]
#[ignore]
fn render_visual_audit_screenshots() {
    let _g = TEST_SETTINGS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let out_dir = match std::env::var("FOLK_VISUAL_OUT") {
        Ok(s) => PathBuf::from(s),
        Err(_) => std::env::temp_dir().join(format!("folk-visual-audit-out-{}", std::process::id())),
    };
    let demo_dir = std::env::temp_dir().join(format!("folk-visual-audit-{}", std::process::id()));
    let _ = fs::remove_dir_all(&demo_dir);

    // 1. Main view (Storm Slate Dark) + 2x cropped zoom of sidebar search + New Thread button (hovered!)
    let mut app = build_demo_app(&demo_dir);
    app.theme_ui.active_theme = theme_storm_slate_dark();
    app.set_rp_tab(RpTab::Files);
    let main_img = capture_app_png(
        &mut app,
        1440,
        900,
        Some(egui::pos2(260.0, 77.0)), // hover right over New Thread icon button!
        &out_dir.join("01_main_dark.png"),
    );
    // Save 2x zoomed crop of top-left sidebar (0..310, 0..170) -> (620x340)
    let crop = image::imageops::crop_imm(&main_img, 0, 0, 310, 170).to_image();
    let zoomed = image::imageops::resize(&crop, 620, 340, image::imageops::FilterType::Nearest);
    zoomed
        .save(out_dir.join("02_sidebar_zoom.png"))
        .expect("save zoomed sidebar");

    app.set_rp_tab(RpTab::Overview);
    capture_app_png(&mut app, 1440, 900, None, &out_dir.join("03_overview_dark.png"));

    // 2b. Right panel: README Markdown + syntax-highlighted code file widget
    app.rp.widgets_collapsed.insert("pulse".to_string());
    app.rp.widgets_collapsed.insert("commits".to_string());
    app.rp.widgets_collapsed.insert("todos".to_string());
    capture_app_png(&mut app, 1440, 900, None, &out_dir.join("07_widgets_readme_code.png"));
    app.rp.widgets_collapsed.clear();

    app.set_rp_tab(RpTab::Changes);
    capture_app_png(&mut app, 1440, 900, None, &out_dir.join("04_changes_dark.png"));
    app.set_rp_tab(RpTab::Overview);
    app.rp.ctx_expanded = true;
    capture_app_png(&mut app, 1440, 900, None, &out_dir.join("12_overview_expanded.png"));
    app.rp.ctx_expanded = false;

    // 4. Settings modal (Obsidian Dark) on Appearance page
    app.theme_ui.active_theme = theme_obsidian_dark();
    app.settings.open = true;
    app.settings.tab = 2; // Appearance
    capture_app_png(&mut app, 1440, 900, None, &out_dir.join("05_settings_dark.png"));
    app.settings.open = false;

    // 5. Light mode with the overview visible
    app.theme_ui.active_theme = theme_storm_slate_light();
    app.set_rp_tab(RpTab::Overview);
    capture_app_png(&mut app, 1440, 900, None, &out_dir.join("06_main_light.png"));

    let forecast = folk::json::parse(r#"{
        "kind":"ui","id":"weather","name":"Weather",
        "view":{
            "version":1,"type":"column","gap":9,"children":[
                {"type":"row","children":[
                    {"type":"column","gap":1,"children":[
                        {"type":"text","text":"Lisbon","size":"caption","tone":"muted"},
                        {"type":"text","text":"19°C","size":"display"}
                    ]},
                    {"type":"column","gap":2,"children":[
                        {"type":"text","text":"Partly cloudy","size":"body"},
                        {"type":"text","text":"H 21°  ·  L 14°","size":"caption","tone":"muted"}
                    ]}
                ]},
                {"type":"chart","values":[14,15,17,19,21,20,18,17],"height":40},
                {"type":"button","label":"Open forecast","action":{"type":"open_url","url":"https://www.ipma.pt/en/"}}
            ]
        }
    }"#).unwrap();
    app.rp.custom.insert(0, forecast);
    app.theme_ui.active_theme = theme_storm_slate_dark();
    capture_app_png(&mut app, 1440, 900, None, &out_dir.join("08_widgets_native_dark.png"));
    app.theme_ui.active_theme = theme_storm_slate_light();
    capture_app_png(&mut app, 930, 740, None, &out_dir.join("09_widgets_native_narrow_light.png"));

    app.open_new_widget_modal();
    app.widget_editor.name = "System monitor".to_string();
    app.widget_editor.spec = crate::gui::modals::new_widget::SYSTEM_LAYOUT.to_string();
    app.widget_editor.command = crate::gui::modals::new_widget::SYSTEM_COMMAND.to_string();
    app.widget_editor.refresh_secs = 5;
    app.widget_editor.show_source = false;
    app.widget_editor.test_output = Some((true, r#"{"memory":32,"load":1.25}"#.to_string()));
    capture_app_png(&mut app, 1440, 900, None, &out_dir.join("10_widget_editor.png"));
    app.theme_ui.active_theme = theme_storm_slate_dark();
    capture_app_png_with_menu(
        &mut app, 1440, 900, None, Some(("This project", "All projects")),
        &out_dir.join("13_widget_scope_menu.png"),
    );
    app.widget_editor.show_source = true;
    capture_app_png(&mut app, 1440, 900, None, &out_dir.join("11_widget_source.png"));
    app.close_widget_modal();
    app.open_widget_agent_request(Some("pulse".to_string()));
    capture_app_png(&mut app, 1440, 900, None, &out_dir.join("14_edit_widget_with_agent.png"));
    app.close_widget_agent_request();

    // 15. Live streaming & working indicator showcase (no vertical cyan cursor bar!)
    let mut live_app = build_demo_app(&demo_dir);
    live_app.theme_ui.active_theme = theme_storm_slate_dark();
    live_app.set_rp_tab(RpTab::Overview);
    let sd = demo_dir.join("sessions/s1");
    let (_tx, rx) = std::sync::mpsc::channel();
    let (steer_tx, _steer_rx) = std::sync::mpsc::channel();
    live_app.runs.insert(
        sd.clone(),
        crate::gui::ActiveRun {
            rx,
            steer_tx,
            cancel: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            started: Instant::now() - std::time::Duration::from_secs(11),
            partial: "I updated the native widget renderer with a 240° arc VRAM gauge, smooth area chart gradients, and a pure-Rust theme-aware SVG canvas.\n\nNext I'll verify the light and dark offscreen captures.".to_string(),
            reasoning: "Checking arc gauge end-cap rounding and verifying var(--accent) contrast in both Storm Slate Dark and Light.".to_string(),
            live_tool_cmd: None,
            live_tool_out: String::new(),
            live_status: None,
            live_subagents: Vec::new(),
            active_delegate_header: None,
            turn_count: 2,
            tok_chars: 420,
            first_tok_at: Some(Instant::now() - std::time::Duration::from_secs(2)),
            last_tok_s: Some(54.2),
            ctx_tokens: 64_200,
            ctx_measured: true,
            ctx_breakdown: live_app.rp.ctx_breakdown,
            last_timings: live_app.last_timings.clone(),
            lines_cache: live_app.lines.clone(),
            queued: Vec::new(),
            last_prompt: String::new(),
            pending_question: None,
            pending_oracle: None,
            pending_bash: None,
        },
    );
    capture_app_png(&mut live_app, 1440, 900, None, &out_dir.join("15_live_working_streaming_dark.png"));

    // 16–18. Rich native widgets: GPU VRAM arc gauge + multi-segment bar + SVG weather + area chart
    let mut rich_app = build_demo_app(&demo_dir);
    rich_app.rp.ctx_expanded = false;
    rich_app.set_rp_tab(RpTab::Overview);
    let gpu_widget = folk::json::parse(r#"{
        "kind":"ui","id":"gpu-vram","name":"GPU & VRAM",
        "view":{
            "version":1,"type":"column","gap":9,"children":[
                {"type":"row","gap":12,"align":"center","weights":[1.0,1.35],"children":[
                    {"type":"gauge","value":18.4,"max":24.0,"style":"arc","size":114,"thickness":8.5,"label":"VRAM","value_text":"18.4 GB","sublabel":"77% of 24","warn_at":75,"danger_at":90,"ticks":true},
                    {"type":"column","gap":5,"children":[
                        {"type":"badge","text":"RTX 4090","tone":"neutral"},
                        {"type":"kv","label":"GPU load","value":"84%"},
                        {"type":"kv","label":"Temp","value":"67°C","dot":"ok"},
                        {"type":"kv","label":"Power","value":"312 W"}
                    ]}
                ]},
                {"type":"progress","label":"Allocation","value_text":"18.4 / 24 GB","max":24,"segments":[
                    {"value":14.2,"tone":"accent","label":"Model"},
                    {"value":3.1,"tone":"ok","label":"KV"},
                    {"value":1.1,"tone":"warn","label":"Other"}
                ]},
                {"type":"chart","values":[48,52,61,68,74,77,76,77],"style":"area","min":0,"max":100,"unit":"%","height":42,"label":"VRAM history","value_text":"77%"}
            ]
        }
    }"#).unwrap();
    let svg_weather = folk::json::parse(r#"{
        "kind":"ui","id":"weather-svg","name":"Weather",
        "view":{
            "version":1,"type":"column","gap":8,"children":[
                {"type":"row","gap":10,"align":"center","weights":[0.65,1.35],"children":[
                    {"type":"svg","height":54,"markup":"<svg viewBox='0 0 64 52'><circle cx='24' cy='20' r='9' fill='var(--warn)' fill-opacity='0.25' stroke='var(--warn)' stroke-width='2'/><path d='M 24 6 V 9 M 24 31 V 34 M 10 20 H 13 M 35 20 H 38 M 14 10 L 16.5 12.5 M 31.5 27.5 L 34 30 M 34 10 L 31.5 12.5' stroke='var(--warn)' stroke-width='1.8' stroke-linecap='round'/><path d='M 20 40 H 48 A 8 8 0 0 0 49 24.5 A 11 11 0 0 0 28 22 A 9 9 0 0 0 20 40 Z' fill='var(--surface)' stroke='var(--soft)' stroke-width='2'/></svg>"},
                    {"type":"metric","label":"Lisbon","value":"19","unit":"°C","sublabel":"Partly cloudy · 62% humidity","size":"large"}
                ]},
                {"type":"chart","values":[14,15,17,19,21,20,18,17],"style":"area","height":38,"unit":"°","label":"Today","value_text":"H 21° · L 14°"}
            ]
        }
    }"#).unwrap();
    rich_app.rp.custom = vec![gpu_widget, svg_weather];
    rich_app.theme_ui.active_theme = theme_storm_slate_dark();
    capture_app_png(&mut rich_app, 1440, 900, None, &out_dir.join("16_widgets_vram_svg_dark.png"));
    rich_app.theme_ui.active_theme = theme_storm_slate_light();
    capture_app_png(&mut rich_app, 1440, 900, None, &out_dir.join("17_widgets_vram_svg_light.png"));
    rich_app.theme_ui.active_theme = theme_storm_slate_dark();
    capture_app_png(&mut rich_app, 930, 740, None, &out_dir.join("18_widgets_vram_narrow_dark.png"));

    // 19. Model menu popup (Basalt loading + 1 preset) — verify ZERO phantom scrollbar & clean alignment
    let mut mm_app = build_demo_app(&demo_dir);
    let (ptx, prx) = std::sync::mpsc::channel();
    mm_app.server.probe_tx = ptx;
    mm_app.server.probe_rx = prx;
    mm_app.server.probe_pending = false;
    mm_app.theme_ui.active_theme = theme_storm_slate_dark();
    mm_app.server.model = "Qwen4-35B".to_string();
    mm_app.cfg.model = "Qwen4-35B".to_string();
    mm_app.cfg.base_url = "http://127.0.0.1:8082/v1".to_string();
    mm_app.presets = vec![crate::gui::persistence::PresetEntry {
        label: "Qwen4-35B · 8082".to_string(),
        base_url: "http://127.0.0.1:8082/v1".to_string(),
        model: "Qwen4-35B".to_string(),
    }];
    mm_app.server.health = Some(folk::agent::ServerHealth {
        is_basalt: true,
        loaded: false,
        loading: true,
        starting: false,
        asleep: false,
        percent: Some(2),
        model: Some("Qwen4-35B".to_string()),
        max_context: 32768,
    });
    mm_app.composer.model_menu_open = true;
    capture_app_png(&mut mm_app, 1440, 900, None, &out_dir.join("19_model_menu_dark.png"));
    mm_app.composer.model_menu_open = false;

    // 20. Stacked toasts (short info + wrapped error) in dark & light modes
    mm_app.toast("Saved", false);
    mm_app.toast("Basalt: failed to connect to http://127.0.0.1:8082/v1 — check server status", true);
    capture_app_png(&mut mm_app, 1440, 900, None, &out_dir.join("20_toasts_dark.png"));
    mm_app.theme_ui.active_theme = theme_storm_slate_light();
    capture_app_png(&mut mm_app, 1440, 900, None, &out_dir.join("21_toasts_light.png"));

    // 22. Narrow compact responsive window (680x540) with Settings modal open
    let mut narrow_app = build_demo_app(&demo_dir);
    narrow_app.theme_ui.active_theme = theme_storm_slate_dark();
    narrow_app.settings.open = true;
    narrow_app.settings.tab = 0;
    capture_app_png(&mut narrow_app, 680, 540, None, &out_dir.join("22_narrow_settings_dark.png"));

    // 23. Ultra-narrow window (520x640) verifying responsive sidebar cap, chat margins, header & toast
    narrow_app.settings.open = false;
    narrow_app.toast("Copied snippet", false);
    capture_app_png(&mut narrow_app, 520, 640, None, &out_dir.join("23_narrow_chat_520_dark.png"));

    // 24. Pasted screenshot thumbnail chip in composer + confirmation toast
    let mut paste_app = build_demo_app(&demo_dir);
    paste_app.theme_ui.active_theme = theme_storm_slate_dark();
    let (sw, sh) = (320u32, 180u32);
    let mut sample_png = Vec::new();
    let sample_rgba = image::RgbaImage::from_fn(sw, sh, |x, y| {
        let r = ((x as f32 / sw as f32) * 90.0 + 24.0) as u8;
        let g = ((y as f32 / sh as f32) * 140.0 + 48.0) as u8;
        let b = 165u8;
        image::Rgba([r, g, b, 255])
    });
    let _ = sample_rgba.write_to(
        &mut std::io::Cursor::new(&mut sample_png),
        image::ImageFormat::Png,
    );
    if let Ok(att) = folk::agent::save_image_bytes(&demo_dir, "clipboard-1.png", &sample_png) {
        let msg = format!("Pasted {} ({})", att.name, att.meta_label());
        paste_app.composer.pending_attachments.push(att);
        paste_app.toast(&msg, false);
    }
    capture_app_png(&mut paste_app, 1440, 900, None, &out_dir.join("24_composer_pasted_image_dark.png"));

    // 25–26. Overview sidebar with Context + Slots + Tasks + live/queued/completed Subagents (dark & light)
    let mut sub_app = build_demo_app(&demo_dir);
    sub_app.theme_ui.active_theme = theme_storm_slate_dark();
    sub_app.server.slots = 4;
    sub_app.server.ctx_window = 262_144;
    sub_app.rp.ctx_expanded = true;
    sub_app.lines.push(
        "@subagent parallel (1): worker\n=== [1] worker ===\nRefactored slot pool scheduler and verified 4-slot KV affinity.\n\n[worktree kept: /tmp/wt-1]\nstatus:\n M src/agent/subagent.rs"
            .to_string(),
    );
    let sd_sub = sub_app.cfg.session_dir.clone().unwrap();
    let (_tx_s, rx_s) = std::sync::mpsc::channel();
    let (stx_s, _srx_s) = std::sync::mpsc::channel();
    sub_app.runs.insert(
        sd_sub,
        crate::gui::ActiveRun {
            rx: rx_s,
            steer_tx: stx_s,
            cancel: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            started: Instant::now() - std::time::Duration::from_secs(9),
            partial: String::new(),
            reasoning: String::new(),
            live_tool_cmd: None,
            live_tool_out: String::new(),
            live_status: None,
            live_subagents: vec![
                crate::gui::LiveSubagent {
                    role: "scout #1".to_string(),
                    task: "Trace Basalt /props and /v1/models slot schema".to_string(),
                    worktree: false,
                    slot_id: Some(1),
                    status: crate::gui::SubagentState::Running,
                    detail: "bash: rg -n \"total_slots\" src/agent/".to_string(),
                    steps: 3,
                    started: Instant::now() - std::time::Duration::from_secs(6),
                    finished_secs: None,
                },
                crate::gui::LiveSubagent {
                    role: "scout #2".to_string(),
                    task: "Audit Overview right panel spacing".to_string(),
                    worktree: false,
                    slot_id: Some(2),
                    status: crate::gui::SubagentState::Running,
                    detail: "repo_map: src/gui/right_panel".to_string(),
                    steps: 2,
                    started: Instant::now() - std::time::Duration::from_secs(4),
                    finished_secs: None,
                },
                crate::gui::LiveSubagent {
                    role: "reviewer".to_string(),
                    task: "Verify thread switch edge cases".to_string(),
                    worktree: false,
                    slot_id: None,
                    status: crate::gui::SubagentState::Queued,
                    detail: "Verify thread switch edge cases".to_string(),
                    steps: 0,
                    started: Instant::now(),
                    finished_secs: None,
                },
            ],
            active_delegate_header: Some("parallel (3): scout #1, scout #2, reviewer".to_string()),
            turn_count: 1,
            tok_chars: 0,
            first_tok_at: None,
            last_tok_s: None,
            ctx_tokens: 64_200,
            ctx_measured: true,
            ctx_breakdown: sub_app.rp.ctx_breakdown,
            last_timings: sub_app.last_timings.clone(),
            lines_cache: sub_app.lines.clone(),
            queued: Vec::new(),
            last_prompt: String::new(),
            pending_question: None,
            pending_oracle: None,
            pending_bash: None,
        },
    );
    // Expand the completed historical `worker` row so we visually verify the inline drawer too!
    let hist_idx = sub_app.lines.len() - 1;
    sub_app
        .rp.expanded_subagent_rows
        .insert(format!("hist:{hist_idx}:0:worker"));
    capture_app_png(
        &mut sub_app,
        1440,
        900,
        None,
        &out_dir.join("25_overview_subagents_dark.png"),
    );
    sub_app.theme_ui.active_theme = theme_storm_slate_light();
    capture_app_png(
        &mut sub_app,
        1440,
        900,
        None,
        &out_dir.join("26_overview_subagents_light.png"),
    );

    // 27–29. Overview with live Goal card (verified + failing criteria + inline Diff/Apply/Resume)
    // and the `/goal` launcher modal (dark & light).
    let mut goal_app = build_demo_app(&demo_dir);
    goal_app.theme_ui.active_theme = theme_storm_slate_dark();
    goal_app.server.slots = 4;
    goal_app.server.ctx_window = 262_144;
    goal_app.rp.ctx_expanded = false;
    goal_app.cfg.oracle.mode = "auto".to_string();
    goal_app.cfg.oracle.model = "opencode/claude-sonnet-4".to_string();
    let g_sd = goal_app.cfg.session_dir.clone().unwrap();
    let g_wt = g_sd.join(folk::agent::GOAL_WORKTREE_NAME);
    let _ = fs::create_dir_all(&g_wt);
    let mut sample_goal = folk::agent::GoalState::new(
        "Refactor session persistence to atomic writes and verify crash recovery".into(),
        "cargo test --offline".into(),
        true,
    );
    sample_goal.status = folk::agent::GoalStatus::Paused;
    sample_goal.phase = "paused".into();
    sample_goal.iteration = 2;
    sample_goal.isolated = true;
    sample_goal.worktree_path = Some(g_wt.display().to_string());
    sample_goal.criteria = vec![
        folk::agent::GoalCriterion {
            id: "C1".into(),
            text: "All settings and session writes use temp-file + atomic rename".into(),
            status: folk::agent::CriterionStatus::Pass,
            evidence: "persistence/sessions.rs:118 verified atomic write".into(),
        },
        folk::agent::GoalCriterion {
            id: "C2".into(),
            text: "Corrupt temp files are ignored safely on startup".into(),
            status: folk::agent::CriterionStatus::Pass,
            evidence: "persistence/tests.rs:64 passing".into(),
        },
        folk::agent::GoalCriterion {
            id: "C3".into(),
            text: "Surface write errors via AgentEvent::Warning instead of swallowing".into(),
            status: folk::agent::CriterionStatus::Fail,
            evidence: "runner.rs:204 still drops error on flush".into(),
        },
    ];
    let _ = folk::agent::save_goal_state(&g_sd, &sample_goal);
    goal_app.rp.goal_cache = None;
    capture_app_png(
        &mut goal_app,
        1440,
        900,
        None,
        &out_dir.join("27_overview_goal_dark.png"),
    );
    goal_app.theme_ui.active_theme = theme_storm_slate_light();
    capture_app_png(
        &mut goal_app,
        1440,
        900,
        None,
        &out_dir.join("28_overview_goal_light.png"),
    );
    goal_app.theme_ui.active_theme = theme_storm_slate_dark();
    goal_app.open_goal_modal(Some(
        "Migrate token estimation to exact BPE counts and verify zero UI drift".into(),
    ));
    capture_app_png(
        &mut goal_app,
        1440,
        900,
        None,
        &out_dir.join("29_goal_modal_dark.png"),
    );

    let _ = fs::remove_dir_all(&demo_dir);
}
