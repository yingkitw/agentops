use std::collections::HashMap;
use std::collections::HashSet;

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

    // Tool calls trailing an assistant (conversation order) render as a
    // "tool calls" cluster under it — mirroring the nested conversation view.
    let tool_owner = tool_owners(graph);
    let mut cluster_seq = 0usize;

    for node in &graph.nodes {
        let mid = id_map.get(&node.id).cloned().unwrap_or_else(|| sanitize_id(&node.id));
        if node.kind == NodeKind::Tool && tool_owner.contains_key(&node.id) {
            continue; // declared inside the owning assistant's cluster below
        }
        let label = escape_label(&node.label);
        let line = match node.kind {
            NodeKind::User => format!("  {mid}(\"{label}\")\n"),
            NodeKind::Assistant => format!("  {mid}[\"{label}\"]\n"),
            NodeKind::Tool => format!("  {mid}[\"{label}\"]\n"),
            NodeKind::Checkpoint => format!("  {mid}[[\"{label}\"]]\n"),
            NodeKind::GraphNode => format!("  {mid}{{\"{label}\"}}\n"),
        };
        out.push_str(&line);

        if node.kind == NodeKind::Assistant {
            let tools: Vec<&crate::model::FlowNode> = graph
                .nodes
                .iter()
                .filter(|n| {
                    n.kind == NodeKind::Tool
                        && tool_owner.get(&n.id).is_some_and(|a| *a == node.id)
                })
                .collect();
            if !tools.is_empty() {
                cluster_seq += 1;
                out.push_str(&format!("  subgraph sg{cluster_seq}[\"tool calls\"]\n"));
                out.push_str("    direction TB\n");
                for t in tools {
                    let tid = id_map.get(&t.id).cloned().unwrap_or_else(|| sanitize_id(&t.id));
                    let tlabel = escape_label(&t.label);
                    out.push_str(&format!("    {tid}[\"{tlabel}\"]\n"));
                }
                out.push_str("  end\n");
            }
        }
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

/// Map tool-node ids to the assistant node they trail in conversation order.
/// Mirrors `render::conversation::linearize` grouping: walking the graph in
/// DFS (chain) order, consecutive tool nodes after an assistant belong to it;
/// any non-tool node in between resets ownership (orphan tools → unowned).
fn tool_owners(graph: &FlowGraph) -> HashMap<String, String> {
    let adjacency: HashMap<&str, Vec<&str>> = {
        let mut m: HashMap<&str, Vec<&str>> = HashMap::new();
        for e in &graph.edges {
            m.entry(e.from.as_str()).or_default().push(e.to.as_str());
        }
        m
    };
    let kinds: HashMap<&str, NodeKind> =
        graph.nodes.iter().map(|n| (n.id.as_str(), n.kind)).collect();
    let has_parent: HashSet<&str> = graph.edges.iter().map(|e| e.to.as_str()).collect();
    let roots: Vec<&str> = graph
        .nodes
        .iter()
        .map(|n| n.id.as_str())
        .filter(|id| !has_parent.contains(id))
        .collect();

    let mut owner: HashMap<String, String> = HashMap::new();
    let mut visited = HashSet::new();
    for root in roots {
        assign_owner(
            root,
            &adjacency,
            &kinds,
            &mut visited,
            &mut None,
            &mut owner,
        );
    }
    owner
}

fn assign_owner<'a>(
    id: &'a str,
    adjacency: &HashMap<&'a str, Vec<&'a str>>,
    kinds: &HashMap<&'a str, NodeKind>,
    visited: &mut HashSet<String>,
    current: &mut Option<&'a str>,
    owner: &mut HashMap<String, String>,
) {
    if !visited.insert(id.to_string()) {
        return;
    }
    match kinds.get(id) {
        Some(NodeKind::Assistant) => *current = Some(id),
        Some(NodeKind::Tool) => {
            if let Some(a) = current {
                owner.insert(id.to_string(), (*a).to_string());
            }
        }
        _ => *current = None,
    }
    if let Some(children) = adjacency.get(id) {
        for child in children {
            assign_owner(child, adjacency, kinds, visited, current, owner);
        }
    }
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
        // backticks break the lexer (markdown-string delimiter) and `|` breaks
        // edge labels — use mermaid entity codes so they render literally.
        .replace('`', "#96;")
        .replace('|', "#124;")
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
        assert!(!out.contains("subgraph"), "no clusters without tools");
    }

    #[test]
    fn assistant_tools_render_clustered() {
        let mut graph = FlowGraph {
            session_id: "s".into(),
            title: None,
            source: "test".into(),
            nodes: vec![
                FlowNode { id: "u".into(), label: "question".into(), kind: NodeKind::User, detail: None },
                FlowNode { id: "a".into(), label: "thinking".into(), kind: NodeKind::Assistant, detail: None },
                FlowNode { id: "t0".into(), label: "tool: Read".into(), kind: NodeKind::Tool, detail: None },
                FlowNode { id: "t1".into(), label: "tool: Grep".into(), kind: NodeKind::Tool, detail: None },
                FlowNode { id: "u2".into(), label: "next".into(), kind: NodeKind::User, detail: None },
            ],
            edges: vec![],
        };
        graph.push_sequential_edge("u", "a");
        graph.push_sequential_edge("a", "t0");
        graph.push_sequential_edge("t0", "t1");
        graph.push_sequential_edge("t1", "u2");

        let out = to_mermaid(&graph);
        assert!(out.contains("subgraph sg1[\"tool calls\"]"));
        assert!(out.contains("direction TB"));
        // tools are declared exactly once — inside the cluster
        assert_eq!(out.matches("\"tool: Read\"").count(), 1);
        assert!(out.contains("a --> t0"));
        // chain edges are preserved
        assert!(out.contains("t0 --> t1"));
        assert!(out.contains("t1 --> u2"));
    }

    #[test]
    fn orphan_tools_not_clustered() {
        let graph = FlowGraph {
            session_id: "s".into(),
            title: None,
            source: "test".into(),
            nodes: vec![
                FlowNode { id: "t0".into(), label: "tool: Shell".into(), kind: NodeKind::Tool, detail: None },
            ],
            edges: vec![],
        };
        let out = to_mermaid(&graph);
        assert!(!out.contains("subgraph"));
        assert!(out.contains("tool: Shell"));
    }

    #[test]
    fn labels_escape_backticks_and_pipes() {
        let mut graph = FlowGraph {
            session_id: "s".into(),
            title: None,
            source: "test".into(),
            nodes: vec![
                FlowNode {
                    id: "a".into(),
                    label: "`<For>` with primitive str".into(),
                    kind: NodeKind::Assistant,
                    detail: None,
                },
                FlowNode {
                    id: "b".into(),
                    label: "uses |pipe| syntax".into(),
                    kind: NodeKind::User,
                    detail: None,
                },
            ],
            edges: vec![],
        };
        graph.push_sequential_edge("a", "b");
        let out = to_mermaid(&graph);
        assert!(!out.contains('`'), "raw backticks must be escaped");
        assert!(out.contains("#96;"));
        assert!(out.contains("#124;"));
    }
}