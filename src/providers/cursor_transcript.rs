use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};

use walkdir::WalkDir;

use crate::error::{AgentOpsError, Result};
use crate::json_util::parse_json_value;
use crate::model::{FlowGraph, FlowNode, NodeKind, SessionMeta};
use crate::store::AgentStore;

pub struct CursorTranscriptStore {
    root: PathBuf,
}

impl CursorTranscriptStore {
    pub fn open(root: PathBuf) -> Result<Self> {
        Ok(Self { root })
    }

    fn transcript_files(&self) -> Result<Vec<PathBuf>> {
        let mut files = Vec::new();
        if self.root.is_file() && self.root.extension().is_some_and(|e| e == "jsonl") {
            files.push(self.root.clone());
            return Ok(files);
        }
        for entry in WalkDir::new(&self.root)
            .into_iter()
            .filter_map(|e| e.ok())
        {
            let p = entry.path();
            if p.is_file()
                && p.extension().is_some_and(|e| e == "jsonl")
                && p.to_string_lossy().contains("agent-transcripts")
            {
                files.push(p.to_path_buf());
            }
        }
        files.sort();
        Ok(files)
    }

    fn session_id_for(path: &Path) -> String {
        path.file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("unknown")
            .to_string()
    }

    fn title_from_file(path: &Path) -> Option<String> {
        let file = File::open(path).ok()?;
        let reader = BufReader::new(file);
        for line in reader.lines().map_while(std::result::Result::ok) {
            let value = parse_json_value(&line).ok()?;
            if value.get("role").and_then(|r| r.as_str()) != Some("user") {
                continue;
            }
            let text = value
                .pointer("/message/content")
                .and_then(|c| c.as_array())
                .and_then(|arr| {
                    arr.iter().find_map(|item| {
                        if item.get("type").and_then(|t| t.as_str()) == Some("text") {
                            item.get("text").and_then(|t| t.as_str())
                        } else {
                            None
                        }
                    })
                })?;
            return Some(crate::message_text::display_title(text, 80));
        }
        None
    }
}

impl AgentStore for CursorTranscriptStore {
    fn source_id(&self) -> &'static str {
        "cursor-transcript"
    }

    fn list_sessions(&self) -> Result<Vec<SessionMeta>> {
        let mut sessions = Vec::new();
        for path in self.transcript_files()? {
            let id = Self::session_id_for(&path);
            let title = Self::title_from_file(&path);
            sessions.push(SessionMeta {
                id,
                title,
                source: self.source_id().to_string(),
                updated_at: path
                    .metadata()
                    .ok()
                    .and_then(|m| m.modified().ok())
                    .map(|t| format!("{:?}", t)),
            });
        }
        Ok(sessions)
    }

    fn load_flow(&self, session_id: &str) -> Result<FlowGraph> {
        let path = self
            .transcript_files()?
            .into_iter()
            .find(|p| Self::session_id_for(p) == session_id || p.to_string_lossy().contains(session_id))
            .ok_or_else(|| AgentOpsError::msg(format!("transcript not found: {session_id}")))?;

        let title = Self::title_from_file(&path);
        let file = File::open(&path)?;
        let reader = BufReader::new(file);

        let mut graph = FlowGraph {
            session_id: session_id.to_string(),
            title,
            source: self.source_id().to_string(),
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
            let role = value.get("role").and_then(|r| r.as_str()).unwrap_or("unknown");
            let content = value
                .pointer("/message/content")
                .and_then(|c| c.as_array())
                .cloned()
                .unwrap_or_default();

            let turn_id = format!("line-{line_idx}");
            line_idx += 1;

            if role == "user" {
                let text = content
                    .iter()
                    .find_map(|item| {
                        if item.get("type").and_then(|t| t.as_str()) == Some("text") {
                            item.get("text").and_then(|t| t.as_str())
                        } else {
                            None
                        }
                    })
                    .unwrap_or("(user)");
                graph.nodes.push(flow_user(&turn_id, text));
                if let Some(p) = &prev {
                    graph.push_sequential_edge(p, &turn_id);
                }
                prev = Some(turn_id);
                continue;
            }

            if role == "assistant" {
                let mut tool_nodes = Vec::new();
                let mut text_only = String::new();
                for item in &content {
                    let ty = item.get("type").and_then(|t| t.as_str()).unwrap_or("");
                    if ty == "text" {
                        if let Some(t) = item.get("text").and_then(|x| x.as_str()) {
                            append_block(&mut text_only, t);
                        }
                    } else if ty == "tool_use" {
                        let name = item
                            .get("name")
                            .and_then(|n| n.as_str())
                            .unwrap_or("tool");
                        let tool_id = format!("{turn_id}-tool-{}", tool_nodes.len());
                        tool_nodes.push(flow_tool(&tool_id, name, tool_use_detail(item)));
                    }
                }

                if tool_nodes.is_empty() {
                    graph.nodes.push(flow_assistant(&turn_id, &text_only));
                    if let Some(p) = &prev {
                        graph.push_sequential_edge(p, &turn_id);
                    }
                    prev = Some(turn_id);
                } else {
                    let hub_id = format!("{turn_id}-assistant");
                    graph.nodes.push(flow_assistant(
                        &hub_id,
                        if text_only.is_empty() { "(tools)" } else { &text_only },
                    ));
                    if let Some(p) = &prev {
                        graph.push_sequential_edge(p, &hub_id);
                    }
                    let mut last = hub_id.clone();
                    for tool in tool_nodes {
                        graph.push_sequential_edge(&last, &tool.id);
                        graph.nodes.push(tool);
                        last = graph.nodes.last().unwrap().id.clone();
                    }
                    prev = Some(last);
                }
            }
        }

        if graph.nodes.is_empty() {
            return Err(AgentOpsError::msg("empty transcript"));
        }
        Ok(graph)
    }
}

pub(crate) fn flow_user(id: &str, text: &str) -> FlowNode {
    let body = crate::message_text::normalize_user_body(text);
    let detail = if body.is_empty() {
        text.to_string()
    } else if body == text.trim() {
        body.clone()
    } else {
        format!("{body}\n\n---\n{text}")
    };
    FlowNode {
        id: id.to_string(),
        label: truncate_label(
            if body.is_empty() { text } else { &body },
            80,
        ),
        detail: Some(detail),
        kind: NodeKind::User,
    }
}

pub(crate) fn flow_tool(id: &str, name: &str, detail: Option<String>) -> FlowNode {
    FlowNode {
        id: id.to_string(),
        label: format!("tool: {name}"),
        detail,
        kind: NodeKind::Tool,
    }
}

pub(crate) fn flow_assistant(id: &str, detail: &str) -> FlowNode {
    let trimmed = detail.trim();
    let label = if trimmed.is_empty() {
        "assistant".to_string()
    } else {
        truncate_label(trimmed, 80)
    };
    FlowNode {
        id: id.to_string(),
        label,
        detail: (!trimmed.is_empty()).then(|| trimmed.to_string()),
        kind: NodeKind::Assistant,
    }
}

/// Human-readable transcript from Anthropic-style `content` blocks.
pub(crate) fn format_content_array(content: &[serde_json::Value]) -> String {
    let mut out = String::new();
    for item in content {
        let ty = item.get("type").and_then(|t| t.as_str()).unwrap_or("");
        match ty {
            "text" | "reasoning" => {
                if let Some(t) = item.get("text").and_then(|x| x.as_str()) {
                    let prefix = if ty == "reasoning" {
                        "Reasoning:\n"
                    } else {
                        ""
                    };
                    append_block(&mut out, &format!("{prefix}{t}"));
                }
            }
            "tool_use" | "tool-call" | "tool_call" => {
                let name = item
                    .get("name")
                    .and_then(|n| n.as_str())
                    .unwrap_or("tool");
                let input = item.get("input").cloned().unwrap_or(serde_json::Value::Null);
                let input_str = serde_json::to_string_pretty(&input)
                    .unwrap_or_else(|_| input.to_string());
                append_block(&mut out, &format!("Tool: {name}\n{input_str}"));
            }
            "tool_result" | "tool-result" => {
                let name = item
                    .get("name")
                    .or_else(|| item.get("tool_use_id"))
                    .and_then(|n| n.as_str())
                    .unwrap_or("tool");
                let body = item
                    .get("content")
                    .map(|c| c.to_string())
                    .or_else(|| item.get("text").and_then(|t| t.as_str()).map(str::to_string))
                    .unwrap_or_default();
                append_block(&mut out, &format!("Tool result ({name}):\n{body}"));
            }
            _ => {}
        }
    }
    out
}

pub(crate) fn tool_use_detail(item: &serde_json::Value) -> Option<String> {
    let name = item
        .get("name")
        .or_else(|| item.get("toolName"))
        .and_then(|n| n.as_str())
        .unwrap_or("tool");
    let input = item
        .get("input")
        .or_else(|| item.get("arguments"))
        .cloned()
        .unwrap_or(serde_json::Value::Null);
    let input_str =
        serde_json::to_string_pretty(&input).unwrap_or_else(|_| input.to_string());
    Some(format!("Tool: {name}\n{input_str}"))
}

fn append_block(out: &mut String, block: &str) {
    if block.trim().is_empty() {
        return;
    }
    if !out.is_empty() {
        out.push_str("\n\n");
    }
    out.push_str(block);
}

pub(crate) fn truncate_label(s: &str, max: usize) -> String {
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