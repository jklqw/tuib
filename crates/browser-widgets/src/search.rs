use unicode_width::UnicodeWidthStr;

use crate::layout::DocumentLayout;

/// Exact display-column span of an in-page text search match on a wrapped [`VirtualLine`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchMatch {
    pub row: usize,
    pub col_start: usize,
    pub col_end: usize,
}

/// Finds all case-insensitive occurrences of `query` across laid-out virtual lines,
/// returning exact terminal display-column ranges (`col_start..col_end`).
pub fn find_matches(layout: &DocumentLayout, query: &str) -> Vec<SearchMatch> {
    let needle = query.trim();
    if needle.is_empty() {
        return Vec::new();
    }

    let needle_chars: Vec<char> = needle.chars().flat_map(char::to_lowercase).collect();
    if needle_chars.is_empty() {
        return Vec::new();
    }

    let mut matches = Vec::new();

    for (row_idx, line) in layout.lines.iter().enumerate() {
        let plain = line.plain_text();
        if plain.is_empty() {
            continue;
        }

        // Map each lowercased character back to its original character display-column range.
        let mut lowered: Vec<char> = Vec::with_capacity(plain.len());
        let mut col_starts: Vec<usize> = Vec::with_capacity(plain.len());
        let mut col_ends: Vec<usize> = Vec::with_capacity(plain.len());

        let mut col = 0usize;
        for ch in plain.chars() {
            let mut buf = [0u8; 4];
            let cw = UnicodeWidthStr::width(ch.encode_utf8(&mut buf));
            let next_col = col.saturating_add(cw);
            for lc in ch.to_lowercase() {
                lowered.push(lc);
                col_starts.push(col);
                col_ends.push(next_col);
            }
            col = next_col;
        }

        if lowered.len() < needle_chars.len() {
            continue;
        }

        let mut i = 0usize;
        let limit = lowered.len() - needle_chars.len();
        while i <= limit {
            if lowered[i..i + needle_chars.len()] == needle_chars[..] {
                let col_start = col_starts[i];
                let col_end = col_ends[i + needle_chars.len() - 1];
                if col_end > col_start {
                    matches.push(SearchMatch {
                        row: row_idx,
                        col_start,
                        col_end,
                    });
                }
                i += needle_chars.len();
            } else {
                i += 1;
            }
        }
    }

    matches
}

/// Returns the index of the first match at or after `from_row` (wrapping around to 0).
pub fn first_match_from_row(matches: &[SearchMatch], from_row: usize) -> Option<usize> {
    if matches.is_empty() {
        return None;
    }
    matches
        .iter()
        .position(|m| m.row >= from_row)
        .or(Some(0))
}

#[cfg(test)]
mod tests {
    use browser_core::{Block, Document, InlineSpan};

    use super::{find_matches, first_match_from_row};
    use crate::layout::DocumentLayout;

    #[test]
    fn finds_case_insensitive_matches_across_styled_and_unicode_rows() {
        let doc = Document {
            url: None,
            title: "Search".to_string(),
            blocks: vec![
                Block::Paragraph(vec![
                    InlineSpan::plain("Hello "),
                    InlineSpan::bold("Rust"),
                    InlineSpan::plain(" world and rustaceans!"),
                ]),
                Block::Paragraph(vec![InlineSpan::plain("日本語 RUST テスト")]),
            ],
            links: Vec::new(),
            headings: Vec::new(),
            anchors: Vec::new(),
            forms: Vec::new(),
            form_fields: Vec::new(),
            source_html: None,
        };

        let layout = DocumentLayout::compute(&doc, 60);
        let hits = find_matches(&layout, "rust");
        assert_eq!(hits.len(), 3);
        assert_eq!(hits[0].row, 0);
        assert_eq!(hits[0].col_start, 6);
        assert_eq!(hits[0].col_end, 10);
        // Second row: "日本語 " has display width 2*3 + 1 = 7 columns
        assert_eq!(hits[2].col_start, 7);
        assert_eq!(hits[2].col_end, 11);

        assert_eq!(first_match_from_row(&hits, 1), Some(2));
        assert_eq!(first_match_from_row(&hits, 99), Some(0));
    }
}
