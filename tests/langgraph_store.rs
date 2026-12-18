use agentops::providers::langgraph::LangGraphStore;
use agentops::store::AgentStore;
use rusqlite::Connection;

#[test]
fn langgraph_flow_from_fixture_db() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ckpt.sqlite");
    let conn = Connection::open(&path).unwrap();
    conn.execute_batch(
        "
        CREATE TABLE checkpoints (
            thread_id TEXT NOT NULL,
            checkpoint_ns TEXT NOT NULL DEFAULT '',
            checkpoint_id TEXT NOT NULL,
            parent_checkpoint_id TEXT,
            type TEXT,
            checkpoint BLOB,
            metadata BLOB,
            PRIMARY KEY (thread_id, checkpoint_ns, checkpoint_id)
        );
        CREATE TABLE writes (
            thread_id TEXT NOT NULL,
            checkpoint_ns TEXT NOT NULL,
            checkpoint_id TEXT NOT NULL,
            task_id TEXT NOT NULL,
            idx INTEGER NOT NULL,
            channel TEXT NOT NULL,
            type TEXT,
            value BLOB,
            PRIMARY KEY (thread_id, checkpoint_ns, checkpoint_id, task_id, idx)
        );
        INSERT INTO checkpoints VALUES ('t1', '', 'c1', NULL, NULL, NULL, NULL);
        INSERT INTO checkpoints VALUES ('t1', '', 'c2', 'c1', NULL, NULL, NULL);
        INSERT INTO writes VALUES ('t1', '', 'c1', 'task-a', 0, 'branch:to:plan', NULL, NULL);
        ",
    )
    .unwrap();

    #[cfg(feature = "langgraph-msgpack")]
    {
        let blob = rmp_serde::to_vec(&serde_json::json!({ "route": "plan", "step": 2 })).unwrap();
        conn.execute(
            "INSERT INTO writes VALUES ('t1', '', 'c1', 'task-a', 1, 'branch:to:plan', NULL, ?1)",
            rusqlite::params![blob],
        )
        .unwrap();
    }

    let store = LangGraphStore::open(path).unwrap();
    let sessions = store.list_sessions().unwrap();
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0].id, "t1");

    let flow = store.load_flow("t1").unwrap();
    assert_eq!(flow.nodes.len(), 3);
    assert!(flow.edges.iter().any(|e| e.label.as_deref() == Some("plan")));

    #[cfg(feature = "langgraph-msgpack")]
    {
        let graph_node = flow
            .nodes
            .iter()
            .find(|n| n.label.contains("plan"))
            .expect("graph node");
        assert!(
            graph_node
                .detail
                .as_deref()
                .is_some_and(|d| d.contains("route")),
            "msgpack write preview expected in detail"
        );
    }
}