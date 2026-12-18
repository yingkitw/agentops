use crate::model::FlowGraph;
use crate::render::mermaid;

/// Single-file HTML with Mermaid loaded from jsDelivr (needs network when opened in a browser).
pub fn to_html(graph: &FlowGraph) -> String {
    let title = html_escape(
        graph
            .title
            .as_deref()
            .unwrap_or(&graph.session_id),
    );
    let subtitle = html_escape(&format!(
        "{} · {} nodes · {} edges",
        graph.source,
        graph.nodes.len(),
        graph.edges.len()
    ));
    let diagram = mermaid::to_mermaid(graph);

    format!(
        r#"<!DOCTYPE html>
<html lang="en">
<head>
  <meta charset="utf-8" />
  <meta name="viewport" content="width=device-width, initial-scale=1" />
  <title>{title} — agentops</title>
  <style>
    body {{ font-family: system-ui, sans-serif; margin: 1.5rem; background: #0f1419; color: #e7ecf3; }}
    h1 {{ font-size: 1.25rem; margin: 0 0 0.25rem; }}
    p.meta {{ margin: 0 0 1rem; color: #9aa7b5; font-size: 0.9rem; }}
    .mermaid {{ background: #1a2332; padding: 1rem; border-radius: 8px; overflow: auto; }}
  </style>
</head>
<body>
  <h1>{title}</h1>
  <p class="meta">{subtitle}</p>
  <pre class="mermaid">{diagram}</pre>
  <script type="module">
    import mermaid from "https://cdn.jsdelivr.net/npm/mermaid@11/dist/mermaid.esm.min.mjs";
    mermaid.initialize({{ startOnLoad: true, theme: "dark" }});
  </script>
</body>
</html>
"#
    )
}

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{FlowNode, NodeKind};

    #[test]
    fn html_wraps_mermaid_diagram() {
        let graph = FlowGraph {
            session_id: "s1".into(),
            title: Some("Demo & <test>".into()),
            source: "test".into(),
            nodes: vec![FlowNode {
                id: "n0".into(),
                label: "step".into(),
                kind: NodeKind::User,
                detail: None,
            }],
            edges: vec![],
        };
        let html = to_html(&graph);
        assert!(html.starts_with("<!DOCTYPE html>"));
        assert!(html.contains("class=\"mermaid\""));
        assert!(html.contains("flowchart TD"));
        assert!(html.contains("&amp;"));
    }
}