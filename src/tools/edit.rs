// src/tools/edit.rs

use serde_json::{json, Value};
use std::fs;

use super::{Tool, ToolResult, ToolSafety};

pub struct Edit;

impl Tool for Edit {
    fn name(&self) -> &'static str {
        "edit_file"
    }

    fn schema(&self) -> Value {
        json!({
            "type": "function",
            "name": "edit_file",
            "description": "Edit a file by replacing text (first occurrence or all)",
            "parameters": {
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "Workspace file to edit; read it first." },
                    "old": { "type": "string", "description": "Exact nonempty text from the current file. It must occur once unless all_occ is true." },
                    "new": { "type": "string", "description": "Text that replaces exactly the old span. Use full file content here only when old is the full file." },
                    "all_occ": { "type": "boolean", "description": "Replace every matching old span; defaults to false." }
                },
                "required": ["path", "old", "new"],
                "additionalProperties": false
            }
        })
    }

    fn safety(&self) -> ToolSafety {
        ToolSafety::Dangerous
    }

    fn call(&self, args: Value) -> ToolResult {
        let path = args
            .get("path")
            .and_then(Value::as_str)
            .ok_or("missing path")?;
        let old = args
            .get("old")
            .and_then(Value::as_str)
            .ok_or("missing old")?;
        let new = args
            .get("new")
            .and_then(Value::as_str)
            .ok_or("missing new")?;
        if old == new {
            return Err("old and new are identical; no file was changed. Use a replacement that changes the current source, or finish without editing if the task is already satisfied.".into());
        }
        let all = args
            .get("all_occ")
            .and_then(Value::as_bool)
            .unwrap_or(false);

        let pre_hook = crate::hooks::run_hook("pre_edit", &[("path", path)])
            .ok()
            .flatten();
        let src = fs::read_to_string(path).map_err(|e| e.to_string())?;

        if !src.contains(old) {
            return Err("old string not found".into());
        }
        if old.is_empty() || (!all && src.matches(old).count() != 1) {
            return Err(
                "Edit must match one unique nonempty string; provide more context or all_occ=true"
                    .into(),
            );
        }

        let updated = if all {
            src.replace(old, new)
        } else {
            src.replacen(old, new, 1)
        };

        crate::file_guard::replace(
            std::path::Path::new(path),
            Some(src.as_bytes()),
            updated.as_bytes(),
        )?;
        let root = crate::tools::repo_root()?;
        let verification_stale = crate::verification::mark_workspace_edited(&root, [path]);
        let post_hook = crate::hooks::run_hook("post_edit", &[("path", path)])
            .ok()
            .flatten();

        Ok(json!({
            "path": path,
            "mode": if all { "all" } else { "first" },
            "before": src,
            "after": updated,
            "pre_hook": pre_hook,
            "post_hook": post_hook,
            "verification_stale": crate::verification::staleness_to_json(&verification_stale)
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identical_replacement_does_not_write_or_invalidate_verification() {
        let root = std::env::temp_dir().join(format!("no-op-edit-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&root).unwrap();
        let path = root.join("source.py");
        fs::write(&path, "value = 1\n").unwrap();
        let before = fs::metadata(&path).unwrap().modified().unwrap();
        let result = Edit.call(json!({"path":path,"old":"value = 1","new":"value = 1"}));
        assert!(result.unwrap_err().contains("identical"));
        assert_eq!(fs::read_to_string(&path).unwrap(), "value = 1\n");
        assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), before);
        assert_eq!(fs::read_dir(&root).unwrap().count(), 1);
        fs::remove_dir_all(root).unwrap();
    }
}
