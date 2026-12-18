use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NodeKind {
    User,
    Assistant,
    Tool,
    Checkpoint,
    GraphNode,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionMeta {
    pub id: String,
    pub title: Option<String>,
    pub source: String,
    pub updated_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FlowNode {
    pub id: String,
    pub label: String,
    pub kind: NodeKind,
    /// Full message body (user text, assistant reply, tool args) for detail views.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FlowEdge {
    pub from: String,
    pub to: String,
    pub label: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FlowGraph {
    pub session_id: String,
    pub title: Option<String>,
    pub source: String,
    pub nodes: Vec<FlowNode>,
    pub edges: Vec<FlowEdge>,
}

impl FlowGraph {
    pub fn push_sequential_edge(&mut self, from: &str, to: &str) {
        if from == to {
            return;
        }
        self.edges.push(FlowEdge {
            from: from.to_string(),
            to: to.to_string(),
            label: None,
        });
    }

    pub fn push_labeled_edge(&mut self, from: &str, to: &str, label: impl Into<String>) {
        self.edges.push(FlowEdge {
            from: from.to_string(),
            to: to.to_string(),
            label: Some(label.into()),
        });
    }
}