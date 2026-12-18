use std::path::PathBuf;

use crate::providers::jsonl_flow::{JsonlDirectoryStore, JsonlFlavor};
use crate::store::AgentStore;

pub fn default_sessions_dir() -> Option<PathBuf> {
    if let Ok(dir) = std::env::var("PI_CODING_AGENT_SESSION_DIR") {
        return Some(PathBuf::from(dir));
    }
    if let Ok(agent) = std::env::var("PI_AGENT_DIR") {
        return Some(PathBuf::from(agent).join("sessions"));
    }
    directories::UserDirs::new().map(|u| u.home_dir().join(".pi/agent/sessions"))
}

pub fn open(root: PathBuf) -> Box<dyn AgentStore> {
    Box::new(JsonlDirectoryStore::new("pi", JsonlFlavor::Pi, root))
}