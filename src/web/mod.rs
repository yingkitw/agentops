//! Local browser UI (`agentops serve`): session list + flow viewer (read-only).
//!
//! Performance: the server binds and serves immediately while store indexing
//! runs in a background thread (`/api/sessions` reports `loading: true` until
//! the catalog is ready), and requests are handled by a small worker pool so a
//! slow flow load never blocks static assets or the session list.

use std::io::Cursor;
use std::path::PathBuf;
use std::sync::{Arc, RwLock};

use serde::Serialize;
use tiny_http::{Header, Method, Response, Server, StatusCode};

use crate::catalog::{self, ListedSession};
use crate::detect::StoreRef;
use crate::error::{AgentOpsError, Result};
use crate::render::{self, conversation::ConversationTurn, RenderFormat};
use crate::render::mermaid;
use crate::mermaid_vendor::{MERMAID_MIN_JS, MERMAID_SERVE_PATH};
use crate::store::{open_store, SourceKind};

const INDEX_HTML: &str = include_str!("index.html");

#[derive(Debug, Clone)]
pub struct ServeOptions {
    pub bind: String,
    pub port: u16,
    pub open_browser: bool,
}

impl Default for ServeOptions {
    fn default() -> Self {
        Self {
            bind: "127.0.0.1".into(),
            port: 7420,
            open_browser: true,
        }
    }
}

#[derive(Debug)]
pub struct BrowserState {
    /// `None` while store indexing is still running in the background.
    catalog: RwLock<Option<Vec<ListedSession>>>,
}

#[derive(Serialize)]
struct SessionsResponse {
    sessions: Vec<SessionJson>,
    total: usize,
    loading: bool,
}

#[derive(Serialize)]
struct SessionJson {
    index: usize,
    source: &'static str,
    store: String,
    id: String,
    title: Option<String>,
    updated_at: Option<String>,
}

impl BrowserState {
    pub fn from_stores(store_refs: &[StoreRef]) -> Result<Self> {
        use std::io::{stderr, Write};

        eprintln!("Indexing {} store(s)…", store_refs.len());
        let catalog = catalog::list_session_catalog_with_progress(
            store_refs,
            |i, total, store_ref, added| {
                eprintln!(
                    "  [{i}/{total}] {} {} (+{added} sessions)",
                    store_ref.source.as_str(),
                    catalog::display_path(&store_ref.path),
                );
                let _ = stderr().flush();
            },
        )?;
        eprintln!("Catalog ready: {} session(s).", catalog.len());
        let _ = stderr().flush();
        Ok(Self {
            catalog: RwLock::new(Some(catalog)),
        })
    }

    /// Server accepts requests immediately; the catalog fills in later.
    pub fn new_loading() -> Self {
        Self {
            catalog: RwLock::new(None),
        }
    }

    pub fn set_catalog(&self, catalog: Vec<ListedSession>) {
        *self.catalog.write().expect("catalog lock poisoned") = Some(catalog);
    }

    fn snapshot(&self) -> Option<Vec<ListedSession>> {
        self.catalog.read().expect("catalog lock poisoned").clone()
    }

    pub fn session_count(&self) -> usize {
        self.snapshot().map(|c| c.len()).unwrap_or(0)
    }

    fn session_json(&self, entry: &ListedSession, index: usize) -> SessionJson {
        SessionJson {
            index,
            source: entry.store_source.as_str(),
            store: catalog::display_path(&entry.store_path),
            id: entry.id.clone(),
            title: entry
                .title
                .as_ref()
                .map(|t| crate::message_text::display_title(t, 120)),
            updated_at: entry.updated_at.clone(),
        }
    }

    pub fn respond(&self, method: &Method, url: &str) -> Response<Cursor<Vec<u8>>> {
        let path = url.split('?').next().unwrap_or(url);

        if method != &Method::Get {
            return text_response(StatusCode(405), "method not allowed");
        }

        match path {
            "/" | "/index.html" => html_response(INDEX_HTML),
            MERMAID_SERVE_PATH => js_response(MERMAID_MIN_JS),
            "/api/sessions" => self.api_sessions(),
            _ if path.starts_with("/api/flow/") => self.api_flow(path),
            _ if path.starts_with("/view/") => self.view_flow(path),
            _ => text_response(StatusCode(404), "not found"),
        }
    }

    fn sessions_body(&self) -> String {
        match self.snapshot() {
            Some(catalog) => {
                let sessions: Vec<SessionJson> = catalog
                    .iter()
                    .enumerate()
                    .map(|(i, e)| self.session_json(e, i + 1))
                    .collect();
                let total = sessions.len();
                serde_json::to_string(&SessionsResponse { sessions, total, loading: false })
                    .unwrap_or_else(|_| r#"{"sessions":[],"total":0,"loading":false}"#.into())
            }
            None => r#"{"sessions":[],"total":0,"loading":true}"#.into(),
        }
    }

    fn api_sessions(&self) -> Response<Cursor<Vec<u8>>> {
        json_response(&self.sessions_body())
    }

    fn catalog_ready_or(&self) -> std::result::Result<Vec<ListedSession>, Response<Cursor<Vec<u8>>>> {
        match self.snapshot() {
            Some(catalog) => Ok(catalog),
            None => Err(text_response(
                StatusCode(503),
                "catalog still indexing — retry shortly",
            )),
        }
    }

    fn api_flow(&self, path: &str) -> Response<Cursor<Vec<u8>>> {
        let index_str = path.trim_start_matches("/api/flow/");
        let index: usize = match index_str.parse() {
            Ok(n) if n >= 1 => n,
            _ => return text_response(StatusCode(400), "bad index"),
        };
        let catalog = match self.catalog_ready_or() {
            Ok(c) => c,
            Err(resp) => return resp,
        };
        let entry = match catalog::resolve_by_index(&catalog, index) {
            Ok(e) => e,
            Err(e) => return text_response(StatusCode(404), &e.to_string()),
        };
        match load_flow_api(entry) {
            Ok(json) => json_response(&json),
            Err(e) => text_response(StatusCode(500), &e.to_string()),
        }
    }

    fn view_flow(&self, path: &str) -> Response<Cursor<Vec<u8>>> {
        let index_str = path.trim_start_matches("/view/");
        let index: usize = match index_str.parse() {
            Ok(n) if n >= 1 => n,
            _ => return text_response(StatusCode(400), "bad index"),
        };
        let catalog = match self.catalog_ready_or() {
            Ok(c) => c,
            Err(resp) => return resp,
        };
        let entry = match catalog::resolve_by_index(&catalog, index) {
            Ok(e) => e,
            Err(e) => return text_response(StatusCode(404), &e.to_string()),
        };
        match load_flow_html(entry) {
            Ok(html) => Response::from_string(html)
                .with_status_code(StatusCode(200))
                .with_header(content_type("text/html; charset=utf-8")),
            Err(e) => text_response(StatusCode(500), &e.to_string()),
        }
    }
}

fn load_graph(entry: &ListedSession) -> Result<crate::model::FlowGraph> {
    let store = open_store(entry.store_source, Some(&entry.store_path))?;
    store.load_flow(&entry.id)
}

fn load_flow_html(entry: &ListedSession) -> Result<String> {
    let graph = load_graph(entry)?;
    render::render_graph(&graph, RenderFormat::Html)
}

#[derive(Serialize)]
struct FlowApiResponse {
    title: Option<String>,
    source: String,
    session_id: String,
    mermaid: String,
    turns: Vec<ConversationTurn>,
}

fn load_flow_api(entry: &ListedSession) -> Result<String> {
    let graph = load_graph(entry)?;
    let resp = FlowApiResponse {
        title: graph.title.clone(),
        source: graph.source.clone(),
        session_id: graph.session_id.clone(),
        mermaid: mermaid::to_mermaid(&graph),
        turns: crate::render::conversation::linearize(&graph),
    };
    Ok(serde_json::to_string(&resp)?)
}

pub fn run(
    discover: impl FnOnce() -> std::result::Result<Vec<StoreRef>, String> + Send + 'static,
    options: ServeOptions,
) -> Result<()> {
    use std::io::{stderr, Write};

    let addr = format!("{}:{}", options.bind, options.port);
    let server = Arc::new(Server::http(&addr).map_err(|e| {
        AgentOpsError::msg(format!("could not listen on {addr}: {e}"))
    })?);
    let base_url = format!("http://{addr}/");

    // The UI is reachable immediately; store discovery + indexing run in the
    // background and `/api/sessions` reports `loading: true` until ready.
    let state = Arc::new(BrowserState::new_loading());
    eprintln!("agentops browser at {base_url} (discovering + indexing stores in background…)");
    let _ = stderr().flush();
    if options.open_browser {
        open_in_browser(&base_url);
    }

    {
        let state = Arc::clone(&state);
        std::thread::spawn(move || {
            let store_refs = match discover() {
                Ok(refs) => refs,
                Err(e) => {
                    eprintln!("store discovery failed: {e}");
                    return;
                }
            };
            if store_refs.is_empty() {
                eprintln!("warning: no agent stores discovered — install agent data locally or set --path");
                let _ = stderr().flush();
                return;
            }
            let result = catalog::list_session_catalog_with_progress(
                &store_refs,
                |i, total, store_ref, added| {
                    eprintln!(
                        "  [{i}/{total}] {} {} (+{added} sessions)",
                        store_ref.source.as_str(),
                        catalog::display_path(&store_ref.path),
                    );
                    let _ = stderr().flush();
                },
            );
            match result {
                Ok(catalog) => {
                    let count = catalog.len();
                    state.set_catalog(catalog);
                    eprintln!("Catalog ready: {count} session(s).");
                    if count == 0 {
                        eprintln!(
                            "warning: no sessions found — run `agentops list` or adjust --path / --source"
                        );
                    }
                }
                Err(e) => eprintln!("failed to index stores: {e}"),
            }
            let _ = stderr().flush();
        });
    }

    // Serve requests from a small worker pool so a slow flow load never blocks
    // the session list or static assets.
    let workers = std::thread::available_parallelism()
        .map(|n| n.get().clamp(2, 8))
        .unwrap_or(4);
    let mut handles = Vec::with_capacity(workers);
    for _ in 0..workers {
        let server = Arc::clone(&server);
        let state = Arc::clone(&state);
        handles.push(std::thread::spawn(move || {
            while let Ok(request) = server.recv() {
                let response = state.respond(request.method(), request.url());
                let _ = request.respond(response);
            }
        }));
    }
    for handle in handles {
        let _ = handle.join();
    }

    Ok(())
}

fn open_in_browser(url: &str) {
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open").arg(url).spawn();
    }
    #[cfg(target_os = "windows")]
    {
        let _ = std::process::Command::new("cmd")
            .args(["/C", "start", "", url])
            .spawn();
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = std::process::Command::new("xdg-open").arg(url).spawn();
    }
}

fn content_type(value: &str) -> Header {
    Header::from_bytes(b"Content-Type", value.as_bytes()).unwrap()
}

fn text_response(code: StatusCode, body: &str) -> Response<Cursor<Vec<u8>>> {
    Response::from_string(body.to_string())
        .with_status_code(code)
        .with_header(content_type("text/plain; charset=utf-8"))
}

fn html_response(body: &str) -> Response<Cursor<Vec<u8>>> {
    Response::from_string(body.to_string())
        .with_status_code(StatusCode(200))
        .with_header(content_type("text/html; charset=utf-8"))
}

fn json_response(body: &str) -> Response<Cursor<Vec<u8>>> {
    Response::from_string(body.to_string())
        .with_status_code(StatusCode(200))
        .with_header(content_type("application/json; charset=utf-8"))
}

fn js_response(body: &'static str) -> Response<Cursor<Vec<u8>>> {
    Response::from_string(body)
        .with_status_code(StatusCode(200))
        .with_header(content_type("application/javascript; charset=utf-8"))
        .with_header(
            Header::from_bytes(b"Cache-Control", b"public, max-age=31536000, immutable").unwrap(),
        )
}

/// Build a minimal store list for tests (single transcript file).
pub fn test_store_for_path(path: PathBuf, source: SourceKind) -> Vec<StoreRef> {
    vec![StoreRef { source, path }]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::SourceKind;
    use tiny_http::Method;

    fn fixture_transcript() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/transcript_mini.jsonl")
    }

    #[test]
    fn api_sessions_includes_fixture() {
        let stores = test_store_for_path(fixture_transcript(), SourceKind::CursorTranscript);
        let state = BrowserState::from_stores(&stores).unwrap();
        let resp = state.respond(&Method::Get, "/api/sessions");
        assert_eq!(resp.status_code(), StatusCode(200));
        let catalog = state.snapshot().expect("catalog ready");
        assert_eq!(catalog.len(), 1);
        assert_eq!(catalog[0].id, "transcript_mini");
    }

    #[test]
    fn loading_state_reports_loading_flag() {
        let state = BrowserState::new_loading();
        assert!(state.sessions_body().contains("\"loading\":true"));
        assert!(state.snapshot().is_none());
        // flow endpoints refuse politely while indexing
        let resp = state.respond(&Method::Get, "/api/flow/1");
        assert_eq!(resp.status_code(), StatusCode(503));
    }

    #[test]
    fn view_flow_returns_html() {
        let stores = test_store_for_path(fixture_transcript(), SourceKind::CursorTranscript);
        let state = BrowserState::from_stores(&stores).unwrap();
        let catalog = state.snapshot().unwrap();
        let html = load_flow_html(&catalog[0]).unwrap();
        assert!(html.contains("<!DOCTYPE html>"));
        assert!(html.contains("flowchart TD"));
    }

    #[test]
    fn index_route_served() {
        let stores = test_store_for_path(fixture_transcript(), SourceKind::CursorTranscript);
        let state = BrowserState::from_stores(&stores).unwrap();
        let resp = state.respond(&Method::Get, "/");
        assert_eq!(resp.status_code(), StatusCode(200));
    }

    #[test]
    fn vendor_mermaid_route_served() {
        let stores = test_store_for_path(fixture_transcript(), SourceKind::CursorTranscript);
        let state = BrowserState::from_stores(&stores).unwrap();
        let resp = state.respond(&Method::Get, MERMAID_SERVE_PATH);
        assert_eq!(resp.status_code(), StatusCode(200));
    }
}
