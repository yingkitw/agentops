use std::collections::HashSet;
use std::path::PathBuf;

use rusqlite::{Connection, OpenFlags};

use crate::error::{AgentOpsError, Result};
use crate::json_util::parse_json_value;
use crate::message_text::{display_title, normalize_user_body};
use crate::model::{FlowGraph, FlowNode, SessionMeta};
use crate::providers::cursor_transcript::{flow_assistant, flow_tool, flow_user};
use crate::store::AgentStore;

const DETAIL_CAP: usize = 12_000;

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

    fn has_table(&self, name: &str) -> bool {
        self.conn
            .prepare("SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1 LIMIT 1")
            .and_then(|mut s| s.exists([name]))
            .unwrap_or(false)
    }

    fn session_display_title(&self, session_id: &str) -> Option<String> {
        if self.has_table("session") {
            if let Ok(t) = self.conn.query_row(
                "SELECT title FROM session WHERE id = ?1",
                [session_id],
                |row| row.get::<_, String>(0),
            ) {
                return Some(display_title(&t, 120));
            }
        }
        if self.has_table("session_v2") {
            if let Ok(t) = self.conn.query_row(
                "SELECT COALESCE(title, slug) FROM session_v2 WHERE id = ?1",
                [session_id],
                |row| row.get::<_, Option<String>>(0),
            ) {
                return t.map(|s| display_title(&s, 120));
            }
        }
        None
    }

    fn cap_detail(s: String) -> String {
        if s.chars().count() <= DETAIL_CAP {
            return s;
        }
        format!(
            "{}…\n\n[truncated {} chars]",
            s.chars().take(DETAIL_CAP).collect::<String>(),
            s.chars().count().saturating_sub(DETAIL_CAP)
        )
    }

    fn tool_detail_from_state(block: &serde_json::Value) -> Option<String> {
        let mut detail = String::new();
        if let Some(state) = block.get("state") {
            if let Some(input) = state.get("input") {
                detail.push_str(
                    &serde_json::to_string_pretty(input).unwrap_or_else(|_| input.to_string()),
                );
            }
            for key in ["output", "content"] {
                if let Some(out) = state.get(key).and_then(|v| v.as_str()) {
                    if !detail.is_empty() {
                        detail.push_str("\n\n---\n");
                    }
                    detail.push_str(out);
                }
            }
        }
        if detail.is_empty() {
            block
                .get("text")
                .and_then(|t| t.as_str())
                .map(str::to_string)
                .or_else(|| Some(block.to_string()))
        } else {
            Some(Self::cap_detail(detail))
        }
    }

    fn part_to_node(block: &serde_json::Value, bid: &str) -> Option<FlowNode> {
        let ty = block.get("type").and_then(|t| t.as_str()).unwrap_or("");
        match ty {
            "text" | "reasoning" => {
                let text = block.get("text").and_then(|t| t.as_str()).unwrap_or("");
                (!text.is_empty()).then(|| flow_assistant(bid, text))
            }
            "tool" => {
                let name = block
                    .get("tool")
                    .or_else(|| block.get("name"))
                    .and_then(|n| n.as_str())
                    .unwrap_or("tool");
                Some(flow_tool(bid, name, Self::tool_detail_from_state(block)))
            }
            "patch" => {
                let patch = block
                    .get("patch")
                    .or_else(|| block.get("text"))
                    .and_then(|t| t.as_str())
                    .unwrap_or("(patch)");
                Some(flow_tool(
                    bid,
                    "patch",
                    Some(Self::cap_detail(patch.to_string())),
                ))
            }
            "step-start" | "step-finish" => None,
            _ => None,
        }
    }

    fn push_chain_node(
        graph: &mut FlowGraph,
        node: FlowNode,
        prev: &Option<String>,
        chain_tail: &mut Option<String>,
    ) {
        let nid = node.id.clone();
        graph.nodes.push(node);
        match (chain_tail.as_ref(), prev.as_ref()) {
            (None, Some(p)) => graph.push_sequential_edge(p, &nid),
            (Some(t), _) => graph.push_sequential_edge(t, &nid),
            _ => {}
        }
        *chain_tail = Some(nid);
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
            let bid = format!("{node_id}-{i}");
            let Some(node) = Self::part_to_node(block, &bid) else {
                continue;
            };
            Self::push_chain_node(graph, node, prev, &mut chain_tail);
        }
        if let Some(t) = chain_tail {
            *prev = Some(t);
        }
    }

    fn load_flow_session_message(&self, session_id: &str, title: Option<String>) -> Result<FlowGraph> {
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
                "system"
                    | "compaction"
                    | "synthetic"
                    | "idle"
                    | "location-switched"
                    | "model-switched"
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
        Ok(graph)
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

    fn load_flow_message_part(&self, session_id: &str, title: Option<String>) -> Result<FlowGraph> {
        if !self.has_table("message") || !self.has_table("part") {
            return Err(AgentOpsError::msg("opencode.db missing message/part tables"));
        }

        let mut msg_stmt = self.conn.prepare(
            "SELECT id, data FROM message WHERE session_id = ?1 ORDER BY time_created, id",
        )?;
        let messages: Vec<(String, String)> = msg_stmt
            .query_map([session_id], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<std::result::Result<Vec<_>, _>>()?;

        let mut part_stmt = self
            .conn
            .prepare("SELECT data FROM part WHERE message_id = ?1 ORDER BY time_created, id")?;

        let mut graph = FlowGraph {
            session_id: session_id.to_string(),
            title,
            source: self.source_id().to_string(),
            nodes: Vec::new(),
            edges: Vec::new(),
        };

        let mut prev: Option<String> = None;
        for (mi, (message_id, data)) in messages.iter().enumerate() {
            let Ok(msg) = parse_json_value(data) else {
                continue;
            };
            let role = msg.get("role").and_then(|r| r.as_str()).unwrap_or("");
            let parts: Vec<String> = part_stmt
                .query_map([message_id.as_str()], |row| row.get(0))?
                .collect::<std::result::Result<Vec<_>, _>>()?;

            if role == "user" {
                let mut texts = Vec::new();
                for pd in &parts {
                    if let Ok(p) = parse_json_value(pd) {
                        if p.get("type").and_then(|t| t.as_str()) == Some("text") {
                            if let Some(t) = p.get("text").and_then(|x| x.as_str()) {
                                texts.push(t.to_string());
                            }
                        }
                    }
                }
                let body = if texts.is_empty() {
                    data.clone()
                } else {
                    texts.join("\n\n")
                };
                let node_id = format!("m-{mi}-user");
                graph.nodes.push(flow_user(&node_id, &body));
                if let Some(p) = &prev {
                    graph.push_sequential_edge(p, &node_id);
                }
                prev = Some(node_id);
                continue;
            }

            if role == "assistant" {
                let mut chain_tail: Option<String> = None;
                for (pi, pd) in parts.iter().enumerate() {
                    let Ok(p) = parse_json_value(pd) else {
                        continue;
                    };
                    let bid = format!("m-{mi}-p-{pi}");
                    let Some(node) = Self::part_to_node(&p, &bid) else {
                        continue;
                    };
                    Self::push_chain_node(&mut graph, node, &prev, &mut chain_tail);
                }
                if let Some(t) = chain_tail {
                    prev = Some(t);
                }
            }
        }

        Ok(graph)
    }
}

impl AgentStore for OpenCodeStore {
    fn source_id(&self) -> &'static str {
        "opencode"
    }

    fn list_sessions(&self) -> Result<Vec<SessionMeta>> {
        let mut seen = HashSet::new();
        let mut sessions = Vec::new();

        let push = |seen: &mut HashSet<String>, sessions: &mut Vec<SessionMeta>, id: String, title: Option<String>| {
            if !seen.insert(id.clone()) {
                return;
            }
            sessions.push(SessionMeta {
                id,
                title: title
                    .as_deref()
                    .map(|t| display_title(t, 80))
                    .filter(|t| !t.is_empty() && t != "(untitled)"),
                source: "opencode".to_string(),
                updated_at: None,
            });
        };

        if self.has_table("session") {
            let mut stmt = self.conn.prepare(
                "SELECT id, COALESCE(NULLIF(title, ''), slug) FROM session ORDER BY time_updated DESC",
            )?;
            for row in stmt.query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?))
            })? {
                let (id, title) = row?;
                push(&mut seen, &mut sessions, id, title);
            }
        }
        if self.has_table("session_v2") {
            let mut stmt = self.conn.prepare(
                "SELECT id, COALESCE(NULLIF(title, ''), slug) FROM session_v2 ORDER BY time_updated DESC",
            )?;
            for row in stmt.query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?))
            })? {
                let (id, title) = row?;
                push(&mut seen, &mut sessions, id, title);
            }
        }

        Ok(sessions)
    }

    fn load_flow(&self, session_id: &str) -> Result<FlowGraph> {
        let title = self.session_display_title(session_id);

        if self.has_table("session_message") {
            let graph = self.load_flow_session_message(session_id, title.clone())?;
            if !graph.nodes.is_empty() {
                return Ok(graph);
            }
        }

        let graph = self.load_flow_message_part(session_id, title)?;
        if graph.nodes.is_empty() {
            return Err(AgentOpsError::msg(format!(
                "no conversation rows for session {session_id} in {} (checked session_message + message/part)",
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
    let has_session = conn
        .prepare("SELECT 1 FROM sqlite_master WHERE type='table' AND name IN ('session','session_v2') LIMIT 1")
        .and_then(|mut s| s.exists([]))
        .unwrap_or(false);
    let has_messages = conn
        .prepare(
            "SELECT 1 FROM sqlite_master WHERE type='table' AND name IN ('session_message','message') LIMIT 1",
        )
        .and_then(|mut s| s.exists([]))
        .unwrap_or(false);
    has_session && has_messages
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::Connection;

    #[test]
    fn legacy_message_part_builds_flow() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("opencode.db");
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(
            r"
            CREATE TABLE session (id TEXT PRIMARY KEY, slug TEXT, title TEXT, project_id TEXT, directory TEXT, version TEXT, time_created INTEGER, time_updated INTEGER);
            CREATE TABLE message (id TEXT PRIMARY KEY, session_id TEXT, time_created INTEGER, time_updated INTEGER, data TEXT);
            CREATE TABLE part (id TEXT PRIMARY KEY, message_id TEXT, session_id TEXT, time_created INTEGER, time_updated INTEGER, data TEXT);
            INSERT INTO session VALUES ('s1','slug','My title','p','/tmp','1',1,2);
            ",
        )
        .unwrap();
        conn.execute(
            "INSERT INTO message VALUES ('m1','s1',1,1,?1)",
            [r#"{"role":"user"}"#],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO part VALUES ('p1','m1','s1',1,1,?1)",
            [r#"{"type":"text","text":"hello user"}"#],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO message VALUES ('m2','s1',2,2,?1)",
            [r#"{"role":"assistant"}"#],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO part VALUES ('p2','m2','s1',2,2,?1)",
            [r#"{"type":"text","text":"hi there"}"#],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO part VALUES ('p3','m2','s1',3,3,?1)",
            [r#"{"type":"tool","tool":"bash","state":{"input":{"command":"ls"},"output":"ok"}}"#],
        )
        .unwrap();
        drop(conn);

        let store = OpenCodeStore::open(path).unwrap();
        let graph = store.load_flow("s1").unwrap();
        assert!(graph.nodes.len() >= 3);
        assert!(graph
            .nodes
            .iter()
            .any(|n| n.detail.as_deref() == Some("hello user")));
    }
}