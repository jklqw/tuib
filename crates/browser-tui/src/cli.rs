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
