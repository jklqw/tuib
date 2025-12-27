use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Paragraph, Widget},
};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::{status_bar::SPINNER_FRAMES, theme::Theme};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddressBarHit {
    Back,
    Forward,
    Input,
}

pub struct AddressBar<'a> {
    address: &'a str,
    editing: bool,
    cursor_char_idx: usize,
    loading: bool,
    spinner_frame: usize,
    can_back: bool,
    can_forward: bool,
    bookmarked: bool,
    theme: Option<&'a Theme>,
}

impl<'a> AddressBar<'a> {
    pub fn new(address: &'a str) -> Self {
        Self {
            address,
            editing: false,
            cursor_char_idx: 0,
            loading: false,
            spinner_frame: 0,
            can_back: false,
            can_forward: false,
            bookmarked: false,
            theme: None,
        }
    }

    pub fn editing(mut self, editing: bool, cursor_char_idx: usize) -> Self {
        self.editing = editing;
        self.cursor_char_idx = cursor_char_idx;
        self
    }

    pub fn loading(mut self, loading: bool) -> Self {
        self.loading = loading;
        self
    }

    pub fn spinner_frame(mut self, frame: usize) -> Self {
        self.spinner_frame = frame;
        self
    }

    pub fn history(mut self, can_back: bool, can_forward: bool) -> Self {
        self.can_back = can_back;
        self.can_forward = can_forward;
        self
    }

    pub fn bookmarked(mut self, bookmarked: bool) -> Self {
        self.bookmarked = bookmarked;
        self
    }

    pub fn theme(mut self, theme: &'a Theme) -> Self {
        self.theme = Some(theme);
        self
    }

    /// Maps a mouse click at `(col, row)` within `area` to Back `[<]`, Forward `[>]`, or URL input.
    pub fn hit_test(area: Rect, col: u16, row: u16) -> Option<AddressBarHit> {
        if col < area.x
            || col >= area.x.saturating_add(area.width)
            || row < area.y
            || row >= area.y.saturating_add(area.height)
        {
            return None;
        }
        let inner_y = area.y.saturating_add(1);
        if row == inner_y && col == area.x.saturating_add(2) {
            return Some(AddressBarHit::Back);
        }
        if row == inner_y && col == area.x.saturating_add(4) {
            return Some(AddressBarHit::Forward);
        }
        Some(AddressBarHit::Input)
    }

    pub fn cursor_position(&self, area: Rect) -> Option<(u16, u16)> {
        if !self.editing || area.width <= 2 || area.height <= 2 {
            return None;
        }
        let inner = Rect::new(
            area.x + 1,
            area.y + 1,
            area.width.saturating_sub(2),
            area.height.saturating_sub(2),
        );
        let prefix_w = self.prefix_width();
        let avail_w = (inner.width as usize).saturating_sub(prefix_w);
        if avail_w == 0 {
            return None;
        }

        let cursor_col = display_width_before_char(self.address, self.cursor_char_idx);
        let scroll = horizontal_input_scroll(cursor_col, avail_w);
        let rel_x = cursor_col
            .saturating_sub(scroll)
            .min(avail_w.saturating_sub(1));
        Some((inner.x + (prefix_w + rel_x) as u16, inner.y))
    }

    fn prefix_width(&self) -> usize {
        let nav_w = 6;
        let state_w = if self.editing {
            6
        } else if self.loading {
            4
        } else {
            5
        };
        let star_w = if self.bookmarked && !self.editing {
            2
        } else {
            0
        };
        nav_w + state_w + star_w
    }
}

impl Widget for AddressBar<'_> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        let default_theme = Theme::default();
        let theme = self.theme.unwrap_or(&default_theme);
        let border_style = if self.editing {
            Style::default().fg(theme.success)
        } else if self.loading {
            Style::default().fg(theme.warning)
        } else {
            Style::default().fg(theme.border)
        };

        let back_style = if self.can_back {
            Style::default()
                .fg(theme.accent)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(theme.muted)
        };
        let fwd_style = if self.can_forward {
            Style::default()
                .fg(theme.accent)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(theme.muted)
        };

        let (prefix, prefix_style) = if self.editing {
            (
                "EDIT: ".to_string(),
                Style::default()
                    .fg(theme.success)
                    .add_modifier(Modifier::BOLD),
            )
        } else if self.loading {
            let glyph = SPINNER_FRAMES[self.spinner_frame % SPINNER_FRAMES.len()];
            (
                format!("[{glyph}] "),
                Style::default()
                    .fg(theme.warning)
                    .add_modifier(Modifier::BOLD),
            )
        } else {
            ("URL: ".to_string(), Style::default().fg(theme.muted))
        };

        let inner_w = area.width.saturating_sub(2) as usize;
        let avail_w = inner_w.saturating_sub(self.prefix_width());
        let displayed_text = if self.editing {
            let cursor_col = display_width_before_char(self.address, self.cursor_char_idx);
            let scroll = horizontal_input_scroll(cursor_col, avail_w.max(1));
            slice_display_window(self.address, scroll, avail_w)
        } else {
            self.address.to_string()
        };

        let mut spans = vec![
            Span::styled("[", Style::default().fg(theme.muted)),
            Span::styled("<", back_style),
            Span::raw(" "),
            Span::styled(">", fwd_style),
            Span::styled("] ", Style::default().fg(theme.muted)),
            Span::styled(prefix, prefix_style),
        ];
        if self.bookmarked && !self.editing {
            spans.push(Span::styled(
                "★ ",
                Style::default()
                    .fg(theme.warning)
                    .add_modifier(Modifier::BOLD),
            ));
        }
        spans.push(Span::styled(
            displayed_text,
            Style::default().fg(theme.fg).add_modifier(Modifier::BOLD),
        ));
        let line = Line::from(spans);

        let title = if self.editing {
            " Enter URL or Search Query (Enter: go, Esc: cancel) "
        } else {
            ""
        };

        let mut block = Block::default()
            .borders(Borders::ALL)
            .border_style(border_style);
        if !title.is_empty() {
            block = block.title(title);
        }

        Paragraph::new(line).block(block).render(area, buf);
    }
}

fn display_width_before_char(text: &str, char_idx: usize) -> usize {
    text.chars()
        .take(char_idx)
        .map(|c| UnicodeWidthChar::width(c).unwrap_or(0))
        .sum()
}

fn horizontal_input_scroll(cursor_col: usize, avail_w: usize) -> usize {
    if avail_w <= 1 || cursor_col < avail_w {
        0
    } else {
        cursor_col + 1 - avail_w
    }
}

fn slice_display_window(text: &str, skip_cols: usize, max_cols: usize) -> String {
    if max_cols == 0 {
        return String::new();
    }
    if skip_cols == 0 && UnicodeWidthStr::width(text) <= max_cols {
        return text.to_string();
    }
    let mut out = String::new();
    let mut col = 0usize;
    let end_col = skip_cols.saturating_add(max_cols);
    for ch in text.chars() {
        let cw = UnicodeWidthChar::width(ch).unwrap_or(0);
        let ch_end = col.saturating_add(cw);
        if ch_end <= skip_cols {
            col = ch_end;
            continue;
        }
        if col >= end_col || ch_end > end_col {
            break;
        }
        out.push(ch);
        col = ch_end;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hit_tests_back_forward_and_input_regions() {
        let area = Rect::new(0, 1, 60, 3);
        assert_eq!(AddressBar::hit_test(area, 2, 2), Some(AddressBarHit::Back));
        assert_eq!(
            AddressBar::hit_test(area, 4, 2),
            Some(AddressBarHit::Forward)
        );
        assert_eq!(
            AddressBar::hit_test(area, 15, 2),
            Some(AddressBarHit::Input)
        );
        assert_eq!(AddressBar::hit_test(area, 15, 0), None);
    }
}
