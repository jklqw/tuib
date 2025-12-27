use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Widget},
};
use unicode_width::UnicodeWidthChar;

use crate::{
    hints::LinkHint,
    layout::{DocumentLayout, VirtualSpan},
    search::SearchMatch,
    theme::Theme,
};

/// Scrollable document viewport backed by pre-wrapped [`DocumentLayout`] rows,
/// supporting focused-link highlighting, live search highlights, and Vimium hint overlays.
pub struct DocumentView<'a> {
    layout: &'a DocumentLayout,
    title: &'a str,
    focused: bool,
    reader_mode: bool,
    scroll_y: usize,
    scroll_x: usize,
    focused_link: Option<usize>,
    focused_field: Option<usize>,
    editing_field: bool,
    hints: &'a [LinkHint],
    hint_typed: &'a str,
    search_matches: &'a [SearchMatch],
    active_search_match: Option<usize>,
    visual_selection: Option<(usize, usize)>,
    theme: Option<&'a Theme>,
}

impl<'a> DocumentView<'a> {
    pub fn new(layout: &'a DocumentLayout, title: &'a str) -> Self {
        Self {
            layout,
            title,
            focused: true,
            reader_mode: false,
            scroll_y: 0,
            scroll_x: 0,
            focused_link: None,
            focused_field: None,
            editing_field: false,
            hints: &[],
            hint_typed: "",
            search_matches: &[],
            active_search_match: None,
            visual_selection: None,
            theme: None,
        }
    }

    pub fn focused(mut self, focused: bool) -> Self {
        self.focused = focused;
        self
    }

    pub fn reader_mode(mut self, reader_mode: bool) -> Self {
        self.reader_mode = reader_mode;
        self
    }

    pub fn scroll(mut self, scroll_y: usize, scroll_x: usize) -> Self {
        self.scroll_y = scroll_y;
        self.scroll_x = scroll_x;
        self
    }

    pub fn focused_link(mut self, link_id: Option<usize>) -> Self {
        self.focused_link = link_id;
        self
    }

    pub fn focused_field(mut self, field_id: Option<usize>, editing: bool) -> Self {
        self.focused_field = field_id;
        self.editing_field = editing;
        self
    }

    pub fn hints(mut self, hints: &'a [LinkHint], typed: &'a str) -> Self {
        self.hints = hints;
        self.hint_typed = typed;
        self
    }

    pub fn search(mut self, matches: &'a [SearchMatch], active_match: Option<usize>) -> Self {
        self.search_matches = matches;
        self.active_search_match = active_match;
        self
    }

    pub fn visual_selection(mut self, selection: Option<(usize, usize)>) -> Self {
        self.visual_selection = selection;
        self
    }

    pub fn theme(mut self, theme: &'a Theme) -> Self {
        self.theme = Some(theme);
        self
    }
}

impl Widget for DocumentView<'_> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        let default_theme = Theme::default();
        let theme = self.theme.unwrap_or(&default_theme);
        let border_style = if self.focused {
            Style::default().fg(theme.border_active)
        } else {
            Style::default().fg(theme.border)
        };

        let title = if self.reader_mode {
            format!(" {} [READER] ", self.title)
        } else {
            format!(" {} ", self.title)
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

        let total_lines = self.layout.lines.len();
        let visible_rows = inner.height as usize;
        let start = self.scroll_y.min(total_lines);
        let end = start.saturating_add(visible_rows).min(total_lines);

        let focused_field_row = self
            .focused_field
            .and_then(|fid| self.layout.row_for_field(fid));

        for (offset, vline) in self.layout.lines[start..end].iter().enumerate() {
            let abs_row = start + offset;
            let y = inner.y + offset as u16;
            let skip_x = if vline.scrollable_x { self.scroll_x } else { 0 };
            let spans = slice_spans_horizontally(
                &vline.spans,
                skip_x,
                inner.width as usize,
                self.focused_link,
                theme,
            );
            let row_area = Rect::new(inner.x, y, inner.width, 1);
            Line::from(spans).render(row_area, buf);

            if focused_field_row == Some(abs_row) {
                let marker = if self.editing_field { "✎" } else { "▸" };
                let marker_color = if self.editing_field {
                    theme.success
                } else {
                    theme.accent
                };
                if let Some(cell) = buf.cell_mut((inner.x, y)) {
                    cell.set_symbol(marker).set_style(
                        Style::default()
                            .fg(marker_color)
                            .add_modifier(Modifier::BOLD),
                    );
                }
                if self.editing_field {
                    for x in (inner.x + 1)..(inner.x + inner.width) {
                        if let Some(cell) = buf.cell_mut((x, y)) {
                            cell.set_style(cell.style().add_modifier(Modifier::BOLD));
                        }
                    }
                }
            }
        }

        if let Some((anchor, cursor)) = self.visual_selection {
            let lo = anchor.min(cursor);
            let hi = anchor.max(cursor);
            for offset in 0..visible_rows {
                let abs_row = start + offset;
                if abs_row < lo || abs_row > hi {
                    continue;
                }
                let y = inner.y + offset as u16;
                let row_style = if abs_row == cursor {
                    Style::default()
                        .fg(theme.accent_fg)
                        .bg(theme.accent)
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::default().fg(theme.hint_fg).bg(theme.search_bg)
                };
                for x in inner.x..(inner.x + inner.width) {
                    if let Some(cell) = buf.cell_mut((x, y)) {
                        cell.set_style(row_style);
                    }
                }
                if let Some(cell) = buf.cell_mut((inner.x, y)) {
                    cell.set_symbol("▌").set_style(
                        Style::default()
                            .fg(theme.accent)
                            .add_modifier(Modifier::BOLD),
                    );
                }
            }
        }

        if !self.search_matches.is_empty() {
            self.render_search_highlights(inner, buf, theme);
        }

        if !self.hints.is_empty() {
            self.render_hint_overlays(inner, buf, theme);
        }

        if total_lines > visible_rows && area.width >= 2 && area.height >= 3 {
            render_border_scrollbar(area, buf, self.scroll_y, total_lines, visible_rows, theme);
        }
    }
}

impl DocumentView<'_> {
    fn render_search_highlights(&self, inner: Rect, buf: &mut Buffer, theme: &Theme) {
        let visible_end = self.scroll_y.saturating_add(inner.height as usize);
        let inactive_style = Style::default().fg(theme.hint_fg).bg(theme.search_bg);
        let active_style = Style::default()
            .fg(theme.accent_fg)
            .bg(theme.search_active_bg)
            .add_modifier(Modifier::BOLD);

        for (idx, hit) in self.search_matches.iter().enumerate() {
            if hit.row < self.scroll_y || hit.row >= visible_end {
                continue;
            }
            let line = self.layout.lines.get(hit.row);
            let skip_x = if line.is_some_and(|l| l.scrollable_x) {
                self.scroll_x
            } else {
                0
            };

            let vis_start = hit.col_start.max(skip_x);
            let vis_end = hit.col_end.min(skip_x.saturating_add(inner.width as usize));
            if vis_start >= vis_end {
                continue;
            }

            let style = if self.active_search_match == Some(idx) {
                active_style
            } else {
                inactive_style
            };
            let y = inner.y + (hit.row - self.scroll_y) as u16;

            for col in vis_start..vis_end {
                let x = inner.x + (col - skip_x) as u16;
                if let Some(cell) = buf.cell_mut((x, y)) {
                    cell.set_style(style);
                }
            }
        }
    }

    fn render_hint_overlays(&self, inner: Rect, buf: &mut Buffer, theme: &Theme) {
        let visible_end = self.scroll_y.saturating_add(inner.height as usize);
        let badge_style = Style::default()
            .fg(theme.hint_fg)
            .bg(theme.hint_bg)
            .add_modifier(Modifier::BOLD);
        let matched_style = Style::default()
            .fg(theme.muted)
            .bg(theme.hint_bg)
            .add_modifier(Modifier::BOLD);
        let bracket_style = Style::default().fg(theme.hint_fg).bg(theme.hint_bg);

        let mut last_end_by_row: std::collections::HashMap<usize, usize> =
            std::collections::HashMap::new();

        for hint in self.hints {
            if !hint.label.starts_with(self.hint_typed) {
                continue;
            }
            if hint.row < self.scroll_y || hint.row >= visible_end {
                continue;
            }

            let line = self.layout.lines.get(hint.row);
            let skip_x = if line.is_some_and(|l| l.scrollable_x) {
                self.scroll_x
            } else {
                0
            };

            if hint.col < skip_x {
                continue;
            }
            let rel_col = hint.col - skip_x;
            let badge_len = hint.label.len() + 2;
            let max_start = (inner.width as usize).saturating_sub(badge_len);
            let min_col = last_end_by_row.get(&hint.row).copied().unwrap_or(0);
            let draw_col = rel_col.max(min_col).min(max_start);
            last_end_by_row.insert(hint.row, draw_col.saturating_add(badge_len));

            let y = inner.y + (hint.row - self.scroll_y) as u16;
            let base_x = inner.x + draw_col as u16;

            let mut cursor_x = base_x;
            if cursor_x < inner.x + inner.width
                && let Some(cell) = buf.cell_mut((cursor_x, y))
            {
                cell.set_symbol("[").set_style(bracket_style);
            }
            cursor_x = cursor_x.saturating_add(1);

            for (i, ch) in hint.label.chars().enumerate() {
                if cursor_x >= inner.x + inner.width {
                    break;
                }
                let style = if i < self.hint_typed.len() {
                    matched_style
                } else {
                    badge_style
                };
                if let Some(cell) = buf.cell_mut((cursor_x, y)) {
                    let mut s = [0u8; 4];
                    cell.set_symbol(ch.encode_utf8(&mut s)).set_style(style);
                }
                cursor_x = cursor_x.saturating_add(1);
            }

            if cursor_x < inner.x + inner.width
                && let Some(cell) = buf.cell_mut((cursor_x, y))
            {
                cell.set_symbol("]").set_style(bracket_style);
            }
        }
    }
}

fn render_border_scrollbar(
    area: Rect,
    buf: &mut Buffer,
    scroll_y: usize,
    total_lines: usize,
    visible_rows: usize,
    theme: &Theme,
) {
    let track_height = area.height.saturating_sub(2) as usize;
    if track_height == 0 {
        return;
    }

    let max_scroll = total_lines.saturating_sub(visible_rows).max(1);
    let clamped_scroll = scroll_y.min(max_scroll);
    let thumb_len = ((visible_rows * track_height) / total_lines).clamp(1, track_height);
    let movable = track_height.saturating_sub(thumb_len);
    let thumb_top = if movable == 0 {
        0
    } else {
        (clamped_scroll * movable) / max_scroll
    };

    let x = area.x + area.width - 1;
    for i in 0..track_height {
        let y = area.y + 1 + i as u16;
        let is_thumb = i >= thumb_top && i < thumb_top + thumb_len;
        if let Some(cell) = buf.cell_mut((x, y)) {
            if is_thumb {
                cell.set_symbol("┃")
                    .set_style(Style::default().fg(theme.accent));
            } else {
                cell.set_symbol("│")
                    .set_style(Style::default().fg(theme.border));
            }
        }
    }
}

pub(crate) fn slice_spans_horizontally(
    spans: &[VirtualSpan],
    skip_cols: usize,
    max_cols: usize,
    focused_link: Option<usize>,
    theme: &Theme,
) -> Vec<Span<'static>> {
    if max_cols == 0 {
        return Vec::new();
    }

    let mut out = Vec::new();
    let mut col = 0usize;
    let end_col = skip_cols.saturating_add(max_cols);

    for span in spans {
        if col >= end_col {
            break;
        }
        let span_end = col.saturating_add(span.width);
        if span_end <= skip_cols {
            col = span_end;
            continue;
        }

        let mut style = span.style;
        if focused_link.is_some() && span.link_id == focused_link {
            style = style
                .fg(theme.accent_fg)
                .bg(theme.accent)
                .add_modifier(Modifier::BOLD);
        }

        if col >= skip_cols && span_end <= end_col {
            out.push(Span::styled(span.text.clone(), style));
            col = span_end;
            continue;
        }

        let mut visible = String::new();
        for ch in span.text.chars() {
            let cw = UnicodeWidthChar::width(ch).unwrap_or(0);
            let ch_end = col.saturating_add(cw);
            if ch_end <= skip_cols {
                col = ch_end;
                continue;
            }
            if col >= end_col {
                break;
            }
            if col < skip_cols && ch_end > skip_cols {
                visible.push(' ');
                col = ch_end;
                continue;
            }
            if ch_end > end_col {
                break;
            }
            visible.push(ch);
            col = ch_end;
        }

        if !visible.is_empty() {
            out.push(Span::styled(visible, style));
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use ratatui::{
        buffer::Buffer,
        layout::Rect,
        style::{Color, Style},
        widgets::Widget,
    };

    use crate::{
        document_view::{DocumentView, slice_spans_horizontally},
        hints::generate_visible_hints,
        layout::{DocumentLayout, VirtualSpan},
        search::find_matches,
    };
    use browser_core::{Block, Document, InlineSpan, Link};
    use url::Url;

    #[test]
    fn slices_ascii_and_wide_chars_horizontally_without_overflow() {
        let spans = vec![VirtualSpan::new("ab日本cd", Style::default(), None)];
        let sliced = slice_spans_horizontally(&spans, 3, 4, None, &crate::theme::Theme::default());
        let text: String = sliced.iter().map(|s| s.content.as_ref()).collect();
        assert_eq!(text, " 本c");
    }

    #[test]
    fn renders_search_highlights_and_hints_cleanly() {
        let doc = Document {
            url: None,
            title: "Links".to_string(),
            blocks: vec![Block::Paragraph(vec![
                InlineSpan::plain("Go "),
                InlineSpan::link("here", 0),
                InlineSpan::plain(" and here"),
            ])],
            links: vec![Link {
                id: 0,
                href: Url::parse("https://example.com/").unwrap(),
                text: "here".to_string(),
            }],
            headings: Vec::new(),
            anchors: Vec::new(),
            forms: Vec::new(),
            form_fields: Vec::new(),
            source_html: None,
        };
        let layout = DocumentLayout::compute(&doc, 30);
        let hints = generate_visible_hints(&layout, 0, 10);
        let hits = find_matches(&layout, "here");
        assert_eq!(hits.len(), 2);

        let mut buf = Buffer::empty(Rect::new(0, 0, 32, 6));
        DocumentView::new(&layout, &doc.title)
            .reader_mode(true)
            .search(&hits, Some(0))
            .render(Rect::new(0, 0, 32, 6), &mut buf);

        // First match ("here" at inner col 3 -> buf x = 4, y = 1) should have active Magenta bg.
        assert_eq!(buf.cell((4, 1)).unwrap().bg, Color::Magenta);
        // Second match ("here" at inner col 12 -> buf x = 13, y = 1) should have inactive Yellow bg.
        assert_eq!(buf.cell((13, 1)).unwrap().bg, Color::Yellow);

        let mut tiny = Buffer::empty(Rect::new(0, 0, 2, 2));
        DocumentView::new(&layout, &doc.title)
            .scroll(999, 999)
            .hints(&hints, "")
            .search(&hits, Some(0))
            .render(Rect::new(0, 0, 2, 2), &mut tiny);
    }
}
