use std::path::PathBuf;

use rusqlite::{Connection, OpenFlags};

use crate::error::{AgentOpsError, Result};
use crate::json_util::parse_json_value;
use crate::model::{FlowGraph, FlowNode, NodeKind, SessionMeta};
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
                title,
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
                |row| row.get(0),
            )
            .ok();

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
            if matches!(ty.as_str(), "system" | "compaction" | "synthetic" | "idle") {
                continue;
            }
            let node_id = format!("msg-{idx}");
            let Ok(value) = parse_json_value(data) else {
                continue;
            };
            match ty.as_str() {
                "user" => {
                    let label = value
                        .get("text")
                        .and_then(|t| t.as_str())
                        .unwrap_or("(user)");
                    graph.nodes.push(FlowNode {
                        id: node_id.clone(),
                        label: crate::providers::cursor_transcript::truncate_label(label, 80),
                        kind: NodeKind::User,
                    });
                    if let Some(p) = &prev {
                        graph.push_sequential_edge(p, &node_id);
                    }
                    prev = Some(node_id);
                }
                "assistant" => {
                    let hub = format!("{node_id}-assistant");
                    graph.nodes.push(FlowNode {
                        id: hub.clone(),
                        label: "assistant".to_string(),
                        kind: NodeKind::Assistant,
                    });
                    if let Some(p) = &prev {
                        graph.push_sequential_edge(p, &hub);
                    }
                    let mut last = hub;
                    if let Some(content) = value.get("content").and_then(|c| c.as_array()) {
                        for (ti, block) in content.iter().enumerate() {
                            let bt = block.get("type").and_then(|t| t.as_str()).unwrap_or("");
                            if bt.contains("tool") {
                                let name = block
                                    .get("tool")
                                    .or_else(|| block.get("name"))
                                    .and_then(|n| n.as_str())
                                    .unwrap_or("tool");
                                let tid = format!("{node_id}-tool-{ti}");
                                graph.nodes.push(FlowNode {
                                    id: tid.clone(),
                                    label: format!("tool: {name}"),
                                    kind: NodeKind::Tool,
                                });
                                graph.push_sequential_edge(&last, &tid);
                                last = tid;
                            }
                        }
                    }
                    prev = Some(last);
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
    let Ok(conn) =
        Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
    else {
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