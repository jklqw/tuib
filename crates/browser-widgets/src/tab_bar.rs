use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Paragraph, Widget},
};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::{status_bar::SPINNER_FRAMES, theme::Theme};

#[derive(Debug, Clone)]
pub struct TabItem<'a> {
    pub title: &'a str,
    pub loading: bool,
    pub reader_mode: bool,
}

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

    /// Returns the index of the tab under screen coordinate `(col, row)`, if any.
    pub fn tab_at_column(&self, area: Rect, col: u16, row: u16) -> Option<usize> {
        if area.width == 0 || area.height == 0 || self.tabs.is_empty() || row != area.y {
            return None;
        }
        if col < area.x || col >= area.x.saturating_add(area.width) {
            return None;
        }
        let target_x = (col - area.x) as usize;
        let (formatted, start, end, _) = self.compute_window(area.width as usize);
        let mut cursor = if start > 0 { 2usize } else { 0usize };

        for (idx, (_, label_w)) in formatted.iter().enumerate().take(end).skip(start) {
            if idx > start {
                cursor += 1;
            }
            let width = label_w.saturating_sub(1);
            if target_x >= cursor && target_x < cursor + width {
                return Some(idx);
            }
            cursor += width;
        }
        None
    }

    fn compute_window(&self, max_width: usize) -> (Vec<(String, usize)>, usize, usize, String) {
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
                let w = UnicodeWidthStr::width(label.as_str()) + 1;
                (label, w)
            })
            .collect();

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

        (formatted, start, end, right_hint)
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
        let (formatted, start, end, right_hint) = self.compute_window(max_width);
        let right_w = UnicodeWidthStr::width(right_hint.as_str());

        let mut spans = Vec::new();
        if start > 0 {
            spans.push(Span::styled("« ", Style::default().fg(theme.warning)));
        }

        for (idx, (label, _)) in formatted.iter().enumerate().take(end).skip(start) {
            if idx > start {
                spans.push(Span::styled("│", Style::default().fg(theme.border)));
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
            spans.push(Span::styled(" »", Style::default().fg(theme.warning)));
        }

        let left_w: usize = spans
            .iter()
            .map(|s| UnicodeWidthStr::width(s.content.as_ref()))
            .sum();
        if left_w + right_w < max_width {
            spans.push(Span::raw(" ".repeat(max_width - left_w - right_w)));
        }
        spans.push(Span::styled(right_hint, Style::default().fg(theme.muted)));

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
    fn renders_and_hit_tests_tabs_cleanly() {
        let items = vec![
            TabItem {
                title: "One",
                loading: false,
                reader_mode: false,
            },
            TabItem {
                title: "Two",
                loading: false,
                reader_mode: false,
            },
        ];
        let area = Rect::new(0, 0, 80, 1);
        let bar = TabBar::new(&items, 0);
        assert_eq!(bar.tab_at_column(area, 2, 0), Some(0));
        assert_eq!(bar.tab_at_column(area, 11, 0), Some(1));
        assert_eq!(bar.tab_at_column(area, 2, 1), None);

        let titles: Vec<String> = (1..=15)
            .map(|i| format!("Document Title Number {i}"))
            .collect();
        let many: Vec<TabItem<'_>> = titles
            .iter()
            .enumerate()
            .map(|(i, t)| TabItem {
                title: t,
                loading: i == 7,
                reader_mode: i == 8,
            })
            .collect();

        let mut buf = Buffer::empty(area);
        TabBar::new(&many, 8)
            .outline_open(true)
            .render(area, &mut buf);

        let rendered: String = (0..80)
            .map(|x| buf.cell((x, 0)).unwrap().symbol())
            .collect();
        assert!(rendered.contains("9:"));
        assert!(rendered.contains("[9/15]"));
    }
}
