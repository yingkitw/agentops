use std::path::{Path, PathBuf};

use crate::detect::{self, StoreRef};
use crate::error::{AgentOpsError, Result};
use crate::model::{FlowGraph, SessionMeta};
use crate::providers::{
    antigravity::AntigravityStore, claude_code, codex, cursor_cli::CursorCliStore,
    cursor_desktop::CursorDesktopStore, cursor_transcript::CursorTranscriptStore, devin,
    ibm_bob, langgraph::LangGraphStore, langsmith, opencode::OpenCodeStore, pi_agent, vscode,
    windsurf,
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
    #[value(name = "claude-code")]
    ClaudeCode,
    Codex,
    Pi,
    Windsurf,
    #[value(name = "opencode", alias = "open-code")]
    OpenCode,
    #[value(name = "vscode")]
    VsCode,
    Antigravity,
    Devin,
    #[value(name = "ibm-bob", alias = "bob")]
    IbmBob,
    Langgraph,
    Langsmith,
}

impl SourceKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::CursorDesktop => "cursor-desktop",
            Self::CursorTranscript => "cursor-transcript",
            Self::CursorCli => "cursor-cli",
            Self::ClaudeCode => "claude-code",
            Self::Codex => "codex",
            Self::Pi => "pi",
            Self::Windsurf => "windsurf",
            Self::OpenCode => "opencode",
            Self::VsCode => "vscode",
            Self::Antigravity => "antigravity",
            Self::Devin => "devin",
            Self::IbmBob => "ibm-bob",
            Self::Langgraph => "langgraph",
            Self::Langsmith => "langsmith",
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
        SourceKind::ClaudeCode => {
            let path = path
                .map(PathBuf::from)
                .or_else(claude_code::default_projects_dir)
                .ok_or_else(|| AgentOpsError::msg("claude-code projects dir not found"))?;
            Ok(claude_code::open(path))
        }
        SourceKind::Codex => {
            let path = path
                .map(PathBuf::from)
                .or_else(codex::default_sessions_dir)
                .ok_or_else(|| AgentOpsError::msg("codex sessions dir not found"))?;
            Ok(codex::open(path))
        }
        SourceKind::Pi => {
            let path = path
                .map(PathBuf::from)
                .or_else(pi_agent::default_sessions_dir)
                .ok_or_else(|| AgentOpsError::msg("pi sessions dir not found"))?;
            Ok(pi_agent::open(path))
        }
        SourceKind::Windsurf => {
            let path = path
                .map(PathBuf::from)
                .or_else(windsurf::default_workspace_storage)
                .ok_or_else(|| AgentOpsError::msg("windsurf workspaceStorage not found"))?;
            Ok(windsurf::open(path))
        }
        SourceKind::OpenCode => {
            let path = path
                .map(PathBuf::from)
                .or_else(crate::providers::opencode::OpenCodeStore::default_db_path)
                .ok_or_else(|| AgentOpsError::msg("opencode.db not found"))?;
            Ok(Box::new(OpenCodeStore::open(path)?))
        }
        SourceKind::VsCode => {
            let path = path
                .map(PathBuf::from)
                .or_else(vscode::VsCodeStore::default_user_dir)
                .ok_or_else(|| AgentOpsError::msg("VS Code User dir not found"))?;
            Ok(vscode::open(path))
        }
        SourceKind::Antigravity => {
            let path = path.map(PathBuf::from).or_else(|| {
                AntigravityStore::conversation_dirs()
                    .into_iter()
                    .find(|p| p.is_dir())
            });
            let path = path.ok_or_else(|| {
                AgentOpsError::msg("antigravity conversations dir not found")
            })?;
            Ok(Box::new(AntigravityStore::open(path)))
        }
        SourceKind::Devin => {
            let path = path
                .map(PathBuf::from)
                .or_else(devin::default_workspace_storage)
                .ok_or_else(|| AgentOpsError::msg("devin workspaceStorage not found"))?;
            Ok(devin::open(path))
        }
        SourceKind::IbmBob => {
            let path = path
                .map(PathBuf::from)
                .or_else(ibm_bob::IbmBobStore::default_tasks_dir)
                .ok_or_else(|| AgentOpsError::msg("IBM Bob tasks dir not found"))?;
            Ok(ibm_bob::open(path))
        }
        SourceKind::Langgraph => {
            let path = path
                .map(PathBuf::from)
                .ok_or_else(|| AgentOpsError::msg("--path required for langgraph source"))?;
            Ok(Box::new(LangGraphStore::open(path)?))
        }
        SourceKind::Langsmith => {
            let path = path
                .map(PathBuf::from)
                .or_else(langsmith::LangSmithStore::default_export_root)
                .ok_or_else(|| AgentOpsError::msg("LangSmith export dir not found"))?;
            Ok(langsmith::open(path))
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