pub mod graph;
pub mod indexer;
pub mod runtime;
pub enum ContextEvent {
    Started(Option<String>),
    Finished,
    Error(String),
}

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::Sender;
use std::thread;

use crate::context::indexer::load_or_build;

fn git_branch(repo_root: &Path) -> Option<String> {
    let out = Command::new("git")
        .args(["rev-parse", "--abbrev-ref", "HEAD"])
        .current_dir(repo_root)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    String::from_utf8(out.stdout)
        .ok()
        .map(|s| s.trim().to_string())
}

pub fn spawn_indexer(root: PathBuf, tx: Sender<ContextEvent>) {
    thread::spawn(move || {
        let _ = tx.send(ContextEvent::Started(git_branch(&root)));

        let result = std::panic::catch_unwind(|| load_or_build(&root));

        match result {
            Ok(Ok(_)) => {
                let _ = tx.send(ContextEvent::Finished);
            }
            Ok(Err(error)) => {
                let _ = tx.send(ContextEvent::Error(error));
            }
            Err(_) => {
                let _ = tx.send(ContextEvent::Error("context indexing panicked".into()));
            }
        }
    });
}
