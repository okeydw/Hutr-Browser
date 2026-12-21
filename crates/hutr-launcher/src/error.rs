use thiserror::Error;

#[derive(Debug, Error)]
pub enum LauncherError {
    #[error("profile not found: {0}")]
    ProfileNotFound(String),
    #[error("profile is busy or already running")]
    Busy,
    #[error("browser engine error: {0}")]
    Engine(String),
    #[error("isolation error: {0}")]
    Isolation(String),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("launcher error: {0}")]
    Message(String),
}
