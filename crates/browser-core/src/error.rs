use thiserror::Error;

#[derive(Debug, Error)]
pub enum CoreError {
    #[error("invalid URL or target: {0}")]
    InvalidUrl(String),

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("network request failed: {0}")]
    Http(String),

    #[error("unsupported content type: {0}")]
    UnsupportedContentType(String),

    #[error("response exceeded maximum allowed size ({limit_bytes} bytes)")]
    ResponseTooLarge { limit_bytes: usize },
}
