use std::path::PathBuf;

use clap::Parser;

#[derive(Debug, Parser)]
#[command(
    name = "tui-browser",
    version,
    about = "Minimal, lightweight Basalt-inspired TUI web browser"
)]
pub struct Cli {
    /// Initial URL or local HTML file to open (overrides config homepage & session restore)
    pub target: Option<String>,

    /// Path to TOML configuration file (defaults to $XDG_CONFIG_HOME/tui-browser/config.toml)
    #[arg(long, value_name = "PATH")]
    pub config: Option<PathBuf>,

    /// Print the default config.toml to stdout and exit
    #[arg(long)]
    pub print_default_config: bool,

    /// Theme preset override: default, dark, or light
    #[arg(long, value_name = "PRESET")]
    pub theme: Option<String>,

    /// Headless debug mode: fetch and print parsed Document IR to stdout, then exit
    #[arg(long)]
    pub dump: bool,

    /// Headless layout debug mode: print laid-out virtual lines at the given column width
    #[arg(long, value_name = "WIDTH")]
    pub dump_layout: Option<u16>,

    /// Headless export mode: fetch target and print clean Markdown to stdout, then exit
    #[arg(long)]
    pub export_md: bool,

    /// Headless export mode: fetch target and print clean plain text to stdout, then exit
    #[arg(long)]
    pub export_txt: bool,

    /// Apply Reader Mode heuristics when used with `--dump`, `--dump-layout`, or `--export-*`
    #[arg(long)]
    pub reader: bool,

    /// Search engine URL template containing `{query}` (overrides config.toml)
    #[arg(long)]
    pub search_engine: Option<String>,

    /// Directory for persistent bookmarks.jsonl, history.jsonl, and session.json
    #[arg(long, value_name = "DIR")]
    pub data_dir: Option<PathBuf>,

    /// Directory for exported Markdown/text files and downloads (defaults to OS Downloads dir)
    #[arg(long, value_name = "DIR")]
    pub download_dir: Option<PathBuf>,

    /// Disable mouse capture (keyboard-only mode)
    #[arg(long)]
    pub no_mouse: bool,

    /// Disable saving and restoring open tabs across restarts
    #[arg(long)]
    pub no_session: bool,

    /// Disable recording visits into persistent global history
    #[arg(long)]
    pub no_history: bool,

    /// Opt-in persistent cookie file (saved with 0600 permissions on exit; ephemeral in-memory if omitted)
    #[arg(long, value_name = "PATH")]
    pub cookie_file: Option<PathBuf>,

    /// Import cookies from a standard Netscape cookies.txt file on startup (e.g., for Cloudflare cf_clearance)
    #[arg(long, value_name = "PATH")]
    pub import_cookies: Option<PathBuf>,

    /// Automatically launch local Chromium via CDP whenever Cloudflare/WAF challenges a page
    #[arg(long)]
    pub auto_cdp: bool,

    /// Path to Chromium/Chrome/Brave/Edge executable for CDP verification
    #[arg(long, value_name = "PATH")]
    pub cdp_binary: Option<PathBuf>,

    /// Launch Chromium CDP in visible mode so interactive Turnstile checkboxes can be clicked
    #[arg(long)]
    pub cdp_visible: bool,

    /// Optional FlareSolverr-compatible POST /v1 solver proxy URL (e.g. http://127.0.0.1:8191/v1)
    #[arg(long, value_name = "URL")]
    pub solver_url: Option<String>,

    /// Disable persistent keep-alive Chromium CDP background reuse (spawn fresh per solve)
    #[arg(long)]
    pub no_cdp_keep_alive: bool,

    /// Route HTTP/HTTPS and Chromium CDP traffic through an HTTP/HTTPS/SOCKS5 proxy (e.g. socks5h://127.0.0.1:9050)
    #[arg(long, value_name = "URL")]
    pub proxy: Option<String>,

    /// Automatically upgrade remote http:// URLs to https:// (exempting localhost/127.0.0.1)
    #[arg(long)]
    pub https_only: bool,

    /// Disable built-in domain tracker blocking, tracking query stripping, and ad CSS pruning
    #[arg(long)]
    pub no_blocker: bool,

    /// Disable Arabic/Persian contextual glyph shaping and visual BiDi/RTL reordering
    #[arg(long)]
    pub no_bidi: bool,

    /// Fetch and render inline terminal images (`<img>`) inside the viewport
    #[arg(long)]
    pub images: bool,

    /// Preferred inline image graphics protocol: auto, halfblock, kitty, or sixel
    #[arg(long, value_name = "PROTO")]
    pub image_protocol: Option<String>,

    /// Disable native site API fast-paths (e.g. Codeforces JSON API)
    #[arg(long)]
    pub no_native_apis: bool,

    /// Environment variable holding the passphrase for encrypted local storage (default: TUI_BROWSER_PASSPHRASE)
    #[arg(long, value_name = "ENV_VAR")]
    pub passphrase_env: Option<String>,

    /// Disable the in-memory LRU HTTP response cache
    #[arg(long)]
    pub no_cache: bool,

    /// Maximum memory budget for the LRU HTTP response cache in MiB (overrides config.toml)
    #[arg(long)]
    pub cache_max_mb: Option<usize>,

    /// HTTP request timeout in seconds (overrides config.toml)
    #[arg(long)]
    pub timeout_secs: Option<u64>,

    /// Maximum allowed response size in bytes (overrides config.toml)
    #[arg(long)]
    pub max_bytes: Option<usize>,

    /// Path to the structured log file (defaults to XDG cache directory)
    #[arg(long)]
    pub log_file: Option<PathBuf>,
}
