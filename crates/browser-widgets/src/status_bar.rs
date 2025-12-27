use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Paragraph, Widget},
};

pub struct StatusBar<'a> {
    mode: &'a str,
    message: &'a str,
    scroll_y: usize,
    link_count: usize,
}

impl<'a> StatusBar<'a> {
    pub fn new(mode: &'a str, message: &'a str, scroll_y: usize, link_count: usize) -> Self {
        Self {
            mode,
            message,
            scroll_y,
            link_count,
        }
    }
}

impl Widget for StatusBar<'_> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        let line = Line::from(vec![
            Span::styled(
                format!(" {} ", self.mode),
                Style::default()
                    .fg(Color::Black)
                    .bg(Color::Cyan)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::raw(" "),
            Span::styled(self.message, Style::default().fg(Color::Gray)),
            Span::styled(
                format!(
                    "  [line {} | {} links | j/k scroll | r reload | q quit]",
                    self.scroll_y, self.link_count
                ),
                Style::default().fg(Color::DarkGray),
            ),
        ]);

        Paragraph::new(line).render(area, buf);
    }
}
