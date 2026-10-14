use thiserror::Error;

#[derive(Debug, Error)]
pub enum DbError {
    #[error("SQLite error: {0}")]
    Sqlite(#[from] rusqlite::Error),

    #[error("JSON serialization error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("Timestamp out of range: {0}")]
    Timestamp(String),

    #[error("Database path error: {0}")]
    Path(String),

    #[error("Migration error: {0}")]
    Migration(String),

    #[error("Device not found: {0}")]
    NotFound(String),
}

pub type DbResult<T> = Result<T, DbError>;
