use std::path::{Path, PathBuf};

use crate::providers::antigravity;
use crate::providers::claude_code;
use crate::providers::codex;
use crate::providers::cursor_cli::{self, CursorCliStore};
use crate::providers::devin;
use crate::providers::ibm_bob;
use crate::providers::opencode;
use crate::providers::pi_agent;
use crate::providers::vscode_chatdata;
use crate::providers::vscode;
use crate::providers::langsmith;
use crate::providers::windsurf;
use crate::store::SourceKind;

#[derive(Debug, Clone)]
pub struct StoreRef {
    pub source: SourceKind,
    pub path: PathBuf,
}

/// Default Cursor `User` directory for the desktop app.
pub fn cursor_user_dir() -> Option<PathBuf> {
    if let Ok(override_dir) = std::env::var("CURSOR_DESKTOP_USER_DIR") {
        return Some(PathBuf::from(override_dir));
    }
    #[cfg(target_os = "macos")]
    {
        directories::UserDirs::new()
            .map(|u| u.home_dir().join("Library/Application Support/Cursor/User"))
    }
    #[cfg(target_os = "windows")]
    {
        return std::env::var_os("APPDATA").map(|p| PathBuf::from(p).join("Cursor/User"));
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        directories::BaseDirs::new().map(|b| b.home_dir().join(".config/Cursor/User"))
    }
}

pub fn cursor_global_db() -> Option<PathBuf> {
    cursor_user_dir().map(|u| u.join("globalStorage/state.vscdb"))
}

pub fn cursor_chats_dir() -> Option<PathBuf> {
    CursorCliStore::default_chats_dir()
}

pub fn cursor_transcript_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Some(home) = directories::UserDirs::new().map(|u| u.home_dir().to_path_buf()) {
        roots.push(home.join(".cursor/projects"));
    }
    roots
}

fn is_langgraph_db(path: &Path) -> bool {
    let Ok(conn) = rusqlite::Connection::open_with_flags(
        path,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    ) else {
        return false;
    };
    let has_checkpoints: bool = conn
        .prepare(
            "SELECT 1 FROM sqlite_master WHERE type='table' AND name='checkpoints' LIMIT 1",
        )
        .and_then(|mut s| s.exists([]))
        .unwrap_or(false);
    let has_writes: bool = conn
        .prepare("SELECT 1 FROM sqlite_master WHERE type='table' AND name='writes' LIMIT 1")
        .and_then(|mut s| s.exists([]))
        .unwrap_or(false);
    has_checkpoints && has_writes
}

fn is_cursor_vscdb(path: &Path) -> bool {
    let Ok(conn) = rusqlite::Connection::open_with_flags(
        path,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    ) else {
        return false;
    };
    conn.prepare(
        "SELECT 1 FROM sqlite_master WHERE type='table' AND name='cursorDiskKV' LIMIT 1",
    )
    .and_then(|mut s| s.exists([]))
    .unwrap_or(false)
}

fn push_unique(stores: &mut Vec<StoreRef>, entry: StoreRef) {
    if stores
        .iter()
        .any(|s| s.source == entry.source && s.path == entry.path)
    {
        return;
    }
    stores.push(entry);
}

fn scan_sqlite_files(
    root: &Path,
    max_depth: u32,
    mut classify: impl FnMut(&Path) -> Option<SourceKind>,
) -> Vec<StoreRef> {
    let mut found = Vec::new();
    if !root.is_dir() {
        return found;
    }
    for entry in walkdir::WalkDir::new(root)
        .max_depth(max_depth as usize)
        .into_iter()
        .filter_map(|e| e.ok())
    {
        let p = entry.path();
        if !p.is_file() {
            continue;
        }
        let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("");
        let is_vscdb = p.file_name().is_some_and(|n| n == "state.vscdb");
        if ext != "db" && ext != "sqlite" && ext != "sqlite3" && !is_vscdb {
            continue;
        }
        if let Some(kind) = classify(p) {
            push_unique(&mut found, StoreRef {
                source: kind,
                path: p.to_path_buf(),
            });
        }
    }
    found
}

/// Discover known local agent stores on this machine.
pub fn discover_stores() -> Vec<StoreRef> {
    let mut stores = Vec::new();

    if let Ok(path) = std::env::var("AGENTOPS_DB") {
        let path = PathBuf::from(path);
        if let Some(kind) = classify_path(&path) {
            push_unique(&mut stores, StoreRef { source: kind, path });
        }
    }

    if let Some(path) = cursor_global_db() {
        if path.is_file() {
            push_unique(
                &mut stores,
                StoreRef {
                    source: SourceKind::CursorDesktop,
                    path,
                },
            );
        }
    }

    for root in cursor_transcript_roots() {
        if root.is_dir() {
            push_unique(
                &mut stores,
                StoreRef {
                    source: SourceKind::CursorTranscript,
                    path: root,
                },
            );
        }
    }

    if let Some(root) = cursor_chats_dir() {
        if root.is_dir() {
            push_unique(
                &mut stores,
                StoreRef {
                    source: SourceKind::CursorCli,
                    path: root,
                },
            );
        }
    }

    if let Some(p) = claude_code::default_projects_dir() {
        if p.is_dir() {
            push_unique(
                &mut stores,
                StoreRef {
                    source: SourceKind::ClaudeCode,
                    path: p,
                },
            );
        }
    }
    if let Some(p) = codex::default_sessions_dir() {
        if p.is_dir() {
            push_unique(
                &mut stores,
                StoreRef {
                    source: SourceKind::Codex,
                    path: p,
                },
            );
        }
    }
    if let Some(p) = pi_agent::default_sessions_dir() {
        if p.is_dir() {
            push_unique(
                &mut stores,
                StoreRef {
                    source: SourceKind::Pi,
                    path: p,
                },
            );
        }
    }
    if let Some(p) = windsurf::default_workspace_storage() {
        if p.is_dir() {
            push_unique(
                &mut stores,
                StoreRef {
                    source: SourceKind::Windsurf,
                    path: p,
                },
            );
        }
    }
    if let Some(p) = devin::default_workspace_storage() {
        if p.is_dir() {
            push_unique(
                &mut stores,
                StoreRef {
                    source: SourceKind::Devin,
                    path: p,
                },
            );
        }
    }
    for user_dir in vscode::VsCodeStore::discover_user_dirs() {
        push_unique(
            &mut stores,
            StoreRef {
                source: SourceKind::VsCode,
                path: user_dir,
            },
        );
    }
    for tasks_root in ibm_bob::IbmBobStore::discover_task_roots() {
        push_unique(
            &mut stores,
            StoreRef {
                source: SourceKind::IbmBob,
                path: tasks_root,
            },
        );
    }
    if let Some(p) = opencode::OpenCodeStore::default_db_path() {
        push_unique(
            &mut stores,
            StoreRef {
                source: SourceKind::OpenCode,
                path: p,
            },
        );
    }
    if let Some(p) = langsmith::LangSmithStore::default_export_root() {
        let ok = p.is_file() && langsmith::is_langsmith_export_file(&p)
            || p.is_dir() && p.read_dir().map(|mut d| d.next().is_some()).unwrap_or(false);
        if ok {
            push_unique(
                &mut stores,
                StoreRef {
                    source: SourceKind::Langsmith,
                    path: p,
                },
            );
        }
    }
    for dir in antigravity::AntigravityStore::conversation_dirs() {
        push_unique(
            &mut stores,
            StoreRef {
                source: SourceKind::Antigravity,
                path: dir,
            },
        );
    }

    if let Some(home) = directories::UserDirs::new().map(|u| u.home_dir().to_path_buf()) {
        for entry in scan_sqlite_files(&home.join(".cursor"), 8, |p| {
            if cursor_cli::is_cursor_cli_store_db(p) {
                return Some(SourceKind::CursorCli);
            }
            if is_langgraph_db(p) {
                return Some(SourceKind::Langgraph);
            }
            None
        }) {
            push_unique(&mut stores, entry);
        }

        for entry in scan_sqlite_files(&home.join(".gemini"), 4, |p| {
            antigravity::is_antigravity_conversation_db(p).then_some(SourceKind::Antigravity)
        }) {
            push_unique(&mut stores, entry);
        }

        for (kind, root) in [
            (SourceKind::Windsurf, windsurf::default_workspace_storage()),
            (SourceKind::Devin, devin::default_workspace_storage()),
        ] {
            if let Some(dir) = root.filter(|p| p.is_dir()) {
                for entry in scan_sqlite_files(&dir, 2, |p| {
                    vscode_chatdata::is_vscode_itemtable_db(p).then_some(kind)
                }) {
                    push_unique(&mut stores, entry);
                }
            }
        }

        for base in [
            home.join(".langgraph_api"),
            home.join(".cache/langgraph"),
            PathBuf::from("."),
        ] {
            if !base.exists() {
                continue;
            }
            for entry in scan_sqlite_files(&base, 6, |p| {
                is_langgraph_db(p).then_some(SourceKind::Langgraph)
            }) {
                push_unique(&mut stores, entry);
            }
        }
    }

    stores
}

pub fn classify_path(path: &Path) -> Option<SourceKind> {
    if path.is_dir() {
        if path
            .components()
            .any(|c| c.as_os_str().to_string_lossy().contains("agent-transcripts"))
            || path.ends_with(".cursor/projects")
            || path.to_string_lossy().contains("/.cursor/projects")
        {
            return Some(SourceKind::CursorTranscript);
        }
        if path.ends_with(".cursor/chats") || path.to_string_lossy().contains("/.cursor/chats") {
            return Some(SourceKind::CursorCli);
        }
        if ibm_bob::is_bob_tasks_root(path) || ibm_bob::is_bob_user_dir(path) {
            return Some(SourceKind::IbmBob);
        }
        if path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n == "langsmith_exports")
        {
            return Some(SourceKind::Langsmith);
        }
        if vscode::is_vscode_user_dir(path) {
            return Some(SourceKind::VsCode);
        }
        return None;
    }
    if !path.is_file() {
        return None;
    }
    if path
        .file_name()
        .is_some_and(|n| n == "state.vscdb")
        || is_cursor_vscdb(path)
    {
        return Some(SourceKind::CursorDesktop);
    }
    if cursor_cli::is_cursor_cli_store_db(path) {
        return Some(SourceKind::CursorCli);
    }
    if is_langgraph_db(path) {
        return Some(SourceKind::Langgraph);
    }
    if path.extension().is_some_and(|e| e == "jsonl") {
        let s = path.to_string_lossy();
        if s.contains("/.claude/projects/") || s.contains(".claude/projects") {
            return Some(SourceKind::ClaudeCode);
        }
        if s.contains("/.codex/sessions/") || s.contains(".codex/sessions") {
            return Some(SourceKind::Codex);
        }
        if s.contains("/.pi/agent/sessions") || s.contains(".pi/agent/sessions") {
            return Some(SourceKind::Pi);
        }
        if s.contains("agent-transcripts") {
            return Some(SourceKind::CursorTranscript);
        }
        if langsmith::is_langsmith_export_file(path) {
            return Some(SourceKind::Langsmith);
        }
        return None;
    }
    if path.extension().is_some_and(|e| e == "json") {
        if langsmith::is_langsmith_export_file(path) {
            return Some(SourceKind::Langsmith);
        }
        let s = path.to_string_lossy();
        if path.file_name().is_some_and(|n| n == "ui_messages.json") {
            return Some(SourceKind::IbmBob);
        }
        if s.contains("chatSessions") || s.contains("emptyWindowChatSessions") {
            return Some(SourceKind::VsCode);
        }
    }
    if path
        .to_string_lossy()
        .contains("github.copilot-chat/session-store.db")
    {
        return Some(SourceKind::VsCode);
    }
    if opencode::is_opencode_db(path) {
        return Some(SourceKind::OpenCode);
    }
    if antigravity::is_antigravity_conversation_db(path) {
        return Some(SourceKind::Antigravity);
    }
    if vscode_chatdata::is_vscode_itemtable_db(path) {
        let path_str = path.to_string_lossy();
        if path_str.contains("Devin") {
            return Some(SourceKind::Devin);
        }
        if path_str.contains("/Code/")
            || path_str.contains("Code - Insiders")
            || path_str.contains("VSCodium")
        {
            return Some(SourceKind::VsCode);
        }
        return Some(SourceKind::Windsurf);
    }
    None
}