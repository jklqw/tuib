use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Widget},
};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::{layout::HeadingRow, theme::Theme};

/// Basalt-inspired collapsible side pane listing `H1`–`H6` headings for instant section jumps.
pub struct OutlinePane<'a> {
    headings: &'a [HeadingRow],
    selected: usize,
    focused: bool,
    current_scroll_y: usize,
    theme: Option<&'a Theme>,
}

impl<'a> OutlinePane<'a> {
    pub fn new(headings: &'a [HeadingRow], selected: usize) -> Self {
        Self {
            headings,
            selected,
            focused: false,
            current_scroll_y: 0,
            theme: None,
        }
    }

    pub fn focused(mut self, focused: bool) -> Self {
        self.focused = focused;
        self
    }

    pub fn current_scroll_y(mut self, scroll_y: usize) -> Self {
        self.current_scroll_y = scroll_y;
        self
    }

    pub fn theme(mut self, theme: &'a Theme) -> Self {
        self.theme = Some(theme);
        self
    }

    /// Returns the heading index under screen coordinate `(col, row)` inside `area`.
    pub fn heading_at_row(&self, area: Rect, col: u16, row: u16) -> Option<usize> {
        if self.headings.is_empty() || area.width < 3 || area.height < 3 {
            return None;
        }
        let inner_x = area.x + 1;
        let inner_y = area.y + 1;
        let inner_w = area.width.saturating_sub(2);
        let inner_h = area.height.saturating_sub(2);
        if col < inner_x || col >= inner_x + inner_w || row < inner_y || row >= inner_y + inner_h {
            return None;
        }
        let selected = self.selected.min(self.headings.len() - 1);
        let visible_rows = inner_h as usize;
        let offset = if selected >= visible_rows {
            selected + 1 - visible_rows
        } else {
            0
        };
        let idx = offset + (row - inner_y) as usize;
        (idx < self.headings.len()).then_some(idx)
    }
}

impl Widget for OutlinePane<'_> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        let default_theme = Theme::default();
        let theme = self.theme.unwrap_or(&default_theme);
        let border_style = if self.focused {
            Style::default().fg(theme.border_active)
        } else {
            Style::default().fg(theme.border)
        };

        let title = if self.focused {
            format!(" Outline ({}) [Enter] ", self.headings.len())
        } else {
            format!(" Outline ({}) ", self.headings.len())
        };

        let block = Block::default()
            .borders(Borders::ALL)
            .border_style(border_style)
            .title(title);

        let inner = block.inner(area);
        block.render(area, buf);

        if inner.width == 0 || inner.height == 0 {
            return;
        }

        if self.headings.is_empty() {
            let msg = Line::from(Span::styled(
                "(no headings)",
                Style::default()
                    .fg(theme.muted)
                    .add_modifier(Modifier::ITALIC),
            ));
            msg.render(Rect::new(inner.x, inner.y, inner.width, 1), buf);
            return;
        }

        let selected = self.selected.min(self.headings.len() - 1);
        let active_section = self
            .headings
            .iter()
            .rposition(|h| h.row <= self.current_scroll_y);

        let visible_rows = inner.height as usize;
        let offset = if selected >= visible_rows {
            selected + 1 - visible_rows
        } else {
            0
        };

        let max_cols = inner.width as usize;

        for (i, heading) in self
            .headings
            .iter()
            .enumerate()
            .skip(offset)
            .take(visible_rows)
        {
            let y = inner.y + (i - offset) as u16;
            let indent_cols = ((heading.level.saturating_sub(1) as usize) * 2).min(8);
            let is_selected = i == selected;
            let is_active_section = active_section == Some(i);

            let marker = if is_selected && self.focused {
                "▸ "
            } else if is_active_section {
                "• "
            } else {
                "  "
            };

            let prefix = format!("{marker}{}", " ".repeat(indent_cols));
            let prefix_w = UnicodeWidthStr::width(prefix.as_str());
            let text_budget = max_cols.saturating_sub(prefix_w);
            let label = truncate_cols(&heading.text, text_budget);
            let used = prefix_w + UnicodeWidthStr::width(label.as_str());
            let pad = " ".repeat(max_cols.saturating_sub(used));

            let row_style = if is_selected && self.focused {
                Style::default()
                    .fg(theme.accent_fg)
                    .bg(theme.accent)
                    .add_modifier(Modifier::BOLD)
            } else if is_selected {
                Style::default()
                    .fg(theme.accent)
                    .add_modifier(Modifier::BOLD)
            } else if is_active_section {
                Style::default()
                    .fg(theme.fg)
                    .add_modifier(Modifier::BOLD)
            } else {
                match heading.level {
                    1 => Style::default().fg(theme.heading_1),
                    2 => Style::default().fg(theme.heading_2),
                    _ => Style::default().fg(theme.muted),
                }
            };

            let line = Line::from(vec![
                Span::styled(prefix, row_style),
                Span::styled(label, row_style),
                Span::styled(pad, row_style),
            ]);
            line.render(Rect::new(inner.x, y, inner.width, 1), buf);
        }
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

    use super::OutlinePane;
    use crate::layout::HeadingRow;

    #[test]
    fn renders_empty_and_populated_outline_cleanly() {
        let mut buf = Buffer::empty(Rect::new(0, 0, 24, 6));
        OutlinePane::new(&[], 0)
            .focused(true)
            .render(Rect::new(0, 0, 24, 6), &mut buf);

        let headings = vec![
            HeadingRow {
                heading_index: 0,
                level: 1,
                row: 0,
                text: "Introduction".to_string(),
                fragment: Some("intro".to_string()),
            },
            HeadingRow {
                heading_index: 1,
                level: 2,
                row: 12,
                text: "Deeply Nested Technical Section Title".to_string(),
                fragment: None,
            },
        ];

        let mut buf2 = Buffer::empty(Rect::new(0, 0, 24, 6));
        OutlinePane::new(&headings, 1)
            .focused(true)
            .current_scroll_y(14)
            .render(Rect::new(0, 0, 24, 6), &mut buf2);
    }
}
