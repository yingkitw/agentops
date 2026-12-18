use std::path::PathBuf;

use crate::providers::jsonl_flow::{JsonlDirectoryStore, JsonlFlavor};
use crate::store::AgentStore;

pub fn default_projects_dir() -> Option<PathBuf> {
    if let Ok(dir) = std::env::var("CLAUDE_CONFIG_DIR") {
        return Some(PathBuf::from(dir).join("projects"));
    }
    directories::UserDirs::new().map(|u| u.home_dir().join(".claude/projects"))
}

pub fn open(root: PathBuf) -> Box<dyn AgentStore> {
    Box::new(JsonlDirectoryStore::new(
        "claude-code",
        JsonlFlavor::ClaudeCode,
        root,
    ))
}