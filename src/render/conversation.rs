use std::collections::{HashMap, HashSet};

use crate::model::{FlowGraph, NodeKind};

#[derive(Debug, Clone, serde::Serialize)]
pub struct ConversationTurn {
    pub kind: NodeKind,
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

/// Walk the flow graph in conversation order (roots → following edges).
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
    for root in roots {
        walk_turns(root, &adjacency, &by_id, &mut visited, &mut out);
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
        out.push(ConversationTurn {
            kind: node.kind,
            label: node.label.clone(),
            detail: node.detail.clone().filter(|d| !d.is_empty()),
        });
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
    }
}