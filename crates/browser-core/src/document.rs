use std::path::Path;
use url::Url;

use crate::{error::CoreError, sanitize::sanitize_terminal_text};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SpanStyle {
    pub bold: bool,
    pub italic: bool,
    pub code: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InlineSpan {
    pub text: String,
    pub style: SpanStyle,
    pub link_id: Option<usize>,
}

impl InlineSpan {
    pub fn plain(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            style: SpanStyle::default(),
            link_id: None,
        }
    }

    pub fn bold(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            style: SpanStyle {
                bold: true,
                ..Default::default()
            },
            link_id: None,
        }
    }

    pub fn italic(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            style: SpanStyle {
                italic: true,
                ..Default::default()
            },
            link_id: None,
        }
    }

    pub fn code(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            style: SpanStyle {
                code: true,
                ..Default::default()
            },
            link_id: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Block {
    Heading {
        level: u8,
        spans: Vec<InlineSpan>,
        fragment: Option<String>,
    },
    Paragraph(Vec<InlineSpan>),
    List {
        ordered: bool,
        items: Vec<Vec<InlineSpan>>,
    },
    Quote(Vec<InlineSpan>),
    CodeBlock {
        lang: Option<String>,
        content: String,
    },
    Table {
        headers: Vec<Vec<InlineSpan>>,
        rows: Vec<Vec<Vec<InlineSpan>>>,
    },
    Rule,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    pub id: usize,
    pub href: Url,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Heading {
    pub level: u8,
    pub text: String,
    pub block_index: usize,
    pub fragment: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Anchor {
    pub id: String,
    pub block_index: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Document {
    pub url: Option<Url>,
    pub title: String,
    pub blocks: Vec<Block>,
    pub links: Vec<Link>,
    pub headings: Vec<Heading>,
    pub anchors: Vec<Anchor>,
}

impl Document {
    pub fn welcome() -> Self {
        Self {
            url: None,
            title: "Start Page".to_string(),
            blocks: vec![
                Block::Heading {
                    level: 1,
                    spans: vec![InlineSpan::plain("Lightweight TUI Browser")],
                    fragment: Some("top".to_string()),
                },
                Block::Paragraph(vec![
                    InlineSpan::plain("Phase 2 is active: "),
                    InlineSpan::bold("width-aware virtual-line layout engine"),
                    InlineSpan::plain(" with "),
                    InlineSpan::code("unicode-width"),
                    InlineSpan::plain(" wrapping, cached layout per "),
                    InlineSpan::code("(doc_version, width)"),
                    InlineSpan::plain(", adaptive tables, and horizontal code panning."),
                ]),
                Block::Rule,
                Block::Heading {
                    level: 2,
                    spans: vec![InlineSpan::plain("Controls")],
                    fragment: Some("controls".to_string()),
                },
                Block::Table {
                    headers: vec![
                        vec![InlineSpan::plain("Keys")],
                        vec![InlineSpan::plain("Action")],
                        vec![InlineSpan::plain("Notes")],
                    ],
                    rows: vec![
                        vec![
                            vec![InlineSpan::code("j / k, Up / Down")],
                            vec![InlineSpan::plain("Scroll line by line")],
                            vec![InlineSpan::plain("Clamped cleanly to layout bounds")],
                        ],
                        vec![
                            vec![InlineSpan::code("Ctrl+d / Ctrl+u")],
                            vec![InlineSpan::plain("Half-page scroll")],
                            vec![InlineSpan::plain("PageDown / Space / PageUp for full page")],
                        ],
                        vec![
                            vec![InlineSpan::code("gg / G")],
                            vec![InlineSpan::plain("Jump to top / bottom")],
                            vec![InlineSpan::plain("Home / End also supported")],
                        ],
                        vec![
                            vec![InlineSpan::code("h / l / 0")],
                            vec![InlineSpan::plain("Pan wide code & tables")],
                            vec![InlineSpan::plain("Prose stays wrapped to viewport width")],
                        ],
                        vec![
                            vec![InlineSpan::code("r / q")],
                            vec![InlineSpan::plain("Reload / Quit")],
                            vec![InlineSpan::plain("Ctrl+c always exits cleanly")],
                        ],
                    ],
                },
                Block::Heading {
                    level: 2,
                    spans: vec![InlineSpan::plain("Pipeline Architecture")],
                    fragment: Some("architecture".to_string()),
                },
                Block::CodeBlock {
                    lang: Some("text".to_string()),
                    content: "HTTP/File -> scraper DOM -> browser-core::Document IR -> LayoutCache(version, width) -> browser-widgets::DocumentView -> ratatui Buffer\nTry pressing 'l' and 'h' to horizontally pan this intentionally wide architecture diagram line across narrow terminal windows.".to_string(),
                },
                Block::Quote(vec![
                    InlineSpan::plain("Next milestone (Phase 3): "),
                    InlineSpan::italic("hyperlink focus cycling, Vimium-style hint labels, interactive address bar, fragment jumps, and back/forward history."),
                ]),
            ],
            links: Vec::new(),
            headings: vec![
                Heading {
                    level: 1,
                    text: "Lightweight TUI Browser".to_string(),
                    block_index: 0,
                    fragment: Some("top".to_string()),
                },
                Heading {
                    level: 2,
                    text: "Controls".to_string(),
                    block_index: 3,
                    fragment: Some("controls".to_string()),
                },
                Heading {
                    level: 2,
                    text: "Pipeline Architecture".to_string(),
                    block_index: 5,
                    fragment: Some("architecture".to_string()),
                },
            ],
            anchors: vec![
                Anchor {
                    id: "top".to_string(),
                    block_index: 0,
                },
                Anchor {
                    id: "controls".to_string(),
                    block_index: 3,
                },
                Anchor {
                    id: "architecture".to_string(),
                    block_index: 5,
                },
            ],
        }
    }

    pub fn from_plain_text(url: Option<Url>, content: &str) -> Self {
        let title = fallback_title(url.as_ref(), "Plain Text");
        let sanitized = sanitize_terminal_text(content);
        Self {
            url,
            title,
            blocks: vec![Block::CodeBlock {
                lang: Some("text".to_string()),
                content: sanitized,
            }],
            links: Vec::new(),
            headings: Vec::new(),
            anchors: Vec::new(),
        }
    }

    pub fn from_code(url: Option<Url>, lang: &str, content: &str) -> Self {
        let title = fallback_title(url.as_ref(), lang);
        let sanitized = sanitize_terminal_text(content);
        Self {
            url,
            title,
            blocks: vec![Block::CodeBlock {
                lang: Some(lang.to_string()),
                content: sanitized,
            }],
            links: Vec::new(),
            headings: Vec::new(),
            anchors: Vec::new(),
        }
    }

    pub fn error_page(target: &str, message: &str) -> Self {
        let safe_target = sanitize_terminal_text(target);
        let safe_message = sanitize_terminal_text(message);
        Self {
            url: Url::parse(target).ok(),
            title: "Load Error".to_string(),
            blocks: vec![
                Block::Heading {
                    level: 1,
                    spans: vec![InlineSpan::plain("Unable to Load Page")],
                    fragment: None,
                },
                Block::Paragraph(vec![
                    InlineSpan::bold("Target: "),
                    InlineSpan::code(safe_target),
                ]),
                Block::Quote(vec![InlineSpan::plain(safe_message)]),
                Block::Paragraph(vec![InlineSpan::plain(
                    "Press 'r' to retry or 'q' to quit.",
                )]),
            ],
            links: Vec::new(),
            headings: vec![Heading {
                level: 1,
                text: "Unable to Load Page".to_string(),
                block_index: 0,
                fragment: None,
            }],
            anchors: Vec::new(),
        }
    }

    /// Produces a human-readable textual summary of the IR (used by `--dump`).
    pub fn debug_summary(&self) -> String {
        let mut out = String::new();
        out.push_str(&format!("Title: {}\n", self.title));
        out.push_str(&format!(
            "URL: {}\n",
            self.url.as_ref().map(Url::as_str).unwrap_or("(none)")
        ));
        out.push_str(&format!(
            "Stats: {} blocks | {} headings | {} links | {} anchors\n",
            self.blocks.len(),
            self.headings.len(),
            self.links.len(),
            self.anchors.len()
        ));

        if !self.headings.is_empty() {
            out.push_str("\n== Headings ==\n");
            for h in &self.headings {
                let frag = h
                    .fragment
                    .as_deref()
                    .map(|f| format!(" (#{f})"))
                    .unwrap_or_default();
                out.push_str(&format!(
                    "  H{} [block {}]: {}{}\n",
                    h.level, h.block_index, h.text, frag
                ));
            }
        }

        out.push_str("\n== Blocks ==\n");
        for (idx, block) in self.blocks.iter().enumerate() {
            match block {
                Block::Heading {
                    level,
                    spans,
                    fragment,
                } => {
                    let frag = fragment
                        .as_deref()
                        .map(|f| format!(" #{f}"))
                        .unwrap_or_default();
                    out.push_str(&format!(
                        "  [{idx}] H{level}{frag}: {}\n",
                        flatten_spans(spans)
                    ));
                }
                Block::Paragraph(spans) => {
                    out.push_str(&format!("  [{idx}] P: {}\n", flatten_spans(spans)));
                }
                Block::List { ordered, items } => {
                    let kind = if *ordered { "OL" } else { "UL" };
                    out.push_str(&format!("  [{idx}] {kind} ({} items):\n", items.len()));
                    for (i, item) in items.iter().enumerate() {
                        let marker = if *ordered {
                            format!("{}.", i + 1)
                        } else {
                            "-".to_string()
                        };
                        out.push_str(&format!("      {marker} {}\n", flatten_spans(item)));
                    }
                }
                Block::Quote(spans) => {
                    out.push_str(&format!("  [{idx}] QUOTE: {}\n", flatten_spans(spans)));
                }
                Block::CodeBlock { lang, content } => {
                    let lang_label = lang.as_deref().unwrap_or("plain");
                    let lines = content.lines().count();
                    out.push_str(&format!(
                        "  [{idx}] CODE ({lang_label}, {lines} lines)\n"
                    ));
                }
                Block::Table { headers, rows } => {
                    out.push_str(&format!(
                        "  [{idx}] TABLE ({} headers, {} rows)\n",
                        headers.len(),
                        rows.len()
                    ));
                }
                Block::Rule => {
                    out.push_str(&format!("  [{idx}] RULE\n"));
                }
            }
        }

        if !self.links.is_empty() {
            out.push_str("\n== Links ==\n");
            for link in &self.links {
                out.push_str(&format!(
                    "  [{}] {} -> {}\n",
                    link.id, link.text, link.href
                ));
            }
        }

        out
    }
}

pub fn flatten_spans(spans: &[InlineSpan]) -> String {
    let mut out = String::new();
    for s in spans {
        out.push_str(&s.text);
    }
    out
}

pub(crate) fn fallback_title(url: Option<&Url>, default_label: &str) -> String {
    match url {
        Some(u) => {
            if let Some(host) = u.host_str() {
                let path = u.path();
                if path.is_empty() || path == "/" {
                    host.to_string()
                } else {
                    format!("{host}{path}")
                }
            } else {
                u.path()
                    .rsplit('/')
                    .next()
                    .filter(|s| !s.is_empty())
                    .unwrap_or(default_label)
                    .to_string()
            }
        }
        None => default_label.to_string(),
    }
}

/// Normalizes a CLI or address-bar target into a valid `Url`.
pub fn normalize_target(raw: &str) -> Result<Url, CoreError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(CoreError::InvalidUrl("target is empty".to_string()));
    }

    if let Ok(url) = Url::parse(trimmed) {
        return Ok(url);
    }

    let path = Path::new(trimmed);
    if path.exists() {
        let canonical = std::fs::canonicalize(path)?;
        return Url::from_file_path(canonical)
            .map_err(|_| CoreError::InvalidUrl(trimmed.to_string()));
    }

    if !trimmed.contains(char::is_whitespace) && trimmed.contains('.') {
        let with_scheme = format!("https://{trimmed}");
        let url = Url::parse(&with_scheme)
            .map_err(|_| CoreError::InvalidUrl(trimmed.to_string()))?;
        if url.host_str().is_some() {
            return Ok(url);
        }
    }

    Err(CoreError::InvalidUrl(trimmed.to_string()))
}

#[cfg(test)]
mod tests {
    use super::normalize_target;

    #[test]
    fn normalizes_bare_domain_to_https() {
        let url = normalize_target("example.com/docs").unwrap();
        assert_eq!(url.as_str(), "https://example.com/docs");
    }

    #[test]
    fn preserves_explicit_scheme() {
        let url = normalize_target("http://localhost:8080/test").unwrap();
        assert_eq!(url.as_str(), "http://localhost:8080/test");
    }

    #[test]
    fn rejects_empty_input() {
        assert!(normalize_target("   ").is_err());
    }
}
