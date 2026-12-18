use std::path::{Path, PathBuf};

use crate::providers::cursor_cli::{self, CursorCliStore};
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
        return Some(SourceKind::CursorTranscript);
    }
    None
}