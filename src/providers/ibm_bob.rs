//! IBM Bob (Roo/Cline fork): per-task folders under `globalStorage/ibm.bob-code/tasks/{uuid}/`.

use std::fs;
use std::path::{Path, PathBuf};

use crate::error::{AgentOpsError, Result};
use crate::json_util::parse_json_value;
use crate::message_text::{display_title, normalize_user_body};
use crate::model::{FlowEdge, FlowGraph, FlowNode, SessionMeta};
use crate::providers::cursor_transcript::{flow_assistant, flow_tool, flow_user};
use crate::store::AgentStore;

const BOB_APPS: &[&str] = &["IBM Bob", "IBM Bob - Insiders", "Bob-IDE"];

pub struct IbmBobStore {
    tasks_root: PathBuf,
}

impl IbmBobStore {
    pub fn new(tasks_root: PathBuf) -> Self {
        Self {
            tasks_root: normalize_tasks_root(&tasks_root),
        }
    }

    pub fn default_tasks_dir() -> Option<PathBuf> {
        Self::discover_task_roots().into_iter().next()
    }

    pub fn discover_task_roots() -> Vec<PathBuf> {
        if let Ok(p) = std::env::var("IBM_BOB_TASKS_DIR") {
            let p = PathBuf::from(p);
            if is_bob_tasks_root(&p) {
                return vec![p];
            }
        }
        if let Ok(user) = std::env::var("IBM_BOB_USER_DIR") {
            let tasks = tasks_dir_from_user(&PathBuf::from(user));
            if is_bob_tasks_root(&tasks) {
                return vec![tasks];
            }
        }
        let mut roots = Vec::new();
        for app in BOB_APPS {
            if let Some(user) = app_support_user_dir(app) {
                let tasks = tasks_dir_from_user(&user);
                if is_bob_tasks_root(&tasks) && !roots.contains(&tasks) {
                    roots.push(tasks);
                }
            }
        }
        roots
    }

    fn task_dirs(&self) -> Result<Vec<(String, PathBuf)>> {
        let mut out = Vec::new();
        let entries = fs::read_dir(&self.tasks_root).map_err(|e| {
            AgentOpsError::msg(format!(
                "read bob tasks {}: {e}",
                self.tasks_root.display()
            ))
        })?;
        for entry in entries.filter_map(|e| e.ok()) {
            let p = entry.path();
            if !p.is_dir() {
                continue;
            }
            let ui = p.join("ui_messages.json");
            if !ui.is_file() {
                continue;
            }
            let id = entry
                .file_name()
                .to_string_lossy()
                .into_owned();
            out.push((id, p));
        }
        out.sort_by(|a, b| a.0.cmp(&b.0));
        Ok(out)
    }

    fn load_ui_messages(path: &Path) -> Result<Vec<serde_json::Value>> {
        let raw = fs::read_to_string(path)?;
        let v = parse_json_value(&raw)?;
        v.as_array()
            .cloned()
            .ok_or_else(|| AgentOpsError::msg("ui_messages.json must be a JSON array"))
    }

    fn title_from_messages(messages: &[serde_json::Value]) -> String {
        for msg in messages {
            if msg.get("partial").and_then(|p| p.as_bool()) == Some(true) {
                continue;
            }
            let say = msg.get("say").and_then(|s| s.as_str());
            let text = msg.get("text").and_then(|t| t.as_str()).unwrap_or("");
            if text.is_empty() {
                continue;
            }
            if say == Some("text") {
                let t = display_title(text, 60);
                if t != "(untitled)" && !t.is_empty() {
                    return t;
                }
            }
            if say == Some("user_feedback") {
                return display_title(text, 60);
            }
        }
        "(bob task)".to_string()
    }

    pub fn flow_from_ui_messages(
        session_id: &str,
        messages: &[serde_json::Value],
    ) -> FlowGraph {
        let mut nodes = Vec::new();
        let mut edges = Vec::new();
        let mut prev: Option<String> = None;
        let mut idx = 0usize;
        let mut seen_first_say_text = false;

        for msg in messages {
            if msg.get("partial").and_then(|p| p.as_bool()) == Some(true) {
                continue;
            }
            let msg_type = msg.get("type").and_then(|t| t.as_str()).unwrap_or("");
            let text = msg.get("text").and_then(|t| t.as_str()).unwrap_or("");

            match msg_type {
                "say" => {
                    let say = msg.get("say").and_then(|s| s.as_str()).unwrap_or("");
                    let node = match say {
                        "text" if !text.is_empty() => {
                            if !seen_first_say_text {
                                seen_first_say_text = true;
                                let nid = format!("t-{idx}");
                                idx += 1;
                                Some(flow_user(&nid, &normalize_user_body(text)))
                            } else {
                                let nid = format!("t-{idx}");
                                idx += 1;
                                Some(flow_assistant(
                                    &nid,
                                    &normalize_user_body(text),
                                ))
                            }
                        }
                        "user_feedback" if !text.is_empty() => {
                            let nid = format!("t-{idx}");
                            idx += 1;
                            Some(flow_user(&nid, &normalize_user_body(text)))
                        }
                        "subtask_result" | "completion_result" if !text.is_empty() => {
                            let nid = format!("t-{idx}");
                            idx += 1;
                            Some(flow_assistant(
                                &nid,
                                &normalize_user_body(text),
                            ))
                        }
                        "api_req_started" | "api_req_retry_delayed" | "api_req_failed" => None,
                        _ => None,
                    };
                    if let Some(n) = node {
                        push_node(&mut nodes, &mut edges, &mut prev, n);
                    }
                }
                "ask" => {
                    let ask = msg.get("ask").and_then(|a| a.as_str()).unwrap_or("");
                    if ask == "tool" && !text.is_empty() {
                        if let Ok(v) = serde_json::from_str::<serde_json::Value>(text) {
                            let name = v
                                .get("tool")
                                .and_then(|t| t.as_str())
                                .unwrap_or("tool");
                            let detail = v
                                .get("content")
                                .and_then(|c| c.as_str())
                                .map(str::to_string)
                                .or_else(|| Some(text.to_string()));
                            let nid = format!("t-{idx}");
                            idx += 1;
                            push_node(
                                &mut nodes,
                                &mut edges,
                                &mut prev,
                                flow_tool(&nid, name, detail),
                            );
                        }
                    }
                }
                _ => {}
            }
        }

        let title = Self::title_from_messages(messages);
        FlowGraph {
            session_id: session_id.to_string(),
            title: Some(title),
            source: "ibm-bob".to_string(),
            nodes,
            edges,
        }
    }
}

fn push_node(
    nodes: &mut Vec<FlowNode>,
    edges: &mut Vec<FlowEdge>,
    prev: &mut Option<String>,
    node: FlowNode,
) {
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

pub fn tasks_dir_from_user(user_dir: &Path) -> PathBuf {
    user_dir.join("globalStorage/ibm.bob-code/tasks")
}

pub fn is_bob_tasks_root(path: &Path) -> bool {
    if !path.is_dir() {
        return false;
    }
    if path
        .file_name()
        .is_some_and(|n| n == "ibm.bob-code")
        && path.join("tasks").is_dir()
    {
        return true;
    }
    if path.file_name().is_some_and(|n| n == "tasks") {
        return path
            .parent()
            .and_then(|p| p.file_name())
            .is_some_and(|n| n == "ibm.bob-code");
    }
    fs::read_dir(path)
        .ok()
        .map(|mut rd| {
            rd.any(|e| {
                e.ok()
                    .map(|ent| ent.path().join("ui_messages.json").is_file())
                    .unwrap_or(false)
            })
        })
        .unwrap_or(false)
}

pub fn normalize_tasks_root(path: &Path) -> PathBuf {
    if path.join("ui_messages.json").is_file() {
        return path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| path.to_path_buf());
    }
    if path
        .file_name()
        .is_some_and(|n| n == "ibm.bob-code")
        && path.join("tasks").is_dir()
    {
        return path.join("tasks");
    }
    path.to_path_buf()
}

pub fn is_bob_user_dir(path: &Path) -> bool {
    path.is_dir() && is_bob_tasks_root(&tasks_dir_from_user(path))
}

fn app_support_user_dir(app: &str) -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        return directories::UserDirs::new()
            .map(|u| u.home_dir().join(format!("Library/Application Support/{app}/User")));
    }
    #[cfg(target_os = "windows")]
    {
        return std::env::var_os("APPDATA").map(|p| PathBuf::from(p).join(format!("{app}/User")));
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        directories::BaseDirs::new().map(|b| {
            b.home_dir()
                .join(format!(".config/{app}/User"))
        })
    }
}

pub fn open(tasks_root: PathBuf) -> Box<dyn AgentStore> {
    Box::new(IbmBobStore::new(tasks_root))
}

impl AgentStore for IbmBobStore {
    fn source_id(&self) -> &'static str {
        "ibm-bob"
    }

    fn list_sessions(&self) -> Result<Vec<SessionMeta>> {
        let mut sessions = Vec::new();
        for (id, dir) in self.task_dirs()? {
            let ui = dir.join("ui_messages.json");
            let title = Self::load_ui_messages(&ui)
                .ok()
                .map(|m| Self::title_from_messages(&m));
            sessions.push(SessionMeta {
                id,
                title,
                source: "ibm-bob".to_string(),
                updated_at: ui
                    .metadata()
                    .ok()
                    .and_then(|m| m.modified().ok())
                    .map(|t| format!("{t:?}")),
            });
        }
        Ok(sessions)
    }

    fn load_flow(&self, session_id: &str) -> Result<FlowGraph> {
        for (id, dir) in self.task_dirs()? {
            if id != session_id && !id.starts_with(session_id) {
                continue;
            }
            let ui = dir.join("ui_messages.json");
            let messages = Self::load_ui_messages(&ui)?;
            let graph = Self::flow_from_ui_messages(&id, &messages);
            if graph.nodes.is_empty() {
                return Err(AgentOpsError::msg(format!(
                    "no flow nodes in bob task {id}"
                )));
            }
            return Ok(graph);
        }
        Err(AgentOpsError::msg(format!("ibm bob task not found: {session_id}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ui_messages_build_flow() {
        let messages = vec![
            serde_json::json!({
                "type": "say",
                "say": "text",
                "text": "migrate the DAO layer",
                "partial": false
            }),
            serde_json::json!({
                "type": "say",
                "say": "text",
                "text": "I will start by analyzing the codebase.",
                "partial": false
            }),
            serde_json::json!({
                "type": "ask",
                "ask": "tool",
                "text": r#"{"tool":"readFile","content":"/path/to/foo.java"}"#
            }),
        ];
        let g = IbmBobStore::flow_from_ui_messages("abc", &messages);
        assert_eq!(g.nodes.len(), 3);
        assert_eq!(g.edges.len(), 2);
        assert!(g.nodes.iter().any(|n| n.label.contains("tool")));
    }
}