// src/tools/read.rs

use serde_json::{json, Value};
use std::fs;

use super::{Tool, ToolResult, ToolSafety};

pub struct Read;

const DEFAULT_READ_CHAR_LIMIT: usize = 20 * 1024;
const DEFAULT_READ_LINE_LIMIT: usize = 200;

impl Tool for Read {
    fn name(&self) -> &'static str {
        "read_file"
    }

    fn schema(&self) -> Value {
        json!({
            "type": "function",
            "name": "read_file",
            "description": "Read a file, defaulting to 200 lines. Set offset and limit for a specific range, or search first to locate relevant code. Continue partial reads with next_offset and next_column (a UTF-8 byte position within that line).",
            "parameters": {
                "type": "object",
                "properties": {
                    "path":   { "type": "string" },
                    "offset": { "type": "integer", "minimum": 0, "description": "Zero-based line offset" },
                    "limit":  { "type": "integer", "minimum": 1, "description": "Requested lines; defaults to 200. The byte budget can produce a smaller page." },
                    "column": { "type": "integer", "minimum": 0, "description": "UTF-8 byte position within the first requested line; use next_column from the previous result" }
                },
                "required": ["path"],
                "additionalProperties": false
            }
        })
    }

    fn safety(&self) -> ToolSafety {
        ToolSafety::Safe
    }

    fn call(&self, args: Value) -> ToolResult {
        let path = args
            .get("path")
            .and_then(Value::as_str)
            .ok_or("missing path")?;

        let offset = args.get("offset").and_then(Value::as_u64).unwrap_or(0) as usize;

        let column = args.get("column").and_then(Value::as_u64).unwrap_or(0) as usize;
        let limit = args
            .get("limit")
            .and_then(Value::as_u64)
            .map(|v| v as usize);
        if limit == Some(0) {
            return Err("limit must be at least 1".into());
        }

        use std::io::Read;
        let mut content = String::new();
        fs::File::open(path)
            .map_err(|e| e.to_string())?
            .take(20 * 1024 * 1024 + 1)
            .read_to_string(&mut content)
            .map_err(|e| e.to_string())?;
        if content.len() > 20 * 1024 * 1024 {
            return Err(
                "File exceeds the 20 MiB read budget; use search or a scoped shell read".into(),
            );
        }
        let sha256 = crate::file_guard::digest(content.as_bytes());
        let lines: Vec<&str> = content.lines().collect();

        if offset >= lines.len() {
            return Ok(json!({
                "text": "",
                "sha256": sha256,
                "lines": 0,
                "total_lines": lines.len(),
                "truncated": false,
                "next_offset": null, "next_column": null
            }));
        }

        if column > lines[offset].len() || !lines[offset].is_char_boundary(column) {
            return Err("column must be a UTF-8 byte boundary within the requested line".into());
        }
        let requested_end = offset.saturating_add(limit.unwrap_or(DEFAULT_READ_LINE_LIMIT));
        let end = requested_end.min(lines.len());
        let (text, returned_lines, next_column, char_truncated) =
            budget_lines(&lines, offset, end, column, DEFAULT_READ_CHAR_LIMIT);
        let next_offset = offset + returned_lines;
        let has_more = next_offset < lines.len();

        Ok(json!({
            "text": text,
            "sha256": sha256,
            "lines": returned_lines + usize::from(next_column > 0),
            "total_lines": lines.len(),
            "truncated": char_truncated || has_more,
            "next_offset": if has_more { json!(next_offset) } else { json!(null) },
            "next_column": if has_more { json!(next_column) } else { json!(null) }
        }))
    }
}

fn budget_lines(
    lines: &[&str],
    offset: usize,
    end: usize,
    column: usize,
    max_chars: usize,
) -> (String, usize, usize, bool) {
    let mut out = String::new();
    let mut returned = 0usize;
    let mut truncated = false;

    for (index, line) in lines[offset..end].iter().enumerate() {
        let column = if index == 0 { column } else { 0 };
        let line = &line[column..];
        let separator = if returned == 0 { 0 } else { 1 };
        let next_len = out.len() + separator + line.len();
        if next_len > max_chars {
            truncated = true;
            if returned == 0 {
                out = take_chars(line, max_chars);
                let next_column = column + out.len();
                return (out, 0, next_column, true);
            }
            break;
        }
        if returned > 0 {
            out.push('\n');
        }
        out.push_str(line);
        returned += 1;
    }

    (out, returned, 0, truncated || end < lines.len())
}

fn take_chars(text: &str, max_bytes: usize) -> String {
    let mut out = String::new();
    for ch in text.chars() {
        if out.len() + ch.len_utf8() > max_bytes {
            break;
        }
        out.push(ch);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    #[test]
    fn caps_large_read_file_output() {
        let path = temp_path("large-read");
        fs::write(&path, "x".repeat(DEFAULT_READ_CHAR_LIMIT + 128)).unwrap();

        let result = Read
            .call(json!({ "path": path.display().to_string() }))
            .unwrap();

        assert!(
            result.get("text").and_then(Value::as_str).unwrap().len() <= DEFAULT_READ_CHAR_LIMIT
        );
        assert_eq!(result.get("truncated").and_then(Value::as_bool), Some(true));
        assert_eq!(result["next_offset"], 0);
        assert_eq!(result["next_column"], DEFAULT_READ_CHAR_LIMIT);
        let rest = Read
            .call(
                json!({"path":path,"offset":result["next_offset"],"column":result["next_column"]}),
            )
            .unwrap();
        assert_eq!(rest["text"].as_str().unwrap(), "x".repeat(128));
        assert!(rest["next_offset"].is_null());
        let _ = fs::remove_file(path);
    }

    #[test]
    fn returns_next_offset_for_partial_line_reads() {
        let path = temp_path("line-read");
        fs::write(&path, "one\ntwo\nthree\nfour\n").unwrap();

        let result = Read
            .call(json!({ "path": path.display().to_string(), "offset": 1, "limit": 2 }))
            .unwrap();

        assert_eq!(
            result.get("text").and_then(Value::as_str),
            Some("two\nthree")
        );
        assert_eq!(result.get("lines").and_then(Value::as_u64), Some(2));
        assert_eq!(result.get("total_lines").and_then(Value::as_u64), Some(4));
        assert_eq!(result.get("truncated").and_then(Value::as_bool), Some(true));
        assert_eq!(result.get("next_offset").and_then(Value::as_u64), Some(3));
        let _ = fs::remove_file(path);
    }

    #[test]
    fn default_pages_reconstruct_the_file_and_explicit_larger_reads_still_work() {
        let path = temp_path("paged-read");
        let expected = (0..1000)
            .map(|n| format!("value_{n} = {n}"))
            .collect::<Vec<_>>()
            .join("\n");
        fs::write(&path, &expected).unwrap();
        let first = Read.call(json!({"path":path})).unwrap();
        assert_eq!(first["lines"], 200);
        assert_eq!(first["next_offset"], 200);
        assert_eq!(first["next_column"], 0);
        let large = Read.call(json!({"path":path,"limit":500})).unwrap();
        assert_eq!(large["lines"], 500);
        let mut pages = vec![first["text"].as_str().unwrap().to_string()];
        let mut next = first;
        while !next["next_offset"].is_null() {
            next = Read
                .call(
                    json!({"path":path,"offset":next["next_offset"],"column":next["next_column"]}),
                )
                .unwrap();
            pages.push(next["text"].as_str().unwrap().to_string());
        }
        assert_eq!(pages.join("\n"), expected);
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn keeps_leading_empty_lines_and_rejects_zero_limits_at_eof() {
        let path = temp_path("blank-read");
        fs::write(&path, "\n\nrow\n").unwrap();
        assert_eq!(Read.call(json!({"path":path})).unwrap()["text"], "\n\nrow");
        assert!(Read
            .call(json!({"path":path,"offset":100,"limit":0}))
            .is_err());
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn long_unicode_lines_continue_without_losing_bytes_and_large_limits_do_not_overflow() {
        let path = temp_path("unicode-read");
        let expected = format!("{}\nlast", "🦀".repeat(6000));
        fs::write(&path, &expected).unwrap();
        let first = Read.call(json!({"path":path})).unwrap();
        let second = Read
            .call(json!({"path":path,"offset":first["next_offset"],"column":first["next_column"]}))
            .unwrap();
        assert_eq!(
            format!(
                "{}{}",
                first["text"].as_str().unwrap(),
                second["text"].as_str().unwrap()
            ),
            expected
        );
        assert!(second["next_offset"].is_null());
        assert!(Read.call(json!({"path":path,"column":1})).is_err());
        let last = Read
            .call(json!({"path":path,"offset":1,"limit":u64::MAX}))
            .unwrap();
        assert_eq!(last["text"], "last");
        fs::remove_file(path).unwrap();
    }

    fn temp_path(prefix: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("{prefix}-{}.txt", Uuid::new_v4()))
    }
}
