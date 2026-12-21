use super::*;
use serde::Deserialize;
use sha2::{Digest, Sha256};

#[derive(Deserialize)]
struct Case {
    name: String,
    view: Value,
    frame: Frame,
    pictures: Vec<Value>,
}

#[test]
fn native_startup_matches_approved_frames_and_texture_pixels() {
    let cases: Vec<Case> = serde_json::from_str(include_str!(
        "../../../terminal-ui/fixtures/native-bootstrap.json"
    ))
    .unwrap();
    assert_eq!(cases.len(), 76);
    let mut renderer = Bootstrap::default();
    for case in cases {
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
