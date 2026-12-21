//! Convert once per open tab. Only the requested page is rasterized.
use super::{decode, extension, Loaded};
use crate::process_runner::run_command_cancellable;
use image::DynamicImage;
use std::{fs, path::Path, process::Command, sync::Arc, time::Duration};

pub(super) struct Pages {
    dir: tempfile::TempDir,
    pub count: usize,
    #[cfg(target_os = "macos")]
    slides: Option<Deck>,
}

fn run(
    mut cmd: Command,
    dir: &Path,
    cancel: &dyn Fn() -> bool,
    error: &str,
) -> Result<Vec<u8>, String> {
    if cancel() {
        return Err("Preview cancelled".into());
    }
    cmd.current_dir(dir).env("LC_ALL", "C");
    let output = run_command_cancellable(cmd, Duration::from_secs(25), cancel)
        .map_err(|_| error.to_owned())?;
    if output.exit_code != 0 || output.cancelled || output.timed_out {
        return Err(error.into());
    }
    Ok(output.stdout)
}

pub(super) fn open(path: &Path, cancel: &dyn Fn() -> bool) -> Result<Loaded, String> {
    let dir = super::private_dir()?;
    let root = dir.path();
    let ext = extension(path);
    let input = root.join(format!("preview.{ext}"));
    fs::copy(path, &input).map_err(|_| "Cannot read document")?;
    if ext != "pdf" {
        // Never reuse a running Office instance, its extensions or its trusted locations.
        let profile = root.join("profile");
        fs::create_dir_all(profile.join("user")).map_err(|e| e.to_string())?;
        fs::write(
            profile.join("user/registrymodifications.xcu"),
            r#"<oor:items xmlns:oor="http://openoffice.org/2001/registry">
<item oor:path="/org.openoffice.Office.Common/Security/Scripting">
<prop oor:name="DisableMacrosExecution" oor:op="fuse"><value>true</value></prop>
<prop oor:name="MacroSecurityLevel" oor:op="fuse"><value>3</value></prop>
</item></oor:items>"#,
        )
        .map_err(|e| e.to_string())?;
        let url = url::Url::from_directory_path(&profile).map_err(|_| "Invalid preview path")?;
        let mut office = Command::new("soffice");
        office
            .arg(format!("-env:UserInstallation={url}"))
            .args([
                "--headless",
                "--norestore",
                "--convert-to",
                "pdf",
                "--outdir",
            ])
            .arg(root)
            .arg(&input);
        let message = "Word and PowerPoint previews need LibreOffice (soffice)";
        let converted = run(office, root, cancel, message);
        if converted.is_err() || !root.join("preview.pdf").is_file() {
            #[cfg(target_os = "macos")]
            return mac_preview(dir, &input, &ext, cancel);
            #[cfg(not(target_os = "macos"))]
            return Err(message.into());
        }
    }
    let mut info = Command::new("pdfinfo");
    info.arg("preview.pdf");
    let output = run(
        info,
        root,
        cancel,
        "Check the PDF or install Poppler (pdfinfo)",
    )?;
    let count = String::from_utf8_lossy(&output)
        .lines()
        .find_map(|line| line.strip_prefix("Pages:")?.trim().parse::<usize>().ok())
        .filter(|&n| n > 0)
        .ok_or("No readable pages")?;
    Pages {
        dir,
        count,
        #[cfg(target_os = "macos")]
        slides: None,
    }
    .first(cancel)
}

impl Pages {
    fn first(self, cancel: &dyn Fn() -> bool) -> Result<Loaded, String> {
        let image = self.render(1, cancel)?;
        Ok(Loaded::First(Arc::new(self), image))
    }

    pub fn render(&self, page: usize, cancel: &dyn Fn() -> bool) -> Result<DynamicImage, String> {
        #[cfg(target_os = "macos")]
        if let Some(deck) = &self.slides {
            let (slide, size) = deck.page(page)?;
            return super::snapshot(super::sandboxed(&slide), &size, cancel);
        }
        // A cancelled page turn may still be exiting. Never share its output path.
        let output = tempfile::tempdir_in(self.dir.path()).map_err(|e| e.to_string())?;
        let mut cmd = Command::new("pdftoppm");
        cmd.args([
            "-f",
            &page.to_string(),
            "-singlefile",
            "-scale-to",
            "1400",
            "-png",
            "preview.pdf",
        ])
        .arg(output.path().join("page"));
        run(
            cmd,
            self.dir.path(),
            cancel,
            "Cannot render page · check Poppler (pdftoppm)",
        )?;
        decode(&output.path().join("page.png"))
    }
}

#[cfg(target_os = "macos")]
fn mac_preview(
    dir: tempfile::TempDir,
    input: &Path,
    ext: &str,
    cancel: &dyn Fn() -> bool,
) -> Result<Loaded, String> {
    if ext.starts_with("doc") {
        let mut cmd = Command::new("/usr/bin/textutil");
        cmd.args(["-convert", "txt", "-stdout", "-noload", "-format", ext])
            .arg(input);
        let bytes = run(cmd, dir.path(), cancel, "Cannot read Word document")?;
        if bytes.len() > 2 * 1024 * 1024 {
            return Err("Word text exceeds 2 MiB".into());
        }
        let text = String::from_utf8_lossy(&bytes)
            .replace(['\r', '\x0c'], "\n")
            .replace('\t', "    ")
            .replace(|c: char| c.is_control() && c != '\n', "");
        if text.trim().is_empty() {
            return Err("No Word text · try LibreOffice for page layout".into());
        }
        return Ok(Loaded::Text(text));
    }
    let mut cmd = Command::new("/usr/bin/qlmanage");
    cmd.args(["-p", "-o"]).arg(dir.path()).arg(input);
    let error = "Slides unavailable · try LibreOffice and Poppler";
    run(cmd, dir.path(), cancel, error)?;
    let file = dir
        .path()
        .join(format!("preview.{ext}.qlpreview/Preview.html"));
    if fs::metadata(&file).map_err(|_| error)?.len() > 8 * 1024 * 1024 {
        return Err("Slide preview exceeds 8 MiB".into());
    }
    let html = fs::read_to_string(&file).map_err(|_| error)?;
    let count = html.matches(r#"<div class="slide""#).count();
    if count == 0 {
        return Err(error.into());
    }
    Pages {
        dir,
        count,
        slides: Some(Deck {
            html,
            folder: file.parent().unwrap().to_owned(),
        }),
    }
    .first(cancel)
}

#[cfg(target_os = "macos")]
struct Deck {
    html: String,
    folder: std::path::PathBuf,
}

#[cfg(target_os = "macos")]
impl Deck {
    fn page(&self, number: usize) -> Result<(String, String), String> {
        use base64::{engine::general_purpose::STANDARD, Engine};
        use regex::Regex;
        use std::sync::LazyLock;

        // Quick Look emits unitless WebKit CSS. Firefox srcdoc requires explicit pixel units.
        static LENGTH: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(
                r"\b((?:width|height|top|left|font-size|margin|padding):\s*-?\d+(?:\.\d+)?)\s*;",
            )
            .unwrap()
        });
        static SIZE: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"div\.loading-slide\s*\{\s*width:\s*(\d+);\s*height:\s*(\d+);").unwrap()
        });
        static IMAGE: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r#"src="(Attachment[0-9]+\.(png|jpe?g|gif))""#).unwrap());
        let size = SIZE
            .captures(&self.html)
            .and_then(|caps| {
                let width = caps[1].parse::<u16>().ok()?.clamp(1, 1200);
                let height = caps[2].parse::<u16>().ok()?.clamp(1, 1600);
                Some(format!("{width},{height}"))
            })
            .unwrap_or_else(|| "720,540".into());
        let marker = r#"<div class="slide""#;
        let mut parts = self.html.split(marker);
        let header = parts.next().unwrap_or_default();
        let slide = parts.nth(number - 1).ok_or("No such slide")?;
        let html =
            format!("{header}<style>body,div.slide{{margin:0!important}}</style>{marker}{slide}");
        let html = LENGTH.replace_all(&html, "${1}px;");
        let mut budget = 8 * 1024 * 1024;
        let html = IMAGE.replace_all(&html, |caps: &regex::Captures| {
            let file = self.folder.join(&caps[1]);
            if !file
                .symlink_metadata()
                .is_ok_and(|m| m.is_file() && m.len() <= budget)
            {
                return String::new();
            }
            let Ok(bytes) = fs::read(file) else {
                return String::new();
            };
            budget = budget.saturating_sub(bytes.len() as u64);
            let mime = if &caps[2] == "jpg" { "jpeg" } else { &caps[2] };
            format!(
                r#"src="data:image/{mime};base64,{}""#,
                STANDARD.encode(bytes)
            )
        });
        Ok((html.into_owned(), size))
    }
}

#[cfg(all(test, target_os = "macos"))]
#[test]
fn only_the_requested_slide_and_its_local_image_are_inlined() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("Attachment1.png"), b"png").unwrap();
    let deck = Deck {
        folder: dir.path().to_owned(),
        html: r#"<style>div.loading-slide { width: 960; height: 540;}</style>
        <div class="slide">first</div>
        <div class="slide"><img src="Attachment1.png" style="top:72; left:18px;">second</div>"#
            .into(),
    };
    let (page, size) = deck.page(2).unwrap();
    assert_eq!(size, "960,540");
    assert!(page.contains("height: 540px;") && page.contains("top:72px; left:18px;"));
    assert!(page.contains("data:image/png;base64,cG5n"));
    assert!(page.contains("second") && !page.contains("first"));
    assert!(deck.page(3).is_err());
}
