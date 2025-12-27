use ratatui::{
    buffer::Buffer,
    layout::{Constraint, Direction, Layout, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, Paragraph, Widget},
};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::theme::Theme;

#[derive(Debug, Clone)]
pub struct PickerItem<'a> {
    pub title: &'a str,
    pub url: &'a str,
    pub meta: String,
}

/// Centered fuzzy-filterable floating modal for opening and managing Bookmarks or Global History.
pub struct PickerModal<'a> {
    title: &'a str,
    query: &'a str,
    items: &'a [PickerItem<'a>],
    selected: usize,
    empty_hint: &'a str,
    theme: Option<&'a Theme>,
}

impl<'a> PickerModal<'a> {
    pub fn new(
        title: &'a str,
        query: &'a str,
        items: &'a [PickerItem<'a>],
        selected: usize,
    ) -> Self {
        Self {
            title,
            query,
            items,
            selected,
            empty_hint: "No matching entries",
            theme: None,
        }
    }

    pub fn empty_hint(mut self, hint: &'a str) -> Self {
        self.empty_hint = hint;
        self
    }

    pub fn theme(mut self, theme: &'a Theme) -> Self {
        self.theme = Some(theme);
        self
    }

    /// Computes the centered modal bounding rectangle inside `frame_area`.
    pub fn modal_rect(frame_area: Rect) -> Rect {
        let w = ((frame_area.width as usize * 80) / 100)
            .clamp(36, 96)
            .min(frame_area.width.saturating_sub(2) as usize) as u16;
        let h = ((frame_area.height as usize * 70) / 100)
            .clamp(10, 26)
            .min(frame_area.height.saturating_sub(2) as usize) as u16;
        let x = frame_area.x + frame_area.width.saturating_sub(w) / 2;
        let y = frame_area.y + frame_area.height.saturating_sub(h) / 2;
        Rect::new(x, y, w, h)
    }

    /// Returns the terminal cursor position inside the filter input bar.
    /// Returns the filtered result index under screen coordinate `(col, row)`, if inside the list.
    pub fn item_at_row(&self, frame_area: Rect, col: u16, row: u16) -> Option<usize> {
        if self.items.is_empty() {
            return None;
        }
        let modal = Self::modal_rect(frame_area);
        if modal.width < 12 || modal.height < 6 {
            return None;
        }
        let inner_x = modal.x + 1;
        let inner_y = modal.y + 1;
        let inner_w = modal.width.saturating_sub(2);
        let inner_h = modal.height.saturating_sub(2);
        if inner_h < 3 || col < inner_x || col >= inner_x + inner_w {
            return None;
        }
        let list_y = inner_y + 2;
        let list_h = inner_h.saturating_sub(3);
        if row < list_y || row >= list_y + list_h {
            return None;
        }
        let selected = self.selected.min(self.items.len() - 1);
        let visible_rows = list_h as usize;
        let offset = if selected >= visible_rows {
            selected + 1 - visible_rows
        } else {
            0
        };
        let idx = offset + (row - list_y) as usize;
        (idx < self.items.len()).then_some(idx)
    }

    pub fn cursor_position(&self, frame_area: Rect) -> Option<(u16, u16)> {
        let modal = Self::modal_rect(frame_area);
        if modal.width < 12 || modal.height < 6 {
            return None;
        }
        let inner = Rect::new(
            modal.x + 1,
            modal.y + 1,
            modal.width.saturating_sub(2),
            modal.height.saturating_sub(2),
        );
        let prefix_w = 8usize; // "Filter: "
        let query_w = UnicodeWidthStr::width(self.query);
        let avail = (inner.width as usize).saturating_sub(prefix_w);
        if avail == 0 {
            return None;
        }
        let x = inner.x + (prefix_w + query_w.min(avail.saturating_sub(1))) as u16;
        Some((x, inner.y))
    }
}

impl Widget for PickerModal<'_> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        let modal = Self::modal_rect(area);
        if modal.width < 12 || modal.height < 6 {
            return;
        }

        Clear.render(modal, buf);
        let default_theme = Theme::default();
        let theme = self.theme.unwrap_or(&default_theme);

        let block = Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(theme.border_active))
            .title(format!(" {} ({}) ", self.title, self.items.len()));
        let inner = block.inner(modal);
        block.render(modal, buf);

        if inner.width == 0 || inner.height < 3 {
            return;
        }

        let sections = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(1), // filter input
                Constraint::Length(1), // separator
                Constraint::Min(1),    // results list
                Constraint::Length(1), // footer hint
            ])
            .split(inner);

        // 1. Filter input
        let filter_line = Line::from(vec![
            Span::styled(
                "Filter: ",
                Style::default()
                    .fg(theme.accent)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                self.query,
                Style::default().fg(theme.fg).add_modifier(Modifier::BOLD),
            ),
        ]);
        Paragraph::new(filter_line).render(sections[0], buf);

        // 2. Divider
        let sep = "─".repeat(sections[1].width as usize);
        Paragraph::new(Line::from(Span::styled(
            sep,
            Style::default().fg(theme.muted),
        )))
        .render(sections[1], buf);

        // 3. Results list
        let list_area = sections[2];
        let visible_rows = list_area.height as usize;

        if self.items.is_empty() {
            let empty = Line::from(Span::styled(
                format!("  {}", self.empty_hint),
                Style::default()
                    .fg(theme.muted)
                    .add_modifier(Modifier::ITALIC),
            ));
            empty.render(Rect::new(list_area.x, list_area.y, list_area.width, 1), buf);
        } else {
            let selected = self.selected.min(self.items.len() - 1);
            let offset = if selected >= visible_rows {
                selected + 1 - visible_rows
            } else {
                0
            };
            let max_cols = list_area.width as usize;

            for (idx, item) in self
                .items
                .iter()
                .enumerate()
                .skip(offset)
                .take(visible_rows)
            {
                let y = list_area.y + (idx - offset) as u16;
                let is_sel = idx == selected;

                let prefix = if is_sel { "▸ " } else { "  " };
                let meta_str = if item.meta.is_empty() {
                    String::new()
                } else {
                    format!(" [{}]", item.meta)
                };
                let meta_w = UnicodeWidthStr::width(meta_str.as_str());
                let body_budget = max_cols.saturating_sub(2 + meta_w);

                let title_budget = (body_budget * 45) / 100;
                let title_part = truncate_cols(item.title, title_budget.max(8).min(body_budget));
                let title_w = UnicodeWidthStr::width(title_part.as_str());

                let sep_str = if body_budget > title_w + 4 {
                    " — "
                } else {
                    ""
                };
                let sep_w = UnicodeWidthStr::width(sep_str);
                let url_budget = body_budget.saturating_sub(title_w + sep_w);
                let url_part = if url_budget > 0 {
                    truncate_cols(item.url, url_budget)
                } else {
                    String::new()
                };
                let url_w = UnicodeWidthStr::width(url_part.as_str());
                let pad_w = max_cols.saturating_sub(2 + title_w + sep_w + url_w + meta_w);

                let (title_style, url_style, meta_style) = if is_sel {
                    let s = Style::default()
                        .fg(theme.accent_fg)
                        .bg(theme.accent)
                        .add_modifier(Modifier::BOLD);
                    let u = Style::default().fg(theme.accent_fg).bg(theme.accent);
                    (s, u, u)
                } else {
                    (
                        Style::default().fg(theme.fg).add_modifier(Modifier::BOLD),
                        Style::default().fg(theme.link),
                        Style::default().fg(theme.muted),
                    )
                };

                let line = Line::from(vec![
                    Span::styled(prefix, title_style),
                    Span::styled(title_part, title_style),
                    Span::styled(sep_str, url_style),
                    Span::styled(url_part, url_style),
                    Span::styled(" ".repeat(pad_w), url_style),
                    Span::styled(meta_str, meta_style),
                ]);
                line.render(Rect::new(list_area.x, y, list_area.width, 1), buf);
            }
        }

        // 4. Footer controls hint
        let footer = Line::from(Span::styled(
            "Enter open | Ctrl+t new tab | Del/Ctrl+d delete | Tab switch | Esc close",
            Style::default().fg(theme.muted),
        ));
        Paragraph::new(footer).render(sections[3], buf);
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

    use super::{PickerItem, PickerModal};

    #[test]
    fn renders_empty_and_populated_picker_modal_cleanly() {
        let area = Rect::new(0, 0, 80, 24);
        let mut buf = Buffer::empty(area);
        PickerModal::new("Bookmarks", "", &[], 0).render(area, &mut buf);

        let items = vec![
            PickerItem {
                title: "Rust Docs",
                url: "https://doc.rust-lang.org/std/",
                meta: "★".to_string(),
            },
            PickerItem {
                title: "Ratatui",
                url: "https://ratatui.rs/",
                meta: "3x".to_string(),
            },
        ];
        let modal = PickerModal::new("History", "rust", &items, 0);
        assert!(modal.cursor_position(area).is_some());
        modal.render(area, &mut buf);

        let mut all_text = String::new();
        for y in 0..24 {
            for x in 0..80 {
                all_text.push_str(buf.cell((x, y)).unwrap().symbol());
            }
        }
        assert!(all_text.contains("History (2)"));
        assert!(all_text.contains("Rust Docs"));
    }
}
