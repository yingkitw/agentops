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
            return Some(truncate_label(text, 80));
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
                graph.nodes.push(FlowNode {
                    id: turn_id.clone(),
                    label: truncate_label(text, 80),
                    kind: NodeKind::User,
                });
                if let Some(p) = &prev {
                    graph.push_sequential_edge(p, &turn_id);
                }
                prev = Some(turn_id);
                continue;
            }

            if role == "assistant" {
                let mut tool_nodes = Vec::new();
                let mut has_text = false;
                for item in &content {
                    let ty = item.get("type").and_then(|t| t.as_str()).unwrap_or("");
                    if ty == "text" {
                        has_text = true;
                    } else if ty == "tool_use" {
                        let name = item
                            .get("name")
                            .and_then(|n| n.as_str())
                            .unwrap_or("tool");
                        let tool_id = format!("{turn_id}-tool-{}", tool_nodes.len());
                        tool_nodes.push(FlowNode {
                            id: tool_id,
                            label: format!("tool: {name}"),
                            kind: NodeKind::Tool,
                        });
                    }
                }

                if has_text && tool_nodes.is_empty() {
                    graph.nodes.push(FlowNode {
                        id: turn_id.clone(),
                        label: "assistant".to_string(),
                        kind: NodeKind::Assistant,
                    });
                    if let Some(p) = &prev {
                        graph.push_sequential_edge(p, &turn_id);
                    }
                    prev = Some(turn_id);
                } else if !tool_nodes.is_empty() {
                    let hub_id = format!("{turn_id}-assistant");
                    graph.nodes.push(FlowNode {
                        id: hub_id.clone(),
                        label: "assistant".to_string(),
                        kind: NodeKind::Assistant,
                    });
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