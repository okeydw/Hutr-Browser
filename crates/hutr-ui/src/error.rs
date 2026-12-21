use thiserror::Error;

#[derive(Debug, Error)]
pub enum UiError {
    #[error("Dialog error: {0}")]
    Dialog(String),
    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Other(#[from] anyhow::Error),
}
