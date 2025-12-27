use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Paragraph, Widget},
};

pub const SPINNER_FRAMES: &[&str] = &["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

pub struct StatusBar<'a> {
    mode: &'a str,
    message: &'a str,
    scroll_y: usize,
    max_scroll_y: usize,
    scroll_x: usize,
    link_count: usize,
    loading: bool,
    spinner_frame: usize,
}

impl<'a> StatusBar<'a> {
    pub fn new(mode: &'a str, message: &'a str) -> Self {
        Self {
            mode,
            message,
            scroll_y: 0,
            max_scroll_y: 0,
            scroll_x: 0,
            link_count: 0,
            loading: false,
            spinner_frame: 0,
        }
    }

    pub fn scroll(mut self, scroll_y: usize, max_scroll_y: usize, scroll_x: usize) -> Self {
        self.scroll_y = scroll_y;
        self.max_scroll_y = max_scroll_y;
        self.scroll_x = scroll_x;
        self
    }

    pub fn link_count(mut self, count: usize) -> Self {
        self.link_count = count;
        self
    }

    pub fn loading(mut self, loading: bool, spinner_frame: usize) -> Self {
        self.loading = loading;
        self.spinner_frame = spinner_frame;
        self
    }

    fn position_label(&self) -> String {
        if self.max_scroll_y == 0 {
            "All".to_string()
        } else if self.scroll_y == 0 {
            "Top".to_string()
        } else if self.scroll_y >= self.max_scroll_y {
            "Bot".to_string()
        } else {
            let pct = (self.scroll_y.saturating_mul(100)) / self.max_scroll_y;
            format!("{pct}%")
        }
    }
}

impl Widget for StatusBar<'_> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        let mut spans = vec![
            Span::styled(
                format!(" {} ", self.mode),
                Style::default()
                    .fg(Color::Black)
                    .bg(Color::Cyan)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::raw(" "),
        ];

        if self.loading {
            let glyph = SPINNER_FRAMES[self.spinner_frame % SPINNER_FRAMES.len()];
            spans.push(Span::styled(
                format!("{glyph} "),
                Style::default()
                    .fg(Color::Yellow)
                    .add_modifier(Modifier::BOLD),
            ));
        }

        spans.push(Span::styled(self.message, Style::default().fg(Color::Gray)));

        let mut meta = vec![self.position_label()];
        if self.scroll_x > 0 {
            meta.push(format!("col +{}", self.scroll_x));
        }
        meta.push(format!("{} links", self.link_count));
        meta.push("j/k scroll | h/l pan | r reload | q quit".to_string());

        spans.push(Span::styled(
            format!("  [{}]", meta.join(" | ")),
            Style::default().fg(Color::DarkGray),
        ));

        Paragraph::new(Line::from(spans)).render(area, buf);
    }
}
