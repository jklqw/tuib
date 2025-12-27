use ratatui::style::Color;

/// Built-in terminal theme presets.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ThemePreset {
    /// Adapts cleanly to the user's native terminal palette.
    #[default]
    Default,
    /// High-contrast dark palette with cool cyan/blue accents.
    Dark,
    /// Crisp light palette tuned for bright terminal backgrounds.
    Light,
}

impl ThemePreset {
    pub fn from_name(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "default" | "native" | "terminal" => Some(ThemePreset::Default),
            "dark" | "ayu-dark" => Some(ThemePreset::Dark),
            "light" | "ayu-light" => Some(ThemePreset::Light),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            ThemePreset::Default => "default",
            ThemePreset::Dark => "dark",
            ThemePreset::Light => "light",
        }
    }

    pub fn next(self) -> Self {
        match self {
            ThemePreset::Default => ThemePreset::Dark,
            ThemePreset::Dark => ThemePreset::Light,
            ThemePreset::Light => ThemePreset::Default,
        }
    }
}

/// Role-based color palette used consistently across layout and all TUI widgets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Theme {
    pub name: String,
    pub fg: Color,
    pub muted: Color,
    pub accent: Color,
    pub accent_fg: Color,
    pub link: Color,
    pub heading_1: Color,
    pub heading_2: Color,
    pub heading_3: Color,
    pub code: Color,
    pub quote: Color,
    pub border: Color,
    pub border_active: Color,
    pub success: Color,
    pub warning: Color,
    pub error: Color,
    pub search_bg: Color,
    pub search_active_bg: Color,
    pub hint_bg: Color,
    pub hint_fg: Color,
    pub bidi_shaping: bool,
}

impl Default for Theme {
    fn default() -> Self {
        Self::from_preset(ThemePreset::Default)
    }
}

impl Theme {
    pub fn from_preset(preset: ThemePreset) -> Self {
        match preset {
            ThemePreset::Default => Self {
                name: "default".to_string(),
                fg: Color::Reset,
                muted: Color::DarkGray,
                accent: Color::Cyan,
                accent_fg: Color::Black,
                link: Color::LightBlue,
                heading_1: Color::Cyan,
                heading_2: Color::Blue,
                heading_3: Color::Green,
                code: Color::Yellow,
                quote: Color::Gray,
                border: Color::DarkGray,
                border_active: Color::Cyan,
                success: Color::Green,
                warning: Color::Yellow,
                error: Color::Red,
                search_bg: Color::Yellow,
                search_active_bg: Color::Magenta,
                hint_bg: Color::Yellow,
                hint_fg: Color::Black,
                bidi_shaping: true,
            },
            ThemePreset::Dark => Self {
                name: "dark".to_string(),
                fg: Color::Rgb(230, 225, 207),
                muted: Color::Rgb(110, 118, 129),
                accent: Color::Rgb(57, 186, 230),
                accent_fg: Color::Rgb(15, 20, 25),
                link: Color::Rgb(89, 194, 255),
                heading_1: Color::Rgb(255, 180, 84),
                heading_2: Color::Rgb(57, 186, 230),
                heading_3: Color::Rgb(170, 217, 76),
                code: Color::Rgb(255, 180, 84),
                quote: Color::Rgb(160, 168, 180),
                border: Color::Rgb(62, 75, 89),
                border_active: Color::Rgb(57, 186, 230),
                success: Color::Rgb(170, 217, 76),
                warning: Color::Rgb(255, 180, 84),
                error: Color::Rgb(240, 113, 120),
                search_bg: Color::Rgb(255, 180, 84),
                search_active_bg: Color::Rgb(210, 166, 255),
                hint_bg: Color::Rgb(255, 180, 84),
                hint_fg: Color::Rgb(15, 20, 25),
                bidi_shaping: true,
            },
            ThemePreset::Light => Self {
                name: "light".to_string(),
                fg: Color::Rgb(45, 55, 72),
                muted: Color::Rgb(120, 130, 145),
                accent: Color::Rgb(0, 118, 168),
                accent_fg: Color::White,
                link: Color::Rgb(0, 95, 175),
                heading_1: Color::Rgb(194, 89, 0),
                heading_2: Color::Rgb(0, 118, 168),
                heading_3: Color::Rgb(46, 125, 50),
                code: Color::Rgb(154, 72, 0),
                quote: Color::Rgb(92, 102, 118),
                border: Color::Rgb(180, 188, 200),
                border_active: Color::Rgb(0, 118, 168),
                success: Color::Rgb(46, 125, 50),
                warning: Color::Rgb(183, 110, 0),
                error: Color::Rgb(198, 40, 40),
                search_bg: Color::Rgb(255, 213, 79),
                search_active_bg: Color::Rgb(171, 71, 188),
                hint_bg: Color::Rgb(255, 193, 7),
                hint_fg: Color::Black,
                bidi_shaping: true,
            },
        }
    }
}

/// Parses a color name (`cyan`, `light_blue`, `reset`) or `#RRGGBB` hex string into a [`Color`].
pub fn parse_color(raw: &str) -> Option<Color> {
    let trimmed = raw.trim();
    if let Some(hex) = trimmed.strip_prefix('#') {
        if hex.len() == 6 {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            return Some(Color::Rgb(r, g, b));
        }
        return None;
    }

    match trimmed.to_ascii_lowercase().replace('-', "_").as_str() {
        "reset" | "default" => Some(Color::Reset),
        "black" => Some(Color::Black),
        "red" => Some(Color::Red),
        "green" => Some(Color::Green),
        "yellow" => Some(Color::Yellow),
        "blue" => Some(Color::Blue),
        "magenta" => Some(Color::Magenta),
        "cyan" => Some(Color::Cyan),
        "gray" | "grey" => Some(Color::Gray),
        "dark_gray" | "dark_grey" => Some(Color::DarkGray),
        "light_red" => Some(Color::LightRed),
        "light_green" => Some(Color::LightGreen),
        "light_yellow" => Some(Color::LightYellow),
        "light_blue" => Some(Color::LightBlue),
        "light_magenta" => Some(Color::LightMagenta),
        "light_cyan" => Some(Color::LightCyan),
        "white" => Some(Color::White),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_named_and_hex_colors_and_cycles_presets() {
        assert_eq!(parse_color("cyan"), Some(Color::Cyan));
        assert_eq!(parse_color("light-blue"), Some(Color::LightBlue));
        assert_eq!(parse_color("#39BAE6"), Some(Color::Rgb(57, 186, 230)));
        assert_eq!(parse_color("#zzz"), None);

        assert_eq!(ThemePreset::Default.next(), ThemePreset::Dark);
        assert_eq!(ThemePreset::Dark.next(), ThemePreset::Light);
        assert_eq!(ThemePreset::Light.next(), ThemePreset::Default);
        assert_eq!(ThemePreset::from_name("DARK"), Some(ThemePreset::Dark));
    }
}
