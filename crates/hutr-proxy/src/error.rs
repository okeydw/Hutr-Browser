use thiserror::Error;

#[derive(Debug, Error)]
pub enum ProxyError {
    #[error("proxy transport error: {0}")]
    Transport(String),
    #[error("tunnel error: {0}")]
    Tunnel(String),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("invalid proxy configuration: {0}")]
    InvalidConfig(String),
}
