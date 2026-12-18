use std::path::PathBuf;

use agentops::providers::cursor_desktop::CursorDesktopStore;
use agentops::providers::cursor_transcript::CursorTranscriptStore;
use agentops::render::{self, RenderFormat};
use agentops::store::AgentStore;
use rusqlite::Connection;

fn fixture(path: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(path)
}

#[test]
fn transcript_mini_flow_tools_and_mermaid() {
    let path = fixture("tests/fixtures/transcript_mini.jsonl");
    let store = CursorTranscriptStore::open(path).unwrap();
    let sessions = store.list_sessions().unwrap();
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0].id, "transcript_mini");

    let graph = store.load_flow("transcript_mini").unwrap();
    assert_eq!(graph.nodes.len(), 4); // user, assistant hub, Read, Grep
    assert_eq!(graph.edges.len(), 3);

    let mermaid = render::render_graph(&graph, RenderFormat::Mermaid).unwrap();
    assert!(mermaid.contains("flowchart TD"));
    assert!(mermaid.contains("tool: Read"));
    assert!(mermaid.contains("tool: Grep"));
    assert!(mermaid.contains("ping agentops"));
    // tools hang under their assistant as a "tool calls" cluster
    assert!(mermaid.contains("subgraph sg1[\"tool calls\"]"));
    assert_eq!(mermaid.matches("\"tool: Read\"").count(), 1);

    let assistant = graph
        .nodes
        .iter()
        .find(|n| n.detail.as_deref() == Some("ok"))
        .expect("assistant reply text in detail");
    assert_eq!(assistant.kind, agentops::model::NodeKind::Assistant);
}

#[test]
fn committed_cursor_desktop_mini_vscdb_fixture() {
    let path = fixture("tests/fixtures/cursor_desktop_mini.vscdb");
    let store = CursorDesktopStore::open(path).unwrap();
    let composer_id = "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee";
    let sessions = store.list_sessions().unwrap();
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0].id, composer_id);

    let graph = store.load_flow(composer_id).unwrap();
    assert_eq!(graph.nodes.len(), 2);
    assert!(graph.nodes.iter().any(|n| n.label.contains("read_file")));
    assert!(graph.nodes.iter().any(|n| n.label.contains("user asks")));
}

#[test]
fn cursor_desktop_fixture_composer_and_tool() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("state.vscdb");
    let conn = Connection::open(&db_path).unwrap();
    conn.execute_batch(
        "CREATE TABLE cursorDiskKV (key TEXT PRIMARY KEY, value TEXT NOT NULL);",
    )
    .unwrap();

    let composer_id = "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee";
    let user_bubble = "11111111-1111-1111-1111-111111111111";
    let tool_bubble = "22222222-2222-2222-2222-222222222222";

    let composer = format!(
        r#"{{"name":"Fixture chat","fullConversationHeadersOnly":[{{"bubbleId":"{user_bubble}","type":1}},{{"bubbleId":"{tool_bubble}","type":2}}]}}"#
    );
    conn.execute(
        "INSERT INTO cursorDiskKV VALUES (?1, ?2)",
        rusqlite::params![format!("composerData:{composer_id}"), composer],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO cursorDiskKV VALUES (?1, ?2)",
        rusqlite::params![
            format!("bubbleId:{composer_id}:{user_bubble}"),
            r#"{"type":1,"text":"user asks"}"#
        ],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO cursorDiskKV VALUES (?1, ?2)",
        rusqlite::params![
            format!("bubbleId:{composer_id}:{tool_bubble}"),
            r#"{"type":2,"toolFormerData":{"name":"read_file","status":"completed"}}"#
        ],
    )
    .unwrap();

    let store = CursorDesktopStore::open(db_path).unwrap();
    let graph = store.load_flow(composer_id).unwrap();
    assert_eq!(graph.nodes.len(), 2);
    assert!(graph
        .nodes
        .iter()
        .any(|n| n.label.contains("read_file")));

    let dot = render::render_graph(&graph, RenderFormat::Dot).unwrap();
    assert!(dot.contains("digraph agent_flow"));
}

#[test]
fn cursor_desktop_links_subcomposers() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("state.vscdb");
    let conn = Connection::open(&db_path).unwrap();
    conn.execute_batch(
        "CREATE TABLE cursorDiskKV (key TEXT PRIMARY KEY, value TEXT NOT NULL);",
    )
    .unwrap();

    let parent_id = "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee";
    let child_id = "bbbbbbbb-bbbb-cccc-dddd-eeeeeeeeeeee";
    let parent_user = "11111111-1111-1111-1111-111111111111";
    let child_user = "22222222-2222-2222-2222-222222222222";

    let parent = format!(
        r#"{{"name":"Parent","subComposerIds":["{child_id}"],"fullConversationHeadersOnly":[{{"bubbleId":"{parent_user}","type":1}}]}}"#
    );
    let child = format!(
        r#"{{"name":"Explore sub","fullConversationHeadersOnly":[{{"bubbleId":"{child_user}","type":1}}]}}"#
    );
    conn.execute(
        "INSERT INTO cursorDiskKV VALUES (?1, ?2)",
        rusqlite::params![format!("composerData:{parent_id}"), parent],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO cursorDiskKV VALUES (?1, ?2)",
        rusqlite::params![format!("composerData:{child_id}"), child],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO cursorDiskKV VALUES (?1, ?2)",
        rusqlite::params![
            format!("bubbleId:{parent_id}:{parent_user}"),
            r#"{"type":1,"text":"main task"}"#
        ],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO cursorDiskKV VALUES (?1, ?2)",
        rusqlite::params![
            format!("bubbleId:{child_id}:{child_user}"),
            r#"{"type":1,"text":"sub task"}"#
        ],
    )
    .unwrap();

    let store = CursorDesktopStore::open(db_path).unwrap();
    let graph = store.load_flow(parent_id).unwrap();
    assert!(graph.nodes.iter().any(|n| n.label.contains("subagent:")));
    assert!(graph.nodes.iter().any(|n| n.label.contains("sub task")));
    assert!(
        graph
            .edges
            .iter()
            .any(|e| e.label.as_deref() == Some("subComposer"))
    );
}

#[test]
fn cursor_desktop_links_task_toolu_orphan_via_parent_composer_id() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("state.vscdb");
    let conn = Connection::open(&db_path).unwrap();
    conn.execute_batch(
        "CREATE TABLE cursorDiskKV (key TEXT PRIMARY KEY, value TEXT NOT NULL);",
    )
    .unwrap();

    let parent_id = "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee";
    let child_id = "task-toolu_01AbCdEfGhIjKlMn";
    let parent_user = "11111111-1111-1111-1111-111111111111";
    let child_user = "22222222-2222-2222-2222-222222222222";

    let parent = format!(
        r#"{{"name":"Parent","fullConversationHeadersOnly":[{{"bubbleId":"{parent_user}","type":1}}]}}"#
    );
    let child = format!(
        r#"{{"name":"Task subagent","parentComposerId":"{parent_id}","fullConversationHeadersOnly":[{{"bubbleId":"{child_user}","type":1}}]}}"#
    );
    conn.execute(
        "INSERT INTO cursorDiskKV VALUES (?1, ?2)",
        rusqlite::params![format!("composerData:{parent_id}"), parent],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO cursorDiskKV VALUES (?1, ?2)",
        rusqlite::params![format!("composerData:{child_id}"), child],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO cursorDiskKV VALUES (?1, ?2)",
        rusqlite::params![
            format!("bubbleId:{parent_id}:{parent_user}"),
            r#"{"type":1,"text":"spawn task"}"#
        ],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO cursorDiskKV VALUES (?1, ?2)",
        rusqlite::params![
            format!("bubbleId:{child_id}:{child_user}"),
            r#"{"type":1,"text":"task work"}"#
        ],
    )
    .unwrap();

    let store = CursorDesktopStore::open(db_path).unwrap();
    let sessions = store.list_sessions().unwrap();
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0].id, parent_id);

    let graph = store.load_flow(parent_id).unwrap();
    assert!(graph.nodes.iter().any(|n| n.label.contains("task work")));
    assert!(
        graph
            .edges
            .iter()
            .any(|e| e.label.as_deref() == Some("subComposer"))
    );
}