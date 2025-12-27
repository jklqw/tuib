use std::path::PathBuf;
use clap::Parser;

#[derive(Debug, Parser)]
#[command(name = "tui-browser", version, about = "Minimal TUI web browser")]
pub struct Cli {
    /// Initial URL or local HTML file to open
    pub target: Option<String>,

    /// Path to the structured log file (defaults to XDG cache directory)
    #[arg(long)]
    pub log_file: Option<PathBuf>,
}
