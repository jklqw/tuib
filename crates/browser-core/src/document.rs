use std::path::Path;
use url::Url;

use crate::{
    challenge::ChallengeInfo,
    error::CoreError,
    forms::{Form, FormControlKind, FormField, FormMethod},
    media::ImagePixels,
    reader::extract_reader_document,
    sanitize::sanitize_terminal_text,
    storage::{Bookmark, GlobalHistoryEntry},
};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SpanStyle {
    pub bold: bool,
    pub italic: bool,
    pub code: bool,
    pub math: bool,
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

    pub fn math(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            style: SpanStyle {
                math: true,
                ..Default::default()
            },
            link_id: None,
        }
    }

    pub fn link(text: impl Into<String>, link_id: usize) -> Self {
        Self {
            text: text.into(),
            style: SpanStyle::default(),
            link_id: Some(link_id),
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
    /// Display math equation (MathJax, KaTeX, LaTeX, or MathML).
    MathBlock {
        raw: String,
        rendered: String,
    },
    /// Inline or block image (rendered as `[img: alt]` placeholder or decoded RGB pixels).
    Image {
        url: Url,
        alt: String,
        pixels: Option<ImagePixels>,
    },
    Table {
        headers: Vec<Vec<InlineSpan>>,
        rows: Vec<Vec<Vec<InlineSpan>>>,
    },
    /// Compact horizontal bar of links/tabs/breadcrumbs (rendered inline with ` · ` separators).
    NavBar(Vec<Vec<InlineSpan>>),
    FormControl {
        field_id: usize,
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
    pub forms: Vec<Form>,
    pub form_fields: Vec<FormField>,
    /// Original HTML source retained for instant, reversible Reader Mode toggling.
    pub source_html: Option<String>,
}

impl Document {
    pub fn welcome() -> Self {
        let start_url = Url::parse("about:start").expect("static url");
        let links = vec![
            Link {
                id: 0,
                href: Url::parse("https://example.com/").expect("static url"),
                text: "Example Domain".to_string(),
            },
            Link {
                id: 1,
                href: Url::parse("https://lite.duckduckgo.com/lite/").expect("static url"),
                text: "DuckDuckGo Lite".to_string(),
            },
            Link {
                id: 2,
                href: Url::parse("https://en.wikipedia.org/wiki/Rust_(programming_language)")
                    .expect("static url"),
                text: "Rust on Wikipedia".to_string(),
            },
            Link {
                id: 3,
                href: Url::parse("about:start#controls").expect("static url"),
                text: "Jump to Controls (#controls)".to_string(),
            },
            Link {
                id: 4,
                href: Url::parse("about:start#architecture").expect("static url"),
                text: "Jump to Architecture (#architecture)".to_string(),
            },
        ];

        let forms = vec![Form {
            id: 0,
            action: Url::parse("https://lite.duckduckgo.com/lite/").expect("static url"),
            method: FormMethod::Get,
        }];
        let form_fields = vec![
            FormField {
                id: 0,
                form_id: 0,
                name: "q".to_string(),
                label: "Quick Search (DuckDuckGo Lite)".to_string(),
                kind: FormControlKind::Text {
                    value: String::new(),
                    placeholder: "Press 'i' to focus and type query, Enter to search".to_string(),
                },
            },
            FormField {
                id: 1,
                form_id: 0,
                name: String::new(),
                label: "Search".to_string(),
                kind: FormControlKind::Submit {
                    label: "Search Web".to_string(),
                    value: String::new(),
                },
            },
        ];

        Self {
            url: Some(start_url),
            title: "Start Page".to_string(),
            blocks: vec![
                Block::Heading {
                    level: 1,
                    spans: vec![InlineSpan::plain("Lightweight TUI Browser")],
                    fragment: Some("top".to_string()),
                },
                Block::Paragraph(vec![
                    InlineSpan::bold("v2.0.0 ready: "),
                    InlineSpan::plain("Command Palette ("),
                    InlineSpan::code(":"),
                    InlineSpan::plain("), address-bar bangs ("),
                    InlineSpan::code("!gh"),
                    InlineSpan::plain(", "),
                    InlineSpan::code("!cf 1900A"),
                    InlineSpan::plain(", "),
                    InlineSpan::code("!w"),
                    InlineSpan::plain("), code/math yank ("),
                    InlineSpan::code("c"),
                    InlineSpan::plain(" / "),
                    InlineSpan::code("gv"),
                    InlineSpan::plain("), keep-alive CDP ("),
                    InlineSpan::code("gV"),
                    InlineSpan::plain("), privacy shield & proxy ("),
                    InlineSpan::code(":privacy"),
                    InlineSpan::plain("), pipe to CLI ("),
                    InlineSpan::code("|"),
                    InlineSpan::plain("), offline archive ("),
                    InlineSpan::code("A"),
                    InlineSpan::plain(" / "),
                    InlineSpan::code("about:saved"),
                    InlineSpan::plain("), encrypted storage, inline images ("),
                    InlineSpan::code("I"),
                    InlineSpan::plain(
                        "), native Codeforces API / arXiv / Wikipedia views, syntax highlighting, BiDi/RTL, and MathJax (",
                    ),
                    InlineSpan::math("∑ᵢ₌₁ⁿ i = n(n+1)/2"),
                    InlineSpan::plain(")."),
                ]),
                Block::FormControl { field_id: 0 },
                Block::FormControl { field_id: 1 },
                Block::Paragraph(vec![
                    InlineSpan::bold("Quick links "),
                    InlineSpan::plain("(press "),
                    InlineSpan::code("f"),
                    InlineSpan::plain(" or "),
                    InlineSpan::code("F"),
                    InlineSpan::plain("): "),
                    InlineSpan::link("Example Domain", 0),
                    InlineSpan::plain(" · "),
                    InlineSpan::link("DuckDuckGo Lite", 1),
                    InlineSpan::plain(" · "),
                    InlineSpan::link("Rust on Wikipedia", 2),
                ]),
                Block::Paragraph(vec![
                    InlineSpan::bold("In-page anchors: "),
                    InlineSpan::link("Jump to Controls (#controls)", 3),
                    InlineSpan::plain(" · "),
                    InlineSpan::link("Jump to Architecture (#architecture)", 4),
                    InlineSpan::plain(" · Built-ins: "),
                    InlineSpan::code("about:bookmarks"),
                    InlineSpan::plain(", "),
                    InlineSpan::code("about:history"),
                    InlineSpan::plain(", "),
                    InlineSpan::code("about:about"),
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
                            vec![InlineSpan::code("i / Ctrl+n / Ctrl+p")],
                            vec![InlineSpan::plain("Focus / cycle form controls")],
                            vec![InlineSpan::plain("Enter edits/toggles/submits; Esc exits edit")],
                        ],
                        vec![
                            vec![InlineSpan::code("t / x / u")],
                            vec![InlineSpan::plain("New / Close / Reopen tab")],
                            vec![InlineSpan::plain("gt / gT / [ / ] / Alt+1..9 switch tabs")],
                        ],
                        vec![
                            vec![InlineSpan::code("b / Ctrl+o")],
                            vec![InlineSpan::plain("Toggle / Focus Outline Pane")],
                            vec![InlineSpan::plain("Jump directly to any H1-H6 heading")],
                        ],
                        vec![
                            vec![InlineSpan::code("/ and n / N")],
                            vec![InlineSpan::plain("Live in-page search")],
                            vec![InlineSpan::plain("Highlights active and inactive matches")],
                        ],
                        vec![
                            vec![InlineSpan::code("R")],
                            vec![InlineSpan::plain("Toggle Reader Mode")],
                            vec![InlineSpan::plain("Reversible clutter-free view per tab")],
                        ],
                        vec![
                            vec![InlineSpan::code("m / B / gh (Ctrl+h)")],
                            vec![InlineSpan::plain("Bookmark toggle, Bookmarks & History modals")],
                            vec![InlineSpan::plain("Fuzzy filter; Enter open, Ctrl+t new tab, Del remove")],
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
                    content: "HTTP/File -> scraper DOM (+ Forms & Reader Mode) -> browser-core::Document IR -> LayoutCache(version, width) -> DocumentView -> ratatui Buffer".to_string(),
                },
                Block::Quote(vec![
                    InlineSpan::plain("Tip: "),
                    InlineSpan::italic(
                        "click tabs, links, or the outline pane with your mouse, press 'S' to export Markdown, 'D' to download a link, or '?' for the full keybinding reference.",
                    ),
                ]),
            ],
            links,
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
                    block_index: 7,
                    fragment: Some("controls".to_string()),
                },
                Heading {
                    level: 2,
                    text: "Pipeline Architecture".to_string(),
                    block_index: 9,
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
                    block_index: 7,
                },
                Anchor {
                    id: "architecture".to_string(),
                    block_index: 9,
                },
            ],
            forms,
            form_fields,
            source_html: None,
        }
    }

    pub fn to_reader_mode(&self) -> Option<Document> {
        let html = self.source_html.as_deref()?;
        Some(extract_reader_document(html, self.url.as_ref()))
    }

    /// Produces a read-only sanitized View Source [`Document`] when raw HTML/XML source is retained.
    pub fn to_source_document(&self) -> Option<Document> {
        let raw = self.source_html.as_deref()?;
        let sanitized = sanitize_terminal_text(raw);
        let lang = if raw.trim_start().starts_with("<?xml") {
            "xml"
        } else {
            "html"
        };
        Some(Self {
            url: self.url.clone(),
            title: format!("Source: {}", self.title),
            blocks: vec![Block::CodeBlock {
                lang: Some(lang.to_string()),
                content: sanitized,
            }],
            links: Vec::new(),
            headings: Vec::new(),
            anchors: Vec::new(),
            forms: Vec::new(),
            form_fields: Vec::new(),
            source_html: None,
        })
    }

    /// Built-in `about:about` index page linking to internal browser pages.
    pub fn about_index() -> Self {
        let targets = [
            (
                "about:start",
                "Start Page — quick search, demo links & controls",
            ),
            (
                "about:bookmarks",
                "Bookmarks — saved bookmarks as clickable links",
            ),
            (
                "about:history",
                "Global History — recent visits with hit counts",
            ),
        ];
        let mut links = Vec::new();
        let mut items = Vec::new();
        for (id, (uri, desc)) in targets.iter().enumerate() {
            links.push(Link {
                id,
                href: Url::parse(uri).expect("static about url"),
                text: (*uri).to_string(),
            });
            items.push(vec![
                InlineSpan::link(*uri, id),
                InlineSpan::plain(format!(" — {desc}")),
            ]);
        }
        Self {
            url: Some(Url::parse("about:about").expect("static url")),
            title: "About tui-browser".to_string(),
            blocks: vec![
                Block::Heading {
                    level: 1,
                    spans: vec![InlineSpan::plain("tui-browser v1.0.0")],
                    fragment: Some("top".to_string()),
                },
                Block::Paragraph(vec![InlineSpan::plain(
                    "Built-in internal pages available offline anytime:",
                )]),
                Block::List {
                    ordered: false,
                    items,
                },
            ],
            links,
            headings: vec![Heading {
                level: 1,
                text: "tui-browser v1.0.0".to_string(),
                block_index: 0,
                fragment: Some("top".to_string()),
            }],
            anchors: vec![Anchor {
                id: "top".to_string(),
                block_index: 0,
            }],
            forms: Vec::new(),
            form_fields: Vec::new(),
            source_html: None,
        }
    }

    /// Built-in `about:bookmarks` page rendering saved bookmarks as clickable links.
    pub fn about_bookmarks(bookmarks: &[Bookmark]) -> Self {
        let mut links = Vec::new();
        let mut items = Vec::new();
        for bm in bookmarks {
            if let Ok(href) = Url::parse(&bm.url) {
                let id = links.len();
                links.push(Link {
                    id,
                    href,
                    text: bm.title.clone(),
                });
                items.push(vec![
                    InlineSpan::link(bm.title.clone(), id),
                    InlineSpan::plain(" — "),
                    InlineSpan::code(bm.url.clone()),
                ]);
            }
        }
        let mut blocks = vec![Block::Heading {
            level: 1,
            spans: vec![InlineSpan::plain(format!("Bookmarks ({})", items.len()))],
            fragment: Some("top".to_string()),
        }];
        if items.is_empty() {
            blocks.push(Block::Paragraph(vec![InlineSpan::italic(
                "No bookmarks saved yet. Press 'm' on any page to bookmark it.",
            )]));
        } else {
            blocks.push(Block::List {
                ordered: false,
                items,
            });
        }
        Self {
            url: Some(Url::parse("about:bookmarks").expect("static url")),
            title: "Bookmarks".to_string(),
            blocks,
            links,
            headings: vec![Heading {
                level: 1,
                text: "Bookmarks".to_string(),
                block_index: 0,
                fragment: Some("top".to_string()),
            }],
            anchors: vec![Anchor {
                id: "top".to_string(),
                block_index: 0,
            }],
            forms: Vec::new(),
            form_fields: Vec::new(),
            source_html: None,
        }
    }

    /// Built-in `about:history` page rendering global browsing history as clickable links.
    pub fn about_history(entries: &[GlobalHistoryEntry]) -> Self {
        let mut links = Vec::new();
        let mut items = Vec::new();
        for entry in entries.iter().take(200) {
            if let Ok(href) = Url::parse(&entry.url) {
                let id = links.len();
                links.push(Link {
                    id,
                    href,
                    text: entry.title.clone(),
                });
                items.push(vec![
                    InlineSpan::link(entry.title.clone(), id),
                    InlineSpan::plain(format!(" ({}x) — ", entry.visit_count)),
                    InlineSpan::code(entry.url.clone()),
                ]);
            }
        }
        let mut blocks = vec![Block::Heading {
            level: 1,
            spans: vec![InlineSpan::plain(format!(
                "Global History ({})",
                entries.len()
            ))],
            fragment: Some("top".to_string()),
        }];
        if items.is_empty() {
            blocks.push(Block::Paragraph(vec![InlineSpan::italic(
                "No browsing history recorded yet.",
            )]));
        } else {
            blocks.push(Block::List {
                ordered: false,
                items,
            });
        }
        Self {
            url: Some(Url::parse("about:history").expect("static url")),
            title: "Global History".to_string(),
            blocks,
            links,
            headings: vec![Heading {
                level: 1,
                text: "Global History".to_string(),
                block_index: 0,
                fragment: Some("top".to_string()),
            }],
            anchors: vec![Anchor {
                id: "top".to_string(),
                block_index: 0,
            }],
            forms: Vec::new(),
            form_fields: Vec::new(),
            source_html: None,
        }
    }

    pub fn visible_form_field_ids(&self) -> Vec<usize> {
        self.form_fields
            .iter()
            .filter(|f| f.kind.is_visible())
            .map(|f| f.id)
            .collect()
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
            forms: Vec::new(),
            form_fields: Vec::new(),
            source_html: None,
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
            forms: Vec::new(),
            form_fields: Vec::new(),
            source_html: None,
        }
    }

    /// Actionable verification page shown when Cloudflare or another WAF challenges a request.
    pub fn challenge_page(info: &ChallengeInfo) -> Self {
        let host = info.url.host_str().unwrap_or("site").to_string();
        let mut blocks = vec![
            Block::Heading {
                level: 1,
                spans: vec![InlineSpan::plain(format!(
                    "{} Verification Required ({})",
                    info.provider.name(),
                    info.status
                ))],
                fragment: Some("top".to_string()),
            },
            Block::Paragraph(vec![
                InlineSpan::bold("URL: "),
                InlineSpan::code(sanitize_terminal_text(info.url.as_str())),
            ]),
            Block::Quote(vec![InlineSpan::plain(sanitize_terminal_text(
                &info.detail,
            ))]),
        ];

        if let Some(ref ray) = info.ray_id {
            blocks.push(Block::Paragraph(vec![
                InlineSpan::bold("Ray ID: "),
                InlineSpan::code(sanitize_terminal_text(ray)),
            ]));
        }

        blocks.push(Block::Heading {
            level: 2,
            spans: vec![InlineSpan::plain(format!("How to Verify {host}"))],
            fragment: Some("verify".to_string()),
        });
        blocks.push(Block::List {
            ordered: true,
            items: vec![
                vec![
                    InlineSpan::bold("Terminal-only Auto-CDP (Recommended): "),
                    InlineSpan::plain("Press "),
                    InlineSpan::code("gV"),
                    InlineSpan::plain(" (or "),
                    InlineSpan::code("V"),
                    InlineSpan::plain(" then "),
                    InlineSpan::code("Ctrl+a"),
                    InlineSpan::plain(
                        ") to launch local headless Chromium over CDP, clear JS challenges, and capture DOM + cookies automatically (or start with ",
                    ),
                    InlineSpan::code("--auto-cdp"),
                    InlineSpan::plain(")."),
                ],
                vec![
                    InlineSpan::bold("Interactive Turnstile Checkbox via CDP: "),
                    InlineSpan::plain("Press "),
                    InlineSpan::code("V"),
                    InlineSpan::plain(" then "),
                    InlineSpan::code("Ctrl+i"),
                    InlineSpan::plain(
                        " to open a minimal Chromium window — click the checkbox and tui-browser captures the solved page & cookies automatically.",
                    ),
                ],
                vec![
                    InlineSpan::bold("Manual Fallback (No Chromium): "),
                    InlineSpan::plain("Press "),
                    InlineSpan::code("O"),
                    InlineSpan::plain(" to verify in any browser, choose "),
                    InlineSpan::bold("Copy as cURL"),
                    InlineSpan::plain(" in DevTools, then press "),
                    InlineSpan::code("V"),
                    InlineSpan::plain(" -> "),
                    InlineSpan::code("Ctrl+v"),
                    InlineSpan::plain(" -> "),
                    InlineSpan::code("Enter"),
                    InlineSpan::plain("."),
                ],
            ],
        });

        Self {
            url: Some(info.url.clone()),
            title: format!("Verify: {host}"),
            blocks,
            links: Vec::new(),
            headings: vec![
                Heading {
                    level: 1,
                    text: format!("{} Verification Required", info.provider.name()),
                    block_index: 0,
                    fragment: Some("top".to_string()),
                },
                Heading {
                    level: 2,
                    text: format!("How to Verify {host}"),
                    block_index: if info.ray_id.is_some() { 4 } else { 3 },
                    fragment: Some("verify".to_string()),
                },
            ],
            anchors: vec![Anchor {
                id: "top".to_string(),
                block_index: 0,
            }],
            forms: Vec::new(),
            form_fields: Vec::new(),
            source_html: None,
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
                    "Press 'r' to retry, 'O' to open externally, 'y' to copy URL, 'H' to go back, or 'o' to enter a new address.",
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
            forms: Vec::new(),
            form_fields: Vec::new(),
            source_html: None,
        }
    }

    pub fn debug_summary(&self) -> String {
        let mut out = String::new();
        out.push_str(&format!("Title: {}\n", self.title));
        out.push_str(&format!(
            "URL: {}\n",
            self.url.as_ref().map(Url::as_str).unwrap_or("(none)")
        ));
        out.push_str(&format!(
            "Stats: {} blocks | {} headings | {} links | {} anchors | {} forms ({} fields)\n",
            self.blocks.len(),
            self.headings.len(),
            self.links.len(),
            self.anchors.len(),
            self.forms.len(),
            self.form_fields.len()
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
                    out.push_str(&format!("  [{idx}] CODE ({lang_label}, {lines} lines)\n"));
                }
                Block::MathBlock { rendered, .. } => {
                    out.push_str(&format!("  [{idx}] MATH: {rendered}\n"));
                }
                Block::Image { url, alt, pixels } => {
                    let label = if alt.is_empty() {
                        "image"
                    } else {
                        alt.as_str()
                    };
                    let dims = pixels
                        .as_ref()
                        .map(|p| format!(" [{}x{}]", p.width, p.height))
                        .unwrap_or_default();
                    out.push_str(&format!("  [{idx}] IMG: [img: {label}]{dims} ({url})\n"));
                }
                Block::Table { headers, rows } => {
                    out.push_str(&format!(
                        "  [{idx}] TABLE ({} headers, {} rows)\n",
                        headers.len(),
                        rows.len()
                    ));
                }
                Block::NavBar(items) => {
                    let joined = items
                        .iter()
                        .map(|spans| flatten_spans(spans))
                        .collect::<Vec<_>>()
                        .join(" · ");
                    out.push_str(&format!("  [{idx}] NAV: {joined}\n"));
                }
                Block::FormControl { field_id } => {
                    if let Some(f) = self.form_fields.get(*field_id) {
                        out.push_str(&format!(
                            "  [{idx}] FORM_CONTROL #{field_id} (form {}, name='{}', label='{}')\n",
                            f.form_id, f.name, f.label
                        ));
                    }
                }
                Block::Rule => {
                    out.push_str(&format!("  [{idx}] RULE\n"));
                }
            }
        }

        if !self.forms.is_empty() {
            out.push_str("\n== Forms ==\n");
            for form in &self.forms {
                out.push_str(&format!(
                    "  [{}] {} {}\n",
                    form.id,
                    form.method.as_str(),
                    form.action
                ));
            }
        }

        if !self.links.is_empty() {
            out.push_str("\n== Links ==\n");
            for link in &self.links {
                out.push_str(&format!("  [{}] {} -> {}\n", link.id, link.text, link.href));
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
        let url =
            Url::parse(&with_scheme).map_err(|_| CoreError::InvalidUrl(trimmed.to_string()))?;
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
