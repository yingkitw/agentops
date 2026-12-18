use std::path::{Path, PathBuf};

use rusqlite::{Connection, OpenFlags};
use walkdir::WalkDir;

use crate::error::{AgentOpsError, Result};
use crate::json_util::parse_json_value;
use crate::model::{FlowGraph, FlowNode, NodeKind, SessionMeta};
use crate::store::AgentStore;

const CHAT_KEYS: &[&str] = &[
    "workbench.panel.aichat.view.aichat.chatdata",
    "aiChat.chatdata",
    "chat.data",
    "cascade.chatdata",
];

pub struct VsCodeChatdataStore {
    source_id: &'static str,
    workspace_storage: PathBuf,
}

impl VsCodeChatdataStore {
    pub fn new(source_id: &'static str, workspace_storage: PathBuf) -> Self {
        Self {
            source_id,
            workspace_storage,
        }
    }

    fn state_dbs(&self) -> Vec<PathBuf> {
        let mut dbs = Vec::new();
        if self.workspace_storage.is_file()
            && self.workspace_storage.file_name().is_some_and(|n| n == "state.vscdb")
        {
            dbs.push(self.workspace_storage.clone());
            return dbs;
        }
        if !self.workspace_storage.is_dir() {
            return dbs;
        }
        for entry in WalkDir::new(&self.workspace_storage)
            .max_depth( 2)
            .into_iter()
            .filter_map(|e| e.ok())
        {
            let p = entry.path();
            if p.is_file() && p.file_name().is_some_and(|n| n == "state.vscdb") {
                dbs.push(p.to_path_buf());
            }
        }
        dbs.sort();
        dbs
    }

    fn read_chat_json(conn: &Connection) -> Result<Option<serde_json::Value>> {
        for key in CHAT_KEYS {
            let Ok(value) = conn.query_row::<String, _, _>(
                "SELECT value FROM ItemTable WHERE key = ?1",
                [*key],
                |row| row.get(0),
            ) else {
                continue;
            };
            if let Ok(v) = parse_json_value(&value) {
                return Ok(Some(v));
            }
        }
        Ok(None)
    }

    fn sessions_from_chatdata(
        data: &serde_json::Value,
        db_path: &Path,
    ) -> Vec<(String, String, serde_json::Value)> {
        let mut out = Vec::new();
        let ws_id = db_path
            .parent()
            .and_then(|p| p.file_name())
            .and_then(|s| s.to_str())
            .unwrap_or("workspace");

        if let Some(tabs) = data.get("tabs").and_then(|t| t.as_array()) {
            for (i, tab) in tabs.iter().enumerate() {
                let id = tab
                    .get("id")
                    .or_else(|| tab.get("tabId"))
                    .and_then(|v| v.as_str())
                    .map(str::to_string)
                    .unwrap_or_else(|| format!("{ws_id}-tab-{i}"));
                let title = tab
                    .get("title")
                    .or_else(|| tab.get("name"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("chat")
                    .to_string();
                out.push((format!("{ws_id}:{id}"), title, tab.clone()));
            }
            return out;
        }
        if let Some(messages) = data.get("messages").and_then(|m| m.as_array()) {
            if !messages.is_empty() {
                out.push((
                    ws_id.to_string(),
                    "chat".to_string(),
                    data.clone(),
                ));
            }
        }
        out
    }

    fn flow_from_messages(messages: &[serde_json::Value]) -> (Vec<FlowNode>, Vec<crate::model::FlowEdge>) {
        let mut nodes = Vec::new();
        let mut edges = Vec::new();
        let mut prev: Option<String> = None;
        for (i, msg) in messages.iter().enumerate() {
            let role = msg
                .get("role")
                .or_else(|| msg.get("author"))
                .and_then(|r| r.as_str())
                .unwrap_or("unknown");
            let id = format!("m-{i}");
            let (label, kind) = match role {
                "user" | "human" => (
                    msg.get("text")
                        .or_else(|| msg.get("content"))
                        .and_then(|c| c.as_str())
                        .unwrap_or("(user)")
                        .to_string(),
                    NodeKind::User,
                ),
                "assistant" | "bot" => ("assistant".to_string(), NodeKind::Assistant),
                "tool" => (
                    format!(
                        "tool: {}",
                        msg.get("name")
                            .and_then(|n| n.as_str())
                            .unwrap_or("tool")
                    ),
                    NodeKind::Tool,
                ),
                _ => (role.to_string(), NodeKind::Assistant),
            };
            nodes.push(FlowNode {
                id: id.clone(),
                label: crate::providers::cursor_transcript::truncate_label(&label, 80),
                kind,
                detail: Some(label.clone()),
            });
            if let Some(p) = &prev {
                edges.push(crate::model::FlowEdge {
                    from: p.clone(),
                    to: id.clone(),
                    label: None,
                });
            }
            prev = Some(id);
        }
        (nodes, edges)
    }
}

impl AgentStore for VsCodeChatdataStore {
    fn source_id(&self) -> &'static str {
        self.source_id
    }

    fn list_sessions(&self) -> Result<Vec<SessionMeta>> {
        let mut sessions = Vec::new();
        for db in self.state_dbs() {
            let Ok(conn) =
                Connection::open_with_flags(&db, OpenFlags::SQLITE_OPEN_READ_ONLY)
            else {
                continue;
            };
            let Some(data) = Self::read_chat_json(&conn)? else {
                continue;
            };
            for (id, title, _) in Self::sessions_from_chatdata(&data, &db) {
                sessions.push(SessionMeta {
                    id,
                    title: Some(title),
                    source: self.source_id.to_string(),
                    updated_at: db
                        .metadata()
                        .ok()
                        .and_then(|m| m.modified().ok())
                        .map(|t| format!("{t:?}")),
                });
            }
        }
        Ok(sessions)
    }

    fn load_flow(&self, session_id: &str) -> Result<FlowGraph> {
        for db in self.state_dbs() {
            let conn = Connection::open_with_flags(&db, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
            let Some(data) = Self::read_chat_json(&conn)? else {
                continue;
            };
            for (id, title, tab) in Self::sessions_from_chatdata(&data, &db) {
                if id != session_id && !session_id.starts_with(&id) && !id.contains(session_id) {
                    continue;
                }
                let messages = tab
                    .get("messages")
                    .or_else(|| data.get("messages"))
                    .and_then(|m| m.as_array())
                    .cloned()
                    .unwrap_or_default();
                let msgs: Vec<serde_json::Value> = messages;
                let (nodes, edges) = Self::flow_from_messages(&msgs);
                if nodes.is_empty() {
                    return Err(AgentOpsError::msg(format!(
                        "no messages in windsurf/devin chat {session_id}"
                    )));
                }
                return Ok(FlowGraph {
                    session_id: id,
                    title: Some(title),
                    source: self.source_id.to_string(),
                    nodes,
                    edges,
                });
            }
        }
        Err(AgentOpsError::msg(format!("chat session not found: {session_id}")))
    }
}

pub fn is_vscode_itemtable_db(path: &Path) -> bool {
    let Ok(conn) =
        Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
    else {
        return false;
    };
  conn
        .prepare("SELECT 1 FROM sqlite_master WHERE type='table' AND name='ItemTable' LIMIT 1")
        .and_then(|mut s| s.exists([]))
        .unwrap_or(false)
        && CHAT_KEYS.iter().any(|key| {
            conn.query_row::<String, _, _>(
                "SELECT value FROM ItemTable WHERE key = ?1 LIMIT 1",
                [*key],
                |row| row.get(0),
            )
            .is_ok()
        })
}

pub fn app_support_workspace_storage(app_name: &str) -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        directories::UserDirs::new()
            .map(|u| u.home_dir().join(format!("Library/Application Support/{app_name}/User/workspaceStorage")))
    }
    #[cfg(target_os = "windows")]
    {
        return std::env::var_os("APPDATA").map(|p| {
            PathBuf::from(p).join(format!("{app_name}/User/workspaceStorage"))
        });
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        directories::BaseDirs::new().map(|b| {
            b.home_dir()
                .join(format!(".config/{app_name}/User/workspaceStorage"))
        })
    }
}