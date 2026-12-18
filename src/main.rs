use std::io::{self, Write};
use std::path::PathBuf;

use clap::{Parser, Subcommand};
use agentops::catalog::{self, ListedSession};
use agentops::detect;
use agentops::render::{self, RenderFormat};
use agentops::store::{self, SourceKind};
use agentops::web::{self, ServeOptions};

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

    /// Pick session by number from `agentops list` (1-based)
    #[arg(long, global = true)]
    index: Option<usize>,
}

#[derive(Subcommand)]
enum Commands {
    /// List detected local agent stores
    Sources,
    /// List sessions across all discovered stores (numbered for `flow --index`)
    List,
    /// Local web UI to browse sessions and view flows
    Serve {
        /// Port (binds to loopback only by default)
        #[arg(long, default_value_t = 7420)]
        port: u16,
        /// Listen address (default 127.0.0.1)
        #[arg(long, default_value = "127.0.0.1")]
        bind: String,
        /// Do not open a browser tab automatically
        #[arg(long)]
        no_open: bool,
    },
    /// Render the flow graph for a session
    Flow {
        /// Session id or prefix (or use --index / --pick)
        session_id: Option<String>,
        #[arg(long, value_enum, default_value_t = RenderFormat::Mermaid)]
        format: RenderFormat,
        #[arg(short, long)]
        output: Option<PathBuf>,
        /// Print numbered list and read your choice from stdin
        #[arg(long)]
        pick: bool,
    },
}

fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();

    match cli.command {
        Commands::Sources => {
            let stores = stores_for(&cli)?;
            if stores.is_empty() {
                println!("No agent stores found. Set AGENTOPS_DB or install Cursor / LangGraph data.");
                return Ok(());
            }
            for store in &stores {
                let count = store::open_store(store.source, Some(&store.path))
                    .and_then(|s| s.list_sessions())
                    .map(|v| v.len())
                    .unwrap_or(0);
                println!(
                    "{}\t{}\tsessions={count}",
                    store.source.as_str(),
                    catalog::display_path(&store.path)
                );
            }
        }
        Commands::List => {
            print_catalog(&cli)?;
        }
        Commands::Serve {
            port,
            ref bind,
            no_open,
        } => {
            // Store discovery + indexing happen in the background so the
            // browser is up and serving the UI in well under a second.
            let path = cli.path.clone();
            let source = cli.source;
            web::run(
                move || stores_for_parts(&path, source).map_err(|e| e.to_string()),
                ServeOptions {
                    bind: bind.clone(),
                    port,
                    open_browser: !no_open,
                },
            )?;
        }
        Commands::Flow {
            ref session_id,
            format,
            ref output,
            pick,
        } => {
            let entry = resolve_flow_target(&cli, session_id.clone(), pick)?;
            let store = store::open_store(entry.store_source, Some(&entry.store_path))?;
            let graph = store.load_flow(&entry.id)?;
            let rendered = render::render_graph(&graph, format)?;
            render::write_output(output.as_deref(), &rendered)?;
        }
    }

    Ok(())
}

fn resolve_flow_target(
    cli: &Cli,
    session_id: Option<String>,
    pick: bool,
) -> anyhow::Result<ListedSession> {
    if let Some(index) = cli.index {
        let catalog = load_catalog(cli)?;
        return Ok(catalog::resolve_by_index(&catalog, index)?.clone());
    }
    if pick || session_id.is_none() {
        let catalog = load_catalog(cli)?;
        if catalog.is_empty() {
            anyhow::bail!("no sessions found");
        }
        print_catalog_entries(&catalog);
        print!("Choose session # (1–{}): ", catalog.len());
        io::stdout().flush()?;
        let mut line = String::new();
        io::stdin().read_line(&mut line)?;
        let index: usize = line
            .trim()
            .parse()
            .map_err(|_| anyhow::anyhow!("enter a number from the list"))?;
        return Ok(catalog::resolve_by_index(&catalog, index)?.clone());
    }
    let id = session_id.unwrap();
    let catalog = load_catalog(cli)?;
    Ok(catalog::resolve_by_session_id(&catalog, &id)?.clone())
}

fn load_catalog(cli: &Cli) -> anyhow::Result<Vec<ListedSession>> {
    let stores = stores_for(cli)?;
    Ok(catalog::list_session_catalog(&stores)?)
}

fn print_catalog(cli: &Cli) -> anyhow::Result<()> {
    let stores = stores_for(cli)?;
    if stores.is_empty() {
        println!("No stores discovered.");
        return Ok(());
    }
    let catalog = catalog::list_session_catalog(&stores)?;
    if catalog.is_empty() {
        println!("Stores found but no sessions inside them.");
        for store in &stores {
            println!(
                "  {}  {}",
                store.source.as_str(),
                catalog::display_path(&store.path)
            );
        }
        return Ok(());
    }
    print_catalog_entries(&catalog);
    println!();
    println!("Flow:  agentops flow --index <#>   or   agentops serve");
    Ok(())
}

fn print_catalog_entries(catalog: &[ListedSession]) {
    println!(
        "{:>4}  {:<18}  {:<40}  {:<38}  title",
        "#", "source", "store", "session_id"
    );
    for (i, entry) in catalog.iter().enumerate() {
        let title = entry.title.as_deref().unwrap_or("-");
        let title = if title.len() > 48 {
            format!("{}…", &title[..47])
        } else {
            title.to_string()
        };
        let store_path = catalog::display_path(&entry.store_path);
        let store_path = if store_path.len() > 40 {
            format!("…{}", &store_path[store_path.len().saturating_sub(39)..])
        } else {
            store_path
        };
        println!(
            "{:>4}  {:<18}  {:<40}  {:<38}  {title}",
            i + 1,
            entry.store_source.as_str(),
            store_path,
            entry.id,
        );
    }
}

fn stores_for(cli: &Cli) -> anyhow::Result<Vec<detect::StoreRef>> {
    stores_for_parts(&cli.path, cli.source)
}

fn stores_for_parts(
    path: &Option<PathBuf>,
    source: SourceKind,
) -> anyhow::Result<Vec<detect::StoreRef>> {
    if let Some(path) = path {
        let kind = detect::classify_path(path).unwrap_or(source);
        Ok(vec![detect::StoreRef {
            source: if kind == SourceKind::Auto {
                source
            } else {
                kind
            },
            path: path.clone(),
        }])
    } else if source == SourceKind::Auto {
        Ok(detect::discover_stores())
    } else if source == SourceKind::IbmBob {
        let roots = agentops::providers::ibm_bob::IbmBobStore::discover_task_roots();
        if roots.is_empty() {
            Ok(vec![detect::StoreRef {
                source,
                path: PathBuf::from("."),
            }])
        } else {
            Ok(roots
                .into_iter()
                .map(|path| detect::StoreRef {
                    source: SourceKind::IbmBob,
                    path,
                })
                .collect())
        }
    } else {
        // Single backend, default path for that backend
        Ok(vec![detect::StoreRef {
            source,
            path: default_path_for(source).unwrap_or_else(|| PathBuf::from(".")),
        }])
    }
}

fn default_path_for(source: SourceKind) -> Option<PathBuf> {
    use agentops::providers::{
        antigravity::AntigravityStore, claude_code, codex, devin,
        ibm_bob::IbmBobStore, langsmith::LangSmithStore, opencode::OpenCodeStore, pi_agent,
        vscode::VsCodeStore, windsurf,
    };
    match source {
        SourceKind::CursorDesktop => detect::cursor_global_db(),
        SourceKind::CursorTranscript => detect::cursor_transcript_roots().into_iter().next(),
        SourceKind::CursorCli => detect::cursor_chats_dir(),
        SourceKind::ClaudeCode => claude_code::default_projects_dir(),
        SourceKind::Codex => codex::default_sessions_dir(),
        SourceKind::Pi => pi_agent::default_sessions_dir(),
        SourceKind::Windsurf => windsurf::default_workspace_storage(),
        SourceKind::OpenCode => OpenCodeStore::default_db_path(),
        SourceKind::Antigravity => AntigravityStore::conversation_dirs()
            .into_iter()
            .next(),
        SourceKind::Devin => devin::default_workspace_storage(),
        SourceKind::VsCode => VsCodeStore::default_user_dir(),
        SourceKind::IbmBob => IbmBobStore::default_tasks_dir(),
        SourceKind::Langsmith => LangSmithStore::default_export_root(),
        _ => None,
    }
}