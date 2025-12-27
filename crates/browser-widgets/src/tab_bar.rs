use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Paragraph, Widget},
};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::{status_bar::SPINNER_FRAMES, theme::Theme};

/// Lightweight descriptor passed to [`TabBar`] for rendering each open tab.
#[derive(Debug, Clone)]
pub struct TabItem<'a> {
    pub title: &'a str,
    pub loading: bool,
    pub reader_mode: bool,
}

/// Compact single-line tab strip inspired by minimal TUI workspaces.
/// Automatically windows around the active tab when 10+ tabs are open.
pub struct TabBar<'a> {
    tabs: &'a [TabItem<'a>],
    active: usize,
    spinner_frame: usize,
    outline_open: bool,
    theme: Option<&'a Theme>,
}

impl<'a> TabBar<'a> {
    pub fn new(tabs: &'a [TabItem<'a>], active: usize) -> Self {
        Self {
            tabs,
            active,
            spinner_frame: 0,
            outline_open: false,
            theme: None,
        }
    }

    pub fn spinner_frame(mut self, frame: usize) -> Self {
        self.spinner_frame = frame;
        self
    }

    pub fn outline_open(mut self, open: bool) -> Self {
        self.outline_open = open;
        self
    }

    pub fn theme(mut self, theme: &'a Theme) -> Self {
        self.theme = Some(theme);
        self
    }
}

impl Widget for TabBar<'_> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        if area.width == 0 || area.height == 0 || self.tabs.is_empty() {
            return;
        }
        let default_theme = Theme::default();
        let theme = self.theme.unwrap_or(&default_theme);

        let max_width = area.width as usize;
        let active = self.active.min(self.tabs.len() - 1);
        let right_hint = format!(
            " [{}/{}]{} ",
            active + 1,
            self.tabs.len(),
            if self.outline_open { " [OUTLINE]" } else { "" }
        );
        let right_w = UnicodeWidthStr::width(right_hint.as_str());
        let budget = max_width.saturating_sub(right_w);

        let max_title_cols = if self.tabs.len() <= 3 {
            24
        } else if self.tabs.len() <= 6 {
            16
        } else {
            12
        };

        // Pre-format each tab label so we can compute a clean sliding window around `active`.
        let formatted: Vec<(String, usize)> = self
            .tabs
            .iter()
            .enumerate()
            .map(|(idx, tab)| {
                let mut prefix = format!(" {}: ", idx + 1);
                if tab.loading {
                    let glyph = SPINNER_FRAMES[self.spinner_frame % SPINNER_FRAMES.len()];
                    prefix.push_str(glyph);
                    prefix.push(' ');
                }
                if tab.reader_mode {
                    prefix.push_str("[R] ");
                }
                let short = truncate_cols(tab.title, max_title_cols);
                let label = format!("{prefix}{short} ");
                let w = UnicodeWidthStr::width(label.as_str()) + 1; // +1 separator
                (label, w)
            })
            .collect();

        // Expand window outward from `active` until `budget` is filled.
        let mut start = active;
        let mut end = active + 1;
        let mut used = formatted[active].1;

        loop {
            let mut grew = false;
            if end < formatted.len() && used + formatted[end].1 <= budget {
                used += formatted[end].1;
                end += 1;
                grew = true;
            }
            if start > 0 && used + formatted[start - 1].1 <= budget {
                start -= 1;
                used += formatted[start].1;
                grew = true;
            }
            if !grew {
                break;
            }
        }

        let mut spans = Vec::new();
        if start > 0 {
            spans.push(Span::styled("« ", Style::default().fg(Color::Yellow)));
        }

        for (idx, (label, _)) in formatted.iter().enumerate().take(end).skip(start) {
            if idx > start {
                spans.push(Span::styled("│", Style::default().fg(Color::DarkGray)));
            }
            let style = if idx == active {
                Style::default()
                    .fg(theme.accent_fg)
                    .bg(theme.accent)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(theme.muted)
            };
            spans.push(Span::styled(label.clone(), style));
        }

        if end < formatted.len() {
            spans.push(Span::styled(" »", Style::default().fg(Color::Yellow)));
        }

        let left_w: usize = spans
            .iter()
            .map(|s| UnicodeWidthStr::width(s.content.as_ref()))
            .sum();
        if left_w + right_w < max_width {
            spans.push(Span::raw(" ".repeat(max_width - left_w - right_w)));
        }
        spans.push(Span::styled(
            right_hint,
            Style::default().fg(Color::DarkGray),
        ));

        Paragraph::new(Line::from(spans)).render(area, buf);
    }
}

fn truncate_cols(text: &str, max_cols: usize) -> String {
    if max_cols == 0 {
        return String::new();
    }
    if UnicodeWidthStr::width(text) <= max_cols {
        return text.to_string();
    }
    let budget = max_cols.saturating_sub(1);
    let mut out = String::new();
    let mut w = 0usize;
    for ch in text.chars() {
        let cw = UnicodeWidthChar::width(ch).unwrap_or(0);
        if w + cw > budget {
            break;
        }
        out.push(ch);
        w += cw;
    }
    out.push('…');
    out
}

#[cfg(test)]
mod tests {
    use ratatui::{buffer::Buffer, layout::Rect, widgets::Widget};

    use super::{TabBar, TabItem};

    #[test]
    fn renders_many_tabs_cleanly_within_narrow_width() {
        let titles: Vec<String> = (1..=15).map(|i| format!("Document Title Number {i}")).collect();
        let items: Vec<TabItem<'_>> = titles
            .iter()
            .enumerate()
            .map(|(i, t)| TabItem {
                title: t,
                loading: i == 7,
                reader_mode: i == 8,
            })
            .collect();

        let mut buf = Buffer::empty(Rect::new(0, 0, 80, 1));
        TabBar::new(&items, 8)
            .outline_open(true)
            .render(Rect::new(0, 0, 80, 1), &mut buf);

        let rendered: String = (0..80)
            .map(|x| buf.cell((x, 0)).unwrap().symbol())
            .collect();
        assert!(rendered.contains("9:"));
        assert!(rendered.contains("[9/15]"));
    }
}
