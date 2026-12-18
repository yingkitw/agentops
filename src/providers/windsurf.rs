use std::path::PathBuf;

use crate::providers::vscode_chatdata::{app_support_workspace_storage, VsCodeChatdataStore};
use crate::store::AgentStore;

pub fn default_workspace_storage() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("WINDSURF_WORKSPACE_STORAGE") {
        return Some(PathBuf::from(p));
    }
    app_support_workspace_storage("Windsurf")
}

pub fn open(root: PathBuf) -> Box<dyn AgentStore> {
    Box::new(VsCodeChatdataStore::new("windsurf", root))
}