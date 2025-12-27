use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Paragraph, Widget},
};

use crate::theme::Theme;

pub const SPINNER_FRAMES: &[&str] = &["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

pub struct StatusBar<'a> {
    mode: &'a str,
    mode_bg: Option<Color>,
    message: &'a str,
    link_preview: Option<&'a str>,
    hint_input: Option<(&'a str, bool)>,
    command_input: Option<(&'a str, Option<&'a str>)>,
    search_input: Option<&'a str>,
    search_summary: Option<(&'a str, Option<usize>, usize)>,
    scroll_y: usize,
    max_scroll_y: usize,
    scroll_x: usize,
    link_count: usize,
    reader_mode: bool,
    loading: bool,
    spinner_frame: usize,
    theme: Option<&'a Theme>,
}

impl<'a> StatusBar<'a> {
    pub fn new(mode: &'a str, message: &'a str) -> Self {
        Self {
            mode,
            mode_bg: None,
            message,
            link_preview: None,
            hint_input: None,
            command_input: None,
            search_input: None,
            search_summary: None,
            scroll_y: 0,
            max_scroll_y: 0,
            scroll_x: 0,
            link_count: 0,
            reader_mode: false,
            loading: false,
            spinner_frame: 0,
            theme: None,
        }
    }

    pub fn mode_color(mut self, color: Color) -> Self {
        self.mode_bg = Some(color);
        self
    }

    pub fn link_preview(mut self, preview: Option<&'a str>) -> Self {
        self.link_preview = preview;
        self
    }

    pub fn hint_input(mut self, hint: Option<(&'a str, bool)>) -> Self {
        self.hint_input = hint;
        self
    }

    pub fn command_input(mut self, cmd: Option<(&'a str, Option<&'a str>)>) -> Self {
        self.command_input = cmd;
        self
    }

    pub fn search_input(mut self, query: Option<&'a str>) -> Self {
        self.search_input = query;
        self
    }

    pub fn search_summary(mut self, query: &'a str, active: Option<usize>, total: usize) -> Self {
        if !query.is_empty() {
            self.search_summary = Some((query, active, total));
        }
        self
    }

    pub fn scroll(mut self, scroll_y: usize, max_scroll_y: usize, scroll_x: usize) -> Self {
        self.scroll_y = scroll_y;
        self.max_scroll_y = max_scroll_y;
        self.scroll_x = scroll_x;
        self
    }

    pub fn link_count(mut self, count: usize) -> Self {
        self.link_count = count;
        self
    }

    pub fn reader_mode(mut self, active: bool) -> Self {
        self.reader_mode = active;
        self
    }

    pub fn loading(mut self, loading: bool, spinner_frame: usize) -> Self {
        self.loading = loading;
        self.spinner_frame = spinner_frame;
        self
    }

    pub fn theme(mut self, theme: &'a Theme) -> Self {
        self.theme = Some(theme);
        self
    }

    fn position_label(&self) -> String {
        if self.max_scroll_y == 0 {
            "All".to_string()
        } else if self.scroll_y == 0 {
            "Top".to_string()
        } else if self.scroll_y >= self.max_scroll_y {
            "Bot".to_string()
        } else {
            let pct = (self.scroll_y.saturating_mul(100)) / self.max_scroll_y;
            format!("{pct}%")
        }
    }
}

impl Widget for StatusBar<'_> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        let default_theme = Theme::default();
        let theme = self.theme.unwrap_or(&default_theme);
        let badge_bg = self.mode_bg.unwrap_or(theme.accent);

        let mut spans = vec![
            Span::styled(
                format!(" {} ", self.mode),
                Style::default()
                    .fg(theme.accent_fg)
                    .bg(badge_bg)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::raw(" "),
        ];

        if self.loading {
            let glyph = SPINNER_FRAMES[self.spinner_frame % SPINNER_FRAMES.len()];
            spans.push(Span::styled(
                format!("{glyph} "),
                Style::default()
                    .fg(theme.warning)
                    .add_modifier(Modifier::BOLD),
            ));
        }

        if let Some((cmd, suggestion)) = self.command_input {
            spans.push(Span::styled(
                format!(":{cmd}_"),
                Style::default()
                    .fg(theme.accent)
                    .add_modifier(Modifier::BOLD),
            ));
            if let Some(hint) = suggestion {
                spans.push(Span::styled(
                    format!("  [Tab -> :{hint}]"),
                    Style::default().fg(theme.muted),
                ));
            }
            spans.push(Span::styled(
                "  (Enter run | Up/Down history | Tab complete | Esc cancel)",
                Style::default().fg(theme.muted),
            ));
        } else if let Some(query) = self.search_input {
            spans.push(Span::styled(
                format!("/{query}_"),
                Style::default()
                    .fg(theme.search_active_bg)
                    .add_modifier(Modifier::BOLD),
            ));
            if let Some((_, active, total)) = self.search_summary {
                let count_label = if total == 0 {
                    "  [0 matches]".to_string()
                } else {
                    format!("  [{}/{total} matches]", active.map(|i| i + 1).unwrap_or(1))
                };
                spans.push(Span::styled(
                    count_label,
                    Style::default().fg(theme.warning),
                ));
            }
            spans.push(Span::styled(
                "  (Enter confirm, Esc clear)",
                Style::default().fg(theme.muted),
            ));
        } else if let Some((typed, new_tab)) = self.hint_input {
            let target_label = if new_tab { "New-Tab Hint" } else { "Hint" };
            spans.push(Span::styled(
                format!("{target_label}: {typed} "),
                Style::default()
                    .fg(theme.warning)
                    .add_modifier(Modifier::BOLD),
            ));
            spans.push(Span::styled(
                "(type badge letters, Esc cancel)",
                Style::default().fg(theme.muted),
            ));
        } else if let Some(target_url) = self.link_preview {
            spans.push(Span::styled(
                "-> ",
                Style::default()
                    .fg(theme.accent)
                    .add_modifier(Modifier::BOLD),
            ));
            spans.push(Span::styled(target_url, Style::default().fg(theme.link)));
            spans.push(Span::styled(
                "  [Enter follow | gf tab | D dl | Y copy | O ext]",
                Style::default().fg(theme.muted),
            ));
        } else {
            if self.reader_mode {
                spans.push(Span::styled(
                    "[READER] ",
                    Style::default()
                        .fg(theme.success)
                        .add_modifier(Modifier::BOLD),
                ));
            }
            spans.push(Span::styled(self.message, Style::default().fg(theme.quote)));

            let mut meta = vec![self.position_label()];
            if self.scroll_x > 0 {
                meta.push(format!("col +{}", self.scroll_x));
            }
            if let Some((q, active, total)) = self.search_summary {
                if total == 0 {
                    meta.push(format!("0/{q}"));
                } else {
                    meta.push(format!(
                        "{}/{total} \"{q}\"",
                        active.map(|i| i + 1).unwrap_or(1)
                    ));
                }
            }
            meta.push(format!("{} links", self.link_count));
            meta.push(": cmd | ? help | c yank-code | V verify | q quit".to_string());

            spans.push(Span::styled(
                format!("  [{}]", meta.join(" | ")),
                Style::default().fg(theme.muted),
            ));
        }

        Paragraph::new(Line::from(spans)).render(area, buf);
    }
}
