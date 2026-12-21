use super::{preview::Graphic, Action, Kind, Viewer};
use crate::{
    state::UiTheme,
    ui::{art, markdown::Markdown, terminal},
};
use crossterm::{
    cursor::MoveTo,
    queue,
    style::{Colored, Colors, Print, ResetColor, SetColors},
};
use ratatui::{
    backend::{Backend, CrosstermBackend},
    buffer::Buffer,
    layout::Rect,
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Paragraph, Widget, Wrap},
};
use regex::Regex;
use std::{
    io::{self, Write},
    sync::LazyLock,
};
use unicode_width::UnicodeWidthStr;

struct Ink {
    text: Style,
    muted: Style,
    accent: Style,
    current: Style,
    rule: Style,
    string: Style,
}
impl Ink {
    fn new(theme: UiTheme) -> Self {
        let light = theme == UiTheme::Light;
        let tone = |dark, bright| Style::default().fg(if light { bright } else { dark });
        let accent = tone(Color::Rgb(241, 155, 98), Color::Rgb(173, 73, 14));
        Self {
            text: tone(Color::Rgb(255, 255, 255), Color::Rgb(26, 26, 26)),
            muted: tone(Color::Rgb(155, 151, 144), Color::Rgb(95, 93, 88)),
            rule: tone(Color::Rgb(56, 53, 49), Color::Rgb(206, 204, 198)),
            accent,
            current: accent
                .bg(if light {
                    Color::Rgb(250, 235, 220)
                } else {
                    Color::Rgb(42, 32, 26)
                })
                .add_modifier(Modifier::BOLD),
            string: tone(Color::Rgb(146, 202, 160), Color::Rgb(37, 114, 63)),
        }
    }
}

fn short(text: &str, width: usize) -> String {
    if text.width() <= width {
        return text.into();
    }
    let mut remaining = width.saturating_sub(1);
    let mut start = text.len();
    for (i, c) in text.char_indices().rev() {
        use unicode_width::UnicodeWidthChar;
        let Some(next) = remaining.checked_sub(c.width().unwrap_or(0)) else {
            break;
        };
        remaining = next;
        start = i;
    }
    format!("…{}", &text[start..])
}

fn code<'a>(s: &'a str, ink: &Ink) -> Line<'a> {
    static TOKEN: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r#"//.*|#[^\[\da-fA-F].*|"(?:[^"\\]|\\.)*"|'[^']*'|</?[\w-]+|\b(?:as|async|await|class|const|def|else|export|false|fn|for|from|function|if|impl|import|in|let|match|mod|mut|pub|return|struct|true|type|use|var|while)\b|\b\d+\b"#).unwrap()
    });
    let mut spans = Vec::new();
    let mut pos = 0;
    for token in TOKEN.find_iter(s) {
        spans.push(Span::styled(&s[pos..token.start()], ink.text));
        let t = token.as_str();
        let style = match t.as_bytes()[0] {
            b'"' | b'\'' => ink.string,
            b'/' | b'#' => ink.muted,
            _ => ink.accent,
        };
        spans.push(Span::styled(t, style));
        pos = token.end();
    }
    spans.push(Span::styled(&s[pos..], ink.text));
    Line::from(spans)
}

impl Viewer {
    fn button(
        &mut self,
        buf: &mut Buffer,
        x: u16,
        y: u16,
        label: &str,
        style: Style,
        action: Action,
    ) {
        let width = label.width() as u16;
        if x + width > self.area.right() || y >= self.area.height {
            return;
        }
        buf.set_string(x, y, label, style);
        self.hits.push((Rect::new(x, y, width, 1), action));
    }

    fn title(&mut self, buf: &mut Buffer, ink: &Ink) {
        let a = self.area;
        let left = a.x + 2;
        self.button(
            buf,
            left,
            0,
            "Files",
            if self.active.is_none() {
                ink.accent
            } else {
                ink.muted
            },
            Action::Files,
        );
        let count = self.tabs.len();
        let room = a.width.saturating_sub(12) as usize;
        let visible = count.min((room / 12).max(1));
        let first = self
            .active
            .unwrap_or(0)
            .saturating_sub(visible.saturating_sub(1))
            .min(count - visible);
        let mut x = left + 7;
        for i in first..first + visible {
            let active = self.active == Some(i);
            let name = self.tabs[i]
                .file_name()
                .unwrap_or_default()
                .to_string_lossy();
            let name = short(&name, (room / visible).saturating_sub(4).min(22));
            self.button(
                buf,
                x,
                0,
                &name,
                if active { ink.current } else { ink.muted },
                Action::Tab(i),
            );
            x += name.width() as u16;
            if active {
                self.button(buf, x, 0, " ×", ink.muted, Action::CloseTab);
                x += 2;
            }
            x += 2;
        }
        let title = if self.target().as_os_str().is_empty() {
            self.root
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_string()
        } else {
            self.target().to_string_lossy().to_string()
        };
        let mut end = a.right() - 1;
        if let Some((page, count)) = self.document.page() {
            let label = format!(" {page}/{count} ");
            let width = label.width() as u16 + 2;
            if width < a.width - 3 {
                end -= width;
                self.button(buf, end, 2, "‹", ink.accent, Action::Navigate(-1));
                buf.set_string(end + 1, 2, label, ink.text);
                self.button(
                    buf,
                    end + width - 1,
                    2,
                    "›",
                    ink.accent,
                    Action::Navigate(1),
                );
            }
        } else if self.document.kind == Kind::Video && a.width >= 24 {
            let seconds = self.document.seconds();
            let label = format!(
                "{} {}:{:02}",
                if self.playing() {
                    "Pause"
                } else if self.document.ended() {
                    "Replay"
                } else {
                    "Play"
                },
                seconds / 60,
                seconds % 60
            );
            end -= label.width() as u16;
            self.button(buf, end, 2, &label, ink.accent, Action::Navigate(0));
        } else if self.document.switchable() && a.width >= 31 {
            end -= 17;
            self.button(
                buf,
                end,
                2,
                "Preview",
                if self.source { ink.muted } else { ink.accent },
                Action::Mode(false),
            );
            self.button(
                buf,
                end + 9,
                2,
                "Source",
                if self.source { ink.accent } else { ink.muted },
                Action::Mode(true),
            );
        }
        buf.set_stringn(
            left,
            2,
            short(
                &title.replace(char::is_control, ""),
                end.saturating_sub(left + 1) as usize,
            ),
            end.saturating_sub(left) as usize,
            ink.muted,
        );
    }

    fn footer(&mut self, buf: &mut Buffer, ink: &Ink) {
        let a = self.area;
        let mut x = a.x + 2;
        let y = a.bottom() - 1;
        if let Some(notice) = &self.notice {
            buf.set_stringn(
                x,
                y,
                notice.replace(char::is_control, ""),
                a.width.saturating_sub(3) as usize,
                ink.accent,
            );
            return;
        }
        let actions = if !self.focused() {
            vec![("close", Action::Close)]
        } else if self.active.is_none() {
            vec![
                ("esc close", Action::Close),
                ("↵ open", Action::Select(self.selected)),
            ]
        } else {
            let mut items = vec![("esc close", Action::Close)];
            if self.document.kind == Kind::Video {
                items.push((
                    if self.playing() {
                        "space pause"
                    } else {
                        "space play"
                    },
                    Action::Navigate(0),
                ));
                items.push(("← 5s", Action::Navigate(-1)));
                items.push(("5s →", Action::Navigate(1)));
                items.push(("o player", Action::External));
            } else if self.document.page().is_some() {
                items.push(("← prev", Action::Navigate(-1)));
                items.push(("next →", Action::Navigate(1)));
            } else if self.document.kind == Kind::Media {
                items.push(("o play", Action::External));
            }
            items.push((
                if cfg!(target_os = "macos") {
                    "f Finder"
                } else {
                    "f reveal"
                },
                Action::Reveal,
            ));
            items.push(("c path", Action::Copy));
            if !self.covers_chat() {
                items.push(("↵ chat", Action::Chat));
            }
            items
        };
        for (label, action) in actions {
            self.button(buf, x, y, label, ink.muted, action);
            x += label.width() as u16 + 2;
        }
    }

    fn draw(&mut self, buf: &mut Buffer, theme: UiTheme, kitty: bool) {
        let ink = Ink::new(theme);
        self.hits.clear();
        self.graphic = None;
        self.dirty = false;
        self.arrow_dirty = false;
        let a = self.area;
        if a.is_empty() {
            return;
        }
        if !self.shown {
            return;
        }
        for y in a.top()..a.bottom() {
            buf.set_string(a.x, y, "│", ink.rule);
        }
        if a.width < 16 || a.height < 7 {
            return;
        }
        self.title(buf, &ink);
        let body = Rect::new(a.x + 2, 4, a.width - 3, a.height - 6);
        let rows = body.height as usize;
        if self.active.is_none() {
            let top = self
                .selected
                .saturating_sub(rows / 2)
                .min(self.entries.len().saturating_sub(rows));
            if self.entries.is_empty() {
                buf.set_stringn(
                    body.x,
                    body.y,
                    "Empty folder",
                    body.width as usize,
                    ink.muted,
                );
            }
            for (row, entry) in self.entries.iter().enumerate().skip(top).take(rows) {
                let y = body.y + (row - top) as u16;
                let mut style = if entry.directory {
                    ink.accent
                } else {
                    ink.text
                };
                let marker = if row == self.selected {
                    style = ink.current;
                    "› "
                } else {
                    "  "
                };
                if row == self.selected {
                    buf.set_style(Rect::new(body.x, y, body.width, 1), style);
                }
                let suffix = if entry.directory { "/" } else { "" };
                buf.set_stringn(
                    body.x,
                    y,
                    format!("{marker}{}{suffix}", entry.name),
                    body.width as usize,
                    style,
                );
                self.hits
                    .push((Rect::new(body.x, y, body.width, 1), Action::Select(row)));
            }
        } else if self.document.word.is_some() {
            let lines = self.document.word_lines(body.width);
            self.offset = self.offset.min(lines.len().saturating_sub(rows));
            for (row, line) in lines.iter().skip(self.offset).take(rows).enumerate() {
                buf.set_stringn(
                    body.x,
                    body.y + row as u16,
                    line,
                    body.width as usize,
                    ink.text,
                );
            }
        } else if matches!(self.document.kind, Kind::Image | Kind::Video | Kind::Pages)
            || !self.source && self.document.kind == Kind::Html
        {
            self.picture(buf, body, kitty, &ink);
        } else if matches!(self.document.kind, Kind::Media | Kind::Binary) {
            buf.set_stringn(
                body.x,
                body.y,
                format!("{:.1} MiB", self.document.size as f64 / 1048576.),
                body.width as usize,
                ink.text,
            );
            let msg = if self.document.kind == Kind::Media {
                "Open in player"
            } else {
                "No inline preview"
            };
            if self.document.kind == Kind::Media && body.height > 1 {
                self.button(buf, body.x, body.y + 1, msg, ink.accent, Action::External);
            } else if body.height > 1 {
                buf.set_stringn(body.x, body.y + 1, msg, body.width as usize, ink.muted);
            }
        } else {
            self.text(buf, body, &ink);
        }
        self.footer(buf, &ink);
    }

    fn text(&mut self, buf: &mut Buffer, body: Rect, ink: &Ink) {
        let lines = &self.document.lines;
        let markdown = self.document.kind == Kind::Markdown && !self.source;
        let mut md = Markdown::new();
        self.offset = self.offset.min(lines.len().saturating_sub(if markdown {
            1
        } else {
            body.height as usize
        }));
        let digits = lines.len().to_string().len().max(2);
        let gutter = digits as u16 + 2;
        let mut y = body.top();
        if markdown {
            for line in &lines[..self.offset] {
                if line.trim_start().starts_with("```") {
                    md.render_line(line);
                }
            }
        }
        for (n, line) in lines.iter().enumerate().skip(self.offset) {
            if y >= body.bottom() {
                break;
            }
            if markdown {
                let mut styled = md.render_line(line);
                for span in &mut styled.spans {
                    span.style.fg = ink.text.fg;
                    span.style.bg = None;
                }
                let height = styled
                    .width()
                    .div_ceil(body.width as usize)
                    .max(1)
                    .min((body.bottom() - y) as usize) as u16;
                Paragraph::new(styled)
                    .wrap(Wrap { trim: false })
                    .render(Rect::new(body.x, y, body.width, height), buf);
                y += height;
            } else {
                buf.set_string(body.x, y, format!("{:>digits$}", n + 1), ink.muted);
                let width = body.width - gutter;
                let mut chars = line.chars().skip(self.horizontal);
                let part = chars.by_ref().take(width as usize).collect::<String>();
                buf.set_line(body.x + gutter, y, &code(&part, ink), width);
                if chars.next().is_some() {
                    buf.set_string(body.right() - 1, y, "…", ink.muted);
                }
                y += 1;
            }
        }
    }

    fn picture(&mut self, buf: &mut Buffer, body: Rect, kitty: bool, ink: &Ink) {
        let Some(image) = &self.document.image else {
            if let Some(status) = &self.document.status {
                buf.set_stringn(
                    body.x,
                    body.y,
                    status.replace(char::is_control, ""),
                    body.width as usize,
                    ink.muted,
                );
            }
            return;
        };
        let scale = (body.width as f64 / image.width() as f64).min(
            if matches!(self.document.kind, Kind::Image | Kind::Video) {
                body.height as f64 * 2. / image.height() as f64
            } else {
                f64::MAX
            },
        );
        let cols = (image.width() as f64 * scale).round().max(1.) as u16;
        let total = (image.height() as f64 * scale / 2.).round().max(1.) as u32;
        let rows = total.min(body.height as u32) as u16;
        self.offset = self.offset.min((total - rows as u32) as usize);
        let x = body.x + (body.width - cols) / 2;
        let start = self.offset as u32 * image.height() / total;
        let h = (rows as u32 * image.height() / total)
            .max(1)
            .min(image.height() - start);
        if kitty {
            let id = std::process::id().wrapping_mul(128).wrapping_add(121);
            let upload = (!self.document.uploaded)
                .then(|| {
                    let (w, h) = (image.width(), image.height());
                    match image {
                        image::DynamicImage::ImageRgb8(rgb) => {
                            art::encode_png(rgb, w, h, png::ColorType::Rgb)
                        }
                        image::DynamicImage::ImageRgba8(rgba) => {
                            art::encode_png(rgba, w, h, png::ColorType::Rgba)
                        }
                        _ => art::encode_png(&image.to_rgba8(), w, h, png::ColorType::Rgba),
                    }
                })
                .transpose();
            if let Ok(upload) = upload {
                self.graphic = Some(Graphic {
                    id,
                    x,
                    y: body.y,
                    placement: format!(
                        "\x1b_Ga=p,i={id},p=1,x=0,y={start},w={},h={h},c={cols},r={rows},C=1,q=2;\x1b\\",
                        image.width()
                    ),
                    upload,
                });
                return;
            }
        }
        let crop = image.crop_imm(0, start, image.width(), h);
        let tiny = crop.thumbnail_exact(cols as u32, rows as u32 * 2).to_rgb8();
        for dy in 0..rows {
            for dx in 0..cols {
                let color = |row| {
                    let [r, g, b] = tiny.get_pixel(dx.into(), row).0;
                    Color::Rgb(r, g, b)
                };
                let row = dy as u32 * 2;
                buf.get_mut(x + dx, body.y + dy)
                    .set_symbol("▀")
                    .set_fg(color(row))
                    .set_bg(color(row + 1));
            }
        }
    }

    fn arrow_style(&self, theme: UiTheme) -> (&'static str, Style) {
        let ink = Ink::new(theme);
        let label = if self.shown { " › " } else { " ‹ " };
        if !self.arrow_hovered {
            return (label, ink.muted.bg(Color::Reset));
        }
        if terminal::transparent_input() || Colored::ansi_color_disabled_memoized() {
            return (
                if self.shown { "[›]" } else { "[‹]" },
                ink.accent.bg(Color::Reset),
            );
        }
        let fill = match theme {
            UiTheme::Dark => Color::Rgb(40, 40, 40),
            UiTheme::Light => Color::Rgb(230, 230, 230),
        };
        (label, ink.accent.bg(fill))
    }

    pub fn native(&mut self, buf: &mut Buffer, theme: UiTheme) {
        self.draw(buf, theme, false);
        if !self.area.is_empty() {
            let (label, style) = self.arrow_style(theme);
            buf.set_string(self.arrow().x, 0, label, style);
        }
    }

    pub fn write(
        &mut self,
        out: &mut impl Write,
        theme: UiTheme,
        resized: bool,
        tmux: bool,
        origin: (u16, u16),
    ) -> io::Result<()> {
        // Keep the three cells independent of the document and its cached Kitty image.
        if !self.area.is_empty() {
            let (label, style) = self.arrow_style(theme);
            queue!(
                out,
                MoveTo(self.arrow().x, 0),
                SetColors(Colors::new(
                    style.fg.unwrap_or_default().into(),
                    style.bg.unwrap_or_default().into()
                )),
                Print(label),
                ResetColor
            )?;
        }
        self.arrow_dirty = false;
        if !self.dirty && !resized {
            return Ok(());
        }
        let old = self.graphic.take();
        if resized {
            self.document.uploaded = false;
        }
        let mut next = Buffer::empty(self.area);
        let kitty = tmux || (std::env::var_os("TMUX").is_none() && terminal::kitty_terminal());
        self.draw(&mut next, theme, kitty);
        if let Some(old) = old {
            // Keep the full image in the terminal while we move its visible rectangle.
            let keep = self.document.uploaded && self.graphic.is_some();
            let delete = if keep { "i" } else { "I" };
            write!(
                out,
                "{}",
                terminal::graphic_sequence(
                    &format!("\x1b_Ga=d,d={delete},i={},q=2;\x1b\\", old.id),
                    tmux
                )
            )?;
            self.document.uploaded = keep;
        }
        if self.area.is_empty() || !self.shown {
            self.previous = None;
            return Ok(());
        }
        let previous = self
            .previous
            .take()
            .filter(|b| !resized && b.area == self.area)
            .unwrap_or_else(|| Buffer::empty(self.area));
        CrosstermBackend::new(&mut *out).draw(previous.diff(&next).into_iter())?;
        if let Some(g) = &mut self.graphic {
            if let Some(png) = g.upload.take() {
                let header = format!("a=t,f=100,i={},q=2", g.id);
                for chunk in art::kitty_chunks(&png, &header) {
                    out.write_all(terminal::graphic_sequence(&chunk, tmux).as_bytes())?;
                }
                self.document.uploaded = true;
            }
            queue!(
                out,
                MoveTo(g.x, g.y),
                Print(terminal::graphic_at(&g.placement, tmux, origin, g.x, g.y))
            )?;
        }
        self.previous = Some(next);
        Ok(())
    }
}
