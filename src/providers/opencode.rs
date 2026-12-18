use std::path::PathBuf;

use rusqlite::{Connection, OpenFlags};

use crate::error::{AgentOpsError, Result};
use crate::json_util::parse_json_value;
use crate::message_text::{display_title, normalize_user_body};
use crate::model::{FlowGraph, FlowNode, SessionMeta};
use crate::providers::cursor_transcript::{flow_assistant, flow_tool, flow_user};
use crate::store::AgentStore;

pub struct OpenCodeStore {
    path: PathBuf,
    conn: Connection,
}

impl OpenCodeStore {
    pub fn open(path: PathBuf) -> Result<Self> {
        let conn = Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        Ok(Self { path, conn })
    }

    pub fn default_db_path() -> Option<PathBuf> {
        if let Ok(p) = std::env::var("OPENCODE_DB") {
            let p = PathBuf::from(p);
            if p.is_file() {
                return Some(p);
            }
        }
        let home = directories::UserDirs::new().map(|u| u.home_dir().to_path_buf())?;
        [
            home.join(".local/share/opencode/opencode.db"),
            home.join("Library/Application Support/opencode/opencode.db"),
        ]
        .into_iter()
        .find(|p| p.is_file())
    }

    fn has_session_message(&self) -> bool {
        self.conn
            .prepare(
                "SELECT 1 FROM sqlite_master WHERE type='table' AND name='session_message' LIMIT 1",
            )
            .and_then(|mut s| s.exists([]))
            .unwrap_or(false)
    }

    fn user_text(value: &serde_json::Value) -> String {
        if let Some(s) = value.get("text").and_then(|t| t.as_str()) {
            return s.to_string();
        }
        if let Some(parts) = value.get("parts").and_then(|p| p.as_array()) {
            let joined: Vec<String> = parts
                .iter()
                .filter_map(|p| p.as_str().map(str::to_string))
                .collect();
            if !joined.is_empty() {
                return joined.join("\n");
            }
        }
        value.to_string()
    }

    fn append_assistant_blocks(
        graph: &mut FlowGraph,
        node_id: &str,
        value: &serde_json::Value,
        prev: &mut Option<String>,
    ) {
        let content = value
            .get("content")
            .and_then(|c| c.as_array())
            .cloned()
            .unwrap_or_default();
        if content.is_empty() {
            let text = value.get("text").and_then(|t| t.as_str()).unwrap_or("");
            if !text.is_empty() {
                let id = format!("{node_id}-text");
                graph.nodes.push(flow_assistant(&id, text));
                if let Some(p) = prev.as_ref() {
                    graph.push_sequential_edge(p, &id);
                }
                *prev = Some(id);
            }
            return;
        }

        let mut chain_tail: Option<String> = None;
        for (i, block) in content.iter().enumerate() {
            let ty = block.get("type").and_then(|t| t.as_str()).unwrap_or("");
            let bid = format!("{node_id}-{ty}-{i}");
            let node: Option<FlowNode> = match ty {
                "reasoning" => {
                    let text = block.get("text").and_then(|t| t.as_str()).unwrap_or("");
                    (!text.is_empty()).then(|| flow_assistant(&bid, text))
                }
                "text" => {
                    let text = block.get("text").and_then(|t| t.as_str()).unwrap_or("");
                    (!text.is_empty()).then(|| flow_assistant(&bid, text))
                }
                "tool" => {
                    let name = block
                        .get("name")
                        .or_else(|| block.get("tool"))
                        .and_then(|n| n.as_str())
                        .unwrap_or("tool");
                    let mut detail = String::new();
                    if let Some(state) = block.get("state") {
                        if let Some(input) = state.get("input") {
                            detail.push_str(&serde_json::to_string_pretty(input).unwrap_or_else(
                                |_| input.to_string(),
                            ));
                        }
                        if let Some(result) = state.get("content") {
                            if !detail.is_empty() {
                                detail.push_str("\n\n---\n");
                            }
                            detail.push_str(&result.to_string());
                        }
                    }
                    let detail = if detail.is_empty() {
                        Some(block.to_string())
                    } else {
                        Some(detail)
                    };
                    Some(flow_tool(&bid, name, detail))
                }
                _ => None,
            };
            let Some(node) = node else {
                continue;
            };
            let nid = node.id.clone();
            graph.nodes.push(node);
            match (&chain_tail, prev.as_ref()) {
                (None, Some(p)) => graph.push_sequential_edge(p, &nid),
                (Some(t), _) => graph.push_sequential_edge(t, &nid),
                _ => {}
            }
            chain_tail = Some(nid);
        }
        if let Some(t) = chain_tail {
            *prev = Some(t);
        }
    }
}

impl AgentStore for OpenCodeStore {
    fn source_id(&self) -> &'static str {
        "opencode"
    }

    fn list_sessions(&self) -> Result<Vec<SessionMeta>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, COALESCE(title, slug) FROM session ORDER BY time_updated DESC",
        )?;
        let rows = stmt
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?))
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows
            .into_iter()
            .map(|(id, title)| SessionMeta {
                id,
                title: title
                    .as_deref()
                    .map(|t| display_title(t, 80))
                    .filter(|t| !t.is_empty() && t != "(untitled)"),
                source: self.source_id().to_string(),
                updated_at: None,
            })
            .collect())
    }

    fn load_flow(&self, session_id: &str) -> Result<FlowGraph> {
        if !self.has_session_message() {
            return Err(AgentOpsError::msg("opencode.db missing session_message table"));
        }

        let title: Option<String> = self
            .conn
            .query_row(
                "SELECT title FROM session WHERE id = ?1",
                [session_id],
                |row| row.get::<_, Option<String>>(0),
            )
            .ok()
            .flatten()
            .map(|t| display_title(&t, 120));

        let mut stmt = self.conn.prepare(
            "SELECT type, data FROM session_message WHERE session_id = ?1 ORDER BY seq",
        )?;
        let rows = stmt
            .query_map([session_id], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;

        let mut graph = FlowGraph {
            session_id: session_id.to_string(),
            title,
            source: self.source_id().to_string(),
            nodes: Vec::new(),
            edges: Vec::new(),
        };

        let mut prev: Option<String> = None;
        for (idx, (ty, data)) in rows.iter().enumerate() {
            if matches!(
                ty.as_str(),
                "system" | "compaction" | "synthetic" | "idle" | "location-switched" | "model-switched"
            ) {
                continue;
            }
            let node_id = format!("msg-{idx}");
            let Ok(value) = parse_json_value(data) else {
                if ty == "user" || ty == "assistant" {
                    let body = normalize_user_body(data);
                    if body.is_empty() {
                        continue;
                    }
                    graph.nodes.push(flow_user(&node_id, &body));
                    if let Some(p) = &prev {
                        graph.push_sequential_edge(p, &node_id);
                    }
                    prev = Some(node_id);
                }
                continue;
            };
            match ty.as_str() {
                "user" => {
                    let raw = Self::user_text(&value);
                    graph.nodes.push(flow_user(&node_id, &raw));
                    if let Some(p) = &prev {
                        graph.push_sequential_edge(p, &node_id);
                    }
                    prev = Some(node_id);
                }
                "assistant" => {
                    Self::append_assistant_blocks(&mut graph, &node_id, &value, &mut prev);
                }
                _ => {}
            }
        }

        if graph.nodes.is_empty() {
            return Err(AgentOpsError::msg(format!(
                "no messages for session {session_id} in {}",
                self.path.display()
            )));
        }
        Ok(graph)
    }
}

pub fn is_opencode_db(path: &std::path::Path) -> bool {
    let Ok(conn) = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY) else {
        return false;
    };
    conn.prepare("SELECT 1 FROM sqlite_master WHERE type='table' AND name='session' LIMIT 1")
        .and_then(|mut s| s.exists([]))
        .unwrap_or(false)
        && conn
            .prepare(
                "SELECT 1 FROM sqlite_master WHERE type='table' AND name='session_message' LIMIT 1",
            )
            .and_then(|mut s| s.exists([]))
            .unwrap_or(false)
}