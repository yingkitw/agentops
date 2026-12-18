use std::collections::HashMap;
use std::path::PathBuf;

use rusqlite::{Connection, OpenFlags};

use crate::error::{AgentOpsError, Result};
use crate::model::{FlowGraph, FlowNode, NodeKind, SessionMeta};
use crate::store::AgentStore;

pub struct LangGraphStore {
    path: PathBuf,
    conn: Connection,
}

impl LangGraphStore {
    pub fn open(path: PathBuf) -> Result<Self> {
        let conn =
            Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        Ok(Self { path, conn })
    }

    fn thread_ids(&self) -> Result<Vec<String>> {
        let mut stmt = self
            .conn
            .prepare("SELECT DISTINCT thread_id FROM checkpoints ORDER BY thread_id")?;
        let ids = stmt
            .query_map([], |row| row.get::<_, String>(0))?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(ids)
    }
}

impl AgentStore for LangGraphStore {
    fn source_id(&self) -> &'static str {
        "langgraph"
    }

    fn list_sessions(&self) -> Result<Vec<SessionMeta>> {
        Ok(self
            .thread_ids()?
            .into_iter()
            .map(|id| SessionMeta {
                id: id.clone(),
                title: Some(format!("thread {id}")),
                source: self.source_id().to_string(),
                updated_at: None,
            })
            .collect())
    }

    fn load_flow(&self, session_id: &str) -> Result<FlowGraph> {
        let thread_id = session_id;
        let mut stmt = self.conn.prepare(
            "SELECT checkpoint_id, parent_checkpoint_id
             FROM checkpoints
             WHERE thread_id = ?1 AND checkpoint_ns = ''
             ORDER BY checkpoint_id",
        )?;
        let rows: Vec<(String, Option<String>)> = stmt
            .query_map([thread_id], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<std::result::Result<Vec<_>, _>>()?;

        if rows.is_empty() {
            return Err(AgentOpsError::msg(format!(
                "no checkpoints for thread {thread_id} in {}",
                self.path.display()
            )));
        }

        let mut graph = FlowGraph {
            session_id: thread_id.to_string(),
            title: Some(format!("LangGraph thread {thread_id}")),
            source: self.source_id().to_string(),
            nodes: Vec::new(),
            edges: Vec::new(),
        };

        let mut id_to_node: HashMap<String, String> = HashMap::new();

        for (ckpt_id, parent) in &rows {
            let node_id = format!("ckpt-{ckpt_id}");
            graph.nodes.push(FlowNode {
                id: node_id.clone(),
                label: format!("checkpoint {ckpt_id}"),
                kind: NodeKind::Checkpoint,
                detail: None,
            });
            id_to_node.insert(ckpt_id.clone(), node_id.clone());

            if let Some(parent_id) = parent {
                if let Some(parent_node) = id_to_node.get(parent_id) {
                    graph.push_sequential_edge(parent_node, &node_id);
                }
            }
        }

        let write_sql = if cfg!(feature = "langgraph-msgpack") {
            "SELECT checkpoint_id, channel, task_id, value
             FROM writes
             WHERE thread_id = ?1 AND checkpoint_ns = ''
             AND channel LIKE 'branch:to:%'
             ORDER BY checkpoint_id, idx"
        } else {
            "SELECT checkpoint_id, channel, task_id, NULL
             FROM writes
             WHERE thread_id = ?1 AND checkpoint_ns = ''
             AND channel LIKE 'branch:to:%'
             ORDER BY checkpoint_id, idx"
        };
        let mut write_stmt = self.conn.prepare(write_sql)?;

        let writes = write_stmt
            .query_map([thread_id], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, Option<Vec<u8>>>(3)?,
                ))
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;

        for (ckpt_id, channel, task_id, value_blob) in writes {
            let _ = value_blob;
            let target = channel
                .strip_prefix("branch:to:")
                .unwrap_or(&channel)
                .to_string();
            let from = id_to_node.get(&ckpt_id).cloned().unwrap_or_else(|| {
                let node_id = format!("ckpt-{ckpt_id}");
                node_id
            });
            let to_node_id = format!("node-{ckpt_id}-{task_id}-{target}");
            #[cfg(feature = "langgraph-msgpack")]
            let detail = value_blob
                .as_deref()
                .and_then(crate::providers::langgraph_msgpack::write_value_preview);
            #[cfg(not(feature = "langgraph-msgpack"))]
            let detail = None;
            if let Some(node) = graph.nodes.iter_mut().find(|n| n.id == to_node_id) {
                if node.detail.is_none() {
                    node.detail = detail;
                }
            } else {
                graph.nodes.push(FlowNode {
                    id: to_node_id.clone(),
                    label: format!("→ {target}"),
                    kind: NodeKind::GraphNode,
                    detail,
                });
            }
            graph.push_labeled_edge(&from, &to_node_id, target);
        }

        Ok(graph)
    }
}