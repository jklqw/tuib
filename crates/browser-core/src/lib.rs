pub mod archive;
pub mod blocker;
pub mod cache;
pub mod cdp;
pub mod challenge;
pub mod cookies;
pub mod crypto;
pub mod document;
pub mod error;
pub mod export;
pub mod feed;
pub mod forms;
pub mod github;
pub mod html;
pub mod http;
pub mod math;
pub mod media;
pub mod navigation;
pub mod reader;
pub mod sanitize;
pub mod session;
pub mod sites;
pub mod storage;

pub use archive::{SavedArchive, SavedEntry};
pub use blocker::{
    DEFAULT_BLOCKED_DOMAINS, DEFAULT_BLOCKED_SELECTORS, PrivacyConfig, SimpleSelectorRule,
    compile_selector_rules,
};
pub use cache::{
    CacheConfig, CacheControl, CacheLookup, CachePolicy, CacheResponseHeaders, CacheStats,
    DEFAULT_CACHE_MAX_BYTES, DEFAULT_CACHE_MAX_ENTRIES, HttpCache,
};
pub use cdp::{
    CdpConfig, CdpSolveResult, DEFAULT_CDP_TIMEOUT_SECS, PersistentCdpManager,
    discover_chromium_binary, is_challenge_html, run_cdp_session, solve_challenge_url,
    solve_via_proxy,
};
pub use challenge::{
    ChallengeInfo, ChallengeProvider, NetscapeCookie, VerificationPayload, detect_challenge,
    load_netscape_cookies_file, parse_netscape_cookies, parse_verification_input,
};
pub use cookies::{CookieJar, SharedCookieJar, StoredCookie};
pub use crypto::{
    ENCRYPTED_MAGIC, decrypt_with_passphrase, encrypt_with_passphrase, is_encrypted_blob,
    read_protected_bytes, write_protected_bytes,
};
pub use document::{
    Anchor, Block, Document, Heading, InlineSpan, Link, SpanStyle, normalize_target,
};
pub use error::CoreError;
pub use export::{
    ExportFormat, export_document, safe_download_filename, sanitize_filename, to_markdown,
    to_plain_text, unique_output_path, write_export_file,
};
pub use feed::{looks_like_feed, parse_feed};
pub use forms::{
    Form, FormControlKind, FormField, FormMethod, FormSubmission, SelectOption, build_submission,
    encode_form_pairs, select_radio, toggle_checkbox,
};
pub use github::{
    GitHubRoute, build_blob_document_from_raw, classify_github_url, is_github_host, raw_github_url,
    try_parse_github_html,
};
pub use html::{
    DEFAULT_MAX_BLOCKS, DEFAULT_MAX_DOM_DEPTH, ParseOptions, parse_html, parse_html_with_options,
};
pub use http::{
    ContentType, DEFAULT_MAX_DOWNLOAD_BYTES, DEFAULT_MAX_RESPONSE_BYTES, FetchResponse, HttpClient,
    HttpConfig, LoadResult, VerificationSummary,
};
pub use math::{
    MathSegment, extract_mathml_tex, format_subscript, format_superscript, render_mathml,
    render_tex_display, render_tex_inline, split_math_segments,
};
pub use media::{
    DEFAULT_IMAGE_MAX_HEIGHT, DEFAULT_IMAGE_MAX_WIDTH, ImagePixels, ImageProtocol,
    MAX_INLINE_IMAGE_BYTES, MAX_INLINE_IMAGES_PER_PAGE, decode_image_bytes,
    detect_terminal_image_protocol, encode_kitty_rgb, encode_sixel_rgb,
};
pub use navigation::{
    DEFAULT_SEARCH_ENGINE_TEMPLATE, History, HistoryEntry, builtin_bang_descriptions,
    is_same_document_url, resolve_address_input, resolve_address_input_with_bangs,
};
pub use reader::extract_reader_document;
pub use sanitize::{sanitize_inline_text, sanitize_terminal_text};
pub use session::{SavedTab, SessionSnapshot};
pub use sites::{
    CodeforcesApiRoute, classify_codeforces_api_route, codeforces_api_endpoint,
    is_wikipedia_chrome_class, parse_codeforces_contests_json, parse_codeforces_problemset_json,
    parse_codeforces_profile_json, parse_codeforces_submissions_json, try_parse_site_specific_html,
};
pub use storage::{
    Bookmark, BookmarkStore, DEFAULT_MAX_HISTORY_ENTRIES, GlobalHistoryEntry, GlobalHistoryStore,
    fuzzy_score, fuzzy_score_pair,
};
