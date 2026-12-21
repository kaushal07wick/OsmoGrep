use super::*;
use serde::Deserialize;
use sha2::{Digest, Sha256};

#[derive(Deserialize)]
struct Case {
    name: String,
    view: Value,
    frame: Frame,
    pictures: Vec<Value>,
    plain_sha256: String,
}

#[test]
fn native_startup_matches_approved_frames_and_texture_pixels() {
    let cases: Vec<Case> = serde_json::from_str(include_str!(
        "../../../terminal-ui/fixtures/native-bootstrap.json"
    ))
    .unwrap();
    assert_eq!(cases.len(), 76);
    let mut renderer = Bootstrap::default();
    let mut plain = Bootstrap::new(false);
    for case in cases {
        let text = plain.render(&case.view).unwrap().unwrap();
        assert!(text.images.is_empty() && text.native_art.is_empty() && text.paper_light.is_none());
        assert_eq!(
            hex::encode(Sha256::digest(text.rows.join("\n"))),
            case.plain_sha256,
            "{} text rows",
            case.name
        );
        assert_eq!(text.cursor.x, case.frame.cursor.x);
        assert_eq!(text.cursor.y, case.frame.cursor.y);
        let mut frame = renderer.render(&case.view).unwrap().unwrap();
        let pictures: Vec<_> = std::mem::take(&mut frame.images)
            .into_iter()
            .map(|image| {
                let encoded = image
                    .sequence
                    .split("\x1b_G")
                    .skip(1)
                    .map(|chunk| chunk.split_once(';').unwrap().1.trim_end_matches("\x1b\\"))
                    .collect::<String>();
                let png = STANDARD.decode(encoded).unwrap();
                let pixels = image::load_from_memory(&png).unwrap();
                let id = image.id % 128;
                let placement = image
                    .placement
                    .map(|s| s.replace(&format!("i={}", image.id), &format!("i={id}")));
                let mut picture = json!({
                    "id": id, "x": image.x, "y": image.y,
                    "width": pixels.width(), "height": pixels.height(), "placement": placement
                });
                if id == 126 {
                    picture["rgb_sha256"] =
                        json!(hex::encode(Sha256::digest(pixels.to_rgb8().as_raw())));
                } else {
                    picture["png_sha256"] = json!(hex::encode(Sha256::digest(&png)));
                }
                picture
            })
            .collect();
        assert_eq!(pictures, case.pictures, "{} images", case.name);
        for art in &mut frame.native_art {
            art.id %= 128;
        }
        for (row, (actual, expected)) in frame.rows.iter().zip(&case.frame.rows).enumerate() {
            assert_eq!(actual, expected, "{} row {row}", case.name);
        }
        assert_eq!(
            serde_json::to_value(frame).unwrap(),
            serde_json::to_value(case.frame).unwrap(),
            "{} frame metadata",
            case.name
        );
    }
}

#[test]
fn full_bleed_switches_only_the_paper_layer() {
    let mut renderer = Bootstrap::default();
    for theme in ["dark", "light"] {
        for input in ["", "a界\nsecond line"] {
            let mut view = json!({
                "width": 100, "height": 28, "theme": theme, "input": input,
                "cursor": input.chars().count(), "provider": "openai",
                "statusEntries": [{"id": "model", "value": "test-model"}]
            });
            let mut solid = renderer.render(&view).unwrap().unwrap();
            assert_eq!(solid.images.remove(0).id % 128, 126);
            assert_eq!(solid.images[0].id % 128, 124);
            view["transparentInput"] = json!(true);
            let clear = renderer.render(&view).unwrap().unwrap();
            assert!(renderer.paper.is_none());
            let top = usize::from(clear.input.y);
            for row in &clear.rows[top..top + usize::from(clear.input.height)] {
                assert!(row.starts_with("\x1b[49m") && !row.contains("\x1b[48;"));
            }
            assert_eq!(
                serde_json::to_value(clear).unwrap(),
                serde_json::to_value(solid).unwrap()
            );
        }
    }
}

#[test]
fn native_startup_falls_back_without_dropping_user_content() {
    let mut state = crate::init_state();
    assert!(eligible(&state));
    state
        .logs
        .push(crate::state::LogLevel::Info, "a real response");
    assert!(!eligible(&state));
    state.logs.clear();
    crate::logger::log_status(&mut state, "Cleared input.");
    assert!(eligible(&state));
    state.ui.follow_tail = false;
    assert!(!eligible(&state));
    state.ui.follow_tail = true;
    state.ui.input = "x".repeat(33 * 1024);
    assert!(!eligible(&state));
    assert_eq!(state.ui.input.len(), 33 * 1024);
    let mut renderer = Bootstrap::default();
    for input in ["\u{1b}[2J", "🇮🇳", "👍🏽", "👩‍💻"] {
        assert!(
            renderer
                .render(&json!({"width":80,"height":24,"input":input}))
                .unwrap()
                .is_none(),
            "complex input must retain the approved grapheme renderer: {input}"
        );
    }
}

#[test]
fn plain_chat_defers_formatting_links_wrapping_and_selection_to_full_renderer() {
    let mut renderer = Bootstrap::default();
    let mut v = json!({
        "width": 80, "height": 24, "userTurns": 1, "transparentInput": true,
        "logs": [{"text":"USER|hello"}, {"text":"Hey there!"}]
    });
    assert!(renderer.render(&v).unwrap().is_some());
    for rich in [
        "**bold**",
        "src/main.rs",
        "demo.html",
        "https://example.org",
        "\x1b[2J",
        "👩‍💻",
        "This message needs to wrap. ".repeat(4).trim_end(),
    ] {
        v["logs"][1]["text"] = json!(rich);
        assert!(renderer.render(&v).unwrap().is_none(), "{rich}");
    }
    let mut state = crate::init_state();
    state.ui.user_turns = 1;
    state.logs.push(LogLevel::Info, "USER|hello");
    assert!(eligible(&state));
    state.ui.follow_tail = false;
    assert!(!eligible(&state));
    state.ui.follow_tail = true;
    state.logs.push_peer("New teammate message".into());
    assert!(!eligible(&state));
}

#[test]
fn rich_and_plain_frames_share_the_texture_when_the_composer_moves() {
    let mut renderer = Bootstrap::default();
    let mut area = Region {
        x: 1,
        y: 20,
        width: 42,
        height: 3,
    };
    let first = renderer.paper(&area, false).unwrap();
    area.y = 16;
    let moved = renderer.paper(&area, false).unwrap();
    assert_eq!(moved.y, 16);
    assert!(std::sync::Arc::ptr_eq(&first.sequence, &moved.sequence));
    let light = renderer.paper(&area, true).unwrap();
    assert_ne!(light.sequence, first.sequence);
}

#[test]
fn sessions_match_the_bundled_ui_including_animation_and_actions() {
    if !std::process::Command::new("node")
        .arg("--version")
        .output()
        .is_ok_and(|output| {
            crate::diagnostics::node_supported(&String::from_utf8_lossy(&output.stdout))
        })
    {
        assert!(
            std::env::var_os("CI").is_none(),
            "Node.js 22.19+ is required in CI"
        );
        return;
    }
    let node = super::super::NodeRenderer::start("sessions-test".into(), false).unwrap();
    let mut state = crate::init_state();
    crate::ui::workbench::open(&mut state, 10, None);
    assert!(sessions_visible(&state));
    state.ui.team.peers = ["working", "ready", "needs_you"]
        .iter()
        .enumerate()
        .map(|(i, status)| crate::team::Presence {
            id: i.to_string(),
            session: format!("session-{i}"),
            project: "demo".into(),
            workspace: "/home/example/project".into(),
            title: format!("Session {i} · dashboard 界"),
            model: "demo".into(),
            provider: "local".into(),
            status: status.to_string(),
            detail: String::new(),
            updated: 0,
            online: true,
            enabled: true,
            pinned: false,
            role: "Agent A".into(),
        })
        .collect();
    let mut panel = crate::ui::workbench::view(&state).unwrap();
    panel.selected = 1;
    panel.preview = vec!["Review 完成".into(), "More details".into()];
    for (w, h) in [(1, 1), (28, 9), (62, 16), (84, 22), (126, 38)] {
        for step in 0..6 {
            panel.elapsed = step * 55;
            panel.previewing = step == 5;
            panel.editing = step == 3;
            panel.edit_label = "Name".into();
            panel.query = if panel.editing {
                "Test".into()
            } else {
                String::new()
            };
            let light = step % 2 == 0;
            let reduced = step == 1;
            let actual = sessions::render(&panel, 1, w, h, light, "orange", reduced).unwrap();
            node.input
                .send(json!({
                    "id": 1, "width": w, "height": h, "panel": panel,
                    "theme": if light { "light" } else { "dark" },
                    "accent": "orange", "preferences": { "reduce_motion": reduced }
                }))
                .unwrap();
            let result = node
                .frames
                .recv_timeout(std::time::Duration::from_secs(5))
                .unwrap()
                .unwrap();
            let expected: Frame = serde_json::from_str(&result).unwrap();
            for (i, (a, b)) in actual.rows.iter().zip(&expected.rows).enumerate() {
                assert_eq!(a, b, "{w}x{h} step {step} row {i}");
            }
            assert_eq!(
                serde_json::to_value(actual).unwrap(),
                serde_json::to_value(expected).unwrap()
            );
        }
    }
    panel.previewing = false;
    panel.rows[0].label = "malicious\x1b[2J".into();
    assert!(sessions::render(&panel, 1, 120, 36, false, "orange", false).is_none());
}

#[test]
fn incremental_input_matches_the_full_frame_and_defers_layout_changes() {
    use crate::state::{UiAccent, UiTheme};
    let mut state = crate::init_state();
    state.ui.user_turns = 1;
    state.accent = UiAccent::Blue;
    let model = ModelConfig::default();
    for graphics in [false, true] {
        let mut renderer = Bootstrap::new(graphics);
        for theme in [UiTheme::Light, UiTheme::Dark] {
            state.theme = theme;
            for value in ["", "a界🙂", "first\nsecond", &"wrap ".repeat(80)] {
                state.ui.input = value.into();
                state.ui.input_cursor = value.len();
                state.ui.input_selection_anchor = Some(0);
                let frame = renderer
                    .try_render(&state, &model, 1, 80, 24, &mut IntroInteraction::default())
                    .unwrap()
                    .unwrap();
                let area = frame.input.rect();
                let (rows, cursor) = renderer.input_patch(&state, (80, 24), area).unwrap();
                assert_eq!(rows, frame.rows[area.y as usize..area.bottom() as usize]);
                assert_eq!((cursor.x, cursor.y), (frame.cursor.x, frame.cursor.y));
                let mut wrong_size = area;
                wrong_size.height -= 1;
                assert!(renderer.input_patch(&state, (80, 24), wrong_size).is_none());
                state.ui.input = "\x1b[2J".into();
                assert!(renderer.input_patch(&state, (80, 24), area).is_none());
            }
        }
    }
}
