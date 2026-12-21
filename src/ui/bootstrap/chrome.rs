use super::{text, RESET};
use serde_json::Value;
use unicode_width::UnicodeWidthChar;

const LOGO: [&[u8]; 10] = [
    b"...iiiii...",
    b".iiiiiiiii.",
    b".ii.....ii.",
    b"ii.......ii",
    b"ii.......aa",
    b"ii.......aa",
    b"ii.......ii",
    b".ii.....ii.",
    b".iiiiiiiii.",
    b"...iiiii...",
];

pub(super) fn fg(rgb: [u8; 3]) -> String {
    format!("\x1b[38;2;{};{};{}m", rgb[0], rgb[1], rgb[2])
}
pub(super) fn bg(rgb: [u8; 3]) -> String {
    format!("\x1b[48;2;{};{};{}m", rgb[0], rgb[1], rgb[2])
}

// Rows contain our own SGR sequences; external terminal controls use the existing renderer.
pub(super) fn width(s: &str) -> usize {
    let mut chars = s.chars();
    let mut total = 0;
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            if chars.next() == Some('[') {
                for c in chars.by_ref() {
                    if ('@'..='~').contains(&c) {
                        break;
                    }
                }
            }
        } else {
            total += c.width().unwrap_or(0);
        }
    }
    total
}
pub(super) fn clip(s: &str, n: usize, ellipsis: &str) -> String {
    if n == 0 {
        return String::new();
    }
    if width(s) <= n {
        return s.into();
    }
    let limit = n.saturating_sub(width(ellipsis));
    let mut result = String::new();
    let mut pending = String::new();
    let mut cells = 0;
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            pending.push(c);
            if let Some(next) = chars.next() {
                pending.push(next);
                if next == '[' {
                    for c in chars.by_ref() {
                        pending.push(c);
                        if ('@'..='~').contains(&c) {
                            break;
                        }
                    }
                }
            }
        } else {
            let w = c.width().unwrap_or(0);
            if cells + w > limit {
                break;
            }
            result.push_str(&pending);
            pending.clear();
            result.push(c);
            cells += w;
        }
    }
    result.push_str(RESET);
    if !ellipsis.is_empty() {
        result.push_str(ellipsis);
        result.push_str(RESET);
    }
    result
}

pub(super) struct Canvas {
    pub(super) rows: Vec<String>,
    pub(super) width: usize,
}
impl Canvas {
    pub(super) fn put(&mut self, y: usize, text: &str, x: usize, n: usize) {
        if y < self.rows.len() {
            self.rows[y] = " ".repeat(x.min(self.width - 1))
                + &clip(text, n.min(self.width.saturating_sub(x)), "");
        }
    }
}

pub(super) fn input_lines(
    input: &str,
    cursor: usize,
    n: usize,
) -> (Vec<String>, Vec<[usize; 2]>, (usize, usize)) {
    let mut lines = vec![String::new()];
    let mut ranges = vec![[0, 0]];
    let (mut x, mut y, mut pos) = (0, 0, (0, 0));
    let mut count = 0;
    for (i, c) in input.chars().enumerate() {
        count = i + 1;
        if c == '\n' {
            if i == cursor {
                pos = (x, y);
            }
            y += 1;
            lines.push(String::new());
            ranges.push([i + 1, i + 1]);
            x = 0;
            continue;
        }
        let cells = c.width().unwrap_or(0);
        if x > 0 && x + cells > n {
            y += 1;
            lines.push(String::new());
            ranges.push([i, i]);
            x = 0;
        }
        if i == cursor {
            pos = (x, y);
        }
        lines[y].push(c);
        ranges[y][1] = i + 1;
        x += cells;
        if x >= n {
            y += 1;
            lines.push(String::new());
            ranges.push([i + 1, i + 1]);
            x = 0;
        }
    }
    if count == cursor {
        pos = (x, y);
    }
    (lines, ranges, pos)
}

pub(super) fn paper_row(
    content: &str,
    n: usize,
    row: usize,
    height: usize,
    light: bool,
    default_background: bool,
) -> String {
    let foreground = if light {
        fg([48, 46, 40])
    } else {
        fg([223, 218, 205])
    };
    let edge = if row == 0 {
        if light {
            4
        } else {
            2
        }
    } else if row == height - 1 {
        if light {
            -7
        } else {
            -3
        }
    } else {
        0
    };
    let base = if light {
        [220i16, 214, 199]
    } else {
        [37, 37, 33]
    };
    let solid = bg(base.map(|v| (v + edge) as u8));
    let background = |inverse: bool| {
        if default_background && !inverse {
            "\x1b[49m"
        } else {
            solid.as_str()
        }
    };
    let content = clip(content, n, "");
    let mut result = foreground.clone();
    let mut chars = content.chars().peekable();
    let (mut x, mut last, mut inverse) = (0, "", false);
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            let mut token = String::from(c);
            if let Some(next) = chars.next() {
                token.push(next);
                if next == '[' {
                    for c in chars.by_ref() {
                        token.push(c);
                        if ('@'..='~').contains(&c) {
                            break;
                        }
                    }
                }
            }
            result.push_str(&token);
            match token.as_str() {
                "\x1b[7m" => inverse = true,
                "\x1b[27m" => inverse = false,
                RESET => {
                    inverse = false;
                    result.push_str(&foreground);
                    last = "";
                }
                _ => {}
            }
        } else {
            let cells = c.width().unwrap_or(0);
            if x + cells > n {
                break;
            }
            let color = background(inverse);
            if last != color {
                result.push_str(color);
                last = color;
            }
            result.push(c);
            x += cells;
        }
    }
    if x < n {
        let color = background(inverse);
        if last != color {
            result.push_str(color);
        }
        result.push_str(&" ".repeat(n - x));
    }
    result.push_str(RESET);
    result
}

pub(super) fn website_mark(light: bool) -> [String; 3] {
    let color = |p: u8| match p {
        b'i' => Some(if light { [24, 24, 27] } else { [233, 229, 220] }),
        b'a' => Some([234, 88, 12]),
        _ => None,
    };
    let pixel = |x: usize, y: usize| {
        LOGO[((y as f64 + 0.5) * 10.0 / 6.0).floor() as usize]
            [((x as f64 + 0.5) * 11.0 / 7.0).floor() as usize]
    };
    std::array::from_fn(|y| {
        let mut row = String::new();
        for x in 0..7 {
            match (color(pixel(x, y * 2)), color(pixel(x, y * 2 + 1))) {
                (None, None) => row.push(' '),
                (None, Some(b)) => row.push_str(&format!("{}▄{RESET}", fg(b))),
                (Some(a), None) => row.push_str(&format!("{}▀{RESET}", fg(a))),
                (Some(a), Some(b)) if a == b => row.push_str(&format!("{}█{RESET}", fg(a))),
                (Some(a), Some(b)) => row.push_str(&format!("{}{}▀{RESET}", fg(a), bg(b))),
            }
        }
        row
    })
}

pub(super) fn status_layout(
    v: &Value,
    n: usize,
    provider_mark: bool,
) -> (String, Vec<(String, usize, usize)>) {
    let mut fields: Vec<(String, String)> = if let Some(entries) = v["statusEntries"].as_array() {
        entries
            .iter()
            .flat_map(|e| {
                if text(e, "id") == "model" {
                    vec![
                        (
                            "provider".into(),
                            if provider_mark {
                                "  ▾".into()
                            } else {
                                format!("{} ▾", text(v, "provider"))
                            },
                        ),
                        ("model".into(), format!("{} ▾", text(v, "model"))),
                    ]
                } else {
                    vec![(
                        text(e, "id").into(),
                        text(e, "value").replace(['\n', '\t'], " "),
                    )]
                }
            })
            .collect()
    } else {
        vec![(
            "permissions".into(),
            format!(
                "{} · {}",
                text(v, "profile"),
                if v["planMode"] == true {
                    "plan mode"
                } else if v["autoApprove"] == true {
                    "auto-approve on"
                } else {
                    "ask approvals"
                }
            ),
        )]
    };
    let join = |f: &[(String, String)]| {
        f.iter()
            .filter(|(_, s)| !s.is_empty())
            .map(|(_, s)| s.as_str())
            .collect::<Vec<_>>()
            .join(" · ")
    };
    if width(&join(&fields)) > n {
        if let Some((_, path)) = fields.iter_mut().find(|(id, _)| id == "directory") {
            let parts: Vec<_> = path.split('/').filter(|p| !p.is_empty()).collect();
            let last = parts.last().copied().unwrap_or(path);
            *path = if parts.len() > 2 {
                format!("{}/…/{last}", if path.starts_with('~') { "~" } else { "" })
            } else {
                last.into()
            };
        }
    }
    for id in [
        "version",
        "elapsed",
        "tokens",
        "activity",
        "context",
        "session",
        "branch",
        "permissions",
    ] {
        if width(&join(&fields)) <= n || fields.len() <= 1 {
            break;
        }
        if let Some(i) = fields.iter().position(|(key, _)| key == id) {
            fields.remove(i);
        }
    }
    if width(&join(&fields)) > n {
        if let Some((_, model)) = fields.iter_mut().find(|(id, _)| id == "model") {
            *model = model.split(" · ").next().unwrap_or("").into();
        }
    }
    if width(&join(&fields)) > n {
        let current = width(&join(&fields));
        if let Some((_, path)) = fields.iter_mut().find(|(id, _)| id == "directory") {
            *path = clip(
                path,
                n.saturating_sub(current.saturating_sub(width(path))).max(4),
                "…",
            );
        }
    }
    let text = clip(&join(&fields), n, "…");
    let mut x = 0;
    let mut items = Vec::new();
    for (id, value) in fields.iter().filter(|(_, value)| !value.is_empty()) {
        let cells = width(value).min(width(&text).saturating_sub(x));
        if cells > 0 {
            items.push((id.clone(), x, cells));
        }
        x += width(value) + 3;
    }
    (text, items)
}
