use std::fs;
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OpenFlags};
use walkdir::WalkDir;

use crate::error::{AgentOpsError, Result};
use crate::json_util::parse_json_value;
use crate::model::{FlowGraph, FlowNode, NodeKind, SessionMeta};
use crate::store::AgentStore;

const ROLE_USER: &str = "user";
const ROLE_ASSISTANT: &str = "assistant";
const ROLE_TOOL: &str = "tool";

pub struct CursorCliStore {
    root: PathBuf,
}

impl CursorCliStore {
    pub fn open(root: PathBuf) -> Result<Self> {
        Ok(Self { root })
    }

    pub fn default_chats_dir() -> Option<PathBuf> {
        if let Ok(dir) = std::env::var("CURSOR_CHATS_DIR") {
            return Some(PathBuf::from(dir));
        }
        directories::UserDirs::new().map(|u| u.home_dir().join(".cursor/chats"))
    }

    fn is_store_db(path: &Path) -> bool {
        path.file_name().is_some_and(|n| n == "store.db") && path.is_file()
    }

    fn session_id_from_store_db(path: &Path) -> String {
        path.parent()
            .and_then(|p| p.file_name())
            .and_then(|s| s.to_str())
            .unwrap_or("unknown")
            .to_string()
    }

    fn store_databases(&self) -> Result<Vec<PathBuf>> {
        if Self::is_store_db(&self.root) {
            return Ok(vec![self.root.clone()]);
        }
        if !self.root.is_dir() {
            return Err(AgentOpsError::msg(format!(
                "cursor-cli path not found: {}",
                self.root.display()
            )));
        }

        let mut dbs = Vec::new();
        for entry in WalkDir::new(&self.root)
            .max_depth(4)
            .into_iter()
            .filter_map(|e| e.ok())
        {
            let p = entry.path();
            if Self::is_store_db(p) {
                dbs.push(p.to_path_buf());
            }
        }
        dbs.sort();
        Ok(dbs)
    }

    fn title_from_session_dir(db_path: &Path) -> Option<String> {
        let session_dir = db_path.parent()?;
        let meta_path = session_dir.join("meta.json");
        let text = fs::read_to_string(meta_path).ok()?;
        let value = parse_json_value(&text).ok()?;
        value
            .get("title")
            .and_then(|v| v.as_str())
            .map(str::to_string)
    }

    fn load_blobs_ordered(conn: &Connection) -> Result<Vec<serde_json::Value>> {
        let mut stmt = conn.prepare("SELECT data FROM blobs ORDER BY rowid")?;
        let rows = stmt.query_map([], |row| {
            let data: Vec<u8> = row.get(0)?;
            Ok(data)
        })?;
        let mut messages = Vec::new();
        for row in rows {
            let data = row?;
            let Ok(text) = std::str::from_utf8(&data) else {
                continue;
            };
            let Ok(value) = parse_json_value(text) else {
                continue;
            };
            if value.get("role").and_then(|r| r.as_str()).is_some() {
                messages.push(value);
            }
        }
        Ok(messages)
    }

    fn user_label(value: &serde_json::Value) -> String {
        match value.get("content") {
            Some(serde_json::Value::String(s)) => truncate_label(s, 80),
            Some(serde_json::Value::Array(blocks)) => {
                for block in blocks {
                    if block.get("type").and_then(|t| t.as_str()) == Some("text") {
                        if let Some(t) = block.get("text").and_then(|x| x.as_str()) {
                            return truncate_label(t, 80);
                        }
                    }
                }
                "(user)".to_string()
            }
            _ => "(user)".to_string(),
        }
    }

    fn append_message(
        graph: &mut FlowGraph,
        idx: usize,
        value: &serde_json::Value,
        prev: &mut Option<String>,
    ) {
        let role = value.get("role").and_then(|r| r.as_str()).unwrap_or("");
        let node_base = format!("blob-{idx}");

        match role {
            ROLE_USER => {
                if is_context_only_user(value) {
                    return;
                }
                let id = node_base.clone();
                graph.nodes.push(FlowNode {
                    id: id.clone(),
                    label: Self::user_label(value),
                    kind: NodeKind::User,
                });
                if let Some(p) = prev {
                    graph.push_sequential_edge(p, &id);
                }
                *prev = Some(id);
            }
            ROLE_ASSISTANT => {
                let hub = format!("{node_base}-assistant");
                graph.nodes.push(FlowNode {
                    id: hub.clone(),
                    label: "assistant".to_string(),
                    kind: NodeKind::Assistant,
                });
                if let Some(p) = prev {
                    graph.push_sequential_edge(p, &hub);
                }
                let mut last = hub;
                let blocks = value
                    .get("content")
                    .and_then(|c| c.as_array())
                    .cloned()
                    .unwrap_or_default();
                let mut tool_idx = 0usize;
                for block in blocks {
                    let ty = block.get("type").and_then(|t| t.as_str()).unwrap_or("");
                    if ty == "tool-call" {
                        let name = block
                            .get("toolName")
                            .or_else(|| block.get("name"))
                            .and_then(|n| n.as_str())
                            .unwrap_or("tool");
                        let id = format!("{node_base}-tool-{tool_idx}");
                        tool_idx += 1;
                        graph.nodes.push(FlowNode {
                            id: id.clone(),
                            label: format!("tool: {name}"),
                            kind: NodeKind::Tool,
                        });
                        graph.push_sequential_edge(&last, &id);
                        last = id;
                    }
                }
                *prev = Some(last);
            }
            ROLE_TOOL => {
                let name = value
                    .get("toolName")
                    .and_then(|n| n.as_str())
                    .unwrap_or("tool result");
                let id = node_base.clone();
                graph.nodes.push(FlowNode {
                    id: id.clone(),
                    label: format!("tool result: {name}"),
                    kind: NodeKind::Tool,
                });
                if let Some(p) = prev {
                    graph.push_sequential_edge(p, &id);
                }
                *prev = Some(id);
            }
            _ => {}
        }
    }
}

fn is_context_only_user(value: &serde_json::Value) -> bool {
    let Some(serde_json::Value::String(s)) = value.get("content") else {
        return false;
    };
    s.contains("<user_query>")
        && s.trim().starts_with('<')
        && !s.contains("</user_query>")
}

impl AgentStore for CursorCliStore {
    fn source_id(&self) -> &'static str {
        "cursor-cli"
    }

    fn list_sessions(&self) -> Result<Vec<SessionMeta>> {
        let mut sessions = Vec::new();
        for db in self.store_databases()? {
            let id = Self::session_id_from_store_db(&db);
            let title = Self::title_from_session_dir(&db);
            sessions.push(SessionMeta {
                id,
                title,
                source: self.source_id().to_string(),
                updated_at: db
                    .metadata()
                    .ok()
                    .and_then(|m| m.modified().ok())
                    .map(|t| format!("{t:?}")),
            });
        }
        Ok(sessions)
    }

    fn load_flow(&self, session_id: &str) -> Result<FlowGraph> {
        let db_path = self
            .store_databases()?
            .into_iter()
            .find(|p| Self::session_id_from_store_db(p) == session_id)
            .ok_or_else(|| AgentOpsError::msg(format!("cursor-cli session not found: {session_id}")))?;

        let conn = Connection::open_with_flags(&db_path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        let blobs = Self::load_blobs_ordered(&conn)?;

        let title = Self::title_from_session_dir(&db_path);
        let mut graph = FlowGraph {
            session_id: session_id.to_string(),
            title,
            source: self.source_id().to_string(),
            nodes: Vec::new(),
            edges: Vec::new(),
        };

        let mut prev = None;
        for (idx, value) in blobs.iter().enumerate() {
            Self::append_message(&mut graph, idx, value, &mut prev);
        }

        if graph.nodes.is_empty() {
            return Err(AgentOpsError::msg(format!(
                "no JSON message blobs in {}",
                db_path.display()
            )));
        }

        Ok(graph)
    }
}

fn truncate_label(s: &str, max: usize) -> String {
    let flat: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= max {
        flat
    } else {
        format!(
            "{}…",
            flat.chars().take(max.saturating_sub(1)).collect::<String>()
        )
    }
}

pub fn is_cursor_cli_store_db(path: &Path) -> bool {
    if !CursorCliStore::is_store_db(path) {
        return false;
    }
    let Ok(conn) =
        Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
    else {
        return false;
    };
    conn.prepare("SELECT 1 FROM sqlite_master WHERE type='table' AND name='blobs' LIMIT 1")
        .and_then(|mut s| s.exists([]))
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn context_only_user_skipped() {
        let v = parse_json_value(r#"{"role":"user","content":"<system>ctx</system>"}"#).unwrap();
        assert!(!is_context_only_user(&v));
        let v2 =
            parse_json_value(r#"{"role":"user","content":"<user_query>only opener"}"#).unwrap();
        assert!(is_context_only_user(&v2));
    }
}