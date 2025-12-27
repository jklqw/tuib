use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, Paragraph, Widget},
};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::theme::Theme;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastLevel {
    Info,
    Success,
    Warning,
    Error,
}

/// Compact floating toast notification anchored in the top-right corner of the viewport.
pub struct Toast<'a> {
    message: &'a str,
    level: ToastLevel,
    theme: &'a Theme,
}

impl<'a> Toast<'a> {
    pub fn new(message: &'a str, level: ToastLevel, theme: &'a Theme) -> Self {
        Self {
            message,
            level,
            theme,
        }
    }
}

impl Widget for Toast<'_> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        if area.width < 16 || area.height < 6 {
            return;
        }

        let (badge, color) = match self.level {
            ToastLevel::Info => ("INFO", self.theme.accent),
            ToastLevel::Success => ("OK", self.theme.success),
            ToastLevel::Warning => ("WARN", self.theme.warning),
            ToastLevel::Error => ("ERR", self.theme.error),
        };

        let max_toast_w = (area.width.saturating_sub(4) as usize).min(64);
        let prefix = format!(" [{badge}] ");
        let prefix_w = UnicodeWidthStr::width(prefix.as_str());
        let text_budget = max_toast_w.saturating_sub(prefix_w + 3); // borders + trailing space
        let shown = truncate_cols(self.message, text_budget);
        let content_w = prefix_w + UnicodeWidthStr::width(shown.as_str()) + 1;
        let box_w = (content_w + 2).clamp(16, max_toast_w) as u16;

        let x = area.x + area.width.saturating_sub(box_w + 1);
        let y = area.y + 4; // sits cleanly below TabBar (1) + AddressBar (3)
        if y + 3 > area.y + area.height {
            return;
        }
        let rect = Rect::new(x, y, box_w, 3);

        Clear.render(rect, buf);

        let line = Line::from(vec![
            Span::styled(
                prefix,
                Style::default().fg(color).add_modifier(Modifier::BOLD),
            ),
            Span::styled(shown, Style::default().fg(self.theme.fg)),
        ]);

        Paragraph::new(line)
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .border_style(Style::default().fg(color)),
            )
            .render(rect, buf);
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

    use super::{Toast, ToastLevel};
    use crate::theme::Theme;

    #[test]
    fn renders_toast_overlay_in_top_right_without_panicking() {
        let theme = Theme::default();
        let area = Rect::new(0, 0, 80, 24);
        let mut buf = Buffer::empty(area);
        Toast::new("Bookmark saved", ToastLevel::Success, &theme).render(area, &mut buf);

        let row5: String = (0..80)
            .map(|x| buf.cell((x, 5)).unwrap().symbol())
            .collect();
        assert!(row5.contains("[OK]"));
        assert!(row5.contains("Bookmark saved"));
    }
}
