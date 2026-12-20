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
    assert_eq!(cases.len(), 62);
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
