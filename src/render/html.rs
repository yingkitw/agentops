use crate::model::FlowGraph;
use crate::mermaid_vendor::MERMAID_MIN_JS;
use crate::render::{mermaid, text};

const MERMAID_INIT: &str = r#"mermaid.initialize({
      startOnLoad: true,
      theme: "dark",
      maxTextSize: 1_000_000,
      maxEdges: 20_000,
      flowchart: { useMaxWidth: false },
    });"#;

/// Single-file HTML with vendored Mermaid 11 (no CDN; large embed ~2.6MB JS).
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
    let diagram = html_escape(&mermaid::to_mermaid(graph));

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
  <script>{mermaid_js}</script>
  <script>{mermaid_init}</script>
</body>
</html>
"#
    ,
        mermaid_js = MERMAID_MIN_JS,
        mermaid_init = MERMAID_INIT,
    )
}

/// Air-gapped HTML: no CDN scripts; Mermaid source + ASCII tree (paste source into mermaid.live).
pub fn to_html_offline(graph: &FlowGraph) -> String {
    let title = html_escape(
        graph
            .title
            .as_deref()
            .unwrap_or(&graph.session_id),
    );
    let subtitle = html_escape(&format!(
        "{} · {} nodes · {} edges · offline export",
        graph.source,
        graph.nodes.len(),
        graph.edges.len()
    ));
    let diagram = html_escape(&mermaid::to_mermaid(graph));
    let tree = html_escape(&text::to_text_tree(graph));

    format!(
        r#"<!DOCTYPE html>
<html lang="en">
<head>
  <meta charset="utf-8" />
  <meta name="viewport" content="width=device-width, initial-scale=1" />
  <title>{title} — agentops (offline)</title>
  <style>
    body {{ font-family: system-ui, sans-serif; margin: 1.5rem; background: #0f1419; color: #e7ecf3; }}
    h1 {{ font-size: 1.25rem; margin: 0 0 0.25rem; }}
    h2 {{ font-size: 1rem; margin: 1.25rem 0 0.5rem; color: #c5d0de; }}
    p.meta {{ margin: 0 0 1rem; color: #9aa7b5; font-size: 0.9rem; }}
    pre {{
      background: #1a2332; padding: 1rem; border-radius: 8px; overflow: auto;
      font-size: 0.85rem; line-height: 1.35; white-space: pre-wrap;
    }}
  </style>
</head>
<body>
  <h1>{title}</h1>
  <p class="meta">{subtitle}</p>
  <p class="meta">No external scripts. Copy the Mermaid block into mermaid.live when online, or read the ASCII tree below.</p>
  <h2>Mermaid source</h2>
  <pre class="diagram-source">{diagram}</pre>
  <h2>ASCII tree</h2>
  <pre class="text-tree">{tree}</pre>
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
        assert!(!html.contains("jsdelivr"));
        assert!(html.contains("globalThis.mermaid"));
    }

    #[test]
    fn html_offline_has_no_cdn_and_includes_tree() {
        let graph = FlowGraph {
            session_id: "s1".into(),
            title: Some("Offline".into()),
            source: "test".into(),
            nodes: vec![FlowNode {
                id: "n0".into(),
                label: "step".into(),
                kind: NodeKind::User,
                detail: None,
            }],
            edges: vec![],
        };
        let html = to_html_offline(&graph);
        assert!(!html.contains("jsdelivr"));
        assert!(html.contains("flowchart TD"));
        assert!(html.contains("text-tree"));
        assert!(html.contains("step"));
    }
}