use std::path::Path;
use url::Url;

use crate::error::CoreError;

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
pub struct Document {
    pub url: Option<Url>,
    pub title: String,
    pub blocks: Vec<Block>,
    pub links: Vec<Link>,
    pub headings: Vec<Heading>,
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
                },
                Block::Paragraph(vec![
                    InlineSpan::plain("Phase 0 shell is running with a "),
                    InlineSpan::bold("three-crate Basalt-inspired workspace"),
                    InlineSpan::plain(" and an async Elm-style (TEA) event loop."),
                ]),
                Block::Rule,
                Block::Heading {
                    level: 2,
                    spans: vec![InlineSpan::plain("Active Controls")],
                },
                Block::List {
                    ordered: false,
                    items: vec![
                        vec![
                            InlineSpan::code("j / k"),
                            InlineSpan::plain(" or arrows — scroll line by line"),
                        ],
                        vec![
                            InlineSpan::code("Ctrl+d / Ctrl+u"),
                            InlineSpan::plain(" — scroll half-page"),
                        ],
                        vec![
                            InlineSpan::code("gg / G"),
                            InlineSpan::plain(" — jump to top / bottom"),
                        ],
                        vec![
                            InlineSpan::code("q / Ctrl+c"),
                            InlineSpan::plain(" — quit cleanly"),
                        ],
                    ],
                },
                Block::Quote(vec![InlineSpan::plain(
                    "Next milestone (Phase 1): HTTP fetching and HTML5-to-IR parsing inside browser-core.",
                )]),
                Block::CodeBlock {
                    lang: Some("text".to_string()),
                    content: "browser-core (domain) -> browser-widgets (ratatui) -> browser-tui (TEA shell)"
                        .to_string(),
                },
            ],
            links: Vec::new(),
            headings: vec![
                Heading {
                    level: 1,
                    text: "Lightweight TUI Browser".to_string(),
                    block_index: 0,
                    fragment: None,
                },
                Heading {
                    level: 2,
                    text: "Active Controls".to_string(),
                    block_index: 3,
                    fragment: None,
                },
            ],
        }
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
