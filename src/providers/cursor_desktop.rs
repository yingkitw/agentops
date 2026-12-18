use std::collections::HashSet;
use std::path::PathBuf;

use rusqlite::{Connection, OpenFlags};
use serde::Deserialize;

use crate::error::{AgentOpsError, Result};
use crate::json_util::parse_json_value;
use crate::model::{FlowGraph, FlowNode, NodeKind, SessionMeta};
use crate::store::AgentStore;
use crate::time_util::{normalize_session_updated_at, updated_at_sort_key};

pub struct CursorDesktopStore {
    path: PathBuf,
    conn: Connection,
}

impl CursorDesktopStore {
    pub fn open(path: PathBuf) -> Result<Self> {
        let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI;
        let conn = Connection::open_with_flags(&path, flags)?;
        Ok(Self { path, conn })
    }

    fn composer_ids(&self) -> Result<Vec<String>> {
        let mut stmt = self
            .conn
            .prepare("SELECT key FROM cursorDiskKV WHERE key LIKE 'composerData:%'")?;
        let ids = stmt
            .query_map([], |row| {
                let key: String = row.get(0)?;
                Ok(key
                    .strip_prefix("composerData:")
                    .unwrap_or(&key)
                    .to_string())
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(ids)
    }

    fn load_composer_json(&self, composer_id: &str) -> Result<serde_json::Value> {
        let key = format!("composerData:{composer_id}");
        let mut stmt = self
            .conn
            .prepare("SELECT value FROM cursorDiskKV WHERE key = ?1")?;
        let value: String = stmt
            .query_row([&key], |row| row.get(0))
            .map_err(|e| AgentOpsError::msg(format!("missing {key}: {e}")))?;
        parse_json_value(&value)
    }

    fn load_bubble_json(&self, composer_id: &str, bubble_id: &str) -> Result<serde_json::Value> {
        let key = format!("bubbleId:{composer_id}:{bubble_id}");
        let mut stmt = self
            .conn
            .prepare("SELECT value FROM cursorDiskKV WHERE key = ?1")?;
        let value: String = stmt.query_row([&key], |row| row.get(0))?;
        parse_json_value(&value)
    }

    fn sub_composer_ids(composer: &serde_json::Value) -> Vec<String> {
        composer
            .get("subComposerIds")
            .and_then(|v| serde_json::from_value::<Vec<String>>(v.clone()).ok())
            .unwrap_or_default()
            .into_iter()
            .filter(|id| !id.is_empty())
            .collect()
    }

    fn parent_composer_id(composer: &serde_json::Value) -> Option<String> {
        for key in [
            "parentComposerId",
            "parentId",
            "rootComposerId",
            "createdFromComposerId",
            "sourceComposerId",
        ] {
            if let Some(s) = composer.get(key).and_then(|v| v.as_str()) {
                let s = s.trim();
                if !s.is_empty() {
                    return Some(s.to_string());
                }
            }
        }
        None
    }

    fn is_task_orphan_id(id: &str) -> bool {
        id.starts_with("task-toolu") || id.starts_with("task-")
    }

    /// `task-toolu_*` (and `task-*`) composers that name this parent but are not in `subComposerIds`.
    fn orphan_task_sub_ids(&self, parent_id: &str) -> Result<Vec<String>> {
        let mut stmt = self.conn.prepare(
            "SELECT key FROM cursorDiskKV WHERE key LIKE 'composerData:task-%'",
        )?;
        let keys = stmt
            .query_map([], |row| row.get::<_, String>(0))?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        let mut out = Vec::new();
        for key in keys {
            let Some(child_id) = key.strip_prefix("composerData:") else {
                continue;
            };
            if !Self::is_task_orphan_id(child_id) {
                continue;
            }
            let Ok(composer) = self.load_composer_json(child_id) else {
                continue;
            };
            if Self::parent_composer_id(&composer).as_deref() == Some(parent_id) {
                out.push(child_id.to_string());
            }
        }
        out.sort();
        out.dedup();
        Ok(out)
    }

    fn merged_sub_ids(&self, composer: &serde_json::Value, parent_id: &str) -> Result<Vec<String>> {
        let mut ids = Self::sub_composer_ids(composer);
        for orphan in self.orphan_task_sub_ids(parent_id)? {
            if !ids.contains(&orphan) {
                ids.push(orphan);
            }
        }
        Ok(ids)
    }

    fn hidden_orphan_session_ids(&self) -> Result<HashSet<String>> {
        let mut hidden = HashSet::new();
        let mut stmt = self.conn.prepare(
            "SELECT key FROM cursorDiskKV WHERE key LIKE 'composerData:task-%'",
        )?;
        let keys = stmt
            .query_map([], |row| row.get::<_, String>(0))?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        for key in keys {
            let Some(child_id) = key.strip_prefix("composerData:") else {
                continue;
            };
            if !Self::is_task_orphan_id(child_id) {
                continue;
            }
            let Ok(composer) = self.load_composer_json(child_id) else {
                continue;
            };
            if Self::parent_composer_id(&composer).is_some() {
                hidden.insert(child_id.to_string());
            }
        }
        Ok(hidden)
    }

    fn prefix_for_composer(composer_id: &str) -> String {
        let short = composer_id.chars().take(8).collect::<String>();
        format!("sub-{short}-")
    }

    fn append_bubble_flow(
        &self,
        graph: &mut FlowGraph,
        session_id: &str,
        id_prefix: &str,
        headers: &[BubbleHeader],
    ) -> Result<Option<String>> {
        let mut prev_turn_tail: Option<String> = None;

        for (idx, header) in headers.iter().enumerate() {
            let bubble = self.load_bubble_json(session_id, &header.bubble_id)?;
            let node_id = format!("{id_prefix}turn-{idx}");

            match header.bubble_type {
                1 => {
                    let text = bubble
                        .get("text")
                        .and_then(|t| t.as_str())
                        .unwrap_or("(user)");
                    graph.nodes.push(crate::providers::cursor_transcript::flow_user(
                        &node_id, text,
                    ));
                }
                2 => {
                    if let Some(tool) = bubble.get("toolFormerData") {
                        let tf: ToolFormerData = serde_json::from_value(tool.clone())
                            .unwrap_or(ToolFormerData { name: None });
                        let name = tf.name.as_deref().unwrap_or("tool");
                        let detail = tool
                            .get("rawArgs")
                            .and_then(|r| r.as_str())
                            .map(str::to_string)
                            .or_else(|| Some(tool.to_string()));
                        graph.nodes.push(
                            crate::providers::cursor_transcript::flow_tool(
                                &node_id,
                                name,
                                detail,
                            ),
                        );
                        if let Some(prev) = &prev_turn_tail {
                            graph.push_sequential_edge(prev, &node_id);
                        }
                        prev_turn_tail = Some(node_id);
                        continue;
                    }
                    let full = bubble
                        .get("text")
                        .and_then(|t| t.as_str())
                        .unwrap_or("");
                    graph.nodes.push(crate::providers::cursor_transcript::flow_assistant(
                        &node_id, full,
                    ));
                }
                _ => {
                    graph.nodes.push(FlowNode {
                        id: node_id.clone(),
                        label: format!("bubble type {}", header.bubble_type),
                        kind: NodeKind::Assistant,
                        detail: Some(bubble.to_string()),
                    });
                }
            }

            if let Some(prev) = &prev_turn_tail {
                graph.push_sequential_edge(prev, &node_id);
            }
            prev_turn_tail = Some(node_id);
        }

        Ok(prev_turn_tail)
    }

    fn merge_subcomposers(
        &self,
        graph: &mut FlowGraph,
        composer: &serde_json::Value,
        composer_id: &str,
        parent_tail: Option<String>,
        visited: &mut HashSet<String>,
    ) -> Result<()> {
        let subs = self.merged_sub_ids(composer, composer_id)?;
        let mut attach_from = parent_tail;

        for sub_id in subs {
            if visited.contains(&sub_id) {
                continue;
            }
            let Ok(sub_composer) = self.load_composer_json(&sub_id) else {
                continue;
            };
            let prefix = Self::prefix_for_composer(&sub_id);
            let sub_title = sub_composer
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or("subagent");
            let bridge_id = format!("{}entry", prefix);
            graph.nodes.push(FlowNode {
                id: bridge_id.clone(),
                label: format!("subagent: {}", truncate_label(sub_title, 60)),
                kind: NodeKind::GraphNode,
                detail: None,
            });
            if let Some(from) = &attach_from {
                graph.push_labeled_edge(from, &bridge_id, "subComposer");
            }

            let headers: Vec<BubbleHeader> = sub_composer
                .get("fullConversationHeadersOnly")
                .and_then(|v| serde_json::from_value(v.clone()).ok())
                .unwrap_or_default();

            visited.insert(sub_id.clone());
            let sub_tail = if headers.is_empty() {
                None
            } else {
                graph.push_sequential_edge(&bridge_id, &format!("{prefix}turn-0"));
                self.append_bubble_flow(graph, &sub_id, &prefix, &headers)?
            };

            self.merge_subcomposers(graph, &sub_composer, &sub_id, sub_tail, visited)?;

            attach_from = graph.nodes.last().map(|n| n.id.clone());
        }

        Ok(())
    }
}

#[derive(Debug, Deserialize)]
struct BubbleHeader {
    #[serde(rename = "bubbleId")]
    bubble_id: String,
    #[serde(rename = "type")]
    bubble_type: i64,
}

#[derive(Debug, Deserialize)]
struct ToolFormerData {
    name: Option<String>,
}

fn composer_timestamp(value: Option<&serde_json::Value>) -> Option<String> {
    let v = value?;
    if let Some(s) = v.as_str() {
        return Some(normalize_session_updated_at(s));
    }
    if let Some(n) = v.as_u64() {
        return Some(normalize_session_updated_at(&n.to_string()));
    }
    if let Some(n) = v.as_i64() {
        return Some(normalize_session_updated_at(&n.to_string()));
    }
    None
}

impl AgentStore for CursorDesktopStore {
    fn source_id(&self) -> &'static str {
        "cursor-desktop"
    }

    fn list_sessions(&self) -> Result<Vec<SessionMeta>> {
        let hidden_orphans = self.hidden_orphan_session_ids()?;
        let mut sessions = Vec::new();
        for id in self.composer_ids()? {
            if hidden_orphans.contains(&id) {
                continue;
            }
            let composer = self.load_composer_json(&id)?;
            let title = composer
                .get("name")
                .and_then(|v| v.as_str())
                .map(str::to_string);
            let updated_at = composer_timestamp(composer.get("lastUpdatedAt"))
                .or_else(|| composer_timestamp(composer.get("createdAt")));
            sessions.push(SessionMeta {
                id,
                title,
                source: self.source_id().to_string(),
                updated_at,
            });
        }
        sessions.sort_by(|a, b| {
            updated_at_sort_key(b.updated_at.as_deref())
                .cmp(&updated_at_sort_key(a.updated_at.as_deref()))
        });
        Ok(sessions)
    }

    fn load_flow(&self, session_id: &str) -> Result<FlowGraph> {
        let composer = self.load_composer_json(session_id)?;
        let title = composer
            .get("name")
            .and_then(|v| v.as_str())
            .map(str::to_string);

        let headers: Vec<BubbleHeader> = composer
            .get("fullConversationHeadersOnly")
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or_default();

        let mut graph = FlowGraph {
            session_id: session_id.to_string(),
            title: title.clone(),
            source: self.source_id().to_string(),
            nodes: Vec::new(),
            edges: Vec::new(),
        };

        let mut visited = HashSet::new();
        visited.insert(session_id.to_string());

        let parent_tail = self.append_bubble_flow(&mut graph, session_id, "", &headers)?;

        let has_subs = !self.merged_sub_ids(&composer, session_id)?.is_empty();
        if graph.nodes.is_empty() && !has_subs {
            return Err(AgentOpsError::msg(format!(
                "no bubbles found for composer {session_id} in {}",
                self.path.display()
            )));
        }

        self.merge_subcomposers(
            &mut graph,
            &composer,
            session_id,
            parent_tail,
            &mut visited,
        )?;

        if graph.nodes.is_empty() {
            return Err(AgentOpsError::msg(format!(
                "empty flow for composer {session_id} in {}",
                self.path.display()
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truncate_label_respects_chars() {
        let s = "a".repeat(100);
        assert!(truncate_label(&s, 20).chars().count() <= 20);
    }
}