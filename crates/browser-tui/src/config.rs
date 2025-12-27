use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
};

use browser_core::{
    DEFAULT_CDP_TIMEOUT_SECS, DEFAULT_MAX_RESPONSE_BYTES, DEFAULT_SEARCH_ENGINE_TEMPLATE,
    http::DEFAULT_USER_AGENT,
};
use browser_widgets::{Theme, ThemePreset, parse_color};
use serde::{Deserialize, Serialize};

/// Action identifiers that can be remapped to custom single-character Normal-mode keys in `config.toml`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BindableAction {
    Quit,
    Reload,
    OpenAddressBar,
    ToggleOutline,
    ToggleReaderMode,
    NewTab,
    CloseTab,
    OpenBookmarks,
    OpenHistory,
    ToggleBookmark,
    CycleTheme,
    OpenHelp,
    ExportMarkdown,
    ExportPlainText,
    DownloadTarget,
    ToggleViewSource,
    OpenVerify,
    OpenCommandPalette,
    YankCodeBlock,
    VisualSelect,
    ToggleImages,
}

impl BindableAction {
    pub fn description(self) -> &'static str {
        match self {
            BindableAction::Quit => "Quit browser",
            BindableAction::Reload => "Reload current page",
            BindableAction::OpenAddressBar => "Open address bar",
            BindableAction::ToggleOutline => "Toggle outline pane",
            BindableAction::ToggleReaderMode => "Toggle reader mode",
            BindableAction::NewTab => "Open new tab",
            BindableAction::CloseTab => "Close current tab",
            BindableAction::OpenBookmarks => "Open bookmarks modal",
            BindableAction::OpenHistory => "Open global history modal",
            BindableAction::ToggleBookmark => "Toggle bookmark on current page",
            BindableAction::CycleTheme => "Cycle theme preset",
            BindableAction::OpenHelp => "Open help overlay",
            BindableAction::ExportMarkdown => "Export page as Markdown",
            BindableAction::ExportPlainText => "Export page as Plain Text",
            BindableAction::DownloadTarget => "Download focused link or page",
            BindableAction::ToggleViewSource => "Toggle HTML/XML View Source",
            BindableAction::OpenVerify => "Open Cloudflare / WAF verification modal",
            BindableAction::OpenCommandPalette => "Open Vim-style command palette",
            BindableAction::YankCodeBlock => "Yank nearest code or math block",
            BindableAction::VisualSelect => "Enter Visual line-selection yank mode",
            BindableAction::ToggleImages => "Toggle inline terminal images",
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ThemeConfig {
    pub preset: Option<String>,
    pub fg: Option<String>,
    pub muted: Option<String>,
    pub accent: Option<String>,
    pub link: Option<String>,
    pub heading_1: Option<String>,
    pub heading_2: Option<String>,
    pub heading_3: Option<String>,
    pub code: Option<String>,
    pub border: Option<String>,
    pub border_active: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct KeybindingsConfig {
    pub quit: Option<String>,
    pub reload: Option<String>,
    pub open_address: Option<String>,
    pub toggle_outline: Option<String>,
    pub toggle_reader: Option<String>,
    pub new_tab: Option<String>,
    pub close_tab: Option<String>,
    pub bookmarks: Option<String>,
    pub history: Option<String>,
    pub toggle_bookmark: Option<String>,
    pub cycle_theme: Option<String>,
    pub help: Option<String>,
    pub export_markdown: Option<String>,
    pub export_text: Option<String>,
    pub download: Option<String>,
    pub view_source: Option<String>,
    pub verify: Option<String>,
    pub command_palette: Option<String>,
    pub yank_code: Option<String>,
    pub visual_select: Option<String>,
    pub toggle_images: Option<String>,
}

/// Top-level TOML configuration loaded from `$XDG_CONFIG_HOME/tui-browser/config.toml`
/// with zero-config defaults.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub homepage: String,
    pub search_engine: String,
    pub user_agent: String,
    pub timeout_secs: u64,
    pub max_response_bytes: usize,
    pub cache_enabled: bool,
    pub cache_max_mb: usize,
    pub record_history: bool,
    pub mouse_enabled: bool,
    pub restore_session: bool,
    pub download_dir: Option<PathBuf>,
    pub cookie_file: Option<PathBuf>,
    /// Optional custom external opener command template (e.g. `"firefox {url}"`).
    /// Executed directly via argv tokens (never passed through a shell).
    pub external_opener: Option<String>,
    /// Automatically invoke local Chromium CDP when Cloudflare/WAF challenges a page.
    pub cdp_auto: bool,
    /// Optional explicit path to a Chromium/Chrome executable for CDP verification.
    pub cdp_binary: Option<PathBuf>,
    /// Launch Chromium CDP in visible mode for interactive Turnstile checkboxes.
    pub cdp_visible: bool,
    /// Maximum seconds to wait for Chromium CDP verification to clear a challenge.
    pub cdp_timeout_secs: u64,
    /// Keep one background headless Chromium CDP process warm across requests (default: true).
    pub cdp_keep_alive: bool,
    /// Optional FlareSolverr-compatible POST /v1 solver URL (e.g. `"http://127.0.0.1:8191/v1"`).
    pub challenge_solver_url: Option<String>,
    /// Optional HTTP/HTTPS/SOCKS5 proxy URL (e.g. `"socks5h://127.0.0.1:9050"`).
    pub proxy: Option<String>,
    /// Automatically upgrade remote `http://` URLs to `https://` (exempts localhost/loopback).
    pub https_only: bool,
    /// Strip automatic HTTP `Referer` headers on navigation and redirects.
    pub strip_referer: bool,
    /// Enable domain tracker blocking, tracking query param stripping, and ad CSS pruning.
    pub tracker_blocker: bool,
    /// Strip `utm_*`, `fbclid`, `gclid`, and related marketing query parameters.
    pub strip_tracking_params: bool,
    /// Extra domains to block in addition to built-in tracker domains.
    pub blocked_domains: Vec<String>,
    /// Extra simple CSS selectors (`#id`, `.class`, `[attr]`) to strip before layout.
    pub blocked_selectors: Vec<String>,
    /// Enable Arabic/Persian contextual glyph shaping and visual BiDi/RTL reordering.
    pub bidi_shaping: bool,
    /// Fetch and render inline terminal images (`<img>`) automatically.
    pub images_enabled: bool,
    /// Preferred terminal image graphics protocol (`"auto"`, `"halfblock"`, `"kitty"`, `"sixel"`).
    pub image_protocol: String,
    /// Use native JSON APIs for supported sites (e.g. Codeforces contests/problemset/profile).
    pub native_site_apis: bool,
    /// Environment variable name holding optional passphrase for encrypted local storage.
    pub passphrase_env: Option<String>,
    /// Custom address-bar `!bang` aliases (e.g. `so = "https://stackoverflow.com/search?q={query}"`).
    pub bangs: HashMap<String, String>,
    pub theme: ThemeConfig,
    pub keybindings: KeybindingsConfig,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            homepage: "about:start".to_string(),
            search_engine: DEFAULT_SEARCH_ENGINE_TEMPLATE.to_string(),
            user_agent: DEFAULT_USER_AGENT.to_string(),
            timeout_secs: 20,
            max_response_bytes: DEFAULT_MAX_RESPONSE_BYTES,
            cache_enabled: true,
            cache_max_mb: 16,
            record_history: true,
            mouse_enabled: true,
            restore_session: true,
            download_dir: None,
            cookie_file: None,
            external_opener: None,
            cdp_auto: false,
            cdp_binary: None,
            cdp_visible: false,
            cdp_timeout_secs: DEFAULT_CDP_TIMEOUT_SECS,
            cdp_keep_alive: true,
            challenge_solver_url: None,
            proxy: None,
            https_only: false,
            strip_referer: true,
            tracker_blocker: true,
            strip_tracking_params: true,
            blocked_domains: Vec::new(),
            blocked_selectors: Vec::new(),
            bidi_shaping: true,
            images_enabled: false,
            image_protocol: "auto".to_string(),
            native_site_apis: true,
            passphrase_env: None,
            bangs: HashMap::new(),
            theme: ThemeConfig {
                preset: Some("default".to_string()),
                ..Default::default()
            },
            keybindings: KeybindingsConfig::default(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct ConfigLoadResult {
    pub config: AppConfig,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub struct ResolvedKeybindings {
    pub overrides: HashMap<char, BindableAction>,
    pub help_entries: Vec<(String, &'static str)>,
}

pub fn default_config_path() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("tui-browser")
        .join("config.toml")
}

/// Loads `config.toml` if it exists; falls back cleanly to defaults with a warning on parse errors.
pub fn load_config(custom_path: Option<&Path>) -> ConfigLoadResult {
    let path = custom_path
        .map(PathBuf::from)
        .unwrap_or_else(default_config_path);

    if !path.exists() {
        return ConfigLoadResult {
            config: AppConfig::default(),
            warnings: Vec::new(),
        };
    }

    let raw = match fs::read_to_string(&path) {
        Ok(s) => s,
        Err(err) => {
            return ConfigLoadResult {
                config: AppConfig::default(),
                warnings: vec![format!(
                    "Could not read {}: {err} (using defaults)",
                    path.display()
                )],
            };
        }
    };

    match toml::from_str::<AppConfig>(&raw) {
        Ok(config) => ConfigLoadResult {
            config,
            warnings: Vec::new(),
        },
        Err(err) => ConfigLoadResult {
            config: AppConfig::default(),
            warnings: vec![format!(
                "Invalid config {}: {} (using defaults)",
                path.display(),
                err.message()
            )],
        },
    }
}

pub fn render_default_config_toml() -> String {
    let cfg = AppConfig::default();
    let body = toml::to_string_pretty(&cfg).unwrap_or_default();
    format!(
        "# tui-browser configuration ($XDG_CONFIG_HOME/tui-browser/config.toml)\n\
         # All fields are optional; defaults apply cleanly with no config file.\n\n{body}"
    )
}

impl AppConfig {
    /// Resolves the [`ThemePreset`] and full role-based [`Theme`], reporting any invalid color strings.
    pub fn resolve_theme(
        &self,
        cli_preset_override: Option<&str>,
    ) -> (ThemePreset, Theme, Vec<String>) {
        let mut warnings = Vec::new();
        let requested_preset = cli_preset_override.or(self.theme.preset.as_deref());
        let preset = match requested_preset {
            Some(name) => match ThemePreset::from_name(name) {
                Some(p) => p,
                None => {
                    warnings.push(format!(
                        "Unknown theme preset '{name}'; falling back to 'default'"
                    ));
                    ThemePreset::Default
                }
            },
            None => ThemePreset::Default,
        };

        let mut theme = Theme::from_preset(preset);

        let mut apply = |field: &str, opt: Option<&str>, target: &mut ratatui::style::Color| {
            if let Some(raw) = opt {
                if let Some(c) = parse_color(raw) {
                    *target = c;
                } else {
                    warnings.push(format!("Invalid color '{raw}' for theme.{field}"));
                }
            }
        };

        apply("fg", self.theme.fg.as_deref(), &mut theme.fg);
        apply("muted", self.theme.muted.as_deref(), &mut theme.muted);
        apply("accent", self.theme.accent.as_deref(), &mut theme.accent);
        apply("link", self.theme.link.as_deref(), &mut theme.link);
        apply(
            "heading_1",
            self.theme.heading_1.as_deref(),
            &mut theme.heading_1,
        );
        apply(
            "heading_2",
            self.theme.heading_2.as_deref(),
            &mut theme.heading_2,
        );
        apply(
            "heading_3",
            self.theme.heading_3.as_deref(),
            &mut theme.heading_3,
        );
        apply("code", self.theme.code.as_deref(), &mut theme.code);
        apply("border", self.theme.border.as_deref(), &mut theme.border);
        apply(
            "border_active",
            self.theme.border_active.as_deref(),
            &mut theme.border_active,
        );

        (preset, theme, warnings)
    }

    /// Validates and builds Normal-mode keybinding overrides, flagging invalid or conflicting keys.
    pub fn resolve_keybindings(&self) -> (ResolvedKeybindings, Vec<String>) {
        let mut warnings = Vec::new();
        let mut resolved = ResolvedKeybindings::default();
        let mut seen = HashSet::new();

        let entries: &[(&str, Option<&str>, BindableAction)] = &[
            (
                "quit",
                self.keybindings.quit.as_deref(),
                BindableAction::Quit,
            ),
            (
                "reload",
                self.keybindings.reload.as_deref(),
                BindableAction::Reload,
            ),
            (
                "open_address",
                self.keybindings.open_address.as_deref(),
                BindableAction::OpenAddressBar,
            ),
            (
                "toggle_outline",
                self.keybindings.toggle_outline.as_deref(),
                BindableAction::ToggleOutline,
            ),
            (
                "toggle_reader",
                self.keybindings.toggle_reader.as_deref(),
                BindableAction::ToggleReaderMode,
            ),
            (
                "new_tab",
                self.keybindings.new_tab.as_deref(),
                BindableAction::NewTab,
            ),
            (
                "close_tab",
                self.keybindings.close_tab.as_deref(),
                BindableAction::CloseTab,
            ),
            (
                "bookmarks",
                self.keybindings.bookmarks.as_deref(),
                BindableAction::OpenBookmarks,
            ),
            (
                "history",
                self.keybindings.history.as_deref(),
                BindableAction::OpenHistory,
            ),
            (
                "toggle_bookmark",
                self.keybindings.toggle_bookmark.as_deref(),
                BindableAction::ToggleBookmark,
            ),
            (
                "cycle_theme",
                self.keybindings.cycle_theme.as_deref(),
                BindableAction::CycleTheme,
            ),
            (
                "help",
                self.keybindings.help.as_deref(),
                BindableAction::OpenHelp,
            ),
            (
                "export_markdown",
                self.keybindings.export_markdown.as_deref(),
                BindableAction::ExportMarkdown,
            ),
            (
                "export_text",
                self.keybindings.export_text.as_deref(),
                BindableAction::ExportPlainText,
            ),
            (
                "download",
                self.keybindings.download.as_deref(),
                BindableAction::DownloadTarget,
            ),
            (
                "view_source",
                self.keybindings.view_source.as_deref(),
                BindableAction::ToggleViewSource,
            ),
            (
                "verify",
                self.keybindings.verify.as_deref(),
                BindableAction::OpenVerify,
            ),
            (
                "command_palette",
                self.keybindings.command_palette.as_deref(),
                BindableAction::OpenCommandPalette,
            ),
            (
                "yank_code",
                self.keybindings.yank_code.as_deref(),
                BindableAction::YankCodeBlock,
            ),
            (
                "visual_select",
                self.keybindings.visual_select.as_deref(),
                BindableAction::VisualSelect,
            ),
            (
                "toggle_images",
                self.keybindings.toggle_images.as_deref(),
                BindableAction::ToggleImages,
            ),
        ];

        for (name, opt, action) in entries {
            let Some(raw) = opt else {
                continue;
            };
            let mut chars = raw.chars();
            let Some(ch) = chars.next() else {
                warnings.push(format!("Empty keybinding for keybindings.{name}"));
                continue;
            };
            if chars.next().is_some() || ch.is_control() || ch.is_whitespace() {
                warnings.push(format!(
                    "Invalid keybinding '{raw}' for keybindings.{name} (expected single printable char)"
                ));
                continue;
            }
            if !seen.insert(ch) {
                warnings.push(format!(
                    "Conflicting keybinding '{ch}' for keybindings.{name} (ignored)"
                ));
                continue;
            }
            resolved.overrides.insert(ch, *action);
            resolved
                .help_entries
                .push((ch.to_string(), action.description()));
        }

        (resolved, warnings)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_config_returns_clean_defaults_and_invalid_toml_falls_back_with_warning() {
        let missing = std::env::temp_dir().join("tui-browser-nonexistent-config-99999.toml");
        let res = load_config(Some(&missing));
        assert!(res.warnings.is_empty());
        assert_eq!(res.config.homepage, "about:start");

        let broken_path = std::env::temp_dir().join(format!(
            "tui-browser-broken-config-{}.toml",
            std::process::id()
        ));
        fs::write(&broken_path, "homepage = [unclosed").unwrap();
        let broken = load_config(Some(&broken_path));
        let _ = fs::remove_file(&broken_path);
        assert_eq!(broken.config.homepage, "about:start");
        assert_eq!(broken.warnings.len(), 1);
        assert!(broken.warnings[0].contains("Invalid config"));
    }

    #[test]
    fn resolves_custom_theme_colors_and_detects_keybinding_conflicts() {
        let raw = r##"
homepage = "https://example.com"
cache_max_mb = 32

[theme]
preset = "dark"
accent = "#FF6600"
link = "not-a-color"

[keybindings]
quit = "Q"
reload = "Q"
help = "h"
"##;
        let cfg: AppConfig = toml::from_str(raw).unwrap();
        let (preset, theme, theme_warnings) = cfg.resolve_theme(None);
        assert_eq!(preset, ThemePreset::Dark);
        assert_eq!(theme.accent, ratatui::style::Color::Rgb(255, 102, 0));
        assert_eq!(theme_warnings.len(), 1);

        let (keys, key_warnings) = cfg.resolve_keybindings();
        assert_eq!(keys.overrides.get(&'Q'), Some(&BindableAction::Quit));
        assert_eq!(keys.overrides.get(&'h'), Some(&BindableAction::OpenHelp));
        assert_eq!(key_warnings.len(), 1);
        assert!(key_warnings[0].contains("Conflicting keybinding"));
    }
}
