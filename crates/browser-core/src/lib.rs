pub mod document;
pub mod error;
pub mod html;
pub mod http;
pub mod sanitize;

pub use document::{
    Anchor, Block, Document, Heading, InlineSpan, Link, SpanStyle, normalize_target,
};
pub use error::CoreError;
pub use html::{parse_html, parse_html_with_options, ParseOptions};
pub use http::{ContentType, FetchResponse, HttpClient, HttpConfig};
pub use sanitize::{sanitize_inline_text, sanitize_terminal_text};
