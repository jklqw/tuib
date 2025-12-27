use browser_core::ImagePixels;
use ratatui::style::{Color, Modifier, Style};

use crate::{
    layout::{VirtualLine, VirtualSpan},
    theme::Theme,
};

/// Renders an [`ImagePixels`] buffer into Ratatui-native Unicode half-block (`▀`) rows,
/// packing 2 vertical pixels per terminal cell (`fg` = top pixel, `bg` = bottom pixel)
/// so images scroll, clip, and layer smoothly beneath modals and borders.
pub fn render_image_half_blocks(
    pixels: &ImagePixels,
    alt: &str,
    max_cols: usize,
    theme: &Theme,
) -> Vec<VirtualLine> {
    let mut rows = Vec::new();
    let w = pixels.width as usize;
    let h = pixels.height as usize;
    if w == 0 || h == 0 || max_cols < 4 {
        return rows;
    }

    let inner_cap = max_cols.saturating_sub(4).max(2);
    let draw_w = w.min(inner_cap);
    let border_style = Style::default().fg(theme.border);
    let caption = if alt.trim().is_empty() {
        format!(" image {}x{} ", pixels.width, pixels.height)
    } else {
        format!(" {alt} ({}x{}) ", pixels.width, pixels.height)
    };

    let mut top = VirtualLine::empty();
    top.push_span(VirtualSpan::new("┌─", border_style, None));
    top.push_span(VirtualSpan::new(
        caption,
        Style::default()
            .fg(theme.accent)
            .add_modifier(Modifier::ITALIC),
        None,
    ));
    rows.push(top);

    for y in (0..h).step_by(2) {
        let mut vline = VirtualLine {
            spans: Vec::new(),
            width: 0,
            scrollable_x: true,
        };
        vline.push_span(VirtualSpan::new("│ ", border_style, None));

        for col in 0..draw_w {
            let src_x = ((col * w) / draw_w).min(w - 1) as u32;
            let (tr, tg, tb) = pixels.pixel(src_x, y as u32);
            let style = if y + 1 < h {
                let (br, bg, bb) = pixels.pixel(src_x, (y + 1) as u32);
                Style::default()
                    .fg(Color::Rgb(tr, tg, tb))
                    .bg(Color::Rgb(br, bg, bb))
            } else {
                Style::default().fg(Color::Rgb(tr, tg, tb))
            };
            vline.push_span(VirtualSpan::new("▀", style, None));
        }

        rows.push(vline);
    }

    let mut bottom = VirtualLine::empty();
    bottom.push_span(VirtualSpan::new(
        format!("└{}", "─".repeat(draw_w.saturating_add(1))),
        border_style,
        None,
    ));
    rows.push(bottom);
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_half_block_rows_from_rgb_pixels() {
        let pixels = ImagePixels {
            width: 4,
            height: 4,
            rgb: vec![200u8; 4 * 4 * 3],
        };
        let theme = Theme::default();
        let lines = render_image_half_blocks(&pixels, "Diagram", 40, &theme);
        assert_eq!(lines.len(), 4);
        assert!(lines[0].plain_text().contains("Diagram (4x4)"));
        assert!(lines[1].plain_text().contains("▀▀▀▀"));
    }
}
