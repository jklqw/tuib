use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Widget},
};
use unicode_width::UnicodeWidthChar;

use crate::layout::{DocumentLayout, VirtualSpan};

/// Read-only scrollable document viewport backed by pre-wrapped [`DocumentLayout`] rows.
pub struct DocumentView<'a> {
    layout: &'a DocumentLayout,
    title: &'a str,
    scroll_y: usize,
    scroll_x: usize,
    focused_link: Option<usize>,
}

impl<'a> DocumentView<'a> {
    pub fn new(layout: &'a DocumentLayout, title: &'a str) -> Self {
        Self {
            layout,
            title,
            scroll_y: 0,
            scroll_x: 0,
            focused_link: None,
        }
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
}

impl Widget for DocumentView<'_> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        let block = Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(Color::DarkGray))
            .title(format!(" {} ", self.title));

        let inner = block.inner(area);
        block.render(area, buf);

        if inner.width == 0 || inner.height == 0 {
            return;
        }

        let total_lines = self.layout.lines.len();
        let visible_rows = inner.height as usize;
        let start = self.scroll_y.min(total_lines);
        let end = start.saturating_add(visible_rows).min(total_lines);

        for (offset, vline) in self.layout.lines[start..end].iter().enumerate() {
            let y = inner.y + offset as u16;
            let skip_x = if vline.scrollable_x { self.scroll_x } else { 0 };
            let spans = slice_spans_horizontally(
                &vline.spans,
                skip_x,
                inner.width as usize,
                self.focused_link,
            );
            let row_area = Rect::new(inner.x, y, inner.width, 1);
            Line::from(spans).render(row_area, buf);
        }

        // Draw a minimal scrollbar thumb on the right frame border when content overflows vertically.
        if total_lines > visible_rows && area.width >= 2 && area.height >= 3 {
            render_border_scrollbar(area, buf, self.scroll_y, total_lines, visible_rows);
        }
    }
}

fn render_border_scrollbar(
    area: Rect,
    buf: &mut Buffer,
    scroll_y: usize,
    total_lines: usize,
    visible_rows: usize,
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
                    .set_style(Style::default().fg(Color::Cyan));
            } else {
                cell.set_symbol("│")
                    .set_style(Style::default().fg(Color::DarkGray));
            }
        }
    }
}

/// Slices styled [`VirtualSpan`]s cleanly by terminal display columns (`skip_cols..skip_cols+max_cols`)
/// so double-width Unicode characters never corrupt column alignment during horizontal panning.
pub(crate) fn slice_spans_horizontally(
    spans: &[VirtualSpan],
    skip_cols: usize,
    max_cols: usize,
    focused_link: Option<usize>,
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
                .fg(Color::Black)
                .bg(Color::Cyan)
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
                // Skipped the left half of a wide glyph: emit a single pad space.
                visible.push(' ');
                col = ch_end;
                continue;
            }
            if ch_end > end_col {
                // Right half of a wide glyph would overflow: stop cleanly.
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
    use ratatui::{buffer::Buffer, layout::Rect, style::Style, widgets::Widget};

    use crate::{
        document_view::{DocumentView, slice_spans_horizontally},
        layout::{DocumentLayout, VirtualSpan},
    };
    use browser_core::{Block, Document, InlineSpan};

    #[test]
    fn slices_ascii_and_wide_chars_horizontally_without_overflow() {
        let spans = vec![VirtualSpan::new("ab日本cd", Style::default(), None)];
        // Columns: a(0) b(1) 日(2..4) 本(4..6) c(6) d(7)
        let sliced = slice_spans_horizontally(&spans, 3, 4, None);
        let text: String = sliced.iter().map(|s| s.content.as_ref()).collect();
        // Column 3 is right half of '日' -> space, then '本'(4..6), then 'c'(6)
        assert_eq!(text, " 本c");
    }

    #[test]
    fn renders_on_tiny_and_empty_viewports_without_panicking() {
        let doc = Document {
            url: None,
            title: "Empty".to_string(),
            blocks: vec![Block::Paragraph(vec![InlineSpan::plain("Hello world")])],
            links: Vec::new(),
            headings: Vec::new(),
            anchors: Vec::new(),
        };
        let layout = DocumentLayout::compute(&doc, 10);

        let mut buf = Buffer::empty(Rect::new(0, 0, 2, 2));
        DocumentView::new(&layout, &doc.title)
            .scroll(999, 999)
            .render(Rect::new(0, 0, 2, 2), &mut buf);

        let mut buf2 = Buffer::empty(Rect::new(0, 0, 12, 5));
        DocumentView::new(&layout, &doc.title)
            .scroll(0, 0)
            .render(Rect::new(0, 0, 12, 5), &mut buf2);
    }
}
