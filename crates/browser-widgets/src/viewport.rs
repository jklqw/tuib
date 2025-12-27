use browser_core::{Block as DocBlock, Document, InlineSpan};
use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Paragraph, Widget, Wrap},
};

pub struct Viewport<'a> {
    document: &'a Document,
    scroll_y: usize,
}

impl<'a> Viewport<'a> {
    pub fn new(document: &'a Document, scroll_y: usize) -> Self {
        Self { document, scroll_y }
    }

    pub fn render_lines(document: &'a Document) -> Vec<Line<'a>> {
        let mut lines = Vec::new();

        for block in &document.blocks {
            match block {
                DocBlock::Heading { level, spans } => {
                    let color = match level {
                        1 => Color::Cyan,
                        2 => Color::Blue,
                        _ => Color::Green,
                    };
                    let prefix = format!("{} ", "#".repeat((*level).clamp(1, 6) as usize));
                    let mut row = vec![Span::styled(
                        prefix,
                        Style::default().fg(color).add_modifier(Modifier::BOLD),
                    )];
                    row.extend(spans.iter().map(|s| {
                        Span::styled(
                            s.text.as_str(),
                            Style::default().fg(color).add_modifier(Modifier::BOLD),
                        )
                    }));
                    lines.push(Line::from(row));
                    lines.push(Line::default());
                }
                DocBlock::Paragraph(spans) => {
                    lines.push(Line::from(render_spans(spans)));
                    lines.push(Line::default());
                }
                DocBlock::List { ordered, items } => {
                    for (idx, item) in items.iter().enumerate() {
                        let marker = if *ordered {
                            format!("  {}. ", idx + 1)
                        } else {
                            "  • ".to_string()
                        };
                        let mut row =
                            vec![Span::styled(marker, Style::default().fg(Color::Yellow))];
                        row.extend(render_spans(item));
                        lines.push(Line::from(row));
                    }
                    lines.push(Line::default());
                }
                DocBlock::Quote(spans) => {
                    let mut row =
                        vec![Span::styled("│ ", Style::default().fg(Color::DarkGray))];
                    row.extend(spans.iter().map(|s| {
                        Span::styled(
                            s.text.as_str(),
                            Style::default()
                                .fg(Color::Gray)
                                .add_modifier(Modifier::ITALIC),
                        )
                    }));
                    lines.push(Line::from(row));
                    lines.push(Line::default());
                }
                DocBlock::CodeBlock { content, .. } => {
                    for code_line in content.lines() {
                        lines.push(Line::from(Span::styled(
                            format!("  {code_line}"),
                            Style::default().fg(Color::Yellow),
                        )));
                    }
                    lines.push(Line::default());
                }
                DocBlock::Rule => {
                    lines.push(Line::from(Span::styled(
                        "────────────────────────────────────────",
                        Style::default().fg(Color::DarkGray),
                    )));
                    lines.push(Line::default());
                }
            }
        }

        lines
    }
}

fn render_spans(spans: &[InlineSpan]) -> Vec<Span<'_>> {
    spans
        .iter()
        .map(|s| {
            let mut style = Style::default();
            if s.style.bold {
                style = style.add_modifier(Modifier::BOLD);
            }
            if s.style.italic {
                style = style.add_modifier(Modifier::ITALIC);
            }
            if s.style.code {
                style = style.fg(Color::Yellow);
            }
            if s.link_id.is_some() {
                style = style
                    .fg(Color::LightBlue)
                    .add_modifier(Modifier::UNDERLINED);
            }
            Span::styled(s.text.as_str(), style)
        })
        .collect()
}

impl Widget for Viewport<'_> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        let lines = Self::render_lines(self.document);
        let scroll_y = self.scroll_y.min(u16::MAX as usize) as u16;

        let block = Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(Color::DarkGray))
            .title(format!(" {} ", self.document.title));

        Paragraph::new(lines)
            .block(block)
            .wrap(Wrap { trim: false })
            .scroll((scroll_y, 0))
            .render(area, buf);
    }
}
