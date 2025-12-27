use std::path::PathBuf;

use browser_core::DEFAULT_SEARCH_ENGINE_TEMPLATE;
use clap::Parser;

#[derive(Debug, Parser)]
#[command(name = "tui-browser", version, about = "Minimal TUI web browser")]
pub struct Cli {
    /// Initial URL or local HTML file to open
    pub target: Option<String>,

    /// Headless debug mode: fetch and print parsed Document IR to stdout, then exit
    #[arg(long)]
    pub dump: bool,

    /// Headless layout debug mode: print laid-out virtual lines at the given column width
    #[arg(long, value_name = "WIDTH")]
    pub dump_layout: Option<u16>,

    /// Apply Reader Mode heuristics when used with `--dump` or `--dump-layout`
    #[arg(long)]
    pub reader: bool,

    /// Search engine URL template containing `{query}` for address-bar search fallback
    #[arg(long, default_value = DEFAULT_SEARCH_ENGINE_TEMPLATE)]
    pub search_engine: String,

    /// Directory for persistent bookmarks.jsonl and history.jsonl (defaults to $XDG_DATA_HOME/tui-browser)
    #[arg(long, value_name = "DIR")]
    pub data_dir: Option<PathBuf>,

    /// Disable recording visits into persistent global history
    #[arg(long)]
    pub no_history: bool,

    /// Opt-in persistent cookie file (saved with 0600 permissions on exit; ephemeral in-memory if omitted)
    #[arg(long, value_name = "PATH")]
    pub cookie_file: Option<PathBuf>,

    /// Disable the in-memory LRU HTTP response cache
    #[arg(long)]
    pub no_cache: bool,

    /// Maximum memory budget for the LRU HTTP response cache in MiB (default: 16)
    #[arg(long, default_value_t = 16)]
    pub cache_max_mb: usize,

    /// HTTP request timeout in seconds
    #[arg(long, default_value_t = 20)]
    pub timeout_secs: u64,

    /// Maximum allowed response size in bytes (default: 5 MiB)
    #[arg(long, default_value_t = 5 * 1024 * 1024)]
    pub max_bytes: usize,

    /// Path to the structured log file (defaults to XDG cache directory)
    #[arg(long)]
    pub log_file: Option<PathBuf>,
}
