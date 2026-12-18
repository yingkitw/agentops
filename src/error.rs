use thiserror::Error;

#[derive(Debug, Error)]
pub enum AgentOpsError {
    #[error("database: {0}")]
    Db(#[from] rusqlite::Error),
    #[error("json: {0}")]
    Json(#[from] serde_json::Error),
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("{0}")]
    Msg(String),
}

pub type Result<T> = std::result::Result<T, AgentOpsError>;

impl AgentOpsError {
    pub fn msg(s: impl Into<String>) -> Self {
        Self::Msg(s.into())
    }
}