use std::path::PathBuf;

use crate::providers::jsonl_flow::{JsonlDirectoryStore, JsonlFlavor};
use crate::store::AgentStore;

pub fn default_sessions_dir() -> Option<PathBuf> {
    directories::UserDirs::new().map(|u| u.home_dir().join(".codex/sessions"))
}

pub fn open(root: PathBuf) -> Box<dyn AgentStore> {
    Box::new(JsonlDirectoryStore::new("codex", JsonlFlavor::Codex, root))
}