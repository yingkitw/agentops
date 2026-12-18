use std::collections::HashMap;

use crate::model::{FlowGraph, NodeKind};

pub fn to_mermaid(graph: &FlowGraph) -> String {
    let mut out = String::from("---\ntitle: Agent flow\n---\nflowchart TD\n");
    if let Some(title) = &graph.title {
        out.push_str(&format!("  %% {}\n", escape_comment(title)));
    }

    let id_map: HashMap<String, String> = graph
        .nodes
        .iter()
        .map(|n| (n.id.clone(), sanitize_id(&n.id)))
        .collect();

    for node in &graph.nodes {
        let mid = id_map.get(&node.id).cloned().unwrap_or_else(|| sanitize_id(&node.id));
        let label = escape_label(&node.label);
        let line = match node.kind {
            NodeKind::User => format!("  {mid}(\"{label}\")\n"),
            NodeKind::Assistant => format!("  {mid}[\"{label}\"]\n"),
            NodeKind::Tool => format!("  {mid}[\"{label}\"]\n"),
            NodeKind::Checkpoint => format!("  {mid}[[\"{label}\"]]\n"),
            NodeKind::GraphNode => format!("  {mid}{{\"{label}\"}}\n"),
        };
        out.push_str(&line);
    }

    for edge in &graph.edges {
        let from = id_map.get(&edge.from).cloned().unwrap_or_else(|| sanitize_id(&edge.from));
        let to = id_map.get(&edge.to).cloned().unwrap_or_else(|| sanitize_id(&edge.to));
        if let Some(label) = &edge.label {
            out.push_str(&format!(
                "  {from} -->|{}| {to}\n",
                escape_label(label)
            ));
        } else {
            out.push_str(&format!("  {from} --> {to}\n"));
        }
    }

    out
}

fn sanitize_id(id: &str) -> String {
    let mut s: String = id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c
            } else {
                '_'
            }
        })
        .collect();
    if s
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_digit())
    {
        s.insert(0, 'n');
    }
    s
}

fn escape_label(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('"', "'")
        .replace(['\n', '\r'], " ")
}

fn escape_comment(s: &str) -> String {
    s.replace('\n', " ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{FlowGraph, FlowNode, NodeKind};

    #[test]
    fn sanitize_id_prefixes_leading_digit() {
        assert!(sanitize_id("9turn").starts_with('n'));
    }

    #[test]
    fn renders_minimal_flow() {
        let graph = FlowGraph {
            session_id: "s".into(),
            title: None,
            source: "test".into(),
            nodes: vec![FlowNode {
                id: "turn-0".into(),
                label: "hello".into(),
                kind: NodeKind::User,
                detail: None,
            }],
            edges: vec![],
        };
        let out = to_mermaid(&graph);
        assert!(out.contains("flowchart TD"));
        assert!(out.contains("hello"));
    }
}