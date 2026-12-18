pub mod conversation;
pub mod dot;
pub mod html;
pub mod mermaid;
pub mod text;

use crate::error::{AgentOpsError, Result};
use crate::model::FlowGraph;

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum RenderFormat {
    Mermaid,
    Dot,
    Text,
    Html,
    #[value(name = "html-offline")]
    HtmlOffline,
}

pub fn render_graph(graph: &FlowGraph, format: RenderFormat) -> Result<String> {
    match format {
        RenderFormat::Mermaid => Ok(mermaid::to_mermaid(graph)),
        RenderFormat::Dot => Ok(dot::to_dot(graph)),
        RenderFormat::Text => Ok(text::to_text_tree(graph)),
        RenderFormat::Html => Ok(html::to_html(graph)),
        RenderFormat::HtmlOffline => Ok(html::to_html_offline(graph)),
    }
}

pub fn write_output(out: Option<&std::path::Path>, content: &str) -> Result<()> {
    if let Some(path) = out {
        std::fs::write(path, content)?;
    } else {
        println!("{content}");
    }
    Ok(())
}

pub fn format_from_str(s: &str) -> Result<RenderFormat> {
    match s {
        "mermaid" => Ok(RenderFormat::Mermaid),
        "dot" => Ok(RenderFormat::Dot),
        "text" => Ok(RenderFormat::Text),
        "html" => Ok(RenderFormat::Html),
        "html-offline" => Ok(RenderFormat::HtmlOffline),
        other => Err(AgentOpsError::msg(format!("unknown format: {other}"))),
    }
}