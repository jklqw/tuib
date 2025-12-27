use std::collections::HashSet;

use crate::layout::DocumentLayout;

/// Home-row-first hint alphabet inspired by Vimium / qutebrowser.
pub const HINT_ALPHABET: &[char] = &[
    'a', 's', 'd', 'f', 'g', 'h', 'j', 'k', 'l', 'q', 'w', 'e', 'r', 'u', 'i', 'o', 'p',
];

/// A positioned Vimium-style hint badge attached to a visible link.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkHint {
    pub label: String,
    pub link_id: usize,
    pub row: usize,
    pub col: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HintMatch {
    Exact(usize),
    Partial(usize),
    None,
}

/// Generates prefix-free hint labels for all unique links currently visible in the viewport.
pub fn generate_visible_hints(
    layout: &DocumentLayout,
    scroll_y: usize,
    viewport_height: u16,
) -> Vec<LinkHint> {
    let visible = layout.visible_links(scroll_y, viewport_height);
    let mut seen = HashSet::new();
    let mut targets: Vec<(usize, usize, usize)> = Vec::new();

    for span in visible {
        if seen.insert(span.link_id) {
            targets.push((span.link_id, span.row, span.col_start));
        }
    }

    let labels = generate_labels(targets.len());
    targets
        .into_iter()
        .zip(labels)
        .map(|((link_id, row, col), label)| LinkHint {
            label,
            link_id,
            row,
            col,
        })
        .collect()
}

/// Generates `count` fixed-length prefix-free labels over [`HINT_ALPHABET`].
pub fn generate_labels(count: usize) -> Vec<String> {
    if count == 0 {
        return Vec::new();
    }

    let base = HINT_ALPHABET.len();
    let mut width = 1usize;
    let mut capacity = base;
    while capacity < count {
        width += 1;
        capacity = capacity.saturating_mul(base);
    }

    let mut labels = Vec::with_capacity(count);
    for mut idx in 0..count {
        let mut chars = vec![HINT_ALPHABET[0]; width];
        for pos in (0..width).rev() {
            chars[pos] = HINT_ALPHABET[idx % base];
            idx /= base;
        }
        labels.push(chars.into_iter().collect());
    }
    labels
}

/// Evaluates the user's currently typed hint prefix against active [`LinkHint`]s.
pub fn match_hints(hints: &[LinkHint], typed: &str) -> HintMatch {
    if typed.is_empty() {
        return if hints.is_empty() {
            HintMatch::None
        } else {
            HintMatch::Partial(hints.len())
        };
    }

    let mut partial_count = 0usize;
    for hint in hints {
        if hint.label == typed {
            return HintMatch::Exact(hint.link_id);
        }
        if hint.label.starts_with(typed) {
            partial_count += 1;
        }
    }

    if partial_count > 0 {
        HintMatch::Partial(partial_count)
    } else {
        HintMatch::None
    }
}

#[cfg(test)]
mod tests {
    use browser_core::{Block, Document, InlineSpan, Link};
    use url::Url;

    use super::{HINT_ALPHABET, HintMatch, generate_labels, generate_visible_hints, match_hints};
    use crate::layout::DocumentLayout;

    #[test]
    fn generated_labels_are_unique_and_prefix_free() {
        for count in [0, 1, 5, HINT_ALPHABET.len(), HINT_ALPHABET.len() + 1, 80] {
            let labels = generate_labels(count);
            assert_eq!(labels.len(), count);
            for (i, a) in labels.iter().enumerate() {
                for (j, b) in labels.iter().enumerate() {
                    if i != j {
                        assert_ne!(a, b);
                        assert!(
                            !b.starts_with(a.as_str()),
                            "label '{a}' is a prefix of '{b}' for count={count}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn generates_hints_only_for_unique_visible_links_and_matches_prefixes() {
        let doc = Document {
            url: None,
            title: "Hints".to_string(),
            blocks: vec![
                Block::Paragraph(vec![
                    InlineSpan::link("first very long wrapped link label", 0),
                    InlineSpan::plain(" and "),
                    InlineSpan::link("second", 1),
                ]),
                Block::Paragraph(vec![InlineSpan::plain("spacer line")]),
                Block::Paragraph(vec![InlineSpan::link("third", 2)]),
            ],
            links: (0..3)
                .map(|id| Link {
                    id,
                    href: Url::parse(&format!("https://example.com/{id}")).unwrap(),
                    text: format!("link-{id}"),
                })
                .collect(),
            headings: Vec::new(),
            anchors: Vec::new(),
            forms: Vec::new(),
            form_fields: Vec::new(),
            source_html: None,
        };

        let layout = DocumentLayout::compute(&doc, 16);
        let hints = generate_visible_hints(&layout, 0, 20);
        assert_eq!(hints.len(), 3);
        assert_eq!(hints[0].link_id, 0);
        assert_eq!(hints[1].link_id, 1);
        assert_eq!(hints[2].link_id, 2);

        assert_eq!(match_hints(&hints, &hints[1].label), HintMatch::Exact(1));
        assert_eq!(match_hints(&hints, "zz"), HintMatch::None);
    }
}
