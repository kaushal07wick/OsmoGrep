use super::*;
use crate::state::UiTheme;
use crossterm::event::{KeyEvent, MouseEvent};
use ratatui::buffer::Buffer;
use std::io::Write;

fn key(code: KeyCode) -> Event {
    Event::Key(KeyEvent::new(code, KeyModifiers::NONE))
}
fn click(column: u16, row: u16) -> Event {
    Event::Mouse(MouseEvent {
        column,
        row,
        kind: MouseEventKind::Down(MouseButton::Left),
        modifiers: KeyModifiers::NONE,
    })
}
fn setup() -> (tempfile::TempDir, AgentState, Viewer) {
    let temp = tempfile::tempdir().unwrap();
    let mut state = crate::init_state();
    state.repo_root = temp.path().canonicalize().unwrap();
    state.ui.input = "keep this draft".into();
    state.ui.input_cursor = state.ui.input.len();
    let mut files = Viewer::default();
    files.poll(&state, Rect::new(0, 0, 140, 40));
    (temp, state, files)
}
fn draw(files: &mut Viewer, state: &AgentState, width: u16, height: u16) -> String {
    let area = Rect::new(0, 0, width, height);
    files.poll(state, area);
    let mut buffer = Buffer::empty(area);
    files.native(&mut buffer, state.theme);
    buffer.content.iter().map(|c| c.symbol()).collect()
}

#[test]
fn arrow_hover_only_changes_at_the_edges_and_survives_opening() {
    let (_temp, state, mut files) = setup();
    assert!(!files.hover(136, 0));
    assert!(files.hover(137, 0));
    assert!(!files.hover(139, 0));
    assert!(!files.shown);
    assert!(files.handle(&click(139, 0), &state));
    draw(&mut files, &state, 140, 40);
    assert!(files.shown && files.arrow_hovered);
    assert!(!files.needs_draw());
    assert!(files.hover(138, 1));
    assert!(files.needs_draw() && !files.dirty);
    files
        .write(&mut Vec::new(), state.theme, false, false, (0, 0))
        .unwrap();
    assert!(!files.needs_draw());
    assert!(!files.hover(100, 10));
    assert!(files.hover(138, 0));
    assert!(files.handle(&click(137, 0), &state));
    draw(&mut files, &state, 110, 30);
    assert!(!files.shown && !files.arrow_hovered);
    assert_eq!(state.ui.input, "keep this draft");
}

#[test]
fn click_to_browse_tabs_and_return_to_the_unchanged_draft() {
    let (_temp, state, mut files) = setup();
    let sub = state.repo_root.join("docs");
    fs::create_dir(&sub).unwrap();
    fs::create_dir(state.repo_root.join(".context")).unwrap();
    fs::write(sub.join("read me.md"), "# Title\n**document**").unwrap();
    fs::write(sub.join("example.rs"), "fn example() {}").unwrap();
    assert!(draw(&mut files, &state, 140, 40).contains("‹"));
    assert!(files.handle(&click(138, 0), &state));
    assert!(draw(&mut files, &state, 140, 40).contains("docs/"));
    assert_eq!(files.chat_width(140), 84);
    assert!(files.handle(&click(90, 4), &state));
    let view = draw(&mut files, &state, 140, 40);
    assert!(view.contains("example.rs"));
    assert!(files.handle(&click(90, 5), &state));
    assert!(draw(&mut files, &state, 140, 40).contains("fn example"));
    files.open_link(r#"{"path":"docs/read me.md"}"#).unwrap();
    assert!(draw(&mut files, &state, 140, 40).contains("Title"));
    assert_eq!(files.tabs.len(), 2);
    assert!(files.handle(&key(KeyCode::Char('v')), &state));
    assert!(draw(&mut files, &state, 140, 40).contains("# Title"));
    assert!(files.handle(&key(KeyCode::Char('x')), &state));
    assert_eq!(files.active, Some(0));
    assert!(draw(&mut files, &state, 70, 24).contains("fn example"));
    assert!(files.covers_chat());
    assert!(files.handle(&key(KeyCode::Esc), &state));
    assert!(draw(&mut files, &state, 70, 24).contains("‹"));
    assert_eq!(state.ui.input, "keep this draft");
    assert!(state.ui.attachments.is_empty() && state.ui.references.is_empty());
}

#[test]
fn changes_refresh_and_modal_prompts_keep_priority() {
    let (_temp, mut state, mut files) = setup();
    let path = state.repo_root.join("main.rs");
    fs::write(&path, "fn first() {}").unwrap();
    files.open_link(r#"{"path":"main.rs"}"#).unwrap();
    draw(&mut files, &state, 110, 27);
    fs::write(&path, "fn replacement() {}").unwrap();
    files.last_poll = None;
    assert!(draw(&mut files, &state, 110, 27).contains("replacement"));
    state.ui.input_mode = InputMode::ApiKey;
    assert!(!draw(&mut files, &state, 110, 27).contains("replacement"));
    assert!(!files.handle(&key(KeyCode::Char('x')), &state));
    assert_eq!(files.chat_width(110), 110);
    state.ui.input_mode = InputMode::AgentText;
    state.ui.agent_running = true;
    draw(&mut files, &state, 110, 27);
    assert!(!files.handle(&click(10, 25), &state));
    assert!(!files.handle(&key(KeyCode::Esc), &state));
    assert!(files.handle(
        &Event::Key(KeyEvent::new(KeyCode::Char('b'), KeyModifiers::CONTROL)),
        &state
    ));
    assert!(!files.shown);
}

#[test]
fn guards_workspace_and_control_sequences() {
    let (_temp, state, mut files) = setup();
    let mut outside = tempfile::NamedTempFile::new().unwrap();
    writeln!(outside, "hidden").unwrap();
    assert!(files.open(outside.path(), None).is_err());
    assert!(files.open(Path::new("../escape"), None).is_err());
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(outside.path(), state.repo_root.join("escape")).unwrap();
        assert!(files.open(Path::new("escape"), None).is_err());
    }
    fs::write(
        state.repo_root.join("demo.txt"),
        "untrusted\x1b]52;test\x07\r",
    )
    .unwrap();
    files.open(Path::new("demo.txt"), None).unwrap();
    let text = draw(&mut files, &state, 120, 30);
    assert!(text.contains("untrusted"));
    assert!(!text.contains(char::is_control));
    fs::write(state.repo_root.join("big.txt"), vec![b'a'; 256 * 1024 + 1]).unwrap();
    files.open(Path::new("big.txt"), None).unwrap();
    assert!(draw(&mut files, &state, 120, 30).contains("256 KiB"));
}

#[test]
fn narrow_resizes_preserve_tabs_and_both_themes() {
    let (_temp, mut state, mut files) = setup();
    for i in 0..10 {
        let name = format!("source-{i}-資料.rs");
        fs::write(state.repo_root.join(&name), "fn hello() {}").unwrap();
        files.open(Path::new(&name), None).unwrap();
    }
    assert_eq!(files.tabs.len(), MAX_TABS);
    for theme in [UiTheme::Light, UiTheme::Dark] {
        state.theme = theme;
        for w in [7, 8, 15, 16, 30, 31, 48, 80, 91, 92, 106, 144] {
            for h in [3, 5, 7, 23] {
                draw(&mut files, &state, w, h);
                assert!(files
                    .hits
                    .iter()
                    .all(|(rect, _)| rect.right() <= w && rect.bottom() <= h));
            }
        }
    }
}

#[test]
fn image_is_rendered_in_pane_without_becoming_model_context() {
    let (_temp, state, mut files) = setup();
    image::RgbImage::from_pixel(12, 10, image::Rgb([1, 155, 5]))
        .save(state.repo_root.join("sample.png"))
        .unwrap();
    files.open(Path::new("sample.png"), None).unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    while files.document.image.is_none() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
        files.poll(&state, Rect::new(0, 0, 130, 30));
    }
    assert!(draw(&mut files, &state, 130, 30).contains('▀'));
    assert!(state.ui.attachments.is_empty());
}

#[test]
fn scrolling_html_repositions_one_upload_and_releases_it_on_close() {
    let (_temp, state, mut files) = setup();
    files.shown = true;
    files.tabs.push("preview.html".into());
    files.active = Some(0);
    files.last_poll = Some(Instant::now());
    files.document.kind = Kind::Html;
    files.document.image = Some(image::RgbImage::new(100, 400).into());
    files.poll(&state, Rect::new(0, 0, 140, 40));
    let frame = |files: &mut Viewer, resized| {
        let mut bytes = Vec::new();
        files
            .write(&mut bytes, UiTheme::Dark, resized, true, (2, 4))
            .unwrap();
        String::from_utf8(bytes).unwrap()
    };
    let first = frame(&mut files, false);
    assert_eq!(first.matches("a=t,f=100").count(), 1);
    assert!(first.contains("x=0,y=0,w=100,h=128,c=53,r=34"));
    assert!(files.graphic.as_ref().unwrap().upload.is_none());
    files.shift(3);
    let moved = frame(&mut files, false);
    assert!(moved.contains("a=p,") && moved.contains("x=0,y=11,w=100,h=128"));
    assert!(!moved.contains("f=100") && !moved.contains("d=I,"));
    let resized = frame(&mut files, true);
    assert!(resized.contains("d=I,") && resized.contains("a=t,f=100"));
    files.run(Action::Close);
    assert!(frame(&mut files, false).contains("d=I,"));
    assert!(files.graphic.is_none());
}

#[test]
#[ignore = "requires Poppler (pdfinfo and pdftoppm)"]
fn pdf_navigation_replaces_the_raster_and_preserves_chat() {
    let (_temp, state, mut files) = setup();
    let pdf = b"%PDF-1.4
1 0 obj << /Type /Catalog /Pages 2 0 R >> endobj
2 0 obj << /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >> endobj
3 0 obj << /Type /Page /Parent 2 0 R /MediaBox [0 0 20 40] >> endobj
4 0 obj << /Type /Page /Parent 2 0 R /MediaBox [0 0 40 20] >> endobj
trailer << /Size 5 /Root 1 0 R >>
%%EOF";
    fs::write(state.repo_root.join("two.pdf"), pdf).unwrap();
    files.open(Path::new("two.pdf"), None).unwrap();
    let ready = |files: &mut Viewer| {
        let deadline = Instant::now() + Duration::from_secs(8);
        while files.document.image.is_none() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
            files.poll(&state, Rect::new(0, 0, 140, 40));
        }
        files.document.image.as_ref().expect("page raster").width()
    };
    assert_eq!(ready(&mut files), 700);
    assert_eq!(files.document.page(), Some((1, 2)));
    files.handle(&key(KeyCode::Right), &state);
    assert_eq!(ready(&mut files), 1200); // The image decoder bounds landscape width.
    files.handle(&key(KeyCode::Right), &state);
    assert_eq!(files.document.page(), Some((2, 2)));
    files.handle(&key(KeyCode::Left), &state);
    files.handle(&key(KeyCode::Esc), &state);
    assert!(files.document.page().is_none() && !files.shown);
    assert!(state.ui.attachments.is_empty());
    assert_eq!(state.ui.input, "keep this draft");
}
