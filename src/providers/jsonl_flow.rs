use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};

use walkdir::WalkDir;

use crate::error::{AgentOpsError, Result};
use crate::json_util::parse_json_value;
use crate::model::{FlowGraph, SessionMeta};
use crate::store::AgentStore;

#[derive(Debug, Clone, Copy)]
pub enum JsonlFlavor {
    ClaudeCode,
    Codex,
    Pi,
}

pub struct JsonlDirectoryStore {
    source_id: &'static str,
    flavor: JsonlFlavor,
    root: PathBuf,
}

impl JsonlDirectoryStore {
    pub fn new(source_id: &'static str, flavor: JsonlFlavor, root: PathBuf) -> Self {
        Self {
            source_id,
            flavor,
            root,
        }
    }

    fn jsonl_files(&self) -> Result<Vec<PathBuf>> {
        let mut files = Vec::new();
        if self.root.is_file() && self.root.extension().is_some_and(|e| e == "jsonl") {
            files.push(self.root.clone());
            return Ok(files);
        }
        if !self.root.is_dir() {
            return Ok(files);
        }
        for entry in WalkDir::new(&self.root)
            .into_iter()
            .filter_map(|e| e.ok())
        {
            let p = entry.path();
            if p.is_file() && p.extension().is_some_and(|e| e == "jsonl") {
                files.push(p.to_path_buf());
            }
        }
        files.sort();
        Ok(files)
    }

    fn session_id(path: &Path) -> String {
        path.file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("unknown")
            .to_string()
    }

    fn title_from_path(path: &Path, flavor: JsonlFlavor) -> Option<String> {
        let file = File::open(path).ok()?;
        let reader = BufReader::new(file);
        for line in reader.lines().map_while(std::result::Result::ok) {
            if let Ok(v) = parse_json_value(&line) {
                if let Some(t) = title_from_value(&v, flavor) {
                    return Some(crate::providers::cursor_transcript::truncate_label(
                        &t, 80,
                    ));
                }
            }
        }
        None
    }
}

impl AgentStore for JsonlDirectoryStore {
    fn source_id(&self) -> &'static str {
        self.source_id
    }

    fn list_sessions(&self) -> Result<Vec<SessionMeta>> {
        let mut sessions = Vec::new();
        for path in self.jsonl_files()? {
            let id = Self::session_id(&path);
            let title = Self::title_from_path(&path, self.flavor);
            sessions.push(SessionMeta {
                id,
                title,
                source: self.source_id.to_string(),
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
        let path = self
            .jsonl_files()?
            .into_iter()
            .find(|p| Self::session_id(p) == session_id || p.to_string_lossy().contains(session_id))
            .ok_or_else(|| AgentOpsError::msg(format!("jsonl session not found: {session_id}")))?;

        let title = Self::title_from_path(&path, self.flavor);
        let file = File::open(&path)?;
        let reader = BufReader::new(file);

        let mut graph = FlowGraph {
            session_id: session_id.to_string(),
            title,
            source: self.source_id.to_string(),
            nodes: Vec::new(),
            edges: Vec::new(),
        };

        let mut prev: Option<String> = None;
        let mut line_idx = 0usize;

        for line in reader.lines() {
            let line = line?;
            if line.trim().is_empty() {
                continue;
            }
            let value = parse_json_value(&line)?;
            apply_line(&mut graph, self.flavor, &value, line_idx, &mut prev);
            line_idx += 1;
        }

        if graph.nodes.is_empty() {
            return Err(AgentOpsError::msg(format!(
                "no flow nodes parsed from {}",
                path.display()
            )));
        }
        Ok(graph)
    }
}

fn title_from_value(value: &serde_json::Value, flavor: JsonlFlavor) -> Option<String> {
    match flavor {
        JsonlFlavor::Pi => value
            .get("message")
            .and_then(|m| m.get("role"))
            .filter(|r| r.as_str() == Some("user"))
            .and_then(|_| user_text_from_message(value.get("message")?)),
        JsonlFlavor::Codex => {
            if value.get("type").and_then(|t| t.as_str()) != Some("response_item") {
                return None;
            }
            let payload = value.get("payload")?;
            if payload.get("role").and_then(|r| r.as_str()) != Some("user") {
                return None;
            }
            user_text_from_message(payload)
        }
        JsonlFlavor::ClaudeCode => {
            let ty = value.get("type").and_then(|t| t.as_str())?;
            if ty != "user" && ty != "human" {
                return None;
            }
            value
                .get("message")
                .and_then(user_text_from_message)
                .or_else(|| value.get("content").and_then(|c| c.as_str().map(str::to_string)))
        }
    }
}

fn user_text_from_message(msg: &serde_json::Value) -> Option<String> {
    if let Some(s) = msg.get("content").and_then(|c| c.as_str()) {
        return Some(s.to_string());
    }
    msg.get("content")
        .and_then(|c| c.as_array())
        .and_then(|arr| {
            arr.iter().find_map(|b| {
                if b.get("type").and_then(|t| t.as_str()) == Some("text") {
                    b.get("text").and_then(|t| t.as_str()).map(str::to_string)
                } else if b.get("type").and_then(|t| t.as_str()) == Some("input_text") {
                    b.get("text").and_then(|t| t.as_str()).map(str::to_string)
                } else {
                    None
                }
            })
        })
}

pub fn apply_line(
    graph: &mut FlowGraph,
    flavor: JsonlFlavor,
    value: &serde_json::Value,
    line_idx: usize,
    prev: &mut Option<String>,
) {
    match flavor {
        JsonlFlavor::ClaudeCode => apply_claude_line(graph, value, line_idx, prev),
        JsonlFlavor::Codex => apply_codex_line(graph, value, line_idx, prev),
        JsonlFlavor::Pi => apply_pi_line(graph, value, line_idx, prev),
    }
}

fn apply_claude_line(
    graph: &mut FlowGraph,
    value: &serde_json::Value,
    line_idx: usize,
    prev: &mut Option<String>,
) {
    let ty = value.get("type").and_then(|t| t.as_str()).unwrap_or("");
    let node_id = format!("line-{line_idx}");

    if ty == "user" || ty == "human" {
        let label = value
            .get("message")
            .and_then(user_text_from_message)
            .or_else(|| value.get("content").and_then(|c| c.as_str()).map(str::to_string))
            .unwrap_or_else(|| "(user)".to_string());
        push_user(graph, &node_id, &label, prev);
        return;
    }
    if ty == "assistant" {
        push_assistant_with_tools(graph, &node_id, value.get("message"), prev);
        return;
    }
    if ty == "tool_use" || ty == "tool_result" {
        let name = value
            .get("name")
            .or_else(|| value.get("toolName"))
            .and_then(|n| n.as_str())
            .unwrap_or(ty);
        let detail = Some(value.to_string());
        push_tool(graph, &node_id, name, detail, prev);
    }
    if let Some(msg) = value.get("message") {
        let role = msg.get("role").and_then(|r| r.as_str()).unwrap_or("");
        match role {
            "user" => {
                let label = user_text_from_message(msg).unwrap_or_else(|| "(user)".to_string());
                push_user(graph, &node_id, &label, prev);
            }
            "assistant" => push_assistant_with_tools(graph, &node_id, Some(msg), prev),
            "tool" | "toolResult" => {
                let name = msg
                    .get("toolName")
                    .and_then(|n| n.as_str())
                    .unwrap_or("tool");
                let detail = Some(msg.to_string());
                push_tool(graph, &node_id, name, detail, prev);
            }
            _ => {}
        }
    }
}

fn apply_codex_line(
    graph: &mut FlowGraph,
    value: &serde_json::Value,
    line_idx: usize,
    prev: &mut Option<String>,
) {
    if value.get("type").and_then(|t| t.as_str()) != Some("response_item") {
        return;
    }
    let Some(payload) = value.get("payload") else {
        return;
    };
    let node_id = format!("line-{line_idx}");
    let role = payload.get("role").and_then(|r| r.as_str()).unwrap_or("");
    if role == "user" {
        let label = user_text_from_message(payload).unwrap_or_else(|| "(user)".to_string());
        push_user(graph, &node_id, &label, prev);
    } else if role == "assistant" {
        push_assistant_with_tools(graph, &node_id, Some(payload), prev);
    }
}

fn apply_pi_line(
    graph: &mut FlowGraph,
    value: &serde_json::Value,
    line_idx: usize,
    prev: &mut Option<String>,
) {
    if value.get("type").and_then(|t| t.as_str()) != Some("message") {
        return;
    }
    let Some(msg) = value.get("message") else {
        return;
    };
    let node_id = format!("line-{line_idx}");
    match msg.get("role").and_then(|r| r.as_str()) {
        Some("user") => {
            let label = user_text_from_message(msg).unwrap_or_else(|| "(user)".to_string());
            push_user(graph, &node_id, &label, prev);
        }
        Some("assistant") => push_assistant_with_tools(graph, &node_id, Some(msg), prev),
        Some("toolResult") => {
            let name = msg
                .get("toolName")
                .and_then(|n| n.as_str())
                .unwrap_or("tool");
            let detail = Some(msg.to_string());
            push_tool(graph, &node_id, name, detail, prev);
        }
        _ => {}
    }
}

fn push_user(graph: &mut FlowGraph, id: &str, label: &str, prev: &mut Option<String>) {
    graph.nodes.push(crate::providers::cursor_transcript::flow_user(id, label));
    if let Some(p) = prev.as_ref() {
        graph.push_sequential_edge(p, id);
    }
    *prev = Some(id.to_string());
}

fn push_tool(
    graph: &mut FlowGraph,
    id: &str,
    name: &str,
    detail: Option<String>,
    prev: &mut Option<String>,
) {
    graph.nodes.push(crate::providers::cursor_transcript::flow_tool(
        id, name, detail,
    ));
    if let Some(p) = prev.as_ref() {
        graph.push_sequential_edge(p, id);
    }
    *prev = Some(id.to_string());
}

fn push_assistant_with_tools(
    graph: &mut FlowGraph,
    base_id: &str,
    msg: Option<&serde_json::Value>,
    prev: &mut Option<String>,
) {
    use crate::providers::cursor_transcript::{
        flow_assistant, flow_tool, format_content_array, tool_use_detail,
    };

    let mut text_only = String::new();
    let mut tool_nodes = Vec::new();
    if let Some(m) = msg {
        if let Some(arr) = m.get("content").and_then(|c| c.as_array()) {
            for block in arr {
                let bt = block.get("type").and_then(|t| t.as_str()).unwrap_or("");
                if bt == "text" {
                    if let Some(t) = block.get("text").and_then(|x| x.as_str()) {
                        if !text_only.is_empty() {
                            text_only.push_str("\n\n");
                        }
                        text_only.push_str(t);
                    }
                } else if bt == "tool_use" || bt == "tool-call" || bt == "tool_call" {
                    let name = block
                        .get("name")
                        .or_else(|| block.get("toolName"))
                        .and_then(|n| n.as_str())
                        .unwrap_or("tool");
                    let i = tool_nodes.len();
                    let tid = format!("{base_id}-tool-{i}");
                    tool_nodes.push(flow_tool(&tid, name, tool_use_detail(block)));
                }
            }
        }
        if text_only.is_empty() {
            if let Some(s) = m.get("text").and_then(|t| t.as_str()) {
                text_only = s.to_string();
            } else if !tool_nodes.is_empty() {
                text_only = format_content_array(
                    m.get("content")
                        .and_then(|c| c.as_array())
                        .map(|a| a.as_slice())
                        .unwrap_or(&[]),
                );
            }
        }
    }
    let hub = format!("{base_id}-assistant");
    let hub_body = if text_only.trim().is_empty() && !tool_nodes.is_empty() {
        "(tools)"
    } else {
        text_only.as_str()
    };
    graph.nodes.push(flow_assistant(&hub, hub_body));
    if let Some(p) = prev.as_ref() {
        graph.push_sequential_edge(p, &hub);
    }
    let mut last = hub;
    for tool in tool_nodes {
        graph.push_sequential_edge(&last, &tool.id);
        graph.nodes.push(tool);
        last = graph.nodes.last().unwrap().id.clone();
    }
    *prev = Some(last);
}