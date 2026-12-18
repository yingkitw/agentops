use std::path::{Path, PathBuf};

use rusqlite::{Connection, OpenFlags};
use walkdir::WalkDir;

use crate::error::{AgentOpsError, Result};
use crate::model::{FlowGraph, FlowNode, NodeKind, SessionMeta};
use crate::store::AgentStore;

pub struct AntigravityStore {
    root: PathBuf,
}

impl AntigravityStore {
    pub fn open(root: PathBuf) -> Self {
        Self { root }
    }

    pub fn conversation_dirs() -> Vec<PathBuf> {
        let mut dirs = Vec::new();
        if let Some(home) = directories::UserDirs::new().map(|u| u.home_dir().to_path_buf()) {
            for rel in [
                ".gemini/antigravity-ide/conversations",
                ".gemini/antigravity/conversations",
                ".gemini/antigravity-cli/conversations",
            ] {
                let p = home.join(rel);
                if p.is_dir() {
                    dirs.push(p);
                }
            }
        }
        dirs
    }

    fn conversation_dbs(&self) -> Vec<PathBuf> {
        let mut dbs = Vec::new();
        if self.root.is_file() && self.root.extension().is_some_and(|e| e == "db") {
            return vec![self.root.clone()];
        }
        let roots: Vec<PathBuf> = if self.root.is_dir() {
            vec![self.root.clone()]
        } else {
            Self::conversation_dirs()
        };
        for root in roots {
            for entry in WalkDir::new(&root)
                .max_depth(1)
                .into_iter()
                .filter_map(|e| e.ok())
            {
                let p = entry.path();
                if p.is_file() && p.extension().is_some_and(|e| e == "db") {
                    dbs.push(p.to_path_buf());
                }
            }
        }
        dbs.sort();
        dbs
    }

    fn session_id(path: &Path) -> String {
        path.file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("unknown")
            .to_string()
    }

    fn step_label(step_type: i64) -> (&'static str, NodeKind) {
        match step_type {
            14 => ("user", NodeKind::User),
            15 | 5 | 23 | 85 => ("assistant", NodeKind::Assistant),
            21 | 7 | 8 | 9 | 132 | 101 => ("tool", NodeKind::Tool),
            _ => ("step", NodeKind::GraphNode),
        }
    }
}

impl AgentStore for AntigravityStore {
    fn source_id(&self) -> &'static str {
        "antigravity"
    }

    fn list_sessions(&self) -> Result<Vec<SessionMeta>> {
        let mut sessions = Vec::new();
        for db in self.conversation_dbs() {
            let id = Self::session_id(&db);
            let title = self
                .conn_title(&db)
                .unwrap_or_else(|| format!("conversation {id}"));
            sessions.push(SessionMeta {
                id,
                title: Some(title),
                source: self.source_id().to_string(),
                updated_at: db
                    .metadata()
                    .ok()
                    .and_then(|m| m.modified().ok())
                    .map(|t| format!("{t:?}")),
            });
        }
        Ok(sessions)
    }

    fn load_flow(&self, session_id: &str) -> Result<FlowGraph> {
        let db = self
            .conversation_dbs()
            .into_iter()
            .find(|p| Self::session_id(p) == session_id || p.to_string_lossy().contains(session_id))
            .ok_or_else(|| {
                AgentOpsError::msg(format!("antigravity conversation not found: {session_id}"))
            })?;

        let conn = Connection::open_with_flags(&db, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        let mut stmt = conn.prepare(
            "SELECT idx, step_type FROM steps ORDER BY idx",
        )?;
        let steps: Vec<(i64, i64)> = stmt
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<std::result::Result<Vec<_>, _>>()?;

        if steps.is_empty() {
            return Err(AgentOpsError::msg(format!("no steps in {}", db.display())));
        }

        let title = self.conn_title(&db);
        let mut graph = FlowGraph {
            session_id: session_id.to_string(),
            title,
            source: self.source_id().to_string(),
            nodes: Vec::new(),
            edges: Vec::new(),
        };

        let mut prev: Option<String> = None;
        for (idx, step_type) in steps {
            if matches!(step_type, 90 | 98 | 99) {
                continue;
            }
            let (name, kind) = Self::step_label(step_type);
            let id = format!("step-{idx}");
            graph.nodes.push(FlowNode {
                id: id.clone(),
                label: format!("{name} ({step_type})"),
                kind,
                detail: None,
            });
            if let Some(p) = &prev {
                graph.push_sequential_edge(p, &id);
            }
            prev = Some(id);
        }

        Ok(graph)
    }
}

impl AntigravityStore {
    fn conn_title(&self, db: &Path) -> Option<String> {
        let conn = Connection::open_with_flags(db, OpenFlags::SQLITE_OPEN_READ_ONLY).ok()?;
        conn.query_row(
            "SELECT title FROM conversation_summaries LIMIT 1",
            [],
            |row| row.get(0),
        )
        .ok()
    }
}

pub fn is_antigravity_conversation_db(path: &Path) -> bool {
    if !path.is_file() || path.extension().is_some_and(|e| e != "db") {
        return false;
    }
    let Ok(conn) =
        Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
    else {
        return false;
    };
    conn.prepare("SELECT 1 FROM sqlite_master WHERE type='table' AND name='steps' LIMIT 1")
        .and_then(|mut s| s.exists([]))
        .unwrap_or(false)
}