use std::collections::{HashMap, HashSet};

use crate::model::FlowGraph;

pub fn to_text_tree(graph: &FlowGraph) -> String {
    let mut out = String::new();
    if let Some(title) = &graph.title {
        out.push_str(&format!("Session: {title}\n"));
    }
    out.push_str(&format!(
        "Source: {} | Nodes: {} | Edges: {}\n\n",
        graph.source,
        graph.nodes.len(),
        graph.edges.len()
    ));

    let adjacency: HashMap<&str, Vec<&str>> = {
        let mut m: HashMap<&str, Vec<&str>> = HashMap::new();
        for e in &graph.edges {
            m.entry(e.from.as_str()).or_default().push(e.to.as_str());
        }
        m
    };

    let has_parent: HashSet<&str> = graph.edges.iter().map(|e| e.to.as_str()).collect();
    let roots: Vec<&str> = graph
        .nodes
        .iter()
        .map(|n| n.id.as_str())
        .filter(|id| !has_parent.contains(id))
        .collect();

    let label: HashMap<&str, &str> = graph
        .nodes
        .iter()
        .map(|n| (n.id.as_str(), n.label.as_str()))
        .collect();

    if roots.is_empty() {
        for node in &graph.nodes {
            out.push_str(&format!("• {}\n", node.label));
        }
        return out;
    }

    for root in roots {
        walk(
            &mut out,
            root,
            &adjacency,
            &label,
            0,
            &mut HashSet::<String>::new(),
        );
    }

    out
}

fn walk(
    out: &mut String,
    id: &str,
    adjacency: &HashMap<&str, Vec<&str>>,
    label: &HashMap<&str, &str>,
    depth: usize,
    visited: &mut HashSet<String>,
) {
    if !visited.insert(id.to_string()) {
        return;
    }
    let indent = "  ".repeat(depth);
    let lbl = label.get(id).copied().unwrap_or(id);
    out.push_str(&format!("{indent}• {lbl}\n"));
    if let Some(children) = adjacency.get(id) {
        for child in children {
            walk(out, child, adjacency, label, depth + 1, visited);
        }
    }
}