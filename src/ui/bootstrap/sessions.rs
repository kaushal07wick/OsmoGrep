//! The Sessions surface replaces the whole chat. It needs no transcript snapshot,
//! artwork or renderer process, even while another agent is sending updates.
use super::{
    accent_color,
    chrome::{bg, clip, fg, width},
    safe, Control, Frame, Point, Region, RESET,
};
use crate::ui::workbench::PanelView;

const BOLD: &str = "\x1b[1m";
const FILTERS: [&str; 5] = ["All", "Needs you", "Working", "Ready", "Inactive"];

// Use the compatibility renderer for terminal escapes and complex graphemes.
fn single_line(text: &str) -> bool {
    safe(text) && !text.contains(['\n', '\t'])
}

fn padded(text: &str, cells: usize) -> String {
    let text = clip(text, cells, "…");
    let spaces = cells.saturating_sub(width(&text));
    format!("{text}{:spaces$}", "")
}

pub(super) fn render(
    panel: &PanelView,
    id: u64,
    w: u16,
    h: u16,
    light: bool,
    accent: &str,
    reduced: bool,
) -> Option<Frame> {
    if w == 0 || h == 0 || !single_line(&panel.query) || !single_line(&panel.notice) {
        return None;
    }
    let accent = accent_color(accent, light);
    let (root, ink, dim, selection) = if light {
        (
            bg([250; 3]),
            fg([35, 35, 32]),
            fg([113, 109, 101]),
            bg([232, 226, 216]),
        )
    } else {
        (
            bg([0; 3]),
            fg([226, 222, 211]),
            fg([126, 122, 113]),
            bg([29, 27, 23]),
        )
    };
    let (cols, height) = (usize::from(w), usize::from(h));
    let margin = match cols {
        0..30 => 0,
        30..70 => 2,
        _ => 4,
    };
    let inner = cols - 2 * margin;
    let top = if height >= 18 { 2 } else { 0 };
    let search = (height - 1).min(top + if height >= 10 { 4 } else { 1 });
    let body = height.min(search + 2);
    let footer_rows = match height {
        0..10 => 1,
        10..18 => 3,
        _ => 5,
    };
    let capacity = height.saturating_sub(body + footer_rows + usize::from(height >= 18));
    let mut rows = vec![format!("{root}{:cols$}{RESET}", ""); height];
    let mut controls = Vec::new();
    let space = " ".repeat(margin);
    let mut put = |y: usize, text: String, active: bool| {
        if let Some(row) = rows.get_mut(y) {
            let background = if active { &selection } else { &root };
            let content = padded(&text, inner).replace(RESET, &format!("{RESET}{background}{ink}"));
            *row = format!("{root}{space}{background}{ink}{content}{RESET}{root}{space}{RESET}");
        }
    };
    put(
        top,
        format!("{accent}⠿ {RESET}{BOLD}Sessions{RESET}{dim}  /  OsmoGrep"),
        false,
    );
    if height >= 10 {
        let tabs = FILTERS
            .iter()
            .enumerate()
            .map(|(i, label)| {
                let tone = if i == panel.center_filter {
                    format!("{accent}{BOLD}")
                } else {
                    dim.clone()
                };
                let count = panel.counts.get(i).copied().unwrap_or(0);
                format!("{tone}{label} {count}{RESET}")
            })
            .collect::<Vec<_>>()
            .join(&format!("{dim}   "));
        put(top + 2, tabs, false);
    }
    let label = if panel.editing {
        format!("{accent}{}  ", panel.edit_label)
    } else {
        format!("{dim}/ ")
    };
    let query = if panel.query.is_empty() {
        let hint = match (panel.editing, panel.edit_label.as_str()) {
            (false, _) => "Search tasks, models, and projects",
            (true, "Name") => "Name this conversation",
            _ => "Write to this collaborator",
        };
        format!("{dim}{hint}")
    } else {
        panel.query.clone()
    };
    put(search, format!("{label}{ink}{query}{RESET}"), false);

    let cursor = if panel.previewing {
        let start = panel
            .preview
            .len()
            .saturating_sub(capacity)
            .saturating_sub(panel.preview_offset);
        for (i, line) in panel.preview.iter().skip(start).take(capacity).enumerate() {
            if !single_line(line) {
                return None;
            }
            put(body + i, format!("{ink}{}", clip(line, inner, "…")), false);
        }
        if panel.preview.is_empty() {
            put(
                body,
                format!("{dim}No saved output yet. This snapshot refreshes every second."),
                false,
            );
        }
        if height >= 3 {
            put(height - 3, format!("{dim}{}", panel.notice), false);
        }
        if height >= 2 {
            put(
                height - 2,
                format!("{dim}↑/↓ scroll · home/end · F3 fork · F4 message · esc sessions"),
                false,
            );
        }
        Point { x: 0, y: 0 }
    } else {
        let project = match inner {
            0..72 => 0,
            72..100 => 18,
            _ => 24,
        };
        let status = if inner >= 48 { 18 } else { 0 };
        let title = inner.saturating_sub(project + status + 5).max(1);
        if project > 0 && body > search + 1 {
            put(
                body - 1,
                format!(
                    "{dim}    {:title$}  {:project$}UPDATED",
                    "RECENT SESSIONS", "PROJECT"
                ),
                false,
            );
        }
        let at = panel.selected.min(panel.rows.len().saturating_sub(1));
        let start = at
            .saturating_sub(capacity / 2)
            .min(panel.rows.len().saturating_sub(capacity));
        let phase = if reduced {
            4
        } else {
            (panel.elapsed / 55).min(4) as usize
        };
        for (i, r) in panel.rows.iter().skip(start).take(capacity).enumerate() {
            let group = r.group.as_deref().unwrap_or("This workspace");
            if ![&r.label, group, &r.value].into_iter().all(single_line) {
                return None;
            }
            let active = start + i == at;
            let tag = r.tag.as_deref().unwrap_or("");
            let marker = if active {
                ["○", "◔", "◑", "◕", "●"][phase]
            } else if tag == "working" {
                "●"
            } else {
                "○"
            };
            let tone = match tag {
                _ if active => &accent,
                "needs_you" | "error" => &accent,
                "working" => "\x1b[38;2;123;173;137m",
                _ => &dim,
            };
            let prefix = if active {
                format!("{accent}› ")
            } else {
                format!("{dim}  ")
            };
            let name = clip(&r.label, title, "…");
            let style = if active { BOLD } else { &ink };
            let mut line = format!("{prefix}{tone}{marker} {style}{name}{RESET}");
            if status > 0 {
                line.push_str(&" ".repeat(title.saturating_sub(width(&name)) + 2));
                if project > 0 {
                    let part = group
                        .rsplit('/')
                        .find(|v| !v.is_empty())
                        .unwrap_or("workspace");
                    line.push_str(&dim);
                    line.push_str(&padded(&clip(part, project - 2, "…"), project));
                }
                let mut value = r.value.replace('_', " ");
                if ["needs you", "working", "ready", "inactive"]
                    .iter()
                    .any(|prefix| value.starts_with(prefix))
                {
                    value[..1].make_ascii_uppercase();
                }
                line.push_str(if active { &ink } else { &dim });
                line.push_str(&clip(&value, status, "…"));
            }
            put(body + i, line, active);
            controls.push(Control {
                id: "choice".into(),
                index: Some(start + i),
                label: Some(r.id.as_ref().unwrap_or(&r.label).clone()),
                area: Region {
                    x: margin as u16,
                    y: (body + i) as u16,
                    width: inner as u16,
                    height: 1,
                },
            });
        }
        if panel.rows.is_empty() && capacity > 0 {
            let empty = if panel.query.is_empty() {
                "No sessions yet. Ctrl+N starts a conversation here."
            } else {
                "No matching sessions."
            };
            put(body, format!("{dim}{empty}"), false);
        }
        if height >= 18 {
            let detail = panel
                .rows
                .get(at)
                .map(|r| {
                    r.description
                        .split(" · ")
                        .take(2)
                        .collect::<Vec<_>>()
                        .join(" · ")
                })
                .unwrap_or_else(|| panel.notice.clone());
            if !single_line(&detail) {
                return None;
            }
            put(height - footer_rows, format!("{dim}{detail}"), false);
            put(
                height - footer_rows + 1,
                format!("{dim}{}", panel.notice),
                false,
            );
        }
        let legend = match (panel.editing,panel.edit_label.as_str()) {
            (true,"Name") => "enter save · esc cancel",
            (true,_) => "enter send · esc cancel",
            _ if inner>=95 => "←/→ filter · enter open · F1 preview · ctrl+n new · ctrl+r rename · F3 fork · F4 message · F5 pin · esc back",
            _ => "←/→ filter · enter open · ctrl+n new · ctrl+r rename · esc back",
        };
        put(
            height - if height >= 10 { 2 } else { 1 },
            format!("{dim}{legend}"),
            false,
        );
        Point {
            x: (margin + width(&label) + width(&panel.query)).min(cols - 1) as u16,
            y: search as u16,
        }
    };
    let empty = || Region {
        x: 0,
        y: 0,
        width: w,
        height: 0,
    };
    Some(Frame {
        id,
        rows,
        input: empty(),
        execution: empty(),
        editor_width: w.saturating_sub(8).max(1),
        animate: !reduced && !panel.previewing && panel.elapsed < 240,
        animation_interval_ms: None,
        artwork: None,
        native_art: vec![],
        paper_light: None,
        cursor,
        cursor_visible: Some(!panel.previewing),
        images: vec![],
        controls,
        transcript: None,
        panel_scroll: None,
        workspace_scroll: None,
        jumped_log: None,
        selection_text: String::new(),
    })
}
