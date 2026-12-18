use agentops::providers::langsmith::LangSmithStore;
use agentops::store::AgentStore;

#[test]
fn langsmith_mini_fixture_flow() {
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/langsmith_mini.jsonl");
    let store = LangSmithStore::new(path);
    let sessions = store.list_sessions().unwrap();
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0].id, "11111111-1111-1111-1111-111111111111");

    let flow = store
        .load_flow("11111111-1111-1111-1111-111111111111")
        .unwrap();
    assert!(flow.nodes.len() >= 3);
    assert!(flow
        .nodes
        .iter()
        .any(|n| n.label.contains("search") || n.label.contains("tool")));
    assert!(
        flow.nodes
            .iter()
            .any(|n| n.label.contains("pong") || n.detail.as_deref().is_some_and(|d| d.contains("pong")))
    );
}