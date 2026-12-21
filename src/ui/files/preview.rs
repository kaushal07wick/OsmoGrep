//! Local previews. Only the active file holds decoded data. Dropping the job
//! cancels rendering and prevents late results from replacing another tab.
mod pages;
mod video;

use super::stamp;
use crate::{file_guard::workspace_path, process_runner::run_command_cancellable, ui::references};
use base64::{engine::general_purpose::STANDARD, Engine};
use image::{imageops::FilterType, DynamicImage};
use regex::Regex;
use std::{
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{mpsc, Arc, LazyLock},
    time::{Duration, SystemTime},
};

#[derive(Default, PartialEq, Eq, Clone, Copy)]
pub(super) enum Kind {
    #[default]
    Text,
    Markdown,
    Html,
    Image,
    Pages,
    Video,
    Media,
    Binary,
}

pub(super) struct Graphic {
    pub id: u32,
    pub x: u16,
    pub y: u16,
    pub placement: String,
    pub upload: Option<Vec<u8>>,
}

enum Loaded {
    Image(DynamicImage),
    First(Arc<pages::Pages>, DynamicImage),
    #[cfg(target_os = "macos")]
    Text(String),
}

struct Job {
    receive: mpsc::Receiver<Result<Loaded, String>>,
    _alive: Arc<()>,
}

#[derive(Default)]
pub(super) struct Document {
    pub kind: Kind,
    pub lines: Vec<String>,
    pub image: Option<DynamicImage>,
    pub uploaded: bool,
    pub status: Option<String>,
    pub size: u64,
    pub word: Option<String>,
    wrap_width: u16,
    styles: Vec<(PathBuf, Option<(SystemTime, u64)>)>,
    job: Option<Job>,
    pages: Option<Arc<pages::Pages>>,
    page: usize,
    video: Option<video::Decoder>,
    tick: usize,
    ended: bool,
}

impl Document {
    pub fn load(root: &Path, relative: &Path, preview: bool) -> Result<Self, String> {
        let path = workspace_path(root, relative, false)?;
        let meta = path.metadata().map_err(|_| "File unavailable")?;
        if !meta.is_file() {
            return Err("Not a regular file".into());
        }
        let ext = extension(&path);
        let kind = match ext.as_str() {
            "html" | "htm" => Kind::Html,
            "md" | "markdown" => Kind::Markdown,
            "png" | "jpg" | "jpeg" | "gif" | "webp" => Kind::Image,
            "mp4" | "m4v" | "mov" | "mkv" | "webm" | "avi" => Kind::Video,
            "mp3" | "wav" | "m4a" => Kind::Media,
            "pdf" | "doc" | "docx" | "ppt" | "pptx" => Kind::Pages,
            "zip" | "xlsx" | "gz" | "wasm" => Kind::Binary,
            _ => Kind::Text,
        };
        let mut doc = Self {
            kind,
            size: meta.len(),
            ..Self::default()
        };
        match kind {
            Kind::Binary | Kind::Media => return Ok(doc),
            Kind::Video => {
                if let Err(error) = doc.video(&path, 0, false) {
                    doc.status = Some(error);
                }
            }
            Kind::Pages => {
                if meta.len() > 100 * 1024 * 1024 {
                    return Err("Document exceeds 100 MiB".into());
                }
                doc.start(move |cancel| pages::open(&path, cancel));
            }
            Kind::Image => {
                if meta.len() > 20 * 1024 * 1024 {
                    return Err("Image exceeds 20 MiB".into());
                }
                doc.start(move |_| decode(&path).map(Loaded::Image));
            }
            _ => {
                if meta.len() > 256 * 1024 {
                    return Err("Text preview limit · 256 KiB".into());
                }
                let text = references::read_file(root, relative.to_str().ok_or("Invalid path")?)?;
                if text.contains('\0') {
                    doc.kind = Kind::Binary;
                    return Ok(doc);
                }
                if kind == Kind::Html && preview {
                    let page = doc.static_page(root, relative, &text);
                    doc.start(move |cancel| snapshot(page, "640,1200", cancel).map(Loaded::Image));
                }
                doc.lines = text
                    .lines()
                    .map(|s| s.replace('\t', "    ").replace(char::is_control, ""))
                    .collect();
            }
        }
        Ok(doc)
    }

    pub fn switchable(&self) -> bool {
        matches!(self.kind, Kind::Markdown | Kind::Html)
    }

    pub fn styles_changed(&self) -> bool {
        self.styles.iter().any(|(p, old)| stamp(p) != *old)
    }

    pub fn word_lines(&mut self, width: u16) -> &[String] {
        if width != self.wrap_width {
            self.lines = crate::ui::tui::wrap_visual_lines(
                self.word.as_deref().unwrap_or_default(),
                width as usize,
            );
            self.wrap_width = width;
        }
        &self.lines
    }

    pub fn page(&self) -> Option<(usize, usize)> {
        self.pages.as_ref().map(|pages| (self.page, pages.count))
    }

    pub fn turn(&mut self, by: isize) {
        let Some(pages) = self.pages.clone() else {
            return;
        };
        let page = self.page.saturating_add_signed(by).clamp(1, pages.count);
        if self.page != page {
            self.page = page;
            self.image = None;
            self.start(move |cancel| pages.render(page, cancel).map(Loaded::Image));
        }
    }

    pub fn playing(&self) -> bool {
        self.video.as_ref().is_some_and(|v| v.playing)
    }

    pub fn ended(&self) -> bool {
        self.ended && self.image.is_some()
    }

    pub fn seconds(&self) -> usize {
        self.tick.saturating_sub(1) / video::FPS
    }

    pub fn pause(&mut self) {
        if self.playing() {
            self.video = None;
        }
    }

    pub fn playback(&mut self, path: &Path, skip: isize) -> Result<(), String> {
        let playing = self.playing();
        if skip == 0 && playing {
            self.pause();
            return Ok(());
        }
        let tick = if skip == 0 && self.ended {
            0
        } else {
            self.tick
                .saturating_sub(1)
                .saturating_add_signed(skip * video::FPS as isize)
        };
        self.video(path, tick, playing || skip == 0)
    }

    fn video(&mut self, path: &Path, tick: usize, playing: bool) -> Result<(), String> {
        self.video = Some(video::Decoder::start(path, tick, playing)?);
        self.tick = tick;
        self.ended = false;
        self.status = Some("Loading video…".into());
        Ok(())
    }

    fn start(
        &mut self,
        render: impl FnOnce(&dyn Fn() -> bool) -> Result<Loaded, String> + Send + 'static,
    ) {
        let (send, receive) = mpsc::channel();
        let alive = Arc::new(());
        let owner = Arc::downgrade(&alive);
        self.status = Some("Rendering preview…".into());
        self.job = Some(Job {
            receive,
            _alive: alive,
        });
        std::thread::spawn(move || {
            let _ = send.send(render(&|| owner.upgrade().is_none()));
        });
    }

    fn show(&mut self, image: DynamicImage) {
        self.uploaded = false;
        self.image = Some(image);
        self.status = None;
    }

    pub fn poll(&mut self) -> bool {
        if let Some(video) = &mut self.video {
            match video.poll() {
                Ok(image) => {
                    if !video.playing {
                        self.video = None;
                    }
                    self.tick += 1;
                    self.show(image);
                }
                Err(mpsc::TryRecvError::Empty) => return false,
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.video = None;
                    self.ended = true;
                    self.status = Some(
                        if self.image.is_some() {
                            "End of video"
                        } else {
                            "Cannot decode video"
                        }
                        .into(),
                    );
                }
            }
            return true;
        }
        let Some(job) = self.job.as_ref() else {
            return false;
        };
        match job.receive.try_recv() {
            Ok(Ok(Loaded::Image(image))) => self.show(image),
            Ok(Ok(Loaded::First(pages, image))) => {
                self.pages = Some(pages);
                self.page = 1;
                self.show(image);
            }
            #[cfg(target_os = "macos")]
            Ok(Ok(Loaded::Text(text))) => {
                self.word = Some(text);
                self.status = None;
            }
            Ok(Err(error)) => self.status = Some(error),
            Err(mpsc::TryRecvError::Empty) => return false,
            Err(mpsc::TryRecvError::Disconnected) => {
                self.status = Some("Preview unavailable".into())
            }
        }
        self.job = None;
        true
    }

    // Only inline local, bounded stylesheets. The CSP and sandbox enforce isolation
    // independently of which link tags this convenience step recognizes.
    fn static_page(&mut self, root: &Path, relative: &Path, text: &str) -> String {
        static CSS: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r#"(?i)<link\s+[^>]*?\bhref\s*=\s*["']([^"']+\.css)["'][^>]*>"#).unwrap()
        });
        let page = CSS.replace_all(text, |cap: &regex::Captures| {
            if self.styles.len() >= 8 {
                return String::new();
            }
            let key = relative.parent().unwrap_or(Path::new("")).join(&cap[1]);
            let Ok(path) = workspace_path(root, &key, false) else {
                return String::new();
            };
            if !path.is_file() {
                return String::new();
            }
            self.styles.push((path.clone(), stamp(&path)));
            let Ok(css) = references::read_file(root, &key.to_string_lossy()) else {
                return String::new();
            };
            format!(
                r#"<link rel="stylesheet" href="data:text/css;base64,{}">"#,
                STANDARD.encode(css)
            )
        });
        sandboxed(&page)
    }
}

fn sandboxed(page: &str) -> String {
    let escaped = page
        .replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;");
    format!(
        r#"<!doctype html><meta charset="utf-8">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline' data:; img-src data:; base-uri 'none'; form-action 'none'">
<style>body{{margin:0}}iframe{{border:none;width:100vw;height:100vh;display:block}}</style>
<iframe sandbox srcdoc="{escaped}"></iframe>"#
    )
}

fn extension(path: &Path) -> String {
    path.extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
}

fn decode(path: &Path) -> Result<DynamicImage, String> {
    let mut reader = image::io::Reader::open(path)
        .and_then(|r| r.with_guessed_format())
        .map_err(|e| e.to_string())?;
    let mut limits = image::io::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(64 * 1024 * 1024);
    reader.limits(limits);
    let img = reader
        .decode()
        .map_err(|_| "Image unavailable or too large")?;
    if img.width() > 1200 || img.height() > 2000 {
        Ok(img.resize(1200, 2000, FilterType::Triangle))
    } else {
        Ok(img)
    }
}

fn private_dir() -> Result<tempfile::TempDir, String> {
    let mut builder = tempfile::Builder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(std::fs::Permissions::from_mode(0o700));
    }
    builder.tempdir().map_err(|e| e.to_string())
}

fn snapshot(page: String, size: &str, cancel: &dyn Fn() -> bool) -> Result<DynamicImage, String> {
    let dir = private_dir()?;
    let file = dir.path().join("preview.html");
    let output = dir.path().join("preview.png");
    let profile = dir.path().join("profile");
    std::fs::create_dir(&profile).map_err(|e| e.to_string())?;
    std::fs::write(&file, page).map_err(|e| e.to_string())?;
    std::fs::write(
        profile.join("user.js"),
        r#"user_pref("javascript.enabled", false);
user_pref("network.dns.disablePrefetch", true);
user_pref("network.prefetch-next", false);
user_pref("network.http.speculative-parallel-limit", 0);
user_pref("network.captive-portal-service.enabled", false);
user_pref("datareporting.healthreport.uploadEnabled", false);
user_pref("browser.shell.checkDefaultBrowser", false);"#,
    )
    .map_err(|e| e.to_string())?;
    let url = url::Url::from_file_path(&file).map_err(|_| "Invalid preview path")?;
    #[cfg(target_os = "macos")]
    let browser = "/Applications/Firefox.app/Contents/MacOS/firefox";
    #[cfg(not(target_os = "macos"))]
    let browser = "firefox";
    let mut command = Command::new(browser);
    command
        .current_dir(dir.path())
        .args(["--headless", "--no-remote", "--offline", "--profile"])
        .arg(&profile)
        .args(["--window-size", size, "--screenshot"])
        .arg(&output)
        .arg(url.as_str());
    if cancel() {
        return Err("Preview cancelled".into());
    }
    let result = run_command_cancellable(command, Duration::from_secs(12), cancel)
        .map_err(|_| "Firefox unavailable · v source")?;
    if result.exit_code != 0 || !output.is_file() {
        return Err("Preview unavailable · v source".into());
    }
    decode(&output)
}

pub(super) fn desktop(path: &Path, kind: Kind, reveal: bool) -> Result<(), String> {
    if !reveal && !matches!(kind, Kind::Media | Kind::Video) {
        return Err("Unsupported media".into());
    }
    #[cfg(target_os = "macos")]
    let mut cmd = {
        let mut c = Command::new("open");
        if reveal {
            c.arg("-R");
        } else {
            c.args(["-a", "QuickTime Player"]);
        }
        c.arg(path);
        c
    };
    #[cfg(target_os = "windows")]
    let mut cmd = {
        let mut c = Command::new("explorer.exe");
        if reveal {
            c.arg("/select,");
        }
        c.arg(path);
        c
    };
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let mut cmd = {
        let mut c = Command::new("xdg-open");
        c.arg(if reveal {
            path.parent().ok_or("No parent directory")?
        } else {
            path
        });
        c
    };
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn html_is_inert_and_only_workspace_styles_are_inlined() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let mut doc = Document::default();
        let css = root.join("theme.css");
        std::fs::write(&css, "body { color: red }").unwrap();
        let src = r#"<link href="theme.css"><link href="../secret.css"><link href="https://example.com/t.css"><script>fail()</script></iframe>"#;
        let html = doc.static_page(root, Path::new("report.html"), src);
        assert_eq!(doc.styles.len(), 1);
        assert!(html.contains("<iframe sandbox srcdoc="));
        assert!(html.contains("default-src 'none'"));
        assert!(html.contains(&STANDARD.encode("body { color: red }")));
        assert!(!html.contains("<script>"));
        assert!(!html.contains("secret.css"));
        assert!(!html.contains("example.com"));
        assert!(!doc.styles_changed());
        std::fs::write(&css, "body { color: green }").unwrap();
        assert!(doc.styles_changed());
        std::fs::write(root.join("report.html"), src).unwrap();
        let source = Document::load(root, Path::new("report.html"), false).unwrap();
        assert!(source.job.is_none());
        assert_eq!(source.lines[0], src);
    }
}
