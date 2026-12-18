use std::path::PathBuf;

use clap::{Parser, Subcommand};
use agentops::detect;
use agentops::render::{self, RenderFormat};
use agentops::store::{self, SourceKind};

#[derive(Parser)]
#[command(name = "agentops", about = "Visualize agent flows from local agent databases")]
struct Cli {
    #[command(subcommand)]
    command: Commands,

    /// Database path (store-specific) or transcript root
    #[arg(long, global = true)]
    path: Option<PathBuf>,

    /// Store backend
    #[arg(long, global = true, value_enum, default_value_t = SourceKind::Auto)]
    source: SourceKind,
}

#[derive(Subcommand)]
enum Commands {
    /// List detected local agent stores
    Sources,
    /// List sessions in a store
    List,
    /// Render the flow graph for a session
    Flow {
        session_id: String,
        #[arg(long, value_enum, default_value_t = RenderFormat::Mermaid)]
        format: RenderFormat,
        #[arg(short, long)]
        output: Option<PathBuf>,
    },
}

fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();

    match cli.command {
        Commands::Sources => {
            for store in detect::discover_stores() {
                println!("{}\t{}", store.source.as_str(), store.path.display());
            }
        }
        Commands::List => {
            let stores = stores_for(&cli)?;
            if stores.len() == 1 && cli.source == SourceKind::Auto && cli.path.is_none() {
                let store = store::open_store(stores[0].source, Some(&stores[0].path))?;
                for meta in store.list_sessions()? {
                    print_line(&meta);
                }
            } else if let Some(path) = &cli.path {
                let store = store::open_store(cli.source, Some(path))?;
                for meta in store.list_sessions()? {
                    print_line(&meta);
                }
            } else {
                for store_ref in &stores {
                    let store = store::open_store(store_ref.source, Some(&store_ref.path))?;
                    for meta in store.list_sessions()? {
                        print_line(&meta);
                    }
                }
            }
        }
        Commands::Flow {
            ref session_id,
            format,
            ref output,
        } => {
            let stores = stores_for(&cli)?;
            let (flow_store, full_id) = if cli.path.is_some() || stores.len() == 1 {
                let store_ref = if let Some(path) = &cli.path {
                    let kind = detect::classify_path(path).unwrap_or(cli.source);
                    detect::StoreRef {
                        source: if kind == SourceKind::Auto {
                            cli.source
                        } else {
                            kind
                        },
                        path: path.clone(),
                    }
                } else {
                    stores[0].clone()
                };
                let s = store::open_store(store_ref.source, Some(&store_ref.path))?;
                let full = resolve_id(&*s, session_id)?;
                (s, full)
            } else {
                store::resolve_session(&stores, session_id)?
            };
            let graph = flow_store.load_flow(&full_id)?;
            let rendered = render::render_graph(&graph, format)?;
            render::write_output(output.as_deref(), &rendered)?;
        }
    }

    Ok(())
}

fn stores_for(cli: &Cli) -> anyhow::Result<Vec<detect::StoreRef>> {
    if let Some(path) = &cli.path {
        let kind = detect::classify_path(path).unwrap_or(cli.source);
        Ok(vec![detect::StoreRef {
            source: if kind == SourceKind::Auto {
                cli.source
            } else {
                kind
            },
            path: path.clone(),
        }])
    } else {
        Ok(detect::discover_stores())
    }
}

fn resolve_id(store: &dyn store::AgentStore, prefix: &str) -> anyhow::Result<String> {
    let mut matches = Vec::new();
    for meta in store.list_sessions()? {
        if meta.id == prefix || meta.id.starts_with(prefix) {
            matches.push(meta.id);
        }
    }
    match matches.len() {
        0 => anyhow::bail!("session not found: {prefix}"),
        1 => Ok(matches.remove(0)),
        n => anyhow::bail!("ambiguous session prefix '{prefix}' ({n} matches)"),
    }
}

fn print_line(meta: &agentops::SessionMeta) {
    let title = meta.title.as_deref().unwrap_or("-");
    println!("{}\t{title}\t{}", meta.id, meta.source);
}