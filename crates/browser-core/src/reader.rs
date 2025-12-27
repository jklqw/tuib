use scraper::{ElementRef, Html, Selector};
use url::Url;

use crate::{
    document::Document,
    html::{
        DEFAULT_MAX_BLOCKS, DEFAULT_MAX_DOM_DEPTH, ParseOptions, parse_html, parse_subtree,
        should_skip_element,
    },
};

const NEGATIVE_TOKENS: &[&str] = &[
    "nav",
    "navbar",
    "sidebar",
    "side-bar",
    "footer",
    "breadcrumb",
    "cookie",
    "consent",
    "banner",
    "promo",
    "advert",
    "sponsor",
    "newsletter",
    "subscribe",
    "social",
    "share",
    "related",
    "recommend",
    "comment",
    "popup",
    "modal",
    "toolbar",
    "widget",
    "menu",
];

const POSITIVE_TOKENS: &[&str] = &[
    "article", "content", "main", "post", "entry", "story", "prose", "markdown", "body", "reader",
    "text",
];

/// Extracts a clutter-free Reader Mode [`Document`] from raw HTML using
/// lightweight semantic and link-density scoring heuristics.
/// Always falls back to the full parsed document if pruning would produce an empty page.
pub fn extract_reader_document(html: &str, page_url: Option<&Url>) -> Document {
    let dom = Html::parse_document(html);
    let options = ParseOptions {
        max_depth: DEFAULT_MAX_DOM_DEPTH,
        max_blocks: DEFAULT_MAX_BLOCKS,
        reader_pruning: true,
        blocked_selectors: Vec::new(),
    };

    if let Some(root) = select_best_content_root(&dom) {
        let mut doc = parse_subtree(&dom, root, page_url, options.clone());
        if !doc.blocks.is_empty() {
            doc.source_html = Some(html.to_string());
            return doc;
        }
    }

    // Fallback: prune boilerplate from <body> directly.
    let body_selector = Selector::parse("body").expect("static selector");
    let body = dom
        .select(&body_selector)
        .next()
        .unwrap_or_else(|| dom.root_element());
    let mut pruned_body = parse_subtree(&dom, body, page_url, options);
    if !pruned_body.blocks.is_empty() {
        pruned_body.source_html = Some(html.to_string());
        return pruned_body;
    }

    // Ultimate safety net: never return an empty screen on unusual layouts.
    parse_html(html, page_url)
}

/// Identifies boilerplate chrome subtrees that should be stripped inside Reader Mode.
pub(crate) fn is_reader_clutter_element(el: ElementRef<'_>) -> bool {
    let val = el.value();
    let tag = val.name().to_ascii_lowercase();

    if matches!(
        tag.as_str(),
        "nav" | "aside" | "footer" | "menu" | "form" | "button"
    ) {
        return true;
    }

    if let Some(role) = val.attr("role") {
        let r = role.trim().to_ascii_lowercase();
        if matches!(
            r.as_str(),
            "navigation" | "banner" | "complementary" | "contentinfo" | "search" | "dialog"
        ) {
            return true;
        }
    }

    // Check id / class tokens for obvious boilerplate chrome (avoid matching prose roots).
    if matches!(
        tag.as_str(),
        "div" | "section" | "header" | "ul" | "ol" | "p"
    ) {
        let attrs = combined_id_class(el);
        let has_negative = NEGATIVE_TOKENS.iter().any(|tok| attrs.contains(tok));
        let has_positive = POSITIVE_TOKENS.iter().any(|tok| attrs.contains(tok));
        if has_negative && !has_positive {
            return true;
        }
    }

    // Prune high link-density utility lists/containers (e.g., tag clouds, link navbars).
    if matches!(tag.as_str(), "div" | "ul" | "header") {
        let stats = measure_text_stats(el);
        if stats.total_chars >= 20
            && stats.link_count >= 3
            && stats.paragraph_count == 0
            && stats.link_density() > 0.70
        {
            return true;
        }
    }

    false
}

fn select_best_content_root<'a>(dom: &'a Html) -> Option<ElementRef<'a>> {
    // 1. Prefer semantic `<article>`, `<main>`, or `[role="main"]` containers with real prose.
    let semantic_sel = Selector::parse("article, main, [role='main']").expect("static selector");
    let mut best_semantic: Option<(f64, ElementRef<'a>)> = None;

    for el in dom.select(&semantic_sel) {
        if should_skip_element(el) {
            continue;
        }
        let score = score_candidate(el);
        if score >= 80.0
            && best_semantic
                .as_ref()
                .is_none_or(|(best_score, _)| score > *best_score)
        {
            best_semantic = Some((score, el));
        }
    }
    if let Some((_, el)) = best_semantic {
        return Some(el);
    }

    // 2. Otherwise score general block containers (`section`, `div`).
    let block_sel = Selector::parse("section, div").expect("static selector");
    let mut best: Option<(f64, ElementRef<'a>)> = None;

    for el in dom.select(&block_sel) {
        if should_skip_element(el) || is_reader_clutter_element(el) {
            continue;
        }
        let score = score_candidate(el);
        if score >= 100.0
            && best
                .as_ref()
                .is_none_or(|(best_score, _)| score > *best_score)
        {
            best = Some((score, el));
        }
    }

    best.map(|(_, el)| el)
}

#[derive(Debug, Default)]
struct TextStats {
    total_chars: usize,
    link_chars: usize,
    link_count: usize,
    paragraph_count: usize,
    punctuation_count: usize,
    code_blocks: usize,
}

impl TextStats {
    fn non_link_chars(&self) -> usize {
        self.total_chars.saturating_sub(self.link_chars)
    }

    fn link_density(&self) -> f64 {
        if self.total_chars == 0 {
            0.0
        } else {
            self.link_chars as f64 / self.total_chars as f64
        }
    }
}

fn score_candidate(el: ElementRef<'_>) -> f64 {
    let stats = measure_text_stats(el);
    if stats.non_link_chars() < 60 && stats.code_blocks == 0 {
        return 0.0;
    }

    let mut score = stats.non_link_chars() as f64;
    score += (stats.paragraph_count as f64) * 35.0;
    score += (stats.punctuation_count as f64) * 8.0;
    score += (stats.code_blocks as f64) * 40.0;

    let tag = el.value().name().to_ascii_lowercase();
    if tag == "article" {
        score += 90.0;
    } else if tag == "main" {
        score += 65.0;
    }

    let attrs = combined_id_class(el);
    if POSITIVE_TOKENS.iter().any(|tok| attrs.contains(tok)) {
        score += 45.0;
    }
    if NEGATIVE_TOKENS.iter().any(|tok| attrs.contains(tok)) {
        score -= 120.0;
    }

    // Penalize high link-density containers strongly.
    let density = stats.link_density();
    if density > 0.45 {
        score *= (1.0 - density).max(0.05);
    }

    score.max(0.0)
}

fn measure_text_stats(root: ElementRef<'_>) -> TextStats {
    let mut stats = TextStats::default();
    walk_stats(root, false, &mut stats, 0);
    stats
}

fn walk_stats(el: ElementRef<'_>, in_link: bool, stats: &mut TextStats, depth: usize) {
    if depth > 48 || should_skip_element(el) {
        return;
    }
    let tag = el.value().name().to_ascii_lowercase();
    if depth > 0 && matches!(tag.as_str(), "nav" | "aside" | "footer" | "menu" | "form") {
        return;
    }

    let now_in_link = in_link || tag == "a";
    if tag == "a" && !in_link {
        stats.link_count += 1;
    } else if tag == "p" {
        stats.paragraph_count += 1;
    } else if tag == "pre" {
        stats.code_blocks += 1;
    }

    for child in el.children() {
        match child.value() {
            scraper::Node::Text(t) => {
                let len = t.split_whitespace().map(str::len).sum::<usize>();
                stats.total_chars += len;
                if now_in_link {
                    stats.link_chars += len;
                } else {
                    stats.punctuation_count += t
                        .chars()
                        .filter(|c| matches!(c, '.' | ',' | ';' | ':' | '!' | '?'))
                        .count();
                }
            }
            scraper::Node::Element(_) => {
                if let Some(child_el) = ElementRef::wrap(child) {
                    walk_stats(child_el, now_in_link, stats, depth + 1);
                }
            }
            _ => {}
        }
    }
}

fn combined_id_class(el: ElementRef<'_>) -> String {
    let mut buf = String::new();
    if let Some(id) = el.value().attr("id") {
        buf.push_str(&id.to_ascii_lowercase());
        buf.push(' ');
    }
    if let Some(class) = el.value().attr("class") {
        buf.push_str(&class.to_ascii_lowercase());
    }
    buf
}
