use std::path::{Path, PathBuf};

use crate::detect::{self, StoreRef};
use crate::error::{AgentOpsError, Result};
use crate::model::{FlowGraph, SessionMeta};
use crate::providers::{
    cursor_cli::CursorCliStore, cursor_desktop::CursorDesktopStore,
    cursor_transcript::CursorTranscriptStore, langgraph::LangGraphStore,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, clap::ValueEnum)]
pub enum SourceKind {
    Auto,
    #[value(name = "cursor-desktop")]
    CursorDesktop,
    #[value(name = "cursor-transcript")]
    CursorTranscript,
    #[value(name = "cursor-cli")]
    CursorCli,
    Langgraph,
}

impl SourceKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::CursorDesktop => "cursor-desktop",
            Self::CursorTranscript => "cursor-transcript",
            Self::CursorCli => "cursor-cli",
            Self::Langgraph => "langgraph",
        }
    }
}

pub trait AgentStore: Send {
    fn source_id(&self) -> &'static str;
    fn list_sessions(&self) -> Result<Vec<SessionMeta>>;
    fn load_flow(&self, session_id: &str) -> Result<FlowGraph>;
}

pub fn open_store(source: SourceKind, path: Option<&Path>) -> Result<Box<dyn AgentStore>> {
    match source {
        SourceKind::CursorDesktop => {
            let path = path
                .map(PathBuf::from)
                .or_else(detect::cursor_global_db)
                .ok_or_else(|| AgentOpsError::msg("cursor-desktop path not found"))?;
            Ok(Box::new(CursorDesktopStore::open(path)?))
        }
        SourceKind::CursorTranscript => {
            let path = path.map(PathBuf::from).or_else(|| {
                detect::cursor_transcript_roots()
                    .into_iter()
                    .find(|p| p.is_dir())
            });
            let path = path.ok_or_else(|| AgentOpsError::msg("cursor-transcript root not found"))?;
            Ok(Box::new(CursorTranscriptStore::open(path)?))
        }
        SourceKind::CursorCli => {
            let path = path
                .map(PathBuf::from)
                .or_else(CursorCliStore::default_chats_dir)
                .ok_or_else(|| AgentOpsError::msg("cursor-cli path not found"))?;
            Ok(Box::new(CursorCliStore::open(path)?))
        }
        SourceKind::Langgraph => {
            let path = path
                .map(PathBuf::from)
                .ok_or_else(|| AgentOpsError::msg("--path required for langgraph source"))?;
            Ok(Box::new(LangGraphStore::open(path)?))
        }
        SourceKind::Auto => {
            if let Some(p) = path {
                let kind = detect::classify_path(p).ok_or_else(|| {
                    AgentOpsError::msg(format!("could not classify path: {}", p.display()))
                })?;
                return open_store(kind, Some(p));
            }
            let stores = detect::discover_stores();
            let store_ref = stores.first().ok_or_else(|| {
                AgentOpsError::msg("no agent stores detected; set --path or AGENTOPS_DB")
            })?;
            open_store(store_ref.source, Some(&store_ref.path))
        }
    }
}

pub fn list_all_sessions(stores: &[StoreRef]) -> Result<Vec<SessionMeta>> {
    let mut all = Vec::new();
    for store_ref in stores {
        let store = open_store(store_ref.source, Some(&store_ref.path))?;
        all.extend(store.list_sessions()?);
    }
    Ok(all)
}

pub fn resolve_session(
    stores: &[StoreRef],
    session_id: &str,
) -> Result<(Box<dyn AgentStore>, String)> {
    let mut matches = Vec::new();
    for store_ref in stores {
        let store = open_store(store_ref.source, Some(&store_ref.path))?;
        for meta in store.list_sessions()? {
            if meta.id == session_id || meta.id.starts_with(session_id) {
                matches.push((store_ref.clone(), meta.id));
            }
        }
    }
    match matches.len() {
        0 => Err(AgentOpsError::msg(format!("session not found: {session_id}"))),
        1 => {
            let (store_ref, full_id) = matches.remove(0);
            let store = open_store(store_ref.source, Some(&store_ref.path))?;
            Ok((store, full_id))
        }
        _ => Err(AgentOpsError::msg(format!(
            "ambiguous session prefix '{session_id}' ({} matches)",
            matches.len()
        ))),
    }
}