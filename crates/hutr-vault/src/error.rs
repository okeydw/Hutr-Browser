use thiserror::Error;

#[derive(Debug, Error)]
pub enum VaultError {
    #[error("vault io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("invalid master password or vault file")]
    InvalidKey,
    #[error("vault error: {0}")]
    Message(String),
}
