pub mod document;
pub mod error;
pub mod sanitize;

pub use document::{Block, Document, Heading, InlineSpan, Link, SpanStyle, normalize_target};
pub use error::CoreError;
pub use sanitize::sanitize_terminal_text;
