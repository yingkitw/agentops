use crate::model::{FlowGraph, NodeKind};

pub fn to_dot(graph: &FlowGraph) -> String {
    let mut out = String::from("digraph agent_flow {\n  rankdir=TB;\n  node [fontname=Helvetica];\n");
    if let Some(title) = &graph.title {
        out.push_str(&format!("  label=\"{}\";\n  labelloc=t;\n", escape(title)));
    }

    for node in &graph.nodes {
        let shape = match node.kind {
            NodeKind::User => "oval",
            NodeKind::Assistant => "box",
            NodeKind::Tool => "note",
            NodeKind::Checkpoint => "component",
            NodeKind::GraphNode => "diamond",
        };
        out.push_str(&format!(
            "  \"{}\" [label=\"{}\", shape={}];\n",
            escape_id(&node.id),
            escape(&node.label),
            shape
        ));
    }

    for edge in &graph.edges {
        if let Some(label) = &edge.label {
            out.push_str(&format!(
                "  \"{}\" -> \"{}\" [label=\"{}\"];\n",
                escape_id(&edge.from),
                escape_id(&edge.to),
                escape(label)
            ));
        } else {
            out.push_str(&format!(
                "  \"{}\" -> \"{}\";\n",
                escape_id(&edge.from),
                escape_id(&edge.to)
            ));
        }
    }

    out.push_str("}\n");
    out
}

fn escape_id(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

fn escape(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
}