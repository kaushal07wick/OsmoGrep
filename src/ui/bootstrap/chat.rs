//! Plain transcript rows. Hand off entire frames with rich text or wrapping to the
//! compatibility renderer so links, selection and copy targets stay in sync.
use super::{chrome::width, editor_notice, number, safe, text, RESET};
use crate::ui::helper::elapsed_text;
use serde_json::Value;

fn plain(line: &str) -> bool {
    if !safe(line) || line.contains(['\n', '\t', '/', '\\', '@']) {
        return false;
    }
    // Dotted words can be filenames. The link recognizer lives in the full renderer.
    !line
        .split('.')
        .skip(1)
        .any(|tail| tail.starts_with(|c: char| c.is_alphanumeric() || c == '_'))
}

fn prose(line: &str) -> bool {
    plain(line)
        && !line.is_empty()
        && line.trim() == line
        && !line.contains(['*', '#', '[', ']', '<', '>', '|', '~', '&', '\x60'])
        && !line.starts_with(['+', '-', '=', '●', '└'])
        && !line.starts_with(|c: char| c.is_ascii_digit())
        && line.match_indices('_').all(|(i, _)| {
            line[..i].ends_with(char::is_alphanumeric)
                && line[i + 1..].starts_with(char::is_alphanumeric)
        })
}

pub(super) fn rows(
    v: &Value,
    cells: usize,
    fg: &str,
    dim: &str,
    accent: &str,
) -> Option<Vec<String>> {
    let mut rows = Vec::new();
    let prose_row = |line: &str| {
        format!(
            "{fg}{line}{RESET}{}",
            " ".repeat(cells.saturating_sub(width(line)))
        )
    };
    let mut paragraph = 0;
    let mut prompt = false;
    for log in v["logs"].as_array().into_iter().flatten() {
        let line = text(log, "text");
        if editor_notice(line) {
            paragraph = 0;
            rows.push(format!("{dim}{line}{RESET}"));
        } else if let Some(input) = line.strip_prefix("USER|") {
            if !plain(input) || input.trim() != input || input.starts_with(['/', '!']) {
                return None;
            }
            prompt = true;
            paragraph = 0;
            rows.push(String::new());
            rows.push(format!(
                "{accent}❯ {RESET}{fg}\x1b[1m{input}\x1b[22m{RESET}"
            ));
            rows.push(String::new());
        } else if let Some(duration) = line.strip_prefix("· Finished in ") {
            let seconds = duration.strip_suffix('s')?.parse::<f64>().ok()?;
            if !seconds.is_finite() || seconds < 0.0 {
                return None;
            }
            let elapsed = elapsed_text((seconds * 1000.) as u64, true);
            let time = format!("{elapsed} elapsed");
            let done = if cells >= time.len() + 7 {
                format!("Done{:>space$}", time, space = cells - 4)
            } else {
                format!("Done · {elapsed}")
            };
            paragraph = 0;
            rows.push(String::new());
            rows.push(format!("{dim}{done}{RESET}"));
        } else {
            paragraph += 1;
            if !prompt || paragraph > 32 || line.starts_with("· ") || !prose(line) {
                return None;
            }
            // The Markdown renderer pads prose rows to the full selection width.
            rows.push(prose_row(line));
        }
    }
    if v["streaming"] == true {
        let tail = format!("{}▍", text(v, "stream"));
        if !prompt || !prose(&tail) {
            return None;
        }
        rows.push(prose_row(&tail));
    }
    rows.iter().all(|row| width(row) <= cells).then_some(rows)
}

pub(super) fn activity(v: &Value, reduced: bool) -> (String, String) {
    let elapsed = number(v, "runElapsed");
    let label = match text(v, "phase") {
        "starting" => "Preparing context".to_string(),
        "thinking" => {
            let labels = [
                "Thinking",
                "Working through your request",
                "Considering the next step",
                "Connecting the pieces",
            ];
            labels[if reduced {
                0
            } else {
                elapsed / 6000 % labels.len()
            }]
            .to_string()
        }
        phase => phase.replace('_', " "),
    };
    (
        label,
        format!(
            "{} elapsed · esc interrupt",
            elapsed_text(elapsed as u64, false)
        ),
    )
}
