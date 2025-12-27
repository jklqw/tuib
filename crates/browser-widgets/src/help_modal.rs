use ratatui::{
    buffer::Buffer,
    layout::{Constraint, Direction, Layout, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, Paragraph, Widget},
};

use crate::theme::Theme;

/// Context-sensitive scrollable keybinding help overlay (`?`).
pub struct HelpModal<'a> {
    scroll: usize,
    theme: &'a Theme,
    extra_bindings: &'a [(&'a str, &'a str)],
}

impl<'a> HelpModal<'a> {
    pub fn new(scroll: usize, theme: &'a Theme) -> Self {
        Self {
            scroll,
            theme,
            extra_bindings: &[],
        }
    }

    pub fn extra_bindings(mut self, bindings: &'a [(&'a str, &'a str)]) -> Self {
        self.extra_bindings = bindings;
        self
    }

    pub fn line_count(extra_count: usize) -> usize {
        let base = help_sections()
            .iter()
            .map(|(_, rows)| rows.len() + 2)
            .sum::<usize>();
        if extra_count > 0 {
            base + extra_count + 2
        } else {
            base
        }
    }

    pub fn modal_rect(frame_area: Rect) -> Rect {
        let w = ((frame_area.width as usize * 82) / 100)
            .clamp(44, 92)
            .min(frame_area.width.saturating_sub(2) as usize) as u16;
        let h = ((frame_area.height as usize * 80) / 100)
            .clamp(12, 30)
            .min(frame_area.height.saturating_sub(2) as usize) as u16;
        let x = frame_area.x + frame_area.width.saturating_sub(w) / 2;
        let y = frame_area.y + frame_area.height.saturating_sub(h) / 2;
        Rect::new(x, y, w, h)
    }
}

fn help_sections() -> &'static [(&'static str, &'static [(&'static str, &'static str)])] {
    &[
        (
            "Navigation & Scrolling",
            &[
                ("j / k, Down / Up", "Scroll line by line"),
                ("Ctrl+d / Ctrl+u", "Scroll half-page down / up"),
                ("PageDown / Space / PageUp", "Scroll full page down / up"),
                ("gg / Home, G / End", "Jump to top / bottom of page"),
                (
                    "h / l, Left / Right, 0",
                    "Pan wide code/tables horizontally; 0 resets",
                ),
                (
                    "o / Ctrl+l",
                    "Address Bar (URLs, files, search, or !gh/!cf/!w/!arxiv bangs)",
                ),
                (
                    ":",
                    "Command Palette (:open, :cdp, :images, :image-proto, :https-only, :blocker, :bidi)",
                ),
                (
                    "H / L (Alt+Left / Right)",
                    "Back / Forward in tab history (prefers cache)",
                ),
                ("r", "Reload current page (ETag / Last-Modified check)"),
            ],
        ),
        (
            "Links & Interactive Forms",
            &[
                (
                    "Tab / Shift+Tab",
                    "Cycle focused link (URL preview in status bar)",
                ),
                ("Enter / gf", "Follow focused link in current tab / new tab"),
                ("f / F", "Vimium link hints in current tab / new tab"),
                ("i / Ctrl+n / Ctrl+p", "Focus & cycle HTML form controls"),
                (
                    "Enter (on form control)",
                    "Edit text/password, toggle check/radio, or submit",
                ),
                ("Left / Right (on Select)", "Cycle dropdown select options"),
            ],
        ),
        (
            "Tabs, Outline, Search & Reader",
            &[
                (
                    "t / x (Ctrl+w) / u",
                    "New tab / close tab / reopen closed tab",
                ),
                (
                    "gt / ] and gT / [",
                    "Switch next / previous tab (Alt+1..9 direct)",
                ),
                ("b / Ctrl+o (go)", "Toggle / focus Heading Outline Pane"),
                (
                    "/ and n / N",
                    "Live in-page search and next / previous match",
                ),
                (
                    "R / v",
                    "Toggle reversible Reader Mode / View Source (HTML/XML)",
                ),
            ],
        ),
        (
            "Bookmarks, History, Themes & System",
            &[
                ("m", "Toggle bookmark on current page (★ in address bar)"),
                (
                    "B / gh (Ctrl+h)",
                    "Open fuzzy-filter Bookmarks / Global History modal",
                ),
                (
                    "|",
                    "Pipe active page text/Markdown into any CLI command -> new tab",
                ),
                (
                    "A",
                    "Save active page to Offline Reading Archive (about:saved)",
                ),
                ("I", "Toggle inline terminal images & load page images"),
                ("T", "Cycle color theme preset (default / dark / light)"),
                (
                    "gV / V",
                    "Auto-verify via Chromium CDP / open Verification modal",
                ),
                ("gc / gC", "Clear LRU HTTP cache / clear session cookies"),
                (
                    "S / gs / D",
                    "Export Markdown / Plain Text / Download link or page",
                ),
                (
                    "Mouse click / wheel",
                    "Click tabs, [< >], outline, links; scroll wheel",
                ),
                (
                    "y / Y / c (gy) / gv",
                    "Copy URL / focused link / nearest code block / Visual line yank",
                ),
                ("O (gx)", "Open current page or focused link externally"),
                (
                    "? / Esc / q (Ctrl+c)",
                    "Toggle help / clear focus / quit cleanly",
                ),
            ],
        ),
    ]
}

impl Widget for HelpModal<'_> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        let modal = Self::modal_rect(area);
        if modal.width < 20 || modal.height < 6 {
            return;
        }

        Clear.render(modal, buf);

        let block = Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(self.theme.border_active))
            .title(format!(" Keybindings & Help (theme: {}) ", self.theme.name));
        let inner = block.inner(modal);
        block.render(modal, buf);

        if inner.width == 0 || inner.height < 2 {
            return;
        }

        let sections = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Min(1), Constraint::Length(1)])
            .split(inner);

        let mut lines: Vec<Line<'_>> = Vec::new();
        for (heading, rows) in help_sections() {
            lines.push(Line::from(Span::styled(
                format!("── {heading} "),
                Style::default()
                    .fg(self.theme.accent)
                    .add_modifier(Modifier::BOLD),
            )));
            for (keys, desc) in *rows {
                lines.push(Line::from(vec![
                    Span::styled(
                        format!("  {keys:<28}"),
                        Style::default()
                            .fg(self.theme.code)
                            .add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(*desc, Style::default().fg(self.theme.fg)),
                ]));
            }
            lines.push(Line::default());
        }

        if !self.extra_bindings.is_empty() {
            lines.push(Line::from(Span::styled(
                "── Custom Keybinding Overrides (config.toml) ",
                Style::default()
                    .fg(self.theme.success)
                    .add_modifier(Modifier::BOLD),
            )));
            for (keys, desc) in self.extra_bindings {
                lines.push(Line::from(vec![
                    Span::styled(
                        format!("  {keys:<28}"),
                        Style::default()
                            .fg(self.theme.success)
                            .add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(*desc, Style::default().fg(self.theme.fg)),
                ]));
            }
            lines.push(Line::default());
        }

        let max_scroll = lines.len().saturating_sub(sections[0].height as usize);
        let clamped_scroll = self.scroll.min(max_scroll) as u16;

        Paragraph::new(lines)
            .scroll((clamped_scroll, 0))
            .render(sections[0], buf);

        let footer = Line::from(Span::styled(
            "j/k scroll | PageDown/PageUp page | Esc / ? / q close",
            Style::default().fg(self.theme.muted),
        ));
        Paragraph::new(footer).render(sections[1], buf);
    }
}

#[cfg(test)]
mod tests {
    use ratatui::{buffer::Buffer, layout::Rect, widgets::Widget};

    use super::HelpModal;
    use crate::theme::Theme;

    #[test]
    fn renders_help_modal_cleanly_at_various_scrolls() {
        let theme = Theme::default();
        let area = Rect::new(0, 0, 80, 24);
        let mut buf = Buffer::empty(area);
        HelpModal::new(0, &theme)
            .extra_bindings(&[("Q", "Custom quit override")])
            .render(area, &mut buf);

        let mut all_text = String::new();
        for y in 0..24 {
            for x in 0..80 {
                all_text.push_str(buf.cell((x, y)).unwrap().symbol());
            }
        }
        assert!(all_text.contains("Keybindings & Help"));
        assert!(all_text.contains("Navigation & Scrolling"));
    }
}
