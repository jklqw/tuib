use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Paragraph, Widget},
};

pub struct AddressBar<'a> {
    address: &'a str,
    focused: bool,
    loading: bool,
}

impl<'a> AddressBar<'a> {
    pub fn new(address: &'a str) -> Self {
        Self {
            address,
            focused: false,
            loading: false,
        }
    }

    pub fn focused(mut self, focused: bool) -> Self {
        self.focused = focused;
        self
    }

    pub fn loading(mut self, loading: bool) -> Self {
        self.loading = loading;
        self
    }
}

impl Widget for AddressBar<'_> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        let border_style = if self.focused {
            Style::default().fg(Color::Cyan)
        } else {
            Style::default().fg(Color::DarkGray)
        };

        let (prefix, prefix_style) = if self.loading {
            ("[LOADING] ", Style::default().fg(Color::Yellow).add_modifier(Modifier::BOLD))
        } else {
            ("URL: ", Style::default().fg(Color::DarkGray))
        };

        let line = Line::from(vec![
            Span::styled(prefix, prefix_style),
            Span::styled(
                self.address,
                Style::default()
                    .fg(Color::White)
                    .add_modifier(Modifier::BOLD),
            ),
        ]);

        Paragraph::new(line)
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .border_style(border_style),
            )
            .render(area, buf);
    }
}
