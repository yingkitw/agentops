use std::path::{Path, PathBuf};

use crate::detect::StoreRef;
use crate::error::{AgentOpsError, Result};
use crate::store::{open_store, SourceKind};
use crate::time_util::{normalize_session_updated_at, updated_at_sort_key};

#[derive(Debug, Clone)]
pub struct ListedSession {
    pub store_source: SourceKind,
    pub store_path: PathBuf,
    pub id: String,
    pub title: Option<String>,
    pub updated_at: Option<String>,
}

/// List sessions from every discovered store (stable sort: newest `updated_at` first).
pub fn list_session_catalog(store_refs: &[StoreRef]) -> Result<Vec<ListedSession>> {
    let mut entries = Vec::new();
    for store_ref in store_refs {
        let store = open_store(store_ref.source, Some(&store_ref.path))?;
        for meta in store.list_sessions()? {
            entries.push(ListedSession {
                store_source: store_ref.source,
                store_path: store_ref.path.clone(),
                id: meta.id,
                title: meta.title,
                updated_at: meta.updated_at.as_ref().map(|u| normalize_session_updated_at(u)),
            });
        }
    }
    entries.sort_by(|a, b| {
        updated_at_sort_key(b.updated_at.as_deref())
            .cmp(&updated_at_sort_key(a.updated_at.as_deref()))
            .then_with(|| a.store_source.as_str().cmp(b.store_source.as_str()))
            .then_with(|| a.id.cmp(&b.id))
    });
    Ok(entries)
}

pub fn resolve_by_index(catalog: &[ListedSession], index: usize) -> Result<&ListedSession> {
    catalog.get(index.checked_sub(1).unwrap_or(usize::MAX)).ok_or_else(|| {
        AgentOpsError::msg(format!(
            "index {index} out of range (1–{})",
            catalog.len()
        ))
    })
}

pub fn resolve_by_session_id<'a>(
    catalog: &'a [ListedSession],
    session_id: &str,
) -> Result<&'a ListedSession> {
    let matches: Vec<&ListedSession> = catalog
        .iter()
        .filter(|e| e.id == session_id || e.id.starts_with(session_id))
        .collect();
    match matches.len() {
        0 => Err(AgentOpsError::msg(format!("session not found: {session_id}"))),
        1 => Ok(matches[0]),
        n => {
            let mut msg = format!("ambiguous session prefix '{session_id}' ({n} matches):\n");
            for (i, entry) in catalog.iter().enumerate() {
                if entry.id == session_id || entry.id.starts_with(session_id) {
                    msg.push_str(&format!(
                        "  #{}  {}  {}  {}\n",
                        i + 1,
                        entry.store_source.as_str(),
                        display_path(&entry.store_path),
                        entry.id
                    ));
                }
            }
            msg.push_str("Use: agentops flow --index <#>");
            Err(AgentOpsError::msg(msg))
        }
    }
}

pub fn display_path(path: &Path) -> String {
    let Some(home) = directories::UserDirs::new().map(|u| u.home_dir().to_path_buf()) else {
        return path.display().to_string();
    };
    if path.starts_with(&home) {
        format!("~/{}", path.strip_prefix(&home).unwrap().display())
    } else {
        path.display().to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_sorts_by_updated_at_epoch_not_lexicographic() {
        use crate::store::SourceKind;

        let mut entries = [
            ListedSession {
                store_source: SourceKind::Pi,
                store_path: PathBuf::from("/tmp/a"),
                id: "old".into(),
                title: None,
                updated_at: Some("2020-01-01T00:00:00Z".into()),
            },
            ListedSession {
                store_source: SourceKind::Pi,
                store_path: PathBuf::from("/tmp/b"),
                id: "new".into(),
                title: None,
                updated_at: Some("2025-12-01T12:00:00Z".into()),
            },
        ]
        .to_vec();
        entries.sort_by(|a, b| {
            updated_at_sort_key(b.updated_at.as_deref())
                .cmp(&updated_at_sort_key(a.updated_at.as_deref()))
        });
        assert_eq!(entries[0].id, "new");
    }

    #[test]
    fn display_path_shortens_home() {
        let home = directories::UserDirs::new()
            .expect("home dir")
            .home_dir()
            .to_path_buf();
        let p = home.join(".cursor/chats");
        assert!(display_path(&p).starts_with("~/"));
    }
}