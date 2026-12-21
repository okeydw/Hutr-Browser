use thiserror::Error;

#[derive(Debug, Error)]
pub enum CoreError {
    #[error("validation error: {0}")]
    Validation(String),
    #[error("invalid proxy: {0}")]
    InvalidProxy(String),
    #[error("invalid cookie: {0}")]
    InvalidCookie(String),
    #[error("invalid URL: {0}")]
    InvalidUrl(String),
    #[error("import error: {0}")]
    Import(String),
    #[error("password mismatch")]
    PasswordMismatch,
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
}
