use std::collections::{HashMap, HashSet};

use crate::model::{FlowGraph, NodeKind};

#[derive(Debug, Clone, serde::Serialize)]
pub struct ConversationTurn {
    pub kind: NodeKind,
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// Tool calls that hang off this assistant turn (derived from graph edges).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<ConversationTurn>,
}

impl ConversationTurn {
    fn from_node(node: &crate::model::FlowNode) -> Self {
        Self {
            kind: node.kind,
            label: node.label.clone(),
            detail: node.detail.clone().filter(|d| !d.is_empty()),
            children: Vec::new(),
        }
    }
}

/// Walk the flow graph in conversation order (roots → following edges).
/// Tool nodes chained after an assistant hub become `children` of that
/// assistant turn (they were parallel tool calls serialized as a chain).
pub fn linearize(graph: &FlowGraph) -> Vec<ConversationTurn> {
    let mut out = Vec::new();
    if graph.nodes.is_empty() {
        return out;
    }

    let by_id: HashMap<&str, &crate::model::FlowNode> =
        graph.nodes.iter().map(|n| (n.id.as_str(), n)).collect();

    let adjacency: HashMap<&str, Vec<&str>> = {
        let mut m: HashMap<&str, Vec<&str>> = HashMap::new();
        for e in &graph.edges {
            m.entry(e.from.as_str()).or_default().push(e.to.as_str());
        }
        m
    };

    let has_parent: HashSet<&str> = graph.edges.iter().map(|e| e.to.as_str()).collect();
    let mut roots: Vec<&str> = graph
        .nodes
        .iter()
        .map(|n| n.id.as_str())
        .filter(|id| !has_parent.contains(id))
        .collect();

    if roots.is_empty() {
        roots = graph.nodes.iter().map(|n| n.id.as_str()).collect();
    }

    let mut visited = HashSet::new();
    let mut flat: Vec<ConversationTurn> = Vec::new();
    for root in roots {
        walk_turns(root, &adjacency, &by_id, &mut visited, &mut flat);
    }

    // Group: consecutive tool turns following an assistant belong to it.
    for turn in flat {
        if turn.kind == NodeKind::Tool {
            if let Some(last) = out.last_mut() {
                if last.kind == NodeKind::Assistant {
                    last.children.push(turn);
                    continue;
                }
            }
        }
        out.push(turn);
    }

    out
}

fn walk_turns(
    id: &str,
    adjacency: &HashMap<&str, Vec<&str>>,
    by_id: &HashMap<&str, &crate::model::FlowNode>,
    visited: &mut HashSet<String>,
    out: &mut Vec<ConversationTurn>,
) {
    if !visited.insert(id.to_string()) {
        return;
    }
    if let Some(node) = by_id.get(id) {
        out.push(ConversationTurn::from_node(node));
    }
    if let Some(children) = adjacency.get(id) {
        for child in children {
            walk_turns(child, adjacency, by_id, visited, out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{FlowNode, FlowGraph, NodeKind};

    fn node(id: &str, label: &str, kind: NodeKind) -> FlowNode {
        FlowNode {
            id: id.into(),
            label: label.into(),
            kind,
            detail: None,
        }
    }

    fn tool_node(id: &str, label: &str, detail: &str) -> FlowNode {
        FlowNode {
            id: id.into(),
            label: label.into(),
            kind: NodeKind::Tool,
            detail: Some(detail.into()),
        }
    }

    #[test]
    fn linearize_follows_edges() {
        let mut g = FlowGraph {
            session_id: "s".into(),
            title: None,
            source: "t".into(),
            nodes: vec![
                FlowNode {
                    id: "u".into(),
                    label: "hi".into(),
                    kind: NodeKind::User,
                    detail: Some("hello".into()),
                },
                FlowNode {
                    id: "a".into(),
                    label: "assistant".into(),
                    kind: NodeKind::Assistant,
                    detail: Some("reply".into()),
                },
            ],
            edges: vec![],
        };
        g.push_sequential_edge("u", "a");
        let turns = linearize(&g);
        assert_eq!(turns.len(), 2);
        assert_eq!(turns[0].detail.as_deref(), Some("hello"));
        assert!(turns[0].children.is_empty());
    }

    #[test]
    fn tools_nest_under_assistant() {
        let mut g = FlowGraph {
            session_id: "s".into(),
            title: None,
            source: "t".into(),
            nodes: vec![
                node("u1", "question", NodeKind::User),
                node("a1h", "thinking", NodeKind::Assistant),
                tool_node("a1t0", "tool: Read", "Tool: Read\n{\"path\":\"a.rs\"}"),
                tool_node("a1t1", "tool: Grep", "Tool: Grep\n{\"pattern\":\"x\"}"),
                node("u2", "follow-up", NodeKind::User),
            ],
            edges: vec![],
        };
        g.push_sequential_edge("u1", "a1h");
        g.push_sequential_edge("a1h", "a1t0");
        g.push_sequential_edge("a1t0", "a1t1");
        g.push_sequential_edge("a1t1", "u2");

        let turns = linearize(&g);
        assert_eq!(turns.len(), 3, "tools must not be top-level turns");
        assert_eq!(turns[0].kind, NodeKind::User);
        assert_eq!(turns[1].kind, NodeKind::Assistant);
        assert_eq!(turns[1].children.len(), 2);
        assert_eq!(turns[1].children[0].label, "tool: Read");
        assert_eq!(turns[1].children[1].label, "tool: Grep");
        assert_eq!(turns[2].kind, NodeKind::User);
    }

    #[test]
    fn orphan_tools_stay_top_level() {
        let mut g = FlowGraph {
            session_id: "s".into(),
            title: None,
            source: "t".into(),
            nodes: vec![tool_node("t0", "tool: Shell", "Tool: Shell\n{\"cmd\":\"ls\"}")],
            edges: vec![],
        };

        let turns = linearize(&g);
        assert_eq!(turns.len(), 1);
        assert_eq!(turns[0].kind, NodeKind::Tool);
        assert!(turns[0].children.is_empty());
    }
}