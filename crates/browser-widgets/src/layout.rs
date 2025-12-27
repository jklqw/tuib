use browser_core::{Block as DocBlock, Document, FormControlKind, FormField, InlineSpan};
use ratatui::style::{Modifier, Style};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::{
    bidi::apply_bidi_to_layout, image_render::render_image_half_blocks,
    syntax::highlight_code_line, theme::Theme,
};

/// A styled text fragment on a laid-out virtual terminal row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VirtualSpan {
    pub text: String,
    pub style: Style,
    pub link_id: Option<usize>,
    pub width: usize,
}

impl VirtualSpan {
    pub fn new(text: impl Into<String>, style: Style, link_id: Option<usize>) -> Self {
        let text = text.into();
        let width = UnicodeWidthStr::width(text.as_str());
        Self {
            text,
            style,
            link_id,
            width,
        }
    }
}

/// A single wrapped (or horizontally scrollable) row ready for viewport slicing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VirtualLine {
    pub spans: Vec<VirtualSpan>,
    pub width: usize,
    /// When `true` (e.g. code blocks or wide grid tables), horizontal panning shifts this row.
    pub scrollable_x: bool,
}

impl VirtualLine {
    pub fn empty() -> Self {
        Self::default()
    }

    pub fn push_span(&mut self, span: VirtualSpan) {
        if span.text.is_empty() {
            return;
        }
        self.width += span.width;
        if let Some(last) = self.spans.last_mut()
            && last.style == span.style
            && last.link_id == span.link_id
        {
            last.text.push_str(&span.text);
            last.width += span.width;
            return;
        }
        self.spans.push(span);
    }

    pub fn plain_text(&self) -> String {
        let mut out = String::new();
        for s in &self.spans {
            out.push_str(&s.text);
        }
        out
    }
}

/// Exact terminal-grid bounding span of a link on a laid-out virtual row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkSpan {
    pub link_id: usize,
    pub row: usize,
    pub col_start: usize,
    pub col_end: usize,
}

/// Maps a document heading to its starting virtual row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeadingRow {
    pub heading_index: usize,
    pub level: u8,
    pub row: usize,
    pub text: String,
    pub fragment: Option<String>,
}

/// Maps an HTML `id`/`name` fragment anchor to its starting virtual row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnchorRow {
    pub id: String,
    pub row: usize,
}

/// Maps an interactive HTML form control to its virtual row in the layout.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormControlRow {
    pub field_id: usize,
    pub row: usize,
}

/// Maps a yankable code or display-math block to its virtual row span.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct YankBlockRow {
    pub start_row: usize,
    pub end_row: usize,
    pub block_index: usize,
    pub label: String,
}

/// Width-specific layout computed lazily from a [`Document`] IR.
#[derive(Debug, Clone)]
pub struct DocumentLayout {
    pub width: u16,
    pub lines: Vec<VirtualLine>,
    pub links: Vec<LinkSpan>,
    pub headings: Vec<HeadingRow>,
    pub anchors: Vec<AnchorRow>,
    pub form_controls: Vec<FormControlRow>,
    pub yank_blocks: Vec<YankBlockRow>,
    pub max_scrollable_width: usize,
}

impl DocumentLayout {
    pub fn compute(document: &Document, width: u16) -> Self {
        Self::compute_with_theme(document, width, &Theme::default())
    }

    pub fn compute_with_theme(document: &Document, width: u16, theme: &Theme) -> Self {
        let effective_width = (width as usize).max(1);
        let mut builder = LayoutBuilder::new(effective_width, theme);
        let mut block_rows = Vec::with_capacity(document.blocks.len());
        let mut yank_blocks = Vec::new();

        for (block_index, block) in document.blocks.iter().enumerate() {
            let start_row = builder.lines.len();
            block_rows.push(start_row);
            builder.layout_block(block, &document.form_fields);
            let end_row = builder.lines.len().saturating_sub(1);

            match block {
                DocBlock::CodeBlock { lang, .. } if builder.lines.len() > start_row => {
                    let label = lang
                        .as_deref()
                        .filter(|s| !s.is_empty())
                        .map(|l| format!("{l} code block"))
                        .unwrap_or_else(|| "code block".to_string());
                    yank_blocks.push(YankBlockRow {
                        start_row,
                        end_row,
                        block_index,
                        label,
                    });
                }
                DocBlock::MathBlock { .. } if builder.lines.len() > start_row => {
                    yank_blocks.push(YankBlockRow {
                        start_row,
                        end_row,
                        block_index,
                        label: "math block".to_string(),
                    });
                }
                _ => {}
            }
        }

        // Remove trailing blank spacer row so scrolling to bottom ends flush with content.
        while builder
            .lines
            .last()
            .is_some_and(|line| line.spans.is_empty())
        {
            builder.lines.pop();
        }

        let max_row = builder.lines.len().saturating_sub(1);
        let headings = document
            .headings
            .iter()
            .enumerate()
            .map(|(idx, h)| HeadingRow {
                heading_index: idx,
                level: h.level,
                row: block_rows
                    .get(h.block_index)
                    .copied()
                    .unwrap_or(0)
                    .min(max_row),
                text: h.text.clone(),
                fragment: h.fragment.clone(),
            })
            .collect();

        let anchors = document
            .anchors
            .iter()
            .map(|a| AnchorRow {
                id: a.id.clone(),
                row: block_rows
                    .get(a.block_index)
                    .copied()
                    .unwrap_or(0)
                    .min(max_row),
            })
            .collect();

        if theme.bidi_shaping {
            apply_bidi_to_layout(&mut builder.lines, &mut builder.links, effective_width);
        }

        let max_scrollable_width = builder
            .lines
            .iter()
            .filter(|l| l.scrollable_x)
            .map(|l| l.width)
            .max()
            .unwrap_or(0);

        Self {
            width,
            lines: builder.lines,
            links: builder.links,
            headings,
            anchors,
            form_controls: builder.form_controls,
            yank_blocks,
            max_scrollable_width,
        }
    }

    pub fn line_count(&self) -> usize {
        self.lines.len()
    }

    pub fn max_scroll_y(&self, viewport_height: u16) -> usize {
        self.lines.len().saturating_sub(viewport_height as usize)
    }

    pub fn max_scroll_x(&self, viewport_width: u16) -> usize {
        self.max_scrollable_width
            .saturating_sub(viewport_width as usize)
    }

    pub fn row_for_anchor(&self, fragment: &str) -> Option<usize> {
        self.anchors
            .iter()
            .find(|a| a.id == fragment)
            .map(|a| a.row)
    }

    pub fn row_for_field(&self, field_id: usize) -> Option<usize> {
        self.form_controls
            .iter()
            .find(|fc| fc.field_id == field_id)
            .map(|fc| fc.row)
    }

    /// Returns the `link_id` covering terminal display column `col` on virtual `row`.
    pub fn link_at(&self, row: usize, col: usize) -> Option<usize> {
        self.links
            .iter()
            .find(|ls| ls.row == row && col >= ls.col_start && col < ls.col_end)
            .map(|ls| ls.link_id)
    }

    /// Returns the `field_id` rendered on virtual `row`, if any.
    pub fn field_at_row(&self, row: usize) -> Option<usize> {
        self.form_controls
            .iter()
            .find(|fc| fc.row == row)
            .map(|fc| fc.field_id)
    }

    pub fn visible_links(&self, scroll_y: usize, viewport_height: u16) -> Vec<&LinkSpan> {
        let end = scroll_y.saturating_add(viewport_height as usize);
        self.links
            .iter()
            .filter(|l| l.row >= scroll_y && l.row < end)
            .collect()
    }

    /// Finds the first code/math block overlapping the visible viewport, or the closest one
    /// to `scroll_y` when none are currently visible.
    pub fn nearest_yank_block(
        &self,
        scroll_y: usize,
        viewport_height: u16,
    ) -> Option<&YankBlockRow> {
        let vis_end = scroll_y.saturating_add(viewport_height.max(1) as usize);
        if let Some(visible) = self
            .yank_blocks
            .iter()
            .find(|b| b.end_row >= scroll_y && b.start_row < vis_end)
        {
            return Some(visible);
        }
        self.yank_blocks
            .iter()
            .min_by_key(|b| b.start_row.abs_diff(scroll_y))
    }

    /// Extracts plain text from an inclusive virtual row range `[start_row..=end_row]`.
    pub fn extract_plain_lines(&self, start_row: usize, end_row: usize) -> String {
        if self.lines.is_empty() {
            return String::new();
        }
        let lo = start_row.min(end_row).min(self.lines.len() - 1);
        let hi = start_row.max(end_row).min(self.lines.len() - 1);
        self.lines[lo..=hi]
            .iter()
            .map(VirtualLine::plain_text)
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Plain-text representation of all laid-out lines (used by `--dump-layout` and tests).
    pub fn dump_text(&self) -> String {
        let mut out = String::new();
        for (idx, line) in self.lines.iter().enumerate() {
            let marker = if line.scrollable_x && line.width > self.width as usize {
                " [>]"
            } else {
                ""
            };
            out.push_str(&format!("{idx:4} | {}{marker}\n", line.plain_text()));
        }
        out
    }
}

/// Caches the laid-out [`DocumentLayout`] keyed by `(doc_version, viewport_width)`
/// so rendering frames and scrolling never re-wrap the document unnecessarily.
#[derive(Debug)]
pub struct LayoutCache {
    doc_version: u64,
    width: u16,
    theme_version: u64,
    layout: DocumentLayout,
    recomputations: usize,
}

impl LayoutCache {
    pub fn new(doc_version: u64, width: u16, document: &Document) -> Self {
        Self::new_with_theme(doc_version, width, 0, document, &Theme::default())
    }

    pub fn new_with_theme(
        doc_version: u64,
        width: u16,
        theme_version: u64,
        document: &Document,
        theme: &Theme,
    ) -> Self {
        Self {
            doc_version,
            width,
            theme_version,
            layout: DocumentLayout::compute_with_theme(document, width, theme),
            recomputations: 1,
        }
    }

    pub fn get_or_update(
        &mut self,
        doc_version: u64,
        width: u16,
        document: &Document,
    ) -> &DocumentLayout {
        self.get_or_update_with_theme(
            doc_version,
            width,
            self.theme_version,
            document,
            &Theme::default(),
        )
    }

    pub fn get_or_update_with_theme(
        &mut self,
        doc_version: u64,
        width: u16,
        theme_version: u64,
        document: &Document,
        theme: &Theme,
    ) -> &DocumentLayout {
        if self.doc_version != doc_version
            || self.width != width
            || self.theme_version != theme_version
        {
            self.doc_version = doc_version;
            self.width = width;
            self.theme_version = theme_version;
            self.layout = DocumentLayout::compute_with_theme(document, width, theme);
            self.recomputations += 1;
        }
        &self.layout
    }

    pub fn current(&self) -> &DocumentLayout {
        &self.layout
    }

    pub fn recomputations(&self) -> usize {
        self.recomputations
    }
}

struct LayoutBuilder<'t> {
    width: usize,
    theme: &'t Theme,
    lines: Vec<VirtualLine>,
    links: Vec<LinkSpan>,
    form_controls: Vec<FormControlRow>,
}

impl<'t> LayoutBuilder<'t> {
    fn new(width: usize, theme: &'t Theme) -> Self {
        Self {
            width,
            theme,
            lines: Vec::new(),
            links: Vec::new(),
            form_controls: Vec::new(),
        }
    }

    fn layout_block(&mut self, block: &DocBlock, form_fields: &[FormField]) {
        match block {
            DocBlock::Heading { level, spans, .. } => {
                let color = match level {
                    1 => self.theme.heading_1,
                    2 => self.theme.heading_2,
                    3 => self.theme.heading_3,
                    _ => self.theme.accent,
                };
                let base_style = Style::default().fg(color).add_modifier(Modifier::BOLD);
                let marker = format!("{} ", "#".repeat((*level).clamp(1, 6) as usize));
                let cont_indent = " ".repeat(UnicodeWidthStr::width(marker.as_str()));

                let start_row = self.lines.len();
                let styled = spans
                    .iter()
                    .map(|s| {
                        let mut style = base_style;
                        if s.style.italic {
                            style = style.add_modifier(Modifier::ITALIC);
                        }
                        if s.link_id.is_some() {
                            style = style.add_modifier(Modifier::UNDERLINED);
                        }
                        StyledPiece {
                            text: s.text.as_str(),
                            style,
                            link_id: s.link_id,
                        }
                    })
                    .collect::<Vec<_>>();

                self.wrap_pieces(
                    &styled,
                    Prefix {
                        text: &marker,
                        style: base_style,
                    },
                    Prefix {
                        text: &cont_indent,
                        style: Style::default(),
                    },
                );

                if *level == 1 {
                    let heading_width = self.lines[start_row..]
                        .iter()
                        .map(|l| l.width)
                        .max()
                        .unwrap_or(0)
                        .clamp(4, self.width);
                    let mut underline = VirtualLine::empty();
                    underline.push_span(VirtualSpan::new(
                        "═".repeat(heading_width),
                        Style::default().fg(self.theme.border),
                        None,
                    ));
                    self.lines.push(underline);
                }

                self.push_blank_line();
            }
            DocBlock::Paragraph(spans) => {
                let styled = styled_pieces(spans, Style::default().fg(self.theme.fg), self.theme);
                self.wrap_pieces(&styled, Prefix::empty(), Prefix::empty());
                self.push_blank_line();
            }
            DocBlock::List { ordered, items } => {
                let max_marker_width = if *ordered {
                    format!("  {}. ", items.len()).len()
                } else {
                    4
                };
                let cont_indent = " ".repeat(max_marker_width);

                for (idx, item) in items.iter().enumerate() {
                    let marker = if *ordered {
                        format!(
                            "  {:>width$}. ",
                            idx + 1,
                            width = max_marker_width.saturating_sub(4)
                        )
                    } else {
                        "  • ".to_string()
                    };
                    let styled =
                        styled_pieces(item, Style::default().fg(self.theme.fg), self.theme);
                    self.wrap_pieces(
                        &styled,
                        Prefix {
                            text: &marker,
                            style: Style::default().fg(self.theme.warning),
                        },
                        Prefix {
                            text: &cont_indent,
                            style: Style::default(),
                        },
                    );
                }
                self.push_blank_line();
            }
            DocBlock::Quote(spans) => {
                let quote_base = Style::default()
                    .fg(self.theme.quote)
                    .add_modifier(Modifier::ITALIC);
                let styled = styled_pieces(spans, quote_base, self.theme);
                let bar = Prefix {
                    text: "│ ",
                    style: Style::default().fg(self.theme.border),
                };
                self.wrap_pieces(&styled, bar, bar);
                self.push_blank_line();
            }
            DocBlock::Image { url, alt, pixels } => {
                if let Some(px) = pixels {
                    let img_lines = render_image_half_blocks(px, alt, self.width, self.theme);
                    self.lines.extend(img_lines);
                } else {
                    let label = if alt.is_empty() {
                        "image"
                    } else {
                        alt.as_str()
                    };
                    let mut vline = VirtualLine::empty();
                    vline.push_span(VirtualSpan::new(
                        format!("  [img: {label}] "),
                        Style::default()
                            .fg(self.theme.accent)
                            .add_modifier(Modifier::ITALIC),
                        None,
                    ));
                    vline.push_span(VirtualSpan::new(
                        format!("({url} — press I to load images)"),
                        Style::default().fg(self.theme.muted),
                        None,
                    ));
                    self.lines.push(vline);
                }
                self.push_blank_line();
            }
            DocBlock::MathBlock { rendered, .. } => {
                let border_style = Style::default().fg(self.theme.accent);
                let math_style = Style::default()
                    .fg(self.theme.heading_3)
                    .add_modifier(Modifier::BOLD);
                for math_line in rendered.lines() {
                    let mut vline = VirtualLine {
                        spans: Vec::new(),
                        width: 0,
                        scrollable_x: true,
                    };
                    vline.push_span(VirtualSpan::new("  ║  ", border_style, None));
                    vline.push_span(VirtualSpan::new(math_line, math_style, None));
                    self.lines.push(vline);
                }
                self.push_blank_line();
            }
            DocBlock::CodeBlock { lang, content } => {
                let border_style = Style::default().fg(self.theme.border);

                let label = lang
                    .as_deref()
                    .filter(|s| !s.is_empty())
                    .map(|l| format!(" {l} "))
                    .unwrap_or_default();
                let top_fill = self
                    .width
                    .saturating_sub(2 + UnicodeWidthStr::width(label.as_str()));
                let mut top = VirtualLine::empty();
                top.push_span(VirtualSpan::new(
                    format!("┌─{label}{}", "─".repeat(top_fill)),
                    border_style,
                    None,
                ));
                self.lines.push(top);

                for raw_line in content.lines() {
                    let mut vline = VirtualLine {
                        spans: Vec::new(),
                        width: 0,
                        scrollable_x: true,
                    };
                    vline.push_span(VirtualSpan::new("│ ", border_style, None));
                    for tok in highlight_code_line(raw_line, lang.as_deref(), self.theme) {
                        vline.push_span(tok);
                    }
                    self.lines.push(vline);
                }

                let bottom_fill = self.width.saturating_sub(1);
                let mut bottom = VirtualLine::empty();
                bottom.push_span(VirtualSpan::new(
                    format!("└{}", "─".repeat(bottom_fill)),
                    border_style,
                    None,
                ));
                self.lines.push(bottom);
                self.push_blank_line();
            }
            DocBlock::Table { headers, rows } => {
                self.layout_table(headers, rows);
                self.push_blank_line();
            }
            DocBlock::NavBar(items) => {
                self.layout_navbar(items);
            }
            DocBlock::FormControl { field_id } => {
                if let Some(field) = form_fields.get(*field_id) {
                    self.layout_form_control(field);
                }
            }
            DocBlock::Rule => {
                let mut line = VirtualLine::empty();
                line.push_span(VirtualSpan::new(
                    "─".repeat(self.width),
                    Style::default().fg(self.theme.border),
                    None,
                ));
                self.lines.push(line);
                self.push_blank_line();
            }
        }
    }

    fn layout_navbar(&mut self, items: &[Vec<InlineSpan>]) {
        if items.is_empty() {
            return;
        }
        let sep_style = Style::default().fg(self.theme.muted);
        let mut pieces: Vec<StyledPiece<'_>> = Vec::new();
        for (idx, item) in items.iter().enumerate() {
            if item.is_empty() {
                continue;
            }
            if idx > 0 && !pieces.is_empty() {
                pieces.push(StyledPiece {
                    text: " · ",
                    style: sep_style,
                    link_id: None,
                });
            }
            pieces.extend(styled_pieces(
                item,
                Style::default().fg(self.theme.fg),
                self.theme,
            ));
        }

        self.wrap_pieces(
            &pieces,
            Prefix {
                text: "  ",
                style: Style::default(),
            },
            Prefix {
                text: "  ",
                style: Style::default(),
            },
        );
        self.push_blank_line();
    }

    fn layout_form_control(&mut self, field: &FormField) {
        let row_idx = self.lines.len();
        let label_style = Style::default()
            .fg(self.theme.accent)
            .add_modifier(Modifier::BOLD);
        let box_style = Style::default().fg(self.theme.fg);
        let placeholder_style = Style::default()
            .fg(self.theme.muted)
            .add_modifier(Modifier::ITALIC);
        let accent_style = Style::default()
            .fg(self.theme.warning)
            .add_modifier(Modifier::BOLD);

        let mut line = VirtualLine::empty();
        line.push_span(VirtualSpan::new("  ", Style::default(), None));

        match &field.kind {
            FormControlKind::Text { value, placeholder } => {
                let lbl = format!("{}: ", field.display_label());
                line.push_span(VirtualSpan::new(lbl, label_style, None));
                let box_w = self.width.saturating_sub(line.width + 4).clamp(10, 36);
                line.push_span(VirtualSpan::new("[ ", accent_style, None));
                if value.is_empty() && !placeholder.is_empty() {
                    let shown = truncate_to_width(placeholder, box_w);
                    let pad = box_w.saturating_sub(UnicodeWidthStr::width(shown.as_str()));
                    line.push_span(VirtualSpan::new(shown, placeholder_style, None));
                    if pad > 0 {
                        line.push_span(VirtualSpan::new(" ".repeat(pad), box_style, None));
                    }
                } else {
                    let shown = tail_to_width(value, box_w);
                    let pad = box_w.saturating_sub(UnicodeWidthStr::width(shown.as_str()));
                    line.push_span(VirtualSpan::new(shown, box_style, None));
                    if pad > 0 {
                        line.push_span(VirtualSpan::new(
                            "_".repeat(pad),
                            Style::default().fg(self.theme.border),
                            None,
                        ));
                    }
                }
                line.push_span(VirtualSpan::new(" ]", accent_style, None));
            }
            FormControlKind::Password { value, placeholder } => {
                let lbl = format!("{}: ", field.display_label());
                line.push_span(VirtualSpan::new(lbl, label_style, None));
                let box_w = self.width.saturating_sub(line.width + 4).clamp(10, 36);
                line.push_span(VirtualSpan::new("[ ", accent_style, None));
                if value.is_empty() && !placeholder.is_empty() {
                    let shown = truncate_to_width(placeholder, box_w);
                    let pad = box_w.saturating_sub(UnicodeWidthStr::width(shown.as_str()));
                    line.push_span(VirtualSpan::new(shown, placeholder_style, None));
                    if pad > 0 {
                        line.push_span(VirtualSpan::new(" ".repeat(pad), box_style, None));
                    }
                } else {
                    // Always mask password characters with bullets; never expose plaintext.
                    let mask_len = value.chars().count().min(box_w);
                    let masked = "•".repeat(mask_len);
                    let pad = box_w.saturating_sub(mask_len);
                    line.push_span(VirtualSpan::new(masked, box_style, None));
                    if pad > 0 {
                        line.push_span(VirtualSpan::new(
                            "_".repeat(pad),
                            Style::default().fg(self.theme.border),
                            None,
                        ));
                    }
                }
                line.push_span(VirtualSpan::new(" ]", accent_style, None));
            }
            FormControlKind::Checkbox { checked, .. } => {
                let glyph = if *checked { "[x] " } else { "[ ] " };
                line.push_span(VirtualSpan::new(glyph, accent_style, None));
                line.push_span(VirtualSpan::new(field.display_label(), box_style, None));
            }
            FormControlKind::Radio { checked, .. } => {
                let glyph = if *checked { "(•) " } else { "( ) " };
                line.push_span(VirtualSpan::new(glyph, accent_style, None));
                line.push_span(VirtualSpan::new(field.display_label(), box_style, None));
            }
            FormControlKind::Select { options, selected } => {
                let lbl = format!("{}: ", field.display_label());
                line.push_span(VirtualSpan::new(lbl, label_style, None));
                let current = options
                    .get(*selected)
                    .map(|o| o.label.as_str())
                    .unwrap_or("(none)");
                line.push_span(VirtualSpan::new(
                    format!("< {current} >"),
                    accent_style,
                    None,
                ));
            }
            FormControlKind::Submit { label, .. } => {
                line.push_span(VirtualSpan::new(
                    format!("[ {label} ]"),
                    Style::default()
                        .fg(self.theme.accent_fg)
                        .bg(self.theme.success)
                        .add_modifier(Modifier::BOLD),
                    None,
                ));
            }
            FormControlKind::Hidden { .. } => return,
        }

        self.form_controls.push(FormControlRow {
            field_id: field.id,
            row: row_idx,
        });
        self.lines.push(line);
        self.push_blank_line();
    }

    fn layout_table(&mut self, headers: &[Vec<InlineSpan>], rows: &[Vec<Vec<InlineSpan>>]) {
        let col_count = rows
            .iter()
            .map(Vec::len)
            .max()
            .unwrap_or(0)
            .max(headers.len());
        if col_count == 0 {
            return;
        }

        // Compute natural display widths per column.
        let mut natural = vec![3usize; col_count];
        for (i, cell) in headers.iter().enumerate() {
            natural[i] = natural[i].max(spans_display_width(cell));
        }
        for row in rows {
            for (i, cell) in row.iter().enumerate() {
                natural[i] = natural[i].max(spans_display_width(cell));
            }
        }

        let sep_overhead = 2 + col_count.saturating_sub(1) * 3; // leading "  " + " │ " between cols
        let min_col = 4usize;
        let min_grid_width = sep_overhead + col_count * min_col;

        // Fall back to stacked cards only on very narrow viewports (< 36 cols or extreme column counts).
        if (self.width < 36 && min_grid_width > self.width) || col_count > 10 {
            self.layout_table_stacked(headers, rows, col_count);
            return;
        }

        // Fit column widths to viewport when possible; allow modest horizontal panning (up to 160 cols)
        // for multi-column tables like Codeforces problemsets so columns stay readable and aligned.
        let grid_budget = self.width.max(min_grid_width.min(160));
        let available_for_cols = grid_budget.saturating_sub(sep_overhead);
        let capped_natural: Vec<usize> = natural.iter().map(|&w| w.min(48)).collect();
        let natural_sum: usize = capped_natural.iter().sum();
        let col_widths: Vec<usize> = if natural_sum <= available_for_cols {
            capped_natural
        } else {
            let mut widths = vec![min_col; col_count];
            let extra_pool = available_for_cols.saturating_sub(col_count * min_col);
            let demand: Vec<usize> = capped_natural
                .iter()
                .map(|&w| w.saturating_sub(min_col))
                .collect();
            let total_demand: usize = demand.iter().sum();
            for (width, &col_demand) in widths.iter_mut().zip(&demand) {
                if let Some(share) = (col_demand * extra_pool).checked_div(total_demand) {
                    *width += share;
                }
            }
            widths
        };

        let border_style = Style::default().fg(self.theme.border);
        let header_style = Style::default()
            .fg(self.theme.accent)
            .add_modifier(Modifier::BOLD);

        if !headers.is_empty() {
            self.push_table_grid_row(headers, &col_widths, Some(header_style));
            let rule = col_widths
                .iter()
                .map(|&w| "─".repeat(w))
                .collect::<Vec<_>>()
                .join("─┼─");
            let mut sep_line = VirtualLine {
                spans: Vec::new(),
                width: 0,
                scrollable_x: true,
            };
            sep_line.push_span(VirtualSpan::new(format!("  {rule}"), border_style, None));
            self.lines.push(sep_line);
        }

        for row in rows {
            self.push_table_grid_row(row, &col_widths, None);
        }
    }

    fn push_table_grid_row(
        &mut self,
        cells: &[Vec<InlineSpan>],
        col_widths: &[usize],
        override_style: Option<Style>,
    ) {
        let row_idx = self.lines.len();
        let border_style = Style::default().fg(self.theme.border);
        let mut line = VirtualLine {
            spans: Vec::new(),
            width: 0,
            scrollable_x: true,
        };
        line.push_span(VirtualSpan::new("  ", Style::default(), None));

        for (col, &col_width) in col_widths.iter().enumerate() {
            if col > 0 {
                line.push_span(VirtualSpan::new(" │ ", border_style, None));
            }
            let cell = cells.get(col).map(Vec::as_slice).unwrap_or(&[]);
            let cell_start = line.width;
            let mut used = 0usize;

            for span in cell {
                if used >= col_width {
                    break;
                }
                let style = override_style
                    .map(|base| {
                        if span.link_id.is_some() {
                            base.add_modifier(Modifier::UNDERLINED)
                        } else {
                            base
                        }
                    })
                    .unwrap_or_else(|| {
                        resolve_span_style(span, Style::default().fg(self.theme.fg), self.theme)
                    });

                let remaining = col_width.saturating_sub(used);
                let span_w = UnicodeWidthStr::width(span.text.as_str());
                let piece = if span_w <= remaining {
                    span.text.clone()
                } else {
                    truncate_to_width(&span.text, remaining)
                };

                let piece_start = line.width;
                let vspan = VirtualSpan::new(piece, style, span.link_id);
                let piece_w = vspan.width;
                line.push_span(vspan);
                if let Some(link_id) = span.link_id {
                    self.record_link(link_id, row_idx, piece_start, piece_start + piece_w);
                }
                used += piece_w;
            }

            let filled = line.width.saturating_sub(cell_start);
            if filled < col_width {
                line.push_span(VirtualSpan::new(
                    " ".repeat(col_width - filled),
                    Style::default(),
                    None,
                ));
            }
        }

        self.lines.push(line);
    }

    fn layout_table_stacked(
        &mut self,
        headers: &[Vec<InlineSpan>],
        rows: &[Vec<Vec<InlineSpan>>],
        col_count: usize,
    ) {
        let header_labels: Vec<String> = (0..col_count)
            .map(|i| {
                headers
                    .get(i)
                    .map(|h| browser_core::document::flatten_spans(h))
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| format!("Col {}", i + 1))
            })
            .collect();

        let divider_width = self.width.min(24);
        for (row_i, row) in rows.iter().enumerate() {
            if row_i > 0 {
                let mut sep = VirtualLine::empty();
                sep.push_span(VirtualSpan::new(
                    format!("  {}", "┄".repeat(divider_width.saturating_sub(2))),
                    Style::default().fg(self.theme.border),
                    None,
                ));
                self.lines.push(sep);
            }

            for (col_i, label) in header_labels.iter().enumerate() {
                let cell = row.get(col_i).map(Vec::as_slice).unwrap_or(&[]);
                if cell.is_empty() {
                    continue;
                }
                let prefix_str = format!("  {label}: ");
                let mut pieces = vec![StyledPiece {
                    text: &prefix_str,
                    style: Style::default()
                        .fg(self.theme.accent)
                        .add_modifier(Modifier::BOLD),
                    link_id: None,
                }];
                pieces.extend(styled_pieces(
                    cell,
                    Style::default().fg(self.theme.fg),
                    self.theme,
                ));

                self.wrap_pieces(
                    &pieces,
                    Prefix::empty(),
                    Prefix {
                        text: "    ",
                        style: Style::default(),
                    },
                );
            }
        }
    }

    fn push_blank_line(&mut self) {
        if self.lines.last().is_some_and(|l| !l.spans.is_empty()) {
            self.lines.push(VirtualLine::empty());
        }
    }

    fn record_link(&mut self, link_id: usize, row: usize, col_start: usize, col_end: usize) {
        if col_start >= col_end {
            return;
        }
        if let Some(last) = self.links.last_mut()
            && last.link_id == link_id
            && last.row == row
            && last.col_end == col_start
        {
            last.col_end = col_end;
            return;
        }
        self.links.push(LinkSpan {
            link_id,
            row,
            col_start,
            col_end,
        });
    }

    fn wrap_pieces(
        &mut self,
        pieces: &[StyledPiece<'_>],
        first_prefix: Prefix<'_>,
        cont_prefix: Prefix<'_>,
    ) {
        if pieces.is_empty() {
            return;
        }

        let mut row_idx = self.lines.len();
        let mut current = VirtualLine::empty();
        if !first_prefix.text.is_empty() {
            current.push_span(VirtualSpan::new(
                first_prefix.text,
                first_prefix.style,
                None,
            ));
        }
        let mut line_has_content = false;

        let tokens = tokenize_pieces(pieces);

        for token in tokens {
            if token.is_space {
                // Skip leading spaces on a newly wrapped line.
                if !line_has_content {
                    continue;
                }
                if current.width + token.width <= self.width {
                    let start_col = current.width;
                    current.push_span(VirtualSpan::new(token.text, token.style, token.link_id));
                    if let Some(link_id) = token.link_id {
                        self.record_link(link_id, row_idx, start_col, current.width);
                    }
                } else {
                    // Space pushed past the right margin triggers a clean wrap without emitting trailing whitespace.
                    self.lines.push(current);
                    row_idx = self.lines.len();
                    current = VirtualLine::empty();
                    if !cont_prefix.text.is_empty() {
                        current.push_span(VirtualSpan::new(
                            cont_prefix.text,
                            cont_prefix.style,
                            None,
                        ));
                    }
                    line_has_content = false;
                }
                continue;
            }

            // Non-whitespace token: wrap to next line if it doesn't fit on the current one.
            if line_has_content && current.width + token.width > self.width {
                self.lines.push(current);
                row_idx = self.lines.len();
                current = VirtualLine::empty();
                if !cont_prefix.text.is_empty() {
                    current.push_span(VirtualSpan::new(cont_prefix.text, cont_prefix.style, None));
                }
                line_has_content = false;
            }

            // Fits cleanly on current line.
            if current.width + token.width <= self.width {
                let start_col = current.width;
                current.push_span(VirtualSpan::new(token.text, token.style, token.link_id));
                if let Some(link_id) = token.link_id {
                    self.record_link(link_id, row_idx, start_col, current.width);
                }
                line_has_content = true;
                continue;
            }

            // Overlong unbreakable token (long URL, CJK run, or very narrow viewport):
            // split by grapheme/char respecting exact display cell width.
            let mut chunk = String::new();
            let mut chunk_w = 0usize;

            for ch in token.text.chars() {
                let ch_w = UnicodeWidthChar::width(ch).unwrap_or(0);
                let avail = self.width.saturating_sub(current.width);

                if chunk_w + ch_w > avail && (!chunk.is_empty() || line_has_content) {
                    if !chunk.is_empty() {
                        let start_col = current.width;
                        current.push_span(VirtualSpan::new(
                            std::mem::take(&mut chunk),
                            token.style,
                            token.link_id,
                        ));
                        if let Some(link_id) = token.link_id {
                            self.record_link(link_id, row_idx, start_col, current.width);
                        }
                        chunk_w = 0;
                    }
                    self.lines.push(current);
                    row_idx = self.lines.len();
                    current = VirtualLine::empty();
                    if !cont_prefix.text.is_empty() {
                        current.push_span(VirtualSpan::new(
                            cont_prefix.text,
                            cont_prefix.style,
                            None,
                        ));
                    }
                }

                chunk.push(ch);
                chunk_w += ch_w;
                line_has_content = true;
            }

            if !chunk.is_empty() {
                let start_col = current.width;
                current.push_span(VirtualSpan::new(chunk, token.style, token.link_id));
                if let Some(link_id) = token.link_id {
                    self.record_link(link_id, row_idx, start_col, current.width);
                }
            }
        }

        if line_has_content || !current.spans.is_empty() {
            self.lines.push(current);
        }
    }
}

#[derive(Clone, Copy)]
struct Prefix<'a> {
    text: &'a str,
    style: Style,
}

impl<'a> Prefix<'a> {
    fn empty() -> Self {
        Self {
            text: "",
            style: Style::default(),
        }
    }
}

struct StyledPiece<'a> {
    text: &'a str,
    style: Style,
    link_id: Option<usize>,
}

struct Token<'a> {
    text: &'a str,
    style: Style,
    link_id: Option<usize>,
    width: usize,
    is_space: bool,
}

fn tokenize_pieces<'a>(pieces: &[StyledPiece<'a>]) -> Vec<Token<'a>> {
    let mut tokens = Vec::new();
    for piece in pieces {
        let mut start = 0usize;
        let mut in_space: Option<bool> = None;

        for (idx, ch) in piece.text.char_indices() {
            let is_ws = ch.is_whitespace();
            match in_space {
                None => {
                    start = idx;
                    in_space = Some(is_ws);
                }
                Some(prev) if prev != is_ws => {
                    let slice = &piece.text[start..idx];
                    tokens.push(Token {
                        text: slice,
                        style: piece.style,
                        link_id: piece.link_id,
                        width: UnicodeWidthStr::width(slice),
                        is_space: prev,
                    });
                    start = idx;
                    in_space = Some(is_ws);
                }
                _ => {}
            }
        }

        if let Some(prev) = in_space {
            let slice = &piece.text[start..];
            tokens.push(Token {
                text: slice,
                style: piece.style,
                link_id: piece.link_id,
                width: UnicodeWidthStr::width(slice),
                is_space: prev,
            });
        }
    }
    tokens
}

fn styled_pieces<'a>(spans: &'a [InlineSpan], base: Style, theme: &Theme) -> Vec<StyledPiece<'a>> {
    spans
        .iter()
        .map(|s| StyledPiece {
            text: s.text.as_str(),
            style: resolve_span_style(s, base, theme),
            link_id: s.link_id,
        })
        .collect()
}

fn resolve_span_style(span: &InlineSpan, base: Style, theme: &Theme) -> Style {
    let mut style = base;
    if span.style.bold {
        style = style.add_modifier(Modifier::BOLD);
    }
    if span.style.italic {
        style = style.add_modifier(Modifier::ITALIC);
    }
    if span.style.code {
        style = style.fg(theme.code);
    }
    if span.style.math {
        style = style.fg(theme.heading_3);
    }
    if span.link_id.is_some() {
        style = style.fg(theme.link).add_modifier(Modifier::UNDERLINED);
    }
    style
}

fn spans_display_width(spans: &[InlineSpan]) -> usize {
    spans
        .iter()
        .map(|s| UnicodeWidthStr::width(s.text.as_str()))
        .sum()
}

fn truncate_to_width(text: &str, max_width: usize) -> String {
    if max_width == 0 {
        return String::new();
    }
    if UnicodeWidthStr::width(text) <= max_width {
        return text.to_string();
    }
    let ellipsis = "…";
    let ellipsis_w = UnicodeWidthStr::width(ellipsis);
    if max_width <= ellipsis_w {
        return ellipsis.to_string();
    }
    let budget = max_width - ellipsis_w;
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
    out.push_str(ellipsis);
    out
}

fn tail_to_width(text: &str, max_width: usize) -> String {
    if max_width == 0 || UnicodeWidthStr::width(text) <= max_width {
        return text.to_string();
    }
    let mut rev_chars = Vec::new();
    let mut w = 0usize;
    for ch in text.chars().rev() {
        let cw = UnicodeWidthChar::width(ch).unwrap_or(0);
        if w + cw > max_width {
            break;
        }
        rev_chars.push(ch);
        w += cw;
    }
    rev_chars.into_iter().rev().collect()
}

#[cfg(test)]
mod tests {
    use browser_core::{Anchor, Block, Document, Heading, InlineSpan, Link, SpanStyle};
    use unicode_width::UnicodeWidthStr;
    use url::Url;

    use super::{DocumentLayout, LayoutCache};

    #[test]
    fn wraps_unicode_and_cjk_without_exceeding_viewport_width() {
        let doc = Document {
            url: None,
            title: "Unicode".to_string(),
            blocks: vec![Block::Paragraph(vec![InlineSpan::plain(
                "日本語のテキストと English words が混在する長い文章を正しく折り返します。",
            )])],
            links: Vec::new(),
            headings: Vec::new(),
            anchors: Vec::new(),
            forms: Vec::new(),
            form_fields: Vec::new(),
            source_html: None,
        };

        let layout = DocumentLayout::compute(&doc, 20);
        assert!(layout.lines.len() >= 3);
        for line in &layout.lines {
            assert!(
                line.width <= 20,
                "line exceeded width 20: '{}' (width={})",
                line.plain_text(),
                line.width
            );
            assert_eq!(
                line.width,
                UnicodeWidthStr::width(line.plain_text().as_str())
            );
        }
    }

    #[test]
    fn tracks_link_bounding_spans_across_wrapped_lines() {
        let doc = Document {
            url: None,
            title: "Links".to_string(),
            blocks: vec![Block::Paragraph(vec![
                InlineSpan::plain("Read "),
                InlineSpan {
                    text: "the complete Rust documentation guide".to_string(),
                    style: SpanStyle::default(),
                    link_id: Some(0),
                },
                InlineSpan::plain(" today."),
            ])],
            links: vec![Link {
                id: 0,
                href: Url::parse("https://doc.rust-lang.org/").unwrap(),
                text: "the complete Rust documentation guide".to_string(),
            }],
            headings: Vec::new(),
            anchors: Vec::new(),
            forms: Vec::new(),
            form_fields: Vec::new(),
            source_html: None,
        };

        let layout = DocumentLayout::compute(&doc, 18);
        assert!(layout.links.len() >= 2, "expected wrapped link spans");
        for ls in &layout.links {
            assert_eq!(ls.link_id, 0);
            assert!(ls.col_start < ls.col_end);
            assert!(ls.col_end <= 18);
        }
    }

    #[test]
    fn maps_headings_and_anchors_to_exact_rows() {
        let doc = Document {
            url: None,
            title: "Outline".to_string(),
            blocks: vec![
                Block::Heading {
                    level: 1,
                    spans: vec![InlineSpan::plain("Intro")],
                    fragment: Some("intro".to_string()),
                },
                Block::Paragraph(vec![InlineSpan::plain("Body paragraph text.")]),
                Block::Heading {
                    level: 2,
                    spans: vec![InlineSpan::plain("Details")],
                    fragment: Some("details".to_string()),
                },
            ],
            links: Vec::new(),
            headings: vec![
                Heading {
                    level: 1,
                    text: "Intro".to_string(),
                    block_index: 0,
                    fragment: Some("intro".to_string()),
                },
                Heading {
                    level: 2,
                    text: "Details".to_string(),
                    block_index: 2,
                    fragment: Some("details".to_string()),
                },
            ],
            anchors: vec![
                Anchor {
                    id: "intro".to_string(),
                    block_index: 0,
                },
                Anchor {
                    id: "details".to_string(),
                    block_index: 2,
                },
            ],
            forms: Vec::new(),
            form_fields: Vec::new(),
            source_html: None,
        };

        let layout = DocumentLayout::compute(&doc, 40);
        assert_eq!(layout.headings[0].row, 0);
        let details_row = layout.row_for_anchor("details").unwrap();
        assert_eq!(details_row, layout.headings[1].row);
        assert!(layout.lines[details_row].plain_text().contains("Details"));
    }

    #[test]
    fn wide_tables_fall_back_to_stacked_cards_on_narrow_viewports() {
        let doc = Document {
            url: None,
            title: "Table".to_string(),
            blocks: vec![Block::Table {
                headers: vec![
                    vec![InlineSpan::plain("Name")],
                    vec![InlineSpan::plain("Role")],
                    vec![InlineSpan::plain("Language")],
                    vec![InlineSpan::plain("License")],
                ],
                rows: vec![vec![
                    vec![InlineSpan::plain("tui-browser")],
                    vec![InlineSpan::plain("Terminal Browser")],
                    vec![InlineSpan::plain("Rust")],
                    vec![InlineSpan::plain("MIT")],
                ]],
            }],
            links: Vec::new(),
            headings: Vec::new(),
            anchors: Vec::new(),
            forms: Vec::new(),
            form_fields: Vec::new(),
            source_html: None,
        };

        // 4 columns require at least 2 + 3*3 + 4*6 = 35 cols for grid mode; width 24 triggers stacked cards.
        let narrow = DocumentLayout::compute(&doc, 24);
        let text = narrow.dump_text();
        assert!(text.contains("Name: tui-browser"));
        assert!(text.contains("License: MIT"));
        for line in &narrow.lines {
            assert!(line.width <= 24);
        }

        // At width 80 it renders as a clean horizontal grid with column dividers.
        let wide = DocumentLayout::compute(&doc, 80);
        assert!(wide.dump_text().contains(" │ "));
    }

    #[test]
    fn code_blocks_stay_unwrapped_for_horizontal_panning() {
        let long_code = "let x = \"0123456789_0123456789_0123456789_0123456789\";";
        let doc = Document {
            url: None,
            title: "Code".to_string(),
            blocks: vec![Block::CodeBlock {
                lang: Some("rust".to_string()),
                content: long_code.to_string(),
            }],
            links: Vec::new(),
            headings: Vec::new(),
            anchors: Vec::new(),
            forms: Vec::new(),
            form_fields: Vec::new(),
            source_html: None,
        };

        let layout = DocumentLayout::compute(&doc, 24);
        assert!(layout.max_scroll_x(24) > 0);
        assert!(
            layout
                .lines
                .iter()
                .any(|l| l.scrollable_x && l.plain_text().contains(long_code))
        );
    }

    #[test]
    fn layout_cache_reuses_same_version_and_width() {
        let doc = Document::welcome();
        let mut cache = LayoutCache::new(1, 80, &doc);
        assert_eq!(cache.recomputations(), 1);

        let _ = cache.get_or_update(1, 80, &doc);
        assert_eq!(cache.recomputations(), 1);

        let _ = cache.get_or_update(1, 60, &doc);
        assert_eq!(cache.recomputations(), 2);

        let _ = cache.get_or_update(2, 60, &doc);
        assert_eq!(cache.recomputations(), 3);
    }

    #[test]
    fn masks_password_form_fields_and_tracks_control_rows() {
        use browser_core::{Form, FormControlKind, FormField, FormMethod};

        let doc = Document {
            url: None,
            title: "Login".to_string(),
            blocks: vec![Block::FormControl { field_id: 0 }],
            links: Vec::new(),
            headings: Vec::new(),
            anchors: Vec::new(),
            forms: vec![Form {
                id: 0,
                action: Url::parse("https://example.com/login").unwrap(),
                method: FormMethod::Post,
            }],
            form_fields: vec![FormField {
                id: 0,
                form_id: 0,
                name: "pw".to_string(),
                label: "Password".to_string(),
                kind: FormControlKind::Password {
                    value: "supersecret".to_string(),
                    placeholder: String::new(),
                },
            }],
            source_html: None,
        };

        let layout = DocumentLayout::compute(&doc, 60);
        let rendered = layout.dump_text();
        assert!(
            !rendered.contains("supersecret"),
            "password leaked in layout!"
        );
        assert!(rendered.contains("•••••••••••"));
        assert_eq!(layout.row_for_field(0), Some(0));
    }

    #[test]
    fn hit_tests_links_and_fields_and_applies_light_theme() {
        use crate::theme::{Theme, ThemePreset};
        use browser_core::{Form, FormControlKind, FormField, FormMethod};

        let doc = Document {
            url: None,
            title: "HitTest".to_string(),
            blocks: vec![
                Block::Paragraph(vec![InlineSpan::plain("Go "), InlineSpan::link("Home", 0)]),
                Block::FormControl { field_id: 0 },
            ],
            links: vec![Link {
                id: 0,
                href: Url::parse("https://example.com/").unwrap(),
                text: "Home".to_string(),
            }],
            headings: Vec::new(),
            anchors: Vec::new(),
            forms: vec![Form {
                id: 0,
                action: Url::parse("https://example.com/").unwrap(),
                method: FormMethod::Get,
            }],
            form_fields: vec![FormField {
                id: 0,
                form_id: 0,
                name: "q".to_string(),
                label: "Search".to_string(),
                kind: FormControlKind::Text {
                    value: String::new(),
                    placeholder: "query".to_string(),
                },
            }],
            source_html: None,
        };

        let light = Theme::from_preset(ThemePreset::Light);
        let layout = DocumentLayout::compute_with_theme(&doc, 40, &light);
        assert_eq!(layout.link_at(0, 0), None);
        assert_eq!(layout.link_at(0, 3), Some(0));
        assert_eq!(layout.link_at(0, 6), Some(0));
        assert_eq!(layout.link_at(0, 7), None);

        let field_row = layout.row_for_field(0).unwrap();
        assert_eq!(layout.field_at_row(field_row), Some(0));
        let link_span = layout.lines[0]
            .spans
            .iter()
            .find(|s| s.link_id == Some(0))
            .unwrap();
        assert_eq!(link_span.style.fg, Some(light.link));
    }

    #[test]
    fn navbar_renders_links_horizontally_with_accurate_hit_testing() {
        let doc = Document {
            url: None,
            title: "Nav".to_string(),
            blocks: vec![Block::NavBar(vec![
                vec![InlineSpan::link("Home", 0)],
                vec![InlineSpan::link("Contests", 1)],
                vec![InlineSpan::link("Problemset", 2)],
            ])],
            links: vec![
                Link {
                    id: 0,
                    href: Url::parse("https://codeforces.com/").unwrap(),
                    text: "Home".to_string(),
                },
                Link {
                    id: 1,
                    href: Url::parse("https://codeforces.com/contests").unwrap(),
                    text: "Contests".to_string(),
                },
                Link {
                    id: 2,
                    href: Url::parse("https://codeforces.com/problemset").unwrap(),
                    text: "Problemset".to_string(),
                },
            ],
            headings: Vec::new(),
            anchors: Vec::new(),
            forms: Vec::new(),
            form_fields: Vec::new(),
            source_html: None,
        };

        let layout = DocumentLayout::compute(&doc, 60);
        // All 3 links fit on a single horizontal row (row 0)!
        assert_eq!(layout.lines.len(), 1);
        assert!(
            layout.lines[0]
                .plain_text()
                .contains("Home · Contests · Problemset")
        );
        assert_eq!(layout.link_at(0, 2), Some(0)); // "Home" starts after 2-space indent
        assert_eq!(layout.link_at(0, 9), Some(1)); // "Contests" after " · "
    }
}
