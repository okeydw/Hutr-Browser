use thiserror::Error;

#[derive(Debug, Error)]
pub enum FingerprintError {
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("invalid extension archive: {0}")]
    InvalidExtension(String),
}
