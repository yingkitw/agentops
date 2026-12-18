//! LangSmith offline exports: JSONL (or JSON array) of run trees with `child_runs`.

use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};

use walkdir::WalkDir;

use crate::error::{AgentOpsError, Result};
use crate::json_util::parse_json_value;
use crate::message_text::display_title;
use crate::model::{FlowEdge, FlowGraph, FlowNode, SessionMeta};
use crate::providers::cursor_transcript::{flow_assistant, flow_tool, flow_user};
use crate::store::AgentStore;

pub struct LangSmithStore {
    root: PathBuf,
}

impl LangSmithStore {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    pub fn default_export_root() -> Option<PathBuf> {
        if let Ok(p) = std::env::var("LANGSMITH_EXPORT_DIR") {
            let p = PathBuf::from(p);
            if p.exists() {
                return Some(p);
            }
        }
        directories::UserDirs::new().map(|u| u.home_dir().join("langsmith_exports"))
    }

    fn export_files(&self) -> Result<Vec<PathBuf>> {
        let mut files = Vec::new();
        if self.root.is_file() {
            if is_langsmith_export_file(&self.root) {
                files.push(self.root.clone());
            }
            return Ok(files);
        }
        if !self.root.is_dir() {
            return Ok(files);
        }
        for entry in WalkDir::new(&self.root)
            .max_depth(4)
            .into_iter()
            .filter_map(|e| e.ok())
        {
            let p = entry.path();
            if p.is_file() && is_langsmith_export_file(p) {
                files.push(p.to_path_buf());
            }
        }
        files.sort();
        Ok(files)
    }

    fn load_roots(&self) -> Result<Vec<(String, serde_json::Value)>> {
        let mut roots = Vec::new();
        for path in self.export_files()? {
            let raw = std::fs::read_to_string(&path)?;
            if path.extension().is_some_and(|e| e == "jsonl") {
                for (i, line) in raw.lines().enumerate() {
                    let line = line.trim();
                    if line.is_empty() {
                        continue;
                    }
                    let v = parse_json_value(line)?;
                    if is_langsmith_run(&v) {
                        let id = run_id(&v)
                            .unwrap_or_else(|| format!("{}:{}", path.display(), i + 1));
                        roots.push((id, v));
                    }
                }
            } else {
                let v = parse_json_value(&raw)?;
                if let Some(arr) = v.as_array() {
                    for (i, item) in arr.iter().enumerate() {
                        if is_langsmith_run(item) {
                            let id = run_id(item)
                                .unwrap_or_else(|| format!("{}:{}", path.display(), i + 1));
                            roots.push((id, item.clone()));
                        }
                    }
                } else if is_langsmith_run(&v) {
                    let id = run_id(&v).unwrap_or_else(|| path.display().to_string());
                    roots.push((id, v));
                }
            }
        }
        Ok(roots)
    }

    pub fn flow_from_run(session_id: &str, run: &serde_json::Value) -> FlowGraph {
        let title = run
            .get("name")
            .and_then(|n| n.as_str())
            .map(|s| display_title(s, 80));
        let mut nodes = Vec::new();
        let mut edges = Vec::new();
        let mut prev: Option<String> = None;
        let mut idx = 0usize;
        walk_run(run, &mut idx, &mut prev, &mut nodes, &mut edges);
        FlowGraph {
            session_id: session_id.to_string(),
            title,
            source: "langsmith".to_string(),
            nodes,
            edges,
        }
    }
}

fn walk_run(
    run: &serde_json::Value,
    idx: &mut usize,
    prev: &mut Option<String>,
    nodes: &mut Vec<FlowNode>,
    edges: &mut Vec<FlowEdge>,
) {
    if let Some(node) = node_from_run(run, idx) {
        let id = node.id.clone();
        nodes.push(node);
        if let Some(p) = prev.take() {
            edges.push(FlowEdge {
                from: p,
                to: id.clone(),
                label: None,
            });
        }
        *prev = Some(id);
    }
    if let Some(children) = run.get("child_runs").and_then(|c| c.as_array()) {
        for child in children {
            walk_run(child, idx, prev, nodes, edges);
        }
    }
}

fn node_from_run(run: &serde_json::Value, idx: &mut usize) -> Option<FlowNode> {
    let run_type = run.get("run_type").and_then(|t| t.as_str()).unwrap_or("");
    let name = run.get("name").and_then(|n| n.as_str()).unwrap_or(run_type);
    let id = format!("r-{}", *idx);
    *idx += 1;

    match run_type {
        "tool" => {
            let detail = run.get("inputs").map(|v| v.to_string());
            Some(flow_tool(&id, name, detail))
        }
        "llm" | "chat_model" => {
            let text = run
                .get("outputs")
                .and_then(text_from_io)
                .or_else(|| run.get("inputs").and_then(text_from_io))
                .unwrap_or_else(|| name.to_string());
            Some(flow_assistant(&id, &text))
        }
        "chain" | "retriever" | "prompt" | "parser" => {
            let label = format!("{run_type}: {name}");
            let detail = run
                .get("inputs")
                .or_else(|| run.get("outputs"))
                .map(|v| v.to_string());
            Some(FlowNode {
                id,
                label: crate::providers::cursor_transcript::truncate_label(&label, 80),
                kind: crate::model::NodeKind::GraphNode,
                detail,
            })
        }
        _ => {
            let user_text = run.get("inputs").and_then(text_from_io);
            if run_type == "human" || run_type == "user" || user_text.is_some() {
                let text = user_text.unwrap_or_else(|| name.to_string());
                return Some(flow_user(&id, &text));
            }
            let text = run
                .get("outputs")
                .and_then(text_from_io)
                .or_else(|| run.get("inputs").and_then(text_from_io))
                .unwrap_or_else(|| name.to_string());
            if run_type.is_empty() && text == name {
                return None;
            }
            Some(flow_assistant(&id, &text))
        }
    }
}

fn text_from_io(v: &serde_json::Value) -> Option<String> {
    if let Some(s) = v.as_str() {
        return Some(s.to_string());
    }
    for key in [
        "input",
        "output",
        "question",
        "answer",
        "text",
        "content",
        "messages",
    ] {
        if let Some(t) = v.get(key) {
            if let Some(s) = t.as_str() {
                return Some(s.to_string());
            }
            if let Some(s) = json_messages_to_text(t) {
                return Some(s);
            }
        }
    }
    if let Some(s) = json_messages_to_text(v) {
        return Some(s);
    }
    None
}

fn json_messages_to_text(v: &serde_json::Value) -> Option<String> {
    let arr = v.as_array()?;
    let mut parts = Vec::new();
    for msg in arr {
        let role = msg.get("role").or_else(|| msg.get("type")).and_then(|r| r.as_str());
        let body = msg
            .get("content")
            .and_then(|c| c.as_str())
            .or_else(|| msg.get("text").and_then(|t| t.as_str()))
            .unwrap_or("");
        if body.is_empty() {
            continue;
        }
        parts.push(if let Some(r) = role {
            format!("{r}: {body}")
        } else {
            body.to_string()
        });
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join("\n"))
    }
}

pub fn is_langsmith_run(v: &serde_json::Value) -> bool {
    v.get("run_type").is_some() && v.get("id").or_else(|| v.get("trace_id")).is_some()
}

pub fn is_langsmith_export_file(path: &Path) -> bool {
    let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
    if !(path.extension().is_some_and(|e| e == "jsonl" || e == "json")
        || name.contains("langsmith")
        || name.contains("langchain_export"))
    {
        return false;
    }
    if path.extension().is_some_and(|e| e == "jsonl") {
        if let Ok(f) = File::open(path) {
            let mut lines = BufReader::new(f).lines();
            if let Some(Ok(line)) = lines.next() {
                if let Ok(v) = parse_json_value(&line) {
                    return is_langsmith_run(&v);
                }
            }
        }
        return false;
    }
    if let Ok(raw) = std::fs::read_to_string(path) {
        if let Ok(v) = parse_json_value(&raw) {
            if is_langsmith_run(&v) {
                return true;
            }
            if let Some(arr) = v.as_array() {
                return arr.first().is_some_and(is_langsmith_run);
            }
        }
    }
    false
}

fn run_id(v: &serde_json::Value) -> Option<String> {
    v.get("id")
        .or_else(|| v.get("trace_id"))
        .and_then(|id| id.as_str())
        .map(str::to_string)
}

pub fn open(root: PathBuf) -> Box<dyn AgentStore> {
    Box::new(LangSmithStore::new(root))
}

impl AgentStore for LangSmithStore {
    fn source_id(&self) -> &'static str {
        "langsmith"
    }

    fn list_sessions(&self) -> Result<Vec<SessionMeta>> {
        let mut sessions = Vec::new();
        for (id, run) in self.load_roots()? {
            let title = run
                .get("name")
                .and_then(|n| n.as_str())
                .map(|s| display_title(s, 80));
            sessions.push(SessionMeta {
                id,
                title,
                source: self.source_id().to_string(),
                updated_at: run
                    .get("start_time")
                    .or_else(|| run.get("end_time"))
                    .and_then(|t| t.as_str())
                    .map(str::to_string),
            });
        }
        Ok(sessions)
    }

    fn load_flow(&self, session_id: &str) -> Result<FlowGraph> {
        for (id, run) in self.load_roots()? {
            if id != session_id && !id.starts_with(session_id) {
                continue;
            }
            let graph = Self::flow_from_run(&id, &run);
            if graph.nodes.is_empty() {
                return Err(AgentOpsError::msg(format!(
                    "no flow nodes in langsmith run {id}"
                )));
            }
            return Ok(graph);
        }
        Err(AgentOpsError::msg(format!("langsmith run not found: {session_id}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn run_tree_builds_tool_and_llm_nodes() {
        let run = serde_json::json!({
            "id": "trace-1",
            "name": "agent",
            "run_type": "chain",
            "child_runs": [
                {
                    "id": "c1",
                    "name": "Human",
                    "run_type": "chain",
                    "inputs": { "input": "hello" },
                    "child_runs": []
                },
                {
                    "id": "c2",
                    "name": "WebSearch",
                    "run_type": "tool",
                    "inputs": { "query": "weather" },
                    "child_runs": []
                },
                {
                    "id": "c3",
                    "name": "ChatOpenAI",
                    "run_type": "llm",
                    "outputs": { "output": "sunny" },
                    "child_runs": []
                }
            ]
        });
        let g = LangSmithStore::flow_from_run("trace-1", &run);
        assert!(g.nodes.len() >= 3);
        assert!(g.edges.len() >= 2);
        assert!(g.nodes.iter().any(|n| n.label.contains("tool")));
    }
}