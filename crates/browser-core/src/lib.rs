pub mod document;
pub mod error;
pub mod forms;
pub mod html;
pub mod http;
pub mod navigation;
pub mod reader;
pub mod sanitize;

pub use document::{
    Anchor, Block, Document, Heading, InlineSpan, Link, SpanStyle, normalize_target,
};
pub use error::CoreError;
pub use forms::{
    Form, FormControlKind, FormField, FormMethod, FormSubmission, SelectOption, build_submission,
    encode_form_pairs, select_radio, toggle_checkbox,
};
pub use html::{ParseOptions, parse_html, parse_html_with_options};
pub use http::{ContentType, FetchResponse, HttpClient, HttpConfig};
pub use navigation::{
    DEFAULT_SEARCH_ENGINE_TEMPLATE, History, HistoryEntry, is_same_document_url,
    resolve_address_input,
};
pub use reader::extract_reader_document;
pub use sanitize::{sanitize_inline_text, sanitize_terminal_text};
