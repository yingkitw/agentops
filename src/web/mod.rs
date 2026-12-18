//! Local browser UI (`agentops serve`): session list + flow viewer (read-only).

use std::io::Cursor;
use std::path::PathBuf;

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
    catalog: Vec<ListedSession>,
}

#[derive(Serialize)]
struct SessionsResponse {
    sessions: Vec<SessionJson>,
    total: usize,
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
        Ok(Self { catalog })
    }

    pub fn session_count(&self) -> usize {
        self.catalog.len()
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

    fn api_sessions(&self) -> Response<Cursor<Vec<u8>>> {
        let sessions: Vec<SessionJson> = self
            .catalog
            .iter()
            .enumerate()
            .map(|(i, e)| self.session_json(e, i + 1))
            .collect();
        let total = sessions.len();
        let body = serde_json::to_string(&SessionsResponse { sessions, total })
            .unwrap_or_else(|_| r#"{"sessions":[],"total":0}"#.into());
        json_response(&body)
    }

    fn api_flow(&self, path: &str) -> Response<Cursor<Vec<u8>>> {
        let index_str = path.trim_start_matches("/api/flow/");
        let index: usize = match index_str.parse() {
            Ok(n) if n >= 1 => n,
            _ => return text_response(StatusCode(400), "bad index"),
        };
        let entry = match catalog::resolve_by_index(&self.catalog, index) {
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
        let entry = match catalog::resolve_by_index(&self.catalog, index) {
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

pub fn run(store_refs: &[StoreRef], options: ServeOptions) -> Result<()> {
    let state = BrowserState::from_stores(store_refs)?;
    if state.session_count() == 0 {
        return Err(AgentOpsError::msg(
            "no sessions found — run agentops list or adjust --path / --source",
        ));
    }

    let addr = format!("{}:{}", options.bind, options.port);
    let server = Server::http(&addr).map_err(|e| {
        AgentOpsError::msg(format!("could not listen on {addr}: {e}"))
    })?;
    let base_url = format!("http://{addr}/");

    eprintln!(
        "agentops browser at {base_url} ({})",
        state.session_count()
    );
    if options.open_browser {
        open_in_browser(&base_url);
    }

    for request in server.incoming_requests() {
        let response = state.respond(request.method(), request.url());
        let _ = request.respond(response);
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
        // Body drained separately in tiny_http — use respond flow via load catalog
        let catalog = &state.catalog;
        assert_eq!(catalog.len(), 1);
        assert_eq!(catalog[0].id, "transcript_mini");
    }

    #[test]
    fn view_flow_returns_html() {
        let stores = test_store_for_path(fixture_transcript(), SourceKind::CursorTranscript);
        let state = BrowserState::from_stores(&stores).unwrap();
        let html = load_flow_html(&state.catalog[0]).unwrap();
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