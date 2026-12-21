use thiserror::Error;

#[derive(Debug, Error)]
pub enum SdkError {
    #[error("invalid API endpoint: {0}")]
    InvalidEndpoint(String),
    #[error("request error: {0}")]
    Http(#[from] reqwest::Error),
    #[error("serialization error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("API error: {0}")]
    Api(String),
    #[error("invalid URL: {0}")]
    Url(#[from] url::ParseError),
}
