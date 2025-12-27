use thiserror::Error;

#[derive(Debug, Error)]
pub enum CoreError {
    #[error("invalid URL or target: {0}")]
    InvalidUrl(String),

    #[error("unsupported URL scheme: {0}")]
    UnsupportedScheme(String),

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("network request failed: {0}")]
    Http(String),

    #[error("HTTP error {status} for {url}")]
    HttpStatus { status: u16, url: String },

    #[error("unsupported content type: {mime} ({size_bytes} bytes)")]
    UnsupportedContentType { mime: String, size_bytes: usize },

    #[error("response exceeded maximum allowed size ({limit_bytes} bytes)")]
    ResponseTooLarge { limit_bytes: usize },

    #[error("blocked by privacy/tracker shield: {host}")]
    BlockedByTracker { host: String },
}
