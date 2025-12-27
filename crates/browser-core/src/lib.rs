pub mod cache;
pub mod cookies;
pub mod document;
pub mod error;
pub mod export;
pub mod feed;
pub mod forms;
pub mod html;
pub mod http;
pub mod navigation;
pub mod reader;
pub mod sanitize;
pub mod session;
pub mod storage;

pub use cache::{
    CacheConfig, CacheControl, CacheLookup, CachePolicy, CacheResponseHeaders, CacheStats,
    DEFAULT_CACHE_MAX_BYTES, DEFAULT_CACHE_MAX_ENTRIES, HttpCache,
};
pub use cookies::{CookieJar, SharedCookieJar, StoredCookie};
pub use document::{
    Anchor, Block, Document, Heading, InlineSpan, Link, SpanStyle, normalize_target,
};
pub use error::CoreError;
pub use feed::{looks_like_feed, parse_feed};
pub use export::{
    ExportFormat, export_document, safe_download_filename, sanitize_filename, to_markdown,
    to_plain_text, unique_output_path, write_export_file,
};
pub use forms::{
    Form, FormControlKind, FormField, FormMethod, FormSubmission, SelectOption, build_submission,
    encode_form_pairs, select_radio, toggle_checkbox,
};
pub use html::{
    DEFAULT_MAX_BLOCKS, DEFAULT_MAX_DOM_DEPTH, ParseOptions, parse_html, parse_html_with_options,
};
pub use http::{
    ContentType, DEFAULT_MAX_DOWNLOAD_BYTES, DEFAULT_MAX_RESPONSE_BYTES, FetchResponse, HttpClient,
    HttpConfig, LoadResult,
};
pub use navigation::{
    DEFAULT_SEARCH_ENGINE_TEMPLATE, History, HistoryEntry, is_same_document_url,
    resolve_address_input,
};
pub use reader::extract_reader_document;
pub use sanitize::{sanitize_inline_text, sanitize_terminal_text};
pub use session::{SavedTab, SessionSnapshot};
pub use storage::{
    Bookmark, BookmarkStore, DEFAULT_MAX_HISTORY_ENTRIES, GlobalHistoryEntry, GlobalHistoryStore,
    fuzzy_score, fuzzy_score_pair,
};
