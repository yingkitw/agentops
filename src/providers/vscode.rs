use std::fs;
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OpenFlags};
use walkdir::WalkDir;

use crate::error::{AgentOpsError, Result};
use crate::json_util::parse_json_value;
use crate::message_text::{display_title, normalize_user_body};
use crate::model::{FlowGraph, FlowNode, SessionMeta};
use crate::providers::cursor_transcript::{flow_assistant, flow_tool, flow_user};
use crate::providers::vscode_chatdata;
use crate::store::AgentStore;

/// VS Code / Copilot Chat: `workspaceStorage/*/chatSessions/*.json`,
/// `globalStorage/emptyWindowChatSessions/*.json`, optional Copilot `session-store.db`,
/// and workspace `state.vscdb` chat keys (same as Windsurf-style).
pub struct VsCodeStore {
    user_dir: PathBuf,
}

impl VsCodeStore {
    pub fn new(user_dir: PathBuf) -> Self {
        Self { user_dir }
    }

    pub fn default_user_dir() -> Option<PathBuf> {
        if let Ok(p) = std::env::var("VSCODE_USER_DIR") {
            let p = PathBuf::from(p);
            if p.is_dir() {
                return Some(p);
            }
        }
        for app in ["Code", "Code - Insiders", "VSCodium"] {
            if let Some(p) = app_support_user_dir(app) {
                if p.is_dir() {
                    return Some(p);
                }
            }
        }
        None
    }

    pub fn discover_user_dirs() -> Vec<PathBuf> {
        let mut dirs = Vec::new();
        if let Ok(p) = std::env::var("VSCODE_USER_DIR") {
            let p = PathBuf::from(p);
            if p.is_dir() {
                dirs.push(p);
                return dirs;
            }
        }
        for app in ["Code", "Code - Insiders", "VSCodium"] {
            if let Some(p) = app_support_user_dir(app) {
                if p.is_dir() && !dirs.contains(&p) {
                    dirs.push(p);
                }
            }
        }
        dirs
    }

    fn copilot_session_db(&self) -> Option<PathBuf> {
        let p = self
            .user_dir
            .join("globalStorage/github.copilot-chat/session-store.db");
        p.is_file().then_some(p)
    }

    fn chat_session_files(&self) -> Vec<PathBuf> {
        let mut files = Vec::new();
        let empty = self
            .user_dir
            .join("globalStorage/emptyWindowChatSessions");
        if empty.is_dir() {
            collect_json_sessions(&empty, &mut files);
        }
        let ws = self.user_dir.join("workspaceStorage");
        if ws.is_dir() {
            for entry in WalkDir::new(&ws).max_depth(3).into_iter().filter_map(|e| e.ok()) {
                let p = entry.path();
                if p.is_dir()
                    && p.file_name().is_some_and(|n| n == "chatSessions")
                {
                    collect_json_sessions(p, &mut files);
                }
            }
        }
        files.sort();
        files.dedup();
        files
    }

    fn load_json_session(path: &Path) -> Result<serde_json::Value> {
        let raw = fs::read_to_string(path)?;
        parse_json_value(&raw)
    }

    fn stable_id(path: &Path, doc: &serde_json::Value) -> String {
        let sid = doc
            .get("sessionId")
            .and_then(|v| v.as_str())
            .or_else(|| path.file_stem().and_then(|s| s.to_str()))
            .unwrap_or("unknown");
        let prefix = if path
            .to_string_lossy()
            .contains("emptyWindowChatSessions")
        {
            "global".to_string()
        } else if let Some(ws) = path
            .parent()
            .and_then(|p| p.parent())
            .and_then(|p| p.file_name())
            .and_then(|s| s.to_str())
        {
            ws.to_string()
        } else {
            "vscode".to_string()
        };
        format!("{prefix}:{sid}")
    }

    fn graph_from_json(doc: &serde_json::Value, session_id: &str, source: &str) -> FlowGraph {
        let title = doc
            .get("requests")
            .and_then(|r| r.as_array())
            .and_then(|arr| arr.first())
            .and_then(|req| user_text_from_request(req))
            .map(|t| display_title(&t, 120));

        let mut graph = FlowGraph {
            session_id: session_id.to_string(),
            title,
            source: source.to_string(),
            nodes: Vec::new(),
            edges: Vec::new(),
        };
        let mut prev: Option<String> = None;
        let requests = doc
            .get("requests")
            .and_then(|r| r.as_array())
            .cloned()
            .unwrap_or_default();
        for (ri, req) in requests.iter().enumerate() {
            append_vscode_request(&mut graph, ri, req, &mut prev);
        }
        graph
    }

    fn list_copilot_sqlite(&self) -> Result<Vec<SessionMeta>> {
        let Some(db) = self.copilot_session_db() else {
            return Ok(Vec::new());
        };
        let conn = Connection::open_with_flags(&db, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        let mut stmt = conn.prepare(
            "SELECT id, summary, agent_name, updated_at FROM sessions ORDER BY updated_at DESC",
        )?;
        let rows = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, Option<String>>(1)?,
                    row.get::<_, Option<String>>(2)?,
                    row.get::<_, Option<String>>(3)?,
                ))
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows
            .into_iter()
            .map(|(id, summary, agent, updated)| {
                let title = summary
                    .or(agent)
                    .map(|t| display_title(&t, 80))
                    .filter(|t| !t.is_empty());
                SessionMeta {
                    id: format!("copilot-db:{id}"),
                    title,
                    source: "vscode".to_string(),
                    updated_at: updated,
                }
            })
            .collect())
    }

    fn load_copilot_sqlite(&self, session_id: &str) -> Result<FlowGraph> {
        let id = session_id
            .strip_prefix("copilot-db:")
            .ok_or_else(|| AgentOpsError::msg("not a copilot-db session id"))?;
        let db = self
            .copilot_session_db()
            .ok_or_else(|| AgentOpsError::msg("copilot session-store.db not found"))?;
        let conn = Connection::open_with_flags(&db, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        let title: Option<String> = conn
            .query_row(
                "SELECT summary FROM sessions WHERE id = ?1",
                [id],
                |row| row.get(0),
            )
            .ok();

        let mut stmt =
            conn.prepare("SELECT turn_index, user_message, assistant_response FROM turns WHERE session_id = ?1 ORDER BY turn_index")?;
        let rows = stmt
            .query_map([id], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, Option<String>>(1)?,
                    row.get::<_, Option<String>>(2)?,
                ))
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;

        let mut graph = FlowGraph {
            session_id: session_id.to_string(),
            title: title.map(|t| display_title(&t, 120)),
            source: "vscode".to_string(),
            nodes: Vec::new(),
            edges: Vec::new(),
        };
        let mut prev: Option<String> = None;
        for (turn_index, user, assistant) in rows {
            if let Some(u) = user.filter(|s| !s.trim().is_empty()) {
                let nid = format!("turn-{turn_index}-user");
                graph.nodes.push(flow_user(&nid, &u));
                if let Some(p) = &prev {
                    graph.push_sequential_edge(p, &nid);
                }
                prev = Some(nid);
            }
            if let Some(a) = assistant.filter(|s| !s.trim().is_empty()) {
                let nid = format!("turn-{turn_index}-assistant");
                graph.nodes.push(flow_assistant(&nid, &a));
                if let Some(p) = &prev {
                    graph.push_sequential_edge(p, &nid);
                }
                prev = Some(nid);
            }
        }
        if graph.nodes.is_empty() {
            return Err(AgentOpsError::msg("copilot session has no turns"));
        }
        Ok(graph)
    }
}

fn collect_json_sessions(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = entry.path();
        if p.is_file() && p.extension().is_some_and(|e| e == "json") {
            out.push(p);
        }
    }
}

fn user_text_from_request(req: &serde_json::Value) -> Option<String> {
    if let Some(m) = req.get("message") {
        if let Some(t) = m.get("text").and_then(|x| x.as_str()) {
            return Some(t.to_string());
        }
        if let Some(parts) = m.get("parts").and_then(|p| p.as_array()) {
            let texts: Vec<String> = parts
                .iter()
                .filter_map(|p| p.get("text").and_then(|t| t.as_str()).map(str::to_string))
                .collect();
            if !texts.is_empty() {
                return Some(texts.join("\n"));
            }
        }
    }
    None
}

fn message_value_to_string(v: &serde_json::Value) -> Option<String> {
    if let Some(s) = v.as_str() {
        return Some(s.to_string());
    }
    v.get("value")
        .and_then(|x| x.as_str())
        .map(str::to_string)
}

fn append_vscode_request(
    graph: &mut FlowGraph,
    req_index: usize,
    req: &serde_json::Value,
    prev: &mut Option<String>,
) {
    if let Some(text) = user_text_from_request(req) {
        let nid = format!("req-{req_index}-user");
        graph.nodes.push(flow_user(&nid, &normalize_user_body(&text)));
        if let Some(p) = prev.as_ref() {
            graph.push_sequential_edge(p, &nid);
        }
        *prev = Some(nid);
    }

    let response = req
        .get("response")
        .and_then(|r| r.as_array())
        .cloned()
        .unwrap_or_default();
    let mut chain: Option<String> = None;
    for (pi, part) in response.iter().enumerate() {
        let kind = part.get("kind").and_then(|k| k.as_str());
        let bid = format!("req-{req_index}-p-{pi}");
        let node: Option<FlowNode> = match kind {
            Some("toolInvocationSerialized") => {
                let name = part
                    .get("toolId")
                    .and_then(|n| n.as_str())
                    .unwrap_or("tool");
                let detail = message_value_to_string(
                    part.get("invocationMessage").unwrap_or(part),
                )
                .or_else(|| message_value_to_string(part.get("pastTenseMessage").unwrap_or(part)));
                Some(flow_tool(&bid, name, detail))
            }
            Some("textEditGroup") => {
                let uri = part
                    .get("uri")
                    .and_then(|u| {
                        u.get("fsPath")
                            .and_then(|p| p.as_str())
                            .or_else(|| u.as_str())
                    })
                    .unwrap_or("file");
                let detail = {
                    let s = part.to_string();
                    if s.len() > 8000 {
                        format!("{s:8000}…")
                    } else {
                        s
                    }
                };
                Some(flow_tool(&bid, "edit", Some(detail))).map(|mut n| {
                    n.label = format!("tool: edit ({uri})");
                    n
                })
            }
            Some("inlineReference") | Some("codeblockUri") | Some("undoStop") => None,
            Some(_) | None => part
                .get("value")
                .and_then(message_value_to_string)
                .filter(|s| !s.trim().is_empty())
                .map(|t| flow_assistant(&bid, &t)),
        };
        let Some(node) = node else { continue };
        let nid = node.id.clone();
        graph.nodes.push(node);
        match (chain.as_ref(), prev.as_ref()) {
            (None, Some(p)) => graph.push_sequential_edge(p, &nid),
            (Some(c), _) => graph.push_sequential_edge(c, &nid),
            _ => {}
        }
        chain = Some(nid);
    }
    if let Some(c) = chain {
        *prev = Some(c);
    }
}

pub fn open(user_dir: PathBuf) -> Box<dyn AgentStore> {
    Box::new(VsCodeStore::new(user_dir))
}

impl AgentStore for VsCodeStore {
    fn source_id(&self) -> &'static str {
        "vscode"
    }

    fn list_sessions(&self) -> Result<Vec<SessionMeta>> {
        let mut sessions = self.list_copilot_sqlite()?;
        for path in self.chat_session_files() {
            let Ok(doc) = Self::load_json_session(&path) else {
                continue;
            };
            let requests = doc.get("requests").and_then(|r| r.as_array());
            if requests.is_none_or(|a| a.is_empty()) {
                continue;
            }
            let id = Self::stable_id(&path, &doc);
            let title = doc
                .get("requests")
                .and_then(|r| r.as_array())
                .and_then(|arr| arr.first())
                .and_then(|req| user_text_from_request(req))
                .map(|t| display_title(&t, 80));
            sessions.push(SessionMeta {
                id,
                title,
                source: self.source_id().to_string(),
                updated_at: path
                    .metadata()
                    .ok()
                    .and_then(|m| m.modified().ok())
                    .map(|t| format!("{t:?}")),
            });
        }
        Ok(sessions)
    }

    fn load_flow(&self, session_id: &str) -> Result<FlowGraph> {
        if session_id.starts_with("copilot-db:") {
            return self.load_copilot_sqlite(session_id);
        }
        for path in self.chat_session_files() {
            let Ok(doc) = Self::load_json_session(&path) else {
                continue;
            };
            let id = Self::stable_id(&path, &doc);
            if id != session_id
                && !id.ends_with(session_id)
                && !session_id.ends_with(&id)
                && doc
                    .get("sessionId")
                    .and_then(|s| s.as_str())
                    .is_none_or(|s| s != session_id)
            {
                continue;
            }
            let graph = Self::graph_from_json(&doc, &id, self.source_id());
            if !graph.nodes.is_empty() {
                return Ok(graph);
            }
        }
        Err(AgentOpsError::msg(format!(
            "vscode chat session not found: {session_id}"
        )))
    }
}

pub fn is_vscode_user_dir(path: &Path) -> bool {
    path.is_dir()
        && (path.join("workspaceStorage").is_dir() || path.join("globalStorage").is_dir())
}

fn app_support_user_dir(app: &str) -> Option<PathBuf> {
    vscode_chatdata::app_support_workspace_storage(app)
        .and_then(|ws| ws.parent().map(Path::to_path_buf))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_graph_from_request_fixture() {
        let doc: serde_json::Value = serde_json::json!({
            "sessionId": "abc",
            "requests": [{
                "message": { "text": "hello vscode" },
                "response": [
                    { "kind": "toolInvocationSerialized", "toolId": "search", "invocationMessage": { "value": "Searching" } },
                    { "value": "Done." }
                ]
            }]
        });
        let g = VsCodeStore::graph_from_json(&doc, "ws:abc", "vscode");
        assert!(g.nodes.len() >= 3);
        assert!(g.nodes.iter().any(|n| n.detail.as_deref().map(|d| d.contains("hello")).unwrap_or(false)));
    }
}