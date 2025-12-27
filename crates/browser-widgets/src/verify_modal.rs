use ratatui::{
    buffer::Buffer,
    layout::{Constraint, Direction, Layout, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, Paragraph, Widget},
};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::theme::Theme;

/// Centered interactive modal for completing Cloudflare / WAF verification by
/// importing DevTools "Copy as cURL", a `Cookie:` header, `cf_clearance=...`,
/// or a Netscape `@/path/to/cookies.txt` file.
pub struct VerifyModal<'a> {
    host: &'a str,
    input: &'a str,
    theme: &'a Theme,
}

impl<'a> VerifyModal<'a> {
    pub fn new(host: &'a str, input: &'a str, theme: &'a Theme) -> Self {
        Self { host, input, theme }
    }

    pub fn modal_rect(frame_area: Rect) -> Rect {
        let w = ((frame_area.width as usize * 84) / 100)
            .clamp(44, 96)
            .min(frame_area.width.saturating_sub(2) as usize) as u16;
        let h = 13u16.min(frame_area.height.saturating_sub(2));
        let x = frame_area.x + frame_area.width.saturating_sub(w) / 2;
        let y = frame_area.y + frame_area.height.saturating_sub(h) / 2;
        Rect::new(x, y, w, h)
    }

    pub fn cursor_position(&self, frame_area: Rect) -> Option<(u16, u16)> {
        let modal = Self::modal_rect(frame_area);
        if modal.width < 20 || modal.height < 9 {
            return None;
        }
        let inner = Rect::new(
            modal.x + 1,
            modal.y + 1,
            modal.width.saturating_sub(2),
            modal.height.saturating_sub(2),
        );
        // Row offsets inside inner: 0..4 instructions, 5 blank, 6..8 input box (inner row = 7)
        let input_y = inner.y + 7;
        let avail = inner.width.saturating_sub(4) as usize;
        if avail == 0 {
            return None;
        }
        let shown = tail_cols(self.input, avail.saturating_sub(1));
        let shown_w = UnicodeWidthStr::width(shown.as_str());
        Some((inner.x + 2 + shown_w as u16, input_y))
    }
}

impl Widget for VerifyModal<'_> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        let modal = Self::modal_rect(area);
        if modal.width < 20 || modal.height < 9 {
            return;
        }

        Clear.render(modal, buf);

        let block = Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(self.theme.warning))
            .title(format!(" Verify Service ({}) ", self.host));
        let inner = block.inner(modal);
        block.render(modal, buf);

        if inner.width == 0 || inner.height < 6 {
            return;
        }

        let sections = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(6), // instructions
                Constraint::Length(3), // input box
                Constraint::Min(1),    // footer
            ])
            .split(inner);

        let instructions = vec![
            Line::from(vec![
                Span::styled(
                    "1. ",
                    Style::default()
                        .fg(self.theme.accent)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled("Press ", Style::default().fg(self.theme.fg)),
                Span::styled(
                    "Ctrl+o",
                    Style::default()
                        .fg(self.theme.code)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    " to open this page in your desktop browser and pass Cloudflare/Turnstile.",
                    Style::default().fg(self.theme.fg),
                ),
            ]),
            Line::from(vec![
                Span::styled(
                    "2. ",
                    Style::default()
                        .fg(self.theme.accent)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    "In DevTools -> Network, right-click the verified request -> ",
                    Style::default().fg(self.theme.fg),
                ),
                Span::styled(
                    "Copy as cURL",
                    Style::default()
                        .fg(self.theme.success)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    " (preserves exact User-Agent + cf_clearance!).",
                    Style::default().fg(self.theme.fg),
                ),
            ]),
            Line::from(vec![
                Span::styled(
                    "3. ",
                    Style::default()
                        .fg(self.theme.accent)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled("Press ", Style::default().fg(self.theme.fg)),
                Span::styled(
                    "Ctrl+v",
                    Style::default()
                        .fg(self.theme.code)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    " to paste from clipboard (or type cf_clearance=... / @/path/to/cookies.txt), then ",
                    Style::default().fg(self.theme.fg),
                ),
                Span::styled(
                    "Enter",
                    Style::default()
                        .fg(self.theme.success)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(".", Style::default().fg(self.theme.fg)),
            ]),
            Line::default(),
            Line::from(Span::styled(
                format!(
                    "Accepted: Copy as cURL | Cookie: cf_clearance=... | @cookies.txt  ({} chars)",
                    self.input.chars().count()
                ),
                Style::default().fg(self.theme.muted),
            )),
        ];
        Paragraph::new(instructions).render(sections[0], buf);

        let avail = sections[1].width.saturating_sub(4) as usize;
        let shown = if self.input.is_empty() {
            "Paste cURL command, Cookie header, cf_clearance=..., or @cookies.txt".to_string()
        } else {
            tail_cols(self.input, avail.max(1))
        };
        let input_style = if self.input.is_empty() {
            Style::default()
                .fg(self.theme.muted)
                .add_modifier(Modifier::ITALIC)
        } else {
            Style::default()
                .fg(self.theme.fg)
                .add_modifier(Modifier::BOLD)
        };
        Paragraph::new(Line::from(Span::styled(format!(" {shown}"), input_style)))
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .border_style(Style::default().fg(self.theme.border_active))
                    .title(" Paste Verification Data "),
            )
            .render(sections[1], buf);

        let footer = Line::from(Span::styled(
            "Ctrl+o open browser | Ctrl+v paste clipboard | Ctrl+u clear | Enter apply & reload | Esc close",
            Style::default().fg(self.theme.muted),
        ));
        Paragraph::new(footer).render(sections[2], buf);
    }
}

fn tail_cols(text: &str, max_cols: usize) -> String {
    if max_cols == 0 {
        return String::new();
    }
    let single_line: String = text
        .chars()
        .map(|c| {
            if matches!(c, '\n' | '\r' | '\t') {
                ' '
            } else {
                c
            }
        })
        .collect();
    if UnicodeWidthStr::width(single_line.as_str()) <= max_cols {
        return single_line;
    }
    let mut rev = Vec::new();
    let mut w = 0usize;
    for ch in single_line.chars().rev() {
        let cw = UnicodeWidthChar::width(ch).unwrap_or(0);
        if w + cw > max_cols {
            break;
        }
        rev.push(ch);
        w += cw;
    }
    rev.into_iter().rev().collect()
}

#[cfg(test)]
mod tests {
    use ratatui::{buffer::Buffer, layout::Rect, widgets::Widget};

    use super::VerifyModal;
    use crate::theme::Theme;

    #[test]
    fn renders_verify_modal_and_computes_cursor_cleanly() {
        let theme = Theme::default();
        let area = Rect::new(0, 0, 90, 24);
        let mut buf = Buffer::empty(area);
        let modal = VerifyModal::new("codeforces.com", "cf_clearance=abc", &theme);
        assert!(modal.cursor_position(area).is_some());
        modal.render(area, &mut buf);

        let mut all_text = String::new();
        for y in 0..24 {
            for x in 0..90 {
                all_text.push_str(buf.cell((x, y)).unwrap().symbol());
            }
        }
        assert!(all_text.contains("Verify Service (codeforces.com)"));
        assert!(all_text.contains("cf_clearance=abc"));
    }
}
