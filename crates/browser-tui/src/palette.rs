use browser_core::{ExportFormat, ImageProtocol};
use browser_widgets::ThemePreset;

/// Canonical command names offered for Tab completion and status-bar hints.
pub const PALETTE_COMMANDS: &[&str] = &[
    "about",
    "back",
    "bidi",
    "blocker",
    "bookmarks",
    "cdp",
    "cdp-stop",
    "cdp-visible",
    "clear-cache",
    "clear-cookies",
    "close",
    "download",
    "export",
    "forward",
    "help",
    "history",
    "https-only",
    "image-proto",
    "images",
    "newtab",
    "open",
    "outline",
    "pipe",
    "pipe-md",
    "privacy",
    "quit",
    "save-offline",
    "saved",
    "reader",
    "reload",
    "source",
    "tabopen",
    "theme",
    "verify",
    "visual",
    "yank-code",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PaletteAction {
    Navigate(String),
    OpenNewTab(String),
    CdpVerify { visible: bool },
    StopCdp,
    ToggleHttpsOnly,
    ToggleBlocker,
    ToggleBidi,
    ToggleImages,
    SetImageProtocol(ImageProtocol),
    Pipe { cmd: String, markdown: bool },
    SaveOffline,
    OpenSaved,
    ShowPrivacyStatus,
    OpenVerify,
    Export(ExportFormat),
    Download,
    SetTheme(ThemePreset),
    CycleTheme,
    ToggleReader,
    ToggleSource,
    ToggleOutline,
    YankCode,
    EnterVisual,
    ClearCache,
    ClearCookies,
    OpenBookmarks,
    OpenHistory,
    OpenHelp,
    Reload,
    Back,
    Forward,
    NewTab,
    CloseTab,
    GotoLine(usize),
    Quit,
}

/// Returns the first canonical command matching `input` when the user is typing a command verb
/// (before any space). Returns `None` once arguments are being typed or if already exact.
pub fn complete_command(input: &str) -> Option<&'static str> {
    let trimmed = input.trim_start();
    if trimmed.is_empty() || trimmed.contains(char::is_whitespace) {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    PALETTE_COMMANDS
        .iter()
        .copied()
        .find(|cmd| cmd.starts_with(&lower) && *cmd != lower)
}

/// Parses a Vim-style command palette string (without leading `:`) into a [`PaletteAction`].
pub fn parse_command(raw: &str) -> Result<PaletteAction, String> {
    let trimmed = raw.trim().trim_start_matches(':').trim();
    if trimmed.is_empty() {
        return Err("Empty command".to_string());
    }

    if trimmed.chars().all(|c| c.is_ascii_digit()) {
        let line_no = trimmed
            .parse::<usize>()
            .map_err(|_| format!("Invalid line number '{trimmed}'"))?;
        return Ok(PaletteAction::GotoLine(line_no.saturating_sub(1)));
    }

    let (cmd_raw, rest) = match trimmed.find(char::is_whitespace) {
        Some(idx) => (&trimmed[..idx], trimmed[idx..].trim()),
        None => (trimmed, ""),
    };
    let cmd = cmd_raw.to_ascii_lowercase();

    match cmd.as_str() {
        "o" | "open" | "go" => {
            if rest.is_empty() {
                Err("Usage: :open <url | !bang | search query>".to_string())
            } else {
                Ok(PaletteAction::Navigate(rest.to_string()))
            }
        }
        "to" | "tabopen" | "tab" => {
            if rest.is_empty() {
                Ok(PaletteAction::NewTab)
            } else {
                Ok(PaletteAction::OpenNewTab(rest.to_string()))
            }
        }
        "cdp" => Ok(PaletteAction::CdpVerify { visible: false }),
        "cdp-visible" | "cdp-ui" => Ok(PaletteAction::CdpVerify { visible: true }),
        "cdp-stop" | "stop-cdp" => Ok(PaletteAction::StopCdp),
        "https-only" | "https" => Ok(PaletteAction::ToggleHttpsOnly),
        "blocker" | "adblock" | "shield" => Ok(PaletteAction::ToggleBlocker),
        "bidi" | "rtl" => Ok(PaletteAction::ToggleBidi),
        "img" | "images" => Ok(PaletteAction::ToggleImages),
        "image-proto" | "img-proto" => {
            if let Some(proto) = ImageProtocol::from_name(rest) {
                Ok(PaletteAction::SetImageProtocol(proto))
            } else {
                Err("Usage: :image-proto <auto|halfblock|kitty|sixel>".to_string())
            }
        }
        "privacy" | "proxy" => Ok(PaletteAction::ShowPrivacyStatus),
        "pipe" => {
            if rest.is_empty() {
                Err("Usage: :pipe <command [args...]>".to_string())
            } else {
                Ok(PaletteAction::Pipe {
                    cmd: rest.to_string(),
                    markdown: false,
                })
            }
        }
        "pipe-md" => {
            if rest.is_empty() {
                Err("Usage: :pipe-md <command [args...]>".to_string())
            } else {
                Ok(PaletteAction::Pipe {
                    cmd: rest.to_string(),
                    markdown: true,
                })
            }
        }
        "save-offline" | "archive" => Ok(PaletteAction::SaveOffline),
        "saved" => Ok(PaletteAction::OpenSaved),
        "verify" => Ok(PaletteAction::OpenVerify),
        "export" | "save" => match rest.to_ascii_lowercase().as_str() {
            "" | "md" | "markdown" => Ok(PaletteAction::Export(ExportFormat::Markdown)),
            "txt" | "text" | "plain" => Ok(PaletteAction::Export(ExportFormat::PlainText)),
            other => Err(format!("Unknown export format '{other}' (use md or txt)")),
        },
        "dl" | "download" => Ok(PaletteAction::Download),
        "theme" => {
            if rest.is_empty() {
                Ok(PaletteAction::CycleTheme)
            } else if let Some(preset) = ThemePreset::from_name(rest) {
                Ok(PaletteAction::SetTheme(preset))
            } else {
                Err(format!(
                    "Unknown theme '{rest}' (expected default, dark, or light)"
                ))
            }
        }
        "reader" | "rm" => Ok(PaletteAction::ToggleReader),
        "source" | "src" | "view-source" => Ok(PaletteAction::ToggleSource),
        "outline" | "toc" => Ok(PaletteAction::ToggleOutline),
        "yc" | "yank-code" | "code" => Ok(PaletteAction::YankCode),
        "v" | "visual" | "select" => Ok(PaletteAction::EnterVisual),
        "clear-cache" | "cc" => Ok(PaletteAction::ClearCache),
        "clear-cookies" => Ok(PaletteAction::ClearCookies),
        "bm" | "bookmarks" => Ok(PaletteAction::OpenBookmarks),
        "hist" | "history" => Ok(PaletteAction::OpenHistory),
        "about" => Ok(PaletteAction::Navigate("about:about".to_string())),
        "h" | "help" => Ok(PaletteAction::OpenHelp),
        "r" | "reload" => Ok(PaletteAction::Reload),
        "b" | "back" => Ok(PaletteAction::Back),
        "f" | "fwd" | "forward" => Ok(PaletteAction::Forward),
        "newtab" | "nt" => Ok(PaletteAction::NewTab),
        "x" | "close" | "bd" => Ok(PaletteAction::CloseTab),
        "q" | "quit" | "exit" => Ok(PaletteAction::Quit),
        other => Err(format!("Unknown command ':{other}' (try :help)")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_palette_commands_and_tab_completions() {
        assert_eq!(
            parse_command("open !cf 1900A"),
            Ok(PaletteAction::Navigate("!cf 1900A".to_string()))
        );
        assert_eq!(
            parse_command("to https://github.com/rust-lang/rust"),
            Ok(PaletteAction::OpenNewTab(
                "https://github.com/rust-lang/rust".to_string()
            ))
        );
        assert_eq!(
            parse_command("theme dark"),
            Ok(PaletteAction::SetTheme(ThemePreset::Dark))
        );
        assert_eq!(
            parse_command("export txt"),
            Ok(PaletteAction::Export(ExportFormat::PlainText))
        );
        assert_eq!(parse_command("42"), Ok(PaletteAction::GotoLine(41)));
        assert_eq!(
            parse_command("cdp-visible"),
            Ok(PaletteAction::CdpVerify { visible: true })
        );
        assert_eq!(parse_command("yc"), Ok(PaletteAction::YankCode));
        assert_eq!(parse_command("visual"), Ok(PaletteAction::EnterVisual));
        assert!(parse_command("unknown-cmd").is_err());

        assert_eq!(complete_command("re"), Some("reader"));
        assert_eq!(complete_command("yank"), Some("yank-code"));
        assert_eq!(complete_command("open foo"), None);
    }
}
