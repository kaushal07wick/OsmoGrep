//! Native startup and plain chat. Rich views use the compatibility renderer.
use std::collections::BTreeMap;

use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::{json, Value};

use super::{Control, Frame, IntroInteraction, Point, Preview, Region, Transcript};
use crate::{
    agent::ModelConfig,
    state::{AgentState, InputMode, LogKind, LogLevel},
};

#[path = "bootstrap/chat.rs"]
mod chat;
#[path = "bootstrap/chrome.rs"]
mod chrome;
#[path = "bootstrap/graphics.rs"]
mod graphics;
#[path = "bootstrap/sessions.rs"]
mod sessions;
use chrome::{clip, fg, input_lines, paper_row, status_layout, website_mark, width, Canvas};
use graphics::marks;

const RESET: &str = "\x1b[0m";

fn editor_notice(text: &str) -> bool {
    matches!(
        text,
        "· Selected input."
            | "· Cleared input."
            | "· Killed input."
            | "· Yanked input."
            | "· Deleted previous word."
    )
}

#[derive(Default)]
pub(super) struct Bootstrap {
    pub(super) artwork: crate::ui::art::Artwork,
    plain: bool,
    paper: Option<((u16, u16, bool), Preview)>,
    mark: Option<((String, bool), Preview)>,
}

pub(super) fn sessions_visible(state: &AgentState) -> bool {
    let ui = &state.ui;
    ui.panel.as_ref().is_some_and(|panel| panel.section == 10)
        && ui.pending_permission.is_none()
        && ui.pending_update.is_none()
        && ui.experience.is_none()
}

pub(super) fn eligible(state: &AgentState) -> bool {
    let ui = &state.ui;
    // shortcut: other surfaces retain the compatibility renderer until their native port is complete.
    let chat = ui.user_turns > 0;
    state.logs.iter().len() <= 128
        && state.logs.iter().all(|log| {
            log.kind == LogKind::Output
                && log.level == LogLevel::Info
                && log.text.len() <= 4096
                && (chat || editor_notice(&log.text))
        })
        && state.plan_items.is_empty()
        && (chat
            || !state
                .conversation
                .messages
                .iter()
                .any(|m| m["role"] == "user"))
        && ui.input_mode == InputMode::AgentText
        && ui.follow_tail
        && ui.transcript_selection.is_none()
        && ui.jump_log.is_none()
        && (!ui.agent_running
            || (chat
                && ui.current_tool.is_none()
                && ui.input.is_empty()
                && ui
                    .run_phase
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c == '_')))
        && (!ui.streaming_active || (chat && ui.streaming_buffer.len() <= 4096))
        && ui.panel.is_none()
        && ui.experience.is_none()
        && ui.pending_update.is_none()
        && ui.pending_permission.is_none()
        && ui.command_items.is_empty()
        && ui.attachments.is_empty()
        && ui.references.is_empty()
        && ui.queued_agent_prompts.is_empty()
        && ui.workspace_status.is_none()
        && (!ui.diff_active || ui.diff_snapshot().is_empty())
        && !state.voice.enabled
        && !state.voice.connected
        && ui
            .copy_notice
            .is_none_or(|(_, at)| at.elapsed().as_secs() >= 3)
        && ui.input.len() <= 32 * 1024
}

fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or("")
}
fn number(v: &Value, key: &str) -> usize {
    v[key].as_u64().unwrap_or(0) as usize
}

fn safe(s: &str) -> bool {
    s.chars().all(|c| {
        (!c.is_control() || matches!(c, '\n' | '\t'))
            && !matches!(
                c,
                '\u{200d}' | '\u{fe0e}' | '\u{fe0f}' | '\u{2028}' | '\u{2029}'
                    | '\u{1f1e6}'..='\u{1f1ff}' | '\u{1f3fb}'..='\u{1f3ff}'
                    | '\u{e0020}'..='\u{e007f}'
            )
    })
}

fn accent_color(accent: &str, light: bool) -> String {
    fg(match (accent, light) {
        ("blue", false) => [95, 175, 255],
        ("green", false) => [70, 190, 120],
        ("violet", false) => [185, 140, 255],
        ("rose", false) => [255, 110, 145],
        ("blue", true) => [20, 105, 210],
        ("green", true) => [20, 135, 80],
        ("violet", true) => [120, 85, 210],
        ("rose", true) => [190, 55, 90],
        (_, true) => [210, 105, 20],
        _ => [235, 155, 105],
    })
}

struct Composer {
    canvas: Canvas,
    cursor: Point,
    pad: usize,
    text_width: usize,
}

fn composer(
    v: &Value,
    w: usize,
    h: usize,
    light: bool,
    accent: &str,
    default_background: bool,
) -> Composer {
    let gutter = usize::from(w >= 40);
    let n = (w - gutter * 2).max(1);
    let pad = if n >= 40 {
        2
    } else if n >= 20 {
        1
    } else {
        0
    };
    let text_width = n.saturating_sub(pad * 2 + 2).max(1);
    let value = text(v, "input").replace('\t', "    ");
    let cursor = number(v, "cursor").min(value.chars().count());
    let (lines, ranges, position) = input_lines(&value, cursor, text_width);
    let visible = lines.len().min((h / 3).clamp(1, 8));
    let vertical = usize::from(h >= 8);
    let composer_height = h.min(visible + vertical * 2);

    let mut canvas = Canvas {
        rows: vec![String::new(); composer_height],
        width: w,
    };
    for y in (0..vertical).chain(composer_height - vertical..composer_height) {
        canvas.put(
            y,
            &paper_row("", n, y, composer_height, light, default_background),
            gutter,
            n,
        );
    }
    let top = position.1.saturating_sub(visible - 1);
    let text_y = vertical;
    for i in 0..visible {
        if text_y + i >= composer_height - vertical {
            break;
        }
        let index = top + i;
        let line = lines.get(index).map(String::as_str).unwrap_or("");
        let start = ranges.get(index).map_or(0, |range| range[0]);
        let mut styled = String::new();
        for (offset, c) in line.chars().enumerate() {
            let selected = v["selection"].as_array().is_some_and(|s| {
                start + offset >= s[0].as_u64().unwrap_or(0) as usize
                    && start + offset < s[1].as_u64().unwrap_or(0) as usize
            });
            if selected {
                styled.push_str("\x1b[7m");
            }
            styled.push(c);
            if selected {
                styled.push_str("\x1b[27m");
            }
        }
        let ink = if light {
            fg([48, 46, 40])
        } else {
            fg([223, 218, 205])
        };
        if value.is_empty() {
            styled = format!(
                "{}Try \"explain this codebase\"{ink}",
                if light {
                    fg([121, 115, 102])
                } else {
                    fg([142, 139, 125])
                }
            );
        }
        let content = format!(
            "{}{accent}{}{ink}{styled}",
            " ".repeat(pad),
            if index == 0 { "❯ " } else { "  " }
        );
        canvas.put(
            text_y + i,
            &paper_row(
                &content,
                n,
                text_y + i,
                composer_height,
                light,
                default_background,
            ),
            gutter,
            n,
        );
    }

    Composer {
        canvas,
        pad,
        text_width,
        cursor: Point {
            x: (gutter + pad + 2 + position.0).min(w - 1) as u16,
            y: (text_y + position.1 - top).min(h - 1) as u16,
        },
    }
}

fn foreground_color(light: bool) -> String {
    if light {
        fg([35, 35, 35])
    } else {
        fg([255, 255, 255])
    }
}

fn finish_rows(canvas: Canvas, light: bool, default_background: bool) -> Vec<String> {
    let w = canvas.width;
    let foreground = foreground_color(light);
    let root = if default_background {
        "\x1b[49m"
    } else if light {
        "\x1b[48;2;250;250;250m"
    } else {
        "\x1b[48;2;0;0;0m"
    };
    let restore = format!("{RESET}{root}{foreground}");
    canvas
        .rows
        .into_iter()
        .map(|row| {
            let row = clip(&row, w, "");
            format!(
                "{root}{foreground}{}{}{RESET}",
                row.replace(RESET, &restore),
                " ".repeat(w.saturating_sub(width(&row)))
            )
        })
        .collect()
}

impl Bootstrap {
    pub(super) fn input_patch(
        &self,
        state: &AgentState,
        size: (u16, u16),
        area: ratatui::layout::Rect,
    ) -> Option<(Vec<String>, Point)> {
        let ui = &state.ui;
        let (w, h) = size;
        if !(20..=1000).contains(&w)
            || !(8..=500).contains(&h)
            || ui.input.len() > 32 * 1024
            || !safe(&ui.input)
        {
            return None;
        }
        let light = state.theme == crate::state::UiTheme::Light;
        let default_background = !self.plain || super::super::terminal::transparent_input();
        let input = json!({
            "input":ui.input,
            "cursor":ui.input.get(..ui.input_cursor)?.chars().count(),
            "selection":state.input_selection().map(|r|[ui.input[..r.start].chars().count(),ui.input[..r.end].chars().count()]),
        });
        let mut patch = composer(
            &input,
            w as usize,
            h as usize,
            light,
            &accent_color(state.accent.as_str(), light),
            default_background,
        );
        if patch.canvas.rows.len() != area.height as usize {
            return None;
        }
        patch.cursor.y += area.y;
        Some((
            finish_rows(patch.canvas, light, default_background),
            patch.cursor,
        ))
    }

    pub(super) fn new(graphics: bool) -> Self {
        Self {
            plain: !graphics,
            ..Self::default()
        }
    }

    pub fn try_render(
        &mut self,
        state: &AgentState,
        model: &ModelConfig,
        id: u64,
        width: u16,
        height: u16,
        intro: &mut IntroInteraction,
    ) -> Result<Option<Frame>, String> {
        if sessions_visible(state) {
            let panel = crate::ui::workbench::view(state).expect("active Sessions panel");
            return Ok(sessions::render(
                &panel,
                id,
                width,
                height,
                state.theme == crate::state::UiTheme::Light,
                state.accent.as_str(),
                state.preferences.reduce_motion,
            ));
        }
        if !eligible(state) {
            return Ok(None);
        }
        let ui = &state.ui;
        let cwd = state
            .repo_root
            .strip_prefix(dirs::home_dir().unwrap_or_default())
            .map(|p| format!("~/{}", p.display()))
            .unwrap_or_else(|_| state.repo_root.display().to_string());
        let value = json!({"id":id,"width":width,"height":height,"cwd":cwd,"model":model.model,"provider":model.provider,
            "theme":state.theme.as_str(),"accent":state.accent.as_str(),"density":state.density.as_str(),
            "transparentInput":super::super::terminal::transparent_input(),
            "input":ui.input,"cursor":ui.input.char_indices().take_while(|(at,_)|*at<ui.input_cursor.min(ui.input.len())).count(),
            "userTurns":ui.user_turns, "elapsed":state.started_at.elapsed().as_millis() as u64,
            "running":ui.agent_running, "phase":ui.run_phase, "streaming":ui.streaming_active,
            "stream":if ui.streaming_active {ui.streaming_buffer.rsplit('\n').next().unwrap_or("")} else {""},
            "runElapsed":ui.run_started_at.map(|t|t.elapsed().as_millis() as u64).unwrap_or(0),
            "logs":state.logs.iter().map(|log|json!({"text":log.text,"level":"Info","kind":"Output"})).collect::<Vec<_>>(),
            "selection":state.input_selection().map(|r|[ui.input[..r.start].chars().count(),ui.input[..r.end].chars().count()]),
            "account":ui.account.as_ref().map(|a|json!({"name":a.name})),
            "statusEntries":super::super::workbench::status_entries(state).into_iter().map(|(id,value)|json!({"id":id,"value":value})).collect::<Vec<_>>(),
            "shortcuts":super::super::keymap::BINDINGS.iter().map(|b|(b.id,super::super::keymap::effective(&state.preferences,b))).collect::<BTreeMap<_,_>>(),
            "introElapsed":intro.started.get_or_insert_with(std::time::Instant::now).elapsed().as_millis() as u64,
            "introScene":(["horizon","interference","life","lorenz"][intro.variant]),"introBright":intro.bright,
            "preferences":{"reduce_motion":state.preferences.reduce_motion,"ambient_art":state.preferences.ambient_art}});
        self.render(&value)
    }

    pub(super) fn render(&mut self, v: &Value) -> Result<Option<Frame>, String> {
        if [
            text(v, "input"),
            text(v, "cwd"),
            text(v, "model"),
            text(v, "provider"),
            text(&v["account"], "name"),
        ]
        .iter()
        .any(|s| !safe(s))
            || v["statusEntries"]
                .as_array()
                .is_some_and(|fields| fields.iter().any(|f| !safe(text(f, "value"))))
        {
            return Ok(None);
        }
        let (w, h) = (
            number(v, "width").clamp(1, 1000),
            number(v, "height").clamp(1, 500),
        );
        let gutter = usize::from(w >= 40);
        let n = (w - gutter * 2).max(1);
        let light = text(v, "theme") == "light";
        let foreground = foreground_color(light);
        let dim = if light {
            fg([95, 95, 95])
        } else {
            fg([145, 145, 145])
        };
        let accent = accent_color(text(v, "accent"), light);
        let mut canvas = Canvas {
            rows: vec![String::new(); h],
            width: w,
        };
        let running = v["running"] == true;
        if running && (h < 24 || n < 40) {
            return Ok(None);
        }
        let hide_header = number(v, "userTurns") >= 2;
        let header_y = if hide_header || h < 15 || text(v, "density") == "compact" {
            0
        } else if text(v, "density") == "spacious" {
            2
        } else {
            1
        };
        let header_height = if hide_header {
            0
        } else if h >= 15 && text(v, "density") != "compact" {
            if text(v, "density") == "spacious" {
                5
            } else {
                4
            }
        } else if h >= 8 {
            2
        } else {
            0
        };
        let header = [
            format!("{foreground}\x1b[1mosmogrep\x1b[22m{RESET}"),
            if !v["account"].is_null() {
                format!("{foreground}{}{RESET}", text(&v["account"], "name"))
            } else {
                format!("{dim}{} · {}{RESET}", text(v, "model"), text(v, "provider"))
            },
            format!("{dim}{}{RESET}", text(v, "cwd")),
        ];
        if header_height >= 4 && n >= 40 {
            let mark = website_mark(light);
            for i in 0..3 {
                canvas.put(
                    header_y + i,
                    &format!("{}  {}", mark[i], header[i]),
                    gutter,
                    n,
                );
            }
        } else if header_height > 0 {
            canvas.put(header_y, &header[0], gutter, n);
            canvas.put(header_y + 1, &header[2], gutter, n);
        }
        let default_background = !self.plain || v["transparentInput"] == true;
        let composer = composer(v, w, h, light, &accent, default_background);
        let pad = composer.pad;
        let composer_height = composer.canvas.rows.len();
        let footer = if h > composer_height + header_height + header_y + 1 {
            2
        } else {
            0
        };
        let composer_y = h.saturating_sub(footer + composer_height);
        let input = Region {
            x: gutter as u16,
            y: composer_y as u16,
            width: n as u16,
            height: composer_height as u16,
        };
        let execution = Region {
            x: gutter as u16,
            y: (header_y + header_height) as u16,
            width: n as u16,
            height: composer_y
                .saturating_sub(header_y + header_height + if running { 4 } else { 1 })
                as u16,
        };
        let mut images = Vec::new();
        let mut native_art = Vec::new();
        let transcript_width = n.saturating_sub(pad * 2).max(1);
        let Some(rows) = chat::rows(v, transcript_width, &foreground, &dim, &accent) else {
            return Ok(None);
        };
        let max_scroll = rows.len().saturating_sub(execution.height as usize);
        let mut line_widths = Vec::new();
        for (i, line) in rows.iter().skip(max_scroll).enumerate() {
            canvas.put(
                execution.y as usize + i,
                line,
                gutter + pad,
                transcript_width,
            );
            line_widths.push(width(line));
        }
        let reduced = v["preferences"]["reduce_motion"] == true;
        if running {
            let y = composer_y - 4;
            let (label, time) = chat::activity(v, reduced);
            let orb = crate::ui::art::Request {
                id: std::process::id().wrapping_mul(128).wrapping_add(125),
                kind: crate::ui::art::Kind::Orb,
                x: (gutter + pad) as u16,
                y: y as u16,
                width: 6,
                height: 3,
                elapsed: number(v, "runElapsed") as u64,
                light,
                reduced,
                scene: Default::default(),
                bright: false,
            };
            let dots = if self.plain {
                Some(self.artwork.orb_rows(&orb))
            } else {
                native_art.push(orb);
                None
            };
            for (i, message) in [
                String::new(),
                format!("{accent}{label}"),
                format!("{dim}{time}"),
            ]
            .iter()
            .enumerate()
            {
                let icon = dots.as_ref().map_or_else(
                    || "      ".to_owned(),
                    |rows| format!("{dim}{}{RESET}", rows[i]),
                );
                canvas.put(
                    y + i,
                    &format!("{icon}  {message}{RESET}"),
                    gutter + pad,
                    transcript_width,
                );
            }
        }
        let elapsed = if reduced {
            10_000
        } else {
            number(v, "introElapsed")
        };
        let mut artwork = None;
        if v["preferences"]["ambient_art"] != false
            && rows.is_empty()
            && !running
            && number(v, "userTurns") == 0
            && text(v, "input").is_empty()
            && n >= 36
            && execution.height >= 16
        {
            let clearance = ((f64::from(execution.height) * 0.15).floor() as usize).clamp(3, 6);
            let rows = 26.min(usize::from(execution.height) - clearance - 1);
            let columns = 56.min(rows * 2).min(n - 6);
            let area = Region {
                x: (gutter + (n - columns) / 2) as u16,
                y: execution.y + (usize::from(execution.height) - clearance - rows) as u16 / 2,
                width: columns as u16,
                height: rows as u16,
            };
            let intro = crate::ui::art::Request {
                id: std::process::id().wrapping_mul(128).wrapping_add(127),
                kind: crate::ui::art::Kind::Intro,
                x: area.x,
                y: area.y,
                width: area.width,
                height: area.height,
                elapsed: elapsed as u64,
                light,
                scene: serde_json::from_value(v["introScene"].clone()).unwrap_or_default(),
                bright: v["introBright"] == true,
                reduced: false,
            };
            if self.plain {
                for (i, line) in self.artwork.intro_rows(&intro).iter().enumerate() {
                    canvas.put(usize::from(area.y) + i, line, usize::from(area.x), columns);
                }
            } else {
                native_art.push(intro);
            }
            artwork = Some(area);
        }
        for (i, row) in composer.canvas.rows.into_iter().enumerate() {
            canvas.rows[composer_y + i] = row;
        }
        let mut controls = Vec::new();
        if footer > 0 {
            let sessions = text(&v["shortcuts"], "agents");
            let sessions = if sessions.is_empty() {
                "super+left"
            } else {
                sessions
            };
            let sessions = sessions
                .replace("super+left", "⌘←")
                .replace("shift+left", "shift+←");
            let fallback = text(&v["shortcuts"], "sessions-fallback");
            let fallback = if fallback.is_empty() {
                "ctrl+s"
            } else {
                fallback
            };
            let show_hints = !running
                && number(v, "elapsed") >= 120_000
                && v["logs"].as_array().is_some_and(|logs| {
                    logs.iter()
                        .any(|log| text(log, "text").starts_with("USER|"))
                });
            let status_y = h - if show_hints { 2 } else { 1 };
            if show_hints {
                let keys = v["shortcuts"]["keymap"]
                    .as_str()
                    .unwrap_or("f8")
                    .to_uppercase();
                canvas.put(
                    h - 1,
                    &format!(
                        "{}{dim}{sessions} / {fallback} sessions · {keys} shortcuts{RESET}",
                        " ".repeat(pad)
                    ),
                    gutter,
                    n,
                );
            }
            let right = if running {
                let queue = v["shortcuts"]["queue"].as_str().unwrap_or("tab");
                format!("{dim}{queue} queue{RESET}")
            } else {
                let hint = if sessions == "⌘←" {
                    if n >= 90 {
                        format!("⌘← / {fallback}")
                    } else {
                        fallback.into()
                    }
                } else {
                    sessions
                };
                format!("{dim}{hint} sessions{RESET}")
            };
            let reserve = if n >= 60 { width(&right) + 3 } else { 0 };
            let provider = text(v, "provider").to_lowercase();
            let mark = if self.plain {
                None
            } else {
                marks().get(&provider)
            };
            let (left, items) = status_layout(
                v,
                n.saturating_sub(pad * 2 + reserve).max(1),
                mark.is_some(),
            );
            let left = format!("{dim}{left}{RESET}");
            canvas.put(
                status_y,
                &format!("{}{left}", " ".repeat(pad)),
                gutter,
                n.saturating_sub(pad).max(1),
            );
            for (id, x, cells) in &items {
                if matches!(id.as_str(), "model" | "provider") {
                    controls.push(Control {
                        id: id.clone(),
                        index: None,
                        label: None,
                        area: Region {
                            x: (gutter + pad + x) as u16,
                            y: (status_y) as u16,
                            width: *cells as u16,
                            height: 1,
                        },
                    });
                }
            }
            if let (Some(mark), Some((_, x, cells))) =
                (mark, items.iter().find(|(id, _, _)| id == "provider"))
            {
                if *cells >= 2 {
                    let key = (provider, light);
                    if self.mark.as_ref().is_none_or(|(cached, _)| *cached != key) {
                        let png = STANDARD
                            .decode(if light { &mark.light } else { &mark.dark })
                            .map_err(|e| e.to_string())?;
                        let id = std::process::id().wrapping_mul(128).wrapping_add(124);
                        self.mark = Some((
                            key,
                            Preview {
                                id,
                                x: 0,
                                y: 0,
                                sequence: crate::ui::art::kitty_graphic(&png, id, 2, 1)
                                    .replacen("a=T,", "a=t,", 1)
                                    .into(),
                                placement: Some(format!(
                                    "\x1b_Ga=p,i={id},p=1,c=2,r=1,C=1,q=2;\x1b\\"
                                )),
                            },
                        ));
                    }
                    let mut image = self.mark.as_ref().unwrap().1.clone();
                    image.x = (gutter + pad + x) as u16;
                    image.y = (status_y) as u16;
                    images.push(image);
                }
            }
            if reserve > 0 {
                canvas.rows[status_y].push_str(
                    &" ".repeat(
                        n.saturating_sub(pad * 2 + width(&left) + width(&right))
                            .max(1),
                    ),
                );
                canvas.rows[status_y].push_str(&right);
            }
        }
        if self.plain || v["transparentInput"] == true {
            self.paper = None;
        } else {
            images.insert(0, self.paper(&input, light)?);
        }
        let rows = finish_rows(canvas, light, default_background);
        Ok(Some(Frame {
            id: number(v, "id") as u64,
            rows,
            input,
            editor_width: composer.text_width as u16,
            animate: running || artwork.is_some() && !reduced,
            animation_interval_ms: if artwork.is_some() && elapsed >= 10_000 {
                Some(125)
            } else {
                None
            },
            artwork,
            native_art,
            paper_light: None,
            cursor: Point {
                x: composer.cursor.x,
                y: composer.cursor.y + composer_y as u16,
            },
            cursor_visible: None,
            images,
            controls,
            transcript: Some(Transcript {
                area: Region {
                    x: (gutter + pad) as u16,
                    y: execution.y,
                    width: transcript_width as u16,
                    height: execution.height,
                },
                start: max_scroll,
                max_scroll,
                line_widths,
                scrollbar: None,
            }),
            panel_scroll: None,
            workspace_scroll: None,
            jumped_log: None,
            selection_text: String::new(),
            execution,
        }))
    }
}

#[cfg(test)]
#[path = "bootstrap/tests.rs"]
mod tests;
