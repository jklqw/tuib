use std::collections::HashMap;

use scraper::{ElementRef, Html, Node, Selector};
use url::Url;

use crate::{
    document::{Anchor, Block, Document, Heading, InlineSpan, Link, SpanStyle, fallback_title},
    forms::{Form, FormControlKind, FormField, FormMethod, SelectOption},
    reader::is_reader_clutter_element,
    sanitize::{sanitize_inline_text, sanitize_terminal_text},
};

pub const DEFAULT_MAX_DOM_DEPTH: usize = 128;
pub const DEFAULT_MAX_BLOCKS: usize = 5_000;

#[derive(Debug, Clone, Copy)]
pub struct ParseOptions {
    pub max_depth: usize,
    pub max_blocks: usize,
    pub reader_pruning: bool,
}

impl Default for ParseOptions {
    fn default() -> Self {
        Self {
            max_depth: DEFAULT_MAX_DOM_DEPTH,
            max_blocks: DEFAULT_MAX_BLOCKS,
            reader_pruning: false,
        }
    }
}

/// Parses an HTML5 string into a render-agnostic [`Document`] IR, resolving links
/// and form actions against `page_url` (and honoring `<base href="...">` if present).
pub fn parse_html(html: &str, page_url: Option<&Url>) -> Document {
    parse_html_with_options(html, page_url, ParseOptions::default())
}

pub fn parse_html_with_options(
    html: &str,
    page_url: Option<&Url>,
    options: ParseOptions,
) -> Document {
    let dom = Html::parse_document(html);
    let body_selector = Selector::parse("body").expect("static selector");
    let root = dom
        .select(&body_selector)
        .next()
        .unwrap_or_else(|| dom.root_element());

    let mut doc = parse_subtree(&dom, root, page_url, options);
    doc.source_html = Some(html.to_string());
    doc
}

pub(crate) fn parse_subtree(
    dom: &Html,
    root: ElementRef<'_>,
    page_url: Option<&Url>,
    options: ParseOptions,
) -> Document {
    let base_url = resolve_base_url(dom, page_url);
    let title = extract_title(dom)
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| fallback_title(page_url, "Untitled"));
    let labels_by_for = collect_for_labels(dom);

    let mut parser = DomWalker {
        page_url: page_url.cloned(),
        base_url,
        max_depth: options.max_depth,
        max_blocks: options.max_blocks,
        truncated: false,
        reader_pruning: options.reader_pruning,
        blocks: Vec::new(),
        links: Vec::new(),
        headings: Vec::new(),
        anchors: Vec::new(),
        forms: Vec::new(),
        form_fields: Vec::new(),
        current_form_id: None,
        current_label_text: None,
        labels_by_for,
        inline: InlineBuilder::default(),
    };

    parser.walk_element(root, InlineCtx::default(), 0);
    parser.flush_paragraph();
    if parser.truncated {
        parser.blocks.push(Block::Quote(vec![InlineSpan::plain(
            "[Document truncated at block limit to keep terminal rendering responsive]",
        )]));
    }

    Document {
        url: page_url.cloned(),
        title,
        blocks: parser.blocks,
        links: parser.links,
        headings: parser.headings,
        anchors: parser.anchors,
        forms: parser.forms,
        form_fields: parser.form_fields,
        source_html: None,
    }
}

fn collect_for_labels(dom: &Html) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let sel = Selector::parse("label[for]").expect("static selector");
    for el in dom.select(&sel) {
        if let Some(for_id) = el.value().attr("for") {
            let key = sanitize_inline_text(for_id).trim().to_string();
            let raw_text: String = el.text().collect();
            let text = collapse_inline_whitespace(&sanitize_inline_text(&raw_text));
            if !key.is_empty() && !text.is_empty() {
                map.entry(key).or_insert(text);
            }
        }
    }
    map
}

pub(crate) fn resolve_base_url(dom: &Html, page_url: Option<&Url>) -> Option<Url> {
    let base_selector = Selector::parse("base[href]").expect("static selector");
    if let Some(base_el) = dom.select(&base_selector).next()
        && let Some(raw_href) = base_el.value().attr("href")
    {
        let href = raw_href.trim();
        if let Ok(abs) = Url::parse(href) {
            return Some(abs);
        }
        if let Some(page) = page_url
            && let Ok(joined) = page.join(href)
        {
            return Some(joined);
        }
    }
    page_url.cloned()
}

pub(crate) fn extract_title(dom: &Html) -> Option<String> {
    let title_selector = Selector::parse("title").expect("static selector");
    let title_el = dom.select(&title_selector).next()?;
    let raw: String = title_el.text().collect();
    let cleaned = collapse_inline_whitespace(&sanitize_inline_text(&raw));
    if cleaned.is_empty() {
        None
    } else {
        Some(cleaned)
    }
}

fn collapse_inline_whitespace(input: &str) -> String {
    input.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[derive(Debug, Clone, Default)]
struct InlineCtx {
    style: SpanStyle,
    link_id: Option<usize>,
}

#[derive(Debug, Default)]
struct InlineBuilder {
    spans: Vec<InlineSpan>,
    pending_space: bool,
}

impl InlineBuilder {
    fn is_empty(&self) -> bool {
        self.spans.is_empty()
    }

    fn push_text(&mut self, raw: &str, style: &SpanStyle, link_id: Option<usize>) {
        let clean = sanitize_inline_text(raw);
        let starts_ws = clean.chars().next().is_some_and(char::is_whitespace);
        let ends_ws = clean.chars().last().is_some_and(char::is_whitespace);

        let words: Vec<&str> = clean.split_whitespace().collect();
        if words.is_empty() {
            if !self.spans.is_empty() {
                self.pending_space = true;
            }
            return;
        }

        let need_leading_space = (self.pending_space || starts_ws) && !self.spans.is_empty();
        let joined = words.join(" ");

        if need_leading_space {
            let same_link = self
                .spans
                .last()
                .is_some_and(|prev| prev.link_id == link_id && prev.style == *style);
            if same_link {
                if let Some(last) = self.spans.last_mut() {
                    last.text.push(' ');
                    last.text.push_str(&joined);
                }
            } else {
                self.push_span(" ".to_string(), SpanStyle::default(), None);
                self.push_span(joined, style.clone(), link_id);
            }
        } else {
            self.push_span(joined, style.clone(), link_id);
        }

        self.pending_space = ends_ws;
    }

    fn push_token(&mut self, token: &str, style: SpanStyle, link_id: Option<usize>) {
        let clean = collapse_inline_whitespace(&sanitize_inline_text(token));
        if clean.is_empty() {
            return;
        }
        if self.pending_space && !self.spans.is_empty() {
            self.push_span(" ".to_string(), SpanStyle::default(), None);
        }
        self.push_span(clean, style, link_id);
        self.pending_space = true;
    }

    fn push_span(&mut self, text: String, style: SpanStyle, link_id: Option<usize>) {
        if text.is_empty() {
            return;
        }
        if let Some(last) = self.spans.last_mut()
            && last.style == style
            && last.link_id == link_id
        {
            last.text.push_str(&text);
            return;
        }
        self.spans.push(InlineSpan {
            text,
            style,
            link_id,
        });
    }

    fn take(&mut self) -> Vec<InlineSpan> {
        self.pending_space = false;
        std::mem::take(&mut self.spans)
    }
}

struct DomWalker {
    page_url: Option<Url>,
    base_url: Option<Url>,
    max_depth: usize,
    max_blocks: usize,
    truncated: bool,
    reader_pruning: bool,
    blocks: Vec<Block>,
    links: Vec<Link>,
    headings: Vec<Heading>,
    anchors: Vec<Anchor>,
    forms: Vec<Form>,
    form_fields: Vec<FormField>,
    current_form_id: Option<usize>,
    current_label_text: Option<String>,
    labels_by_for: HashMap<String, String>,
    inline: InlineBuilder,
}

impl DomWalker {
    fn at_block_limit(&mut self) -> bool {
        if self.blocks.len() >= self.max_blocks {
            self.truncated = true;
            true
        } else {
            false
        }
    }

    fn flush_paragraph(&mut self) {
        if !self.inline.is_empty() {
            let spans = self.inline.take();
            if !self.at_block_limit() {
                self.blocks.push(Block::Paragraph(spans));
            }
        }
    }

    fn should_skip(&self, el: ElementRef<'_>, depth: usize) -> bool {
        if should_skip_element(el) {
            return true;
        }
        if self.reader_pruning && depth > 0 && is_reader_clutter_element(el) {
            return true;
        }
        false
    }

    fn record_anchor(&mut self, el: ElementRef<'_>, block_index: usize) {
        let id_attr = el.value().attr("id").or_else(|| {
            if el.value().name().eq_ignore_ascii_case("a") {
                el.value().attr("name")
            } else {
                None
            }
        });

        if let Some(raw_id) = id_attr {
            let id = sanitize_inline_text(raw_id).trim().to_string();
            if !id.is_empty() && !self.anchors.iter().any(|a| a.id == id) {
                self.anchors.push(Anchor { id, block_index });
            }
        }
    }

    fn resolve_href(&self, raw_href: &str) -> Option<Url> {
        let trimmed = raw_href.trim();
        if trimmed.is_empty() {
            return None;
        }
        let lower = trimmed.to_ascii_lowercase();
        if lower.starts_with("javascript:")
            || lower.starts_with("vbscript:")
            || lower.starts_with("data:")
        {
            return None;
        }

        if let Ok(abs) = Url::parse(trimmed) {
            return Some(abs);
        }

        self.base_url
            .as_ref()
            .and_then(|base| base.join(trimmed).ok())
    }

    fn resolve_form_action(&self, raw_action: Option<&str>) -> Url {
        if let Some(raw) = raw_action
            && let Some(resolved) = self.resolve_href(raw)
        {
            return resolved;
        }
        self.page_url
            .clone()
            .or_else(|| self.base_url.clone())
            .unwrap_or_else(|| Url::parse("about:blank").expect("static url"))
    }

    fn ensure_active_form(&mut self) -> usize {
        if let Some(id) = self.current_form_id {
            return id;
        }
        let id = self.forms.len();
        self.forms.push(Form {
            id,
            action: self.resolve_form_action(None),
            method: FormMethod::Get,
        });
        id
    }

    fn resolve_field_label(&self, el: ElementRef<'_>, fallback_name: &str) -> String {
        if let Some(id_attr) = el.value().attr("id") {
            let key = sanitize_inline_text(id_attr).trim().to_string();
            if let Some(lbl) = self.labels_by_for.get(&key) {
                return lbl.clone();
            }
        }
        if let Some(aria) = el.value().attr("aria-label") {
            let clean = collapse_inline_whitespace(&sanitize_inline_text(aria));
            if !clean.is_empty() {
                return clean;
            }
        }
        if let Some(ref enclosing) = self.current_label_text
            && !enclosing.is_empty()
        {
            return enclosing.clone();
        }
        if let Some(ph) = el.value().attr("placeholder") {
            let clean = collapse_inline_whitespace(&sanitize_inline_text(ph));
            if !clean.is_empty() {
                return clean;
            }
        }
        fallback_name.to_string()
    }

    fn register_form_field(&mut self, name: String, label: String, kind: FormControlKind) {
        let form_id = self.ensure_active_form();
        let field_id = self.form_fields.len();
        let visible = kind.is_visible();
        self.form_fields.push(FormField {
            id: field_id,
            form_id,
            name,
            label,
            kind,
        });
        if visible {
            self.flush_paragraph();
            self.blocks.push(Block::FormControl { field_id });
        }
    }

    fn walk_element(&mut self, el: ElementRef<'_>, ctx: InlineCtx, depth: usize) {
        if depth > self.max_depth || self.at_block_limit() {
            return;
        }
        if self.should_skip(el, depth) {
            return;
        }

        let tag = el.value().name().to_ascii_lowercase();
        match tag.as_str() {
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                self.flush_paragraph();
                let level = tag.as_bytes()[1].saturating_sub(b'0').clamp(1, 6);
                let fragment = el
                    .value()
                    .attr("id")
                    .map(|s| sanitize_inline_text(s).trim().to_string())
                    .filter(|s| !s.is_empty());

                let mut collector = InlineBuilder::default();
                self.collect_inline_into(el, ctx, depth + 1, &mut collector);
                let spans = collector.take();
                if !spans.is_empty() {
                    let block_index = self.blocks.len();
                    let text: String = spans.iter().map(|s| s.text.as_str()).collect();
                    if let Some(ref frag) = fragment {
                        self.anchors.push(Anchor {
                            id: frag.clone(),
                            block_index,
                        });
                    }
                    self.headings.push(Heading {
                        level,
                        text,
                        block_index,
                        fragment: fragment.clone(),
                    });
                    self.blocks.push(Block::Heading {
                        level,
                        spans,
                        fragment,
                    });
                }
            }
            "hr" => {
                self.flush_paragraph();
                self.blocks.push(Block::Rule);
            }
            "br" => {
                self.flush_paragraph();
            }
            "pre" => {
                self.flush_paragraph();
                self.record_anchor(el, self.blocks.len());
                let (lang, raw) = extract_code_block(el);
                let content = sanitize_terminal_text(&raw)
                    .trim_matches('\n')
                    .to_string();
                if !content.is_empty() {
                    self.blocks.push(Block::CodeBlock { lang, content });
                }
            }
            "blockquote" => {
                self.flush_paragraph();
                self.record_anchor(el, self.blocks.len());
                let mut collector = InlineBuilder::default();
                self.collect_inline_into(el, ctx, depth + 1, &mut collector);
                let spans = collector.take();
                if !spans.is_empty() {
                    self.blocks.push(Block::Quote(spans));
                }
            }
            "ul" | "ol" => {
                self.flush_paragraph();
                self.record_anchor(el, self.blocks.len());
                let ordered = tag == "ol";
                let items = self.extract_list_items(el, ctx, depth + 1);
                if !items.is_empty() {
                    self.blocks.push(Block::List { ordered, items });
                }
            }
            "table" => {
                self.flush_paragraph();
                self.record_anchor(el, self.blocks.len());
                if let Some(table_block) = self.extract_table(el, ctx, depth + 1) {
                    self.blocks.push(table_block);
                }
            }
            "form" => {
                self.flush_paragraph();
                self.record_anchor(el, self.blocks.len());
                let form_id = self.forms.len();
                let action = self.resolve_form_action(el.value().attr("action"));
                let method = FormMethod::from_attr(el.value().attr("method"));
                self.forms.push(Form {
                    id: form_id,
                    action,
                    method,
                });
                let prev_form = self.current_form_id.replace(form_id);
                self.walk_children(el, ctx, depth + 1);
                self.flush_paragraph();
                self.current_form_id = prev_form;
            }
            "label" => {
                // Capture direct text of `<label>` so nested `<input>` controls inherit it.
                let direct = collect_direct_text(el);
                let prev = self.current_label_text.clone();
                if !direct.is_empty() {
                    self.current_label_text = Some(direct);
                }
                let has_nested_control = contains_form_control(el);
                if has_nested_control {
                    self.walk_children_controls_only(el, ctx, depth + 1);
                } else {
                    self.walk_children(el, ctx, depth + 1);
                }
                self.current_label_text = prev;
            }
            "input" => {
                self.handle_input_element(el);
            }
            "textarea" => {
                let name = sanitize_inline_text(el.value().attr("name").unwrap_or(""))
                    .trim()
                    .to_string();
                let placeholder =
                    collapse_inline_whitespace(&sanitize_inline_text(el.value().attr("placeholder").unwrap_or("")));
                let raw: String = el.text().collect();
                let value = collapse_inline_whitespace(&sanitize_inline_text(&raw));
                let label = self.resolve_field_label(el, &name);
                self.register_form_field(
                    name,
                    label,
                    FormControlKind::Text { value, placeholder },
                );
            }
            "select" => {
                let name = sanitize_inline_text(el.value().attr("name").unwrap_or(""))
                    .trim()
                    .to_string();
                let label = self.resolve_field_label(el, &name);
                let (options, selected) = extract_select_options(el);
                if !options.is_empty() {
                    self.register_form_field(
                        name,
                        label,
                        FormControlKind::Select { options, selected },
                    );
                }
            }
            "button" => {
                let btn_type = el
                    .value()
                    .attr("type")
                    .map(|s| s.trim().to_ascii_lowercase())
                    .unwrap_or_else(|| "submit".to_string());
                if btn_type == "submit" && self.current_form_id.is_some() {
                    let name = sanitize_inline_text(el.value().attr("name").unwrap_or(""))
                        .trim()
                        .to_string();
                    let value = sanitize_inline_text(el.value().attr("value").unwrap_or(""));
                    let raw: String = el.text().collect();
                    let mut label = collapse_inline_whitespace(&sanitize_inline_text(&raw));
                    if label.is_empty() {
                        label = if !value.is_empty() {
                            value.clone()
                        } else {
                            "Submit".to_string()
                        };
                    }
                    self.register_form_field(
                        name,
                        label.clone(),
                        FormControlKind::Submit { label, value },
                    );
                } else {
                    self.walk_children(el, ctx, depth + 1);
                }
            }
            "p" => {
                self.flush_paragraph();
                self.record_anchor(el, self.blocks.len());
                self.walk_children(el, ctx, depth + 1);
                self.flush_paragraph();
            }
            "div" | "section" | "article" | "main" | "header" | "footer" | "nav" | "aside"
            | "figure" | "figcaption" | "details" | "summary" | "address" | "dl" | "dt" | "dd"
            | "body" | "html" | "fieldset" => {
                self.flush_paragraph();
                self.record_anchor(el, self.blocks.len());
                self.walk_children(el, ctx, depth + 1);
                self.flush_paragraph();
            }
            "a" => {
                self.record_anchor(el, self.blocks.len());
                self.walk_link_into_self(el, ctx, depth + 1);
            }
            "strong" | "b" => {
                let mut next = ctx;
                next.style.bold = true;
                self.walk_children(el, next, depth + 1);
            }
            "em" | "i" | "cite" | "var" => {
                let mut next = ctx;
                next.style.italic = true;
                self.walk_children(el, next, depth + 1);
            }
            "code" | "kbd" | "samp" | "tt" => {
                let mut next = ctx;
                next.style.code = true;
                self.walk_children(el, next, depth + 1);
            }
            "img" => {
                if let Some(alt) = el.value().attr("alt") {
                    let alt = collapse_inline_whitespace(&sanitize_inline_text(alt));
                    if !alt.is_empty() {
                        self.inline
                            .push_token(&format!("[img: {alt}]"), ctx.style, ctx.link_id);
                    }
                }
            }
            _ => {
                self.record_anchor(el, self.blocks.len());
                self.walk_children(el, ctx, depth + 1);
            }
        }
    }

    fn handle_input_element(&mut self, el: ElementRef<'_>) {
        let input_type = el
            .value()
            .attr("type")
            .map(|s| s.trim().to_ascii_lowercase())
            .unwrap_or_else(|| "text".to_string());
        let name = sanitize_inline_text(el.value().attr("name").unwrap_or(""))
            .trim()
            .to_string();
        let value = sanitize_inline_text(el.value().attr("value").unwrap_or(""));
        let placeholder = collapse_inline_whitespace(&sanitize_inline_text(
            el.value().attr("placeholder").unwrap_or(""),
        ));

        match input_type.as_str() {
            "hidden" => {
                self.register_form_field(name, String::new(), FormControlKind::Hidden { value });
            }
            "password" => {
                let label = self.resolve_field_label(el, &name);
                self.register_form_field(
                    name,
                    label,
                    FormControlKind::Password { value, placeholder },
                );
            }
            "checkbox" => {
                let checked = el.value().attr("checked").is_some();
                let submit_val = if value.is_empty() {
                    "on".to_string()
                } else {
                    value
                };
                let label = self.resolve_field_label(el, &name);
                self.register_form_field(
                    name,
                    label,
                    FormControlKind::Checkbox {
                        checked,
                        value: submit_val,
                    },
                );
            }
            "radio" => {
                let checked = el.value().attr("checked").is_some();
                let submit_val = if value.is_empty() {
                    "on".to_string()
                } else {
                    value
                };
                let fallback = if !submit_val.is_empty() {
                    submit_val.as_str()
                } else {
                    name.as_str()
                };
                let label = self.resolve_field_label(el, fallback);
                self.register_form_field(
                    name,
                    label,
                    FormControlKind::Radio {
                        checked,
                        value: submit_val,
                    },
                );
            }
            "submit" | "image" => {
                let label = if !value.is_empty() {
                    value.clone()
                } else if let Some(alt) = el.value().attr("alt") {
                    let clean = collapse_inline_whitespace(&sanitize_inline_text(alt));
                    if clean.is_empty() {
                        "Submit".to_string()
                    } else {
                        clean
                    }
                } else {
                    "Submit".to_string()
                };
                self.register_form_field(
                    name,
                    label.clone(),
                    FormControlKind::Submit { label, value },
                );
            }
            "reset" | "button" | "file" => {}
            _ => {
                // text, search, email, url, tel, number, etc.
                let label = self.resolve_field_label(el, &name);
                self.register_form_field(
                    name,
                    label,
                    FormControlKind::Text { value, placeholder },
                );
            }
        }
    }

    fn walk_children(&mut self, el: ElementRef<'_>, ctx: InlineCtx, depth: usize) {
        if depth > self.max_depth {
            return;
        }
        for child in el.children() {
            match child.value() {
                Node::Text(text) => {
                    self.inline.push_text(text, &ctx.style, ctx.link_id);
                }
                Node::Element(_) => {
                    if let Some(child_el) = ElementRef::wrap(child) {
                        self.walk_element(child_el, ctx.clone(), depth);
                    }
                }
                _ => {}
            }
        }
    }

    fn walk_children_controls_only(&mut self, el: ElementRef<'_>, ctx: InlineCtx, depth: usize) {
        if depth > self.max_depth {
            return;
        }
        for child in el.children() {
            if let Node::Element(_) = child.value()
                && let Some(child_el) = ElementRef::wrap(child)
            {
                self.walk_element(child_el, ctx.clone(), depth);
            }
        }
    }

    fn walk_link_into_self(&mut self, el: ElementRef<'_>, ctx: InlineCtx, depth: usize) {
        let Some(href) = el.value().attr("href").and_then(|h| self.resolve_href(h)) else {
            self.walk_children(el, ctx, depth);
            return;
        };

        let link_id = self.links.len();
        let mut link_ctx = ctx;
        link_ctx.link_id = Some(link_id);

        let before_blocks = self.blocks.len();
        let before_spans = self.inline.spans.len();

        self.walk_children(el, link_ctx, depth);

        let mut text_parts = Vec::new();
        for span in self.inline.spans.iter().skip(before_spans) {
            if span.link_id == Some(link_id) {
                text_parts.push(span.text.as_str());
            }
        }
        for block in self.blocks.iter().skip(before_blocks) {
            collect_link_text_from_block(block, link_id, &mut text_parts);
        }

        let label = collapse_inline_whitespace(&text_parts.join(" "));
        if !label.is_empty() {
            self.links.push(Link {
                id: link_id,
                href,
                text: label,
            });
        }
    }

    fn collect_inline_into(
        &mut self,
        el: ElementRef<'_>,
        ctx: InlineCtx,
        depth: usize,
        out: &mut InlineBuilder,
    ) {
        if depth > self.max_depth || self.should_skip(el, depth) {
            return;
        }

        for child in el.children() {
            match child.value() {
                Node::Text(text) => {
                    out.push_text(text, &ctx.style, ctx.link_id);
                }
                Node::Element(_) => {
                    let Some(child_el) = ElementRef::wrap(child) else {
                        continue;
                    };
                    if self.should_skip(child_el, depth) {
                        continue;
                    }
                    let tag = child_el.value().name().to_ascii_lowercase();
                    match tag.as_str() {
                        "br" => {
                            if !out.is_empty() {
                                out.pending_space = true;
                            }
                        }
                        "strong" | "b" => {
                            let mut next = ctx.clone();
                            next.style.bold = true;
                            self.collect_inline_into(child_el, next, depth + 1, out);
                        }
                        "em" | "i" | "cite" | "var" => {
                            let mut next = ctx.clone();
                            next.style.italic = true;
                            self.collect_inline_into(child_el, next, depth + 1, out);
                        }
                        "code" | "kbd" | "samp" | "tt" => {
                            let mut next = ctx.clone();
                            next.style.code = true;
                            self.collect_inline_into(child_el, next, depth + 1, out);
                        }
                        "a" => {
                            if let Some(href) = child_el
                                .value()
                                .attr("href")
                                .and_then(|h| self.resolve_href(h))
                            {
                                let link_id = self.links.len();
                                let mut next = ctx.clone();
                                next.link_id = Some(link_id);
                                let before = out.spans.len();
                                self.collect_inline_into(child_el, next, depth + 1, out);
                                let label: String = out
                                    .spans
                                    .iter()
                                    .skip(before)
                                    .filter(|s| s.link_id == Some(link_id))
                                    .map(|s| s.text.as_str())
                                    .collect::<Vec<_>>()
                                    .join("");
                                let label = collapse_inline_whitespace(&label);
                                if !label.is_empty() {
                                    self.links.push(Link {
                                        id: link_id,
                                        href,
                                        text: label,
                                    });
                                }
                            } else {
                                self.collect_inline_into(child_el, ctx.clone(), depth + 1, out);
                            }
                        }
                        "img" => {
                            if let Some(alt) = child_el.value().attr("alt") {
                                let alt = collapse_inline_whitespace(&sanitize_inline_text(alt));
                                if !alt.is_empty() {
                                    out.push_token(
                                        &format!("[img: {alt}]"),
                                        ctx.style.clone(),
                                        ctx.link_id,
                                    );
                                }
                            }
                        }
                        _ => {
                            self.collect_inline_into(child_el, ctx.clone(), depth + 1, out);
                        }
                    }
                }
                _ => {}
            }
        }
    }

    fn extract_list_items(
        &mut self,
        list_el: ElementRef<'_>,
        ctx: InlineCtx,
        depth: usize,
    ) -> Vec<Vec<InlineSpan>> {
        let mut items = Vec::new();
        for child in list_el.children() {
            let Some(child_el) = ElementRef::wrap(child) else {
                continue;
            };
            if self.should_skip(child_el, depth) {
                continue;
            }
            if child_el.value().name().eq_ignore_ascii_case("li") {
                let mut collector = InlineBuilder::default();
                self.collect_inline_into(child_el, ctx.clone(), depth + 1, &mut collector);
                let spans = collector.take();
                if !spans.is_empty() {
                    items.push(spans);
                }
            }
        }
        items
    }

    fn extract_table(
        &mut self,
        table_el: ElementRef<'_>,
        ctx: InlineCtx,
        depth: usize,
    ) -> Option<Block> {
        let mut headers: Vec<Vec<InlineSpan>> = Vec::new();
        let mut rows: Vec<Vec<Vec<InlineSpan>>> = Vec::new();

        let mut tr_elements = Vec::new();
        collect_direct_table_rows(table_el, &mut tr_elements);

        for tr in tr_elements {
            let mut row_cells: Vec<Vec<InlineSpan>> = Vec::new();
            let mut all_th = true;
            let mut cell_count = 0usize;

            for child in tr.children() {
                let Some(cell_el) = ElementRef::wrap(child) else {
                    continue;
                };
                if self.should_skip(cell_el, depth) {
                    continue;
                }
                let cell_tag = cell_el.value().name().to_ascii_lowercase();
                if cell_tag != "th" && cell_tag != "td" {
                    continue;
                }
                cell_count += 1;
                if cell_tag != "th" {
                    all_th = false;
                }

                let mut collector = InlineBuilder::default();
                self.collect_inline_into(cell_el, ctx.clone(), depth + 1, &mut collector);
                row_cells.push(collector.take());
            }

            if cell_count == 0 {
                continue;
            }
            let has_any_content = row_cells.iter().any(|c| !c.is_empty());
            if !has_any_content {
                continue;
            }

            if headers.is_empty() && all_th {
                headers = row_cells;
            } else {
                rows.push(row_cells);
            }
        }

        if headers.is_empty() && rows.is_empty() {
            None
        } else {
            Some(Block::Table { headers, rows })
        }
    }
}

fn collect_direct_text(el: ElementRef<'_>) -> String {
    let mut parts = Vec::new();
    for child in el.children() {
        if let Node::Text(t) = child.value() {
            let clean = collapse_inline_whitespace(&sanitize_inline_text(t));
            if !clean.is_empty() {
                parts.push(clean);
            }
        }
    }
    parts.join(" ")
}

fn contains_form_control(el: ElementRef<'_>) -> bool {
    for child in el.children() {
        if let Some(child_el) = ElementRef::wrap(child) {
            let tag = child_el.value().name().to_ascii_lowercase();
            if matches!(tag.as_str(), "input" | "textarea" | "select" | "button")
                || contains_form_control(child_el)
            {
                return true;
            }
        }
    }
    false
}

fn extract_select_options(select_el: ElementRef<'_>) -> (Vec<SelectOption>, usize) {
    let mut options = Vec::new();
    let mut selected = 0usize;
    let opt_sel = Selector::parse("option").expect("static selector");
    for opt in select_el.select(&opt_sel) {
        let raw_label: String = opt.text().collect();
        let label = collapse_inline_whitespace(&sanitize_inline_text(&raw_label));
        let value = opt
            .value()
            .attr("value")
            .map(sanitize_inline_text)
            .unwrap_or_else(|| label.clone());
        let display = if label.is_empty() {
            value.clone()
        } else {
            label
        };
        if opt.value().attr("selected").is_some() {
            selected = options.len();
        }
        options.push(SelectOption {
            value,
            label: display,
        });
    }
    (options, selected)
}

fn collect_direct_table_rows<'a>(el: ElementRef<'a>, out: &mut Vec<ElementRef<'a>>) {
    for child in el.children() {
        let Some(child_el) = ElementRef::wrap(child) else {
            continue;
        };
        if should_skip_element(child_el) {
            continue;
        }
        let tag = child_el.value().name().to_ascii_lowercase();
        match tag.as_str() {
            "tr" => out.push(child_el),
            "thead" | "tbody" | "tfoot" => collect_direct_table_rows(child_el, out),
            _ => {}
        }
    }
}

fn extract_code_block(pre_el: ElementRef<'_>) -> (Option<String>, String) {
    let mut lang = detect_lang_class(pre_el);
    if lang.is_none() {
        for child in pre_el.children() {
            if let Some(child_el) = ElementRef::wrap(child)
                && child_el.value().name().eq_ignore_ascii_case("code")
            {
                lang = detect_lang_class(child_el);
                if lang.is_some() {
                    break;
                }
            }
        }
    }
    let text: String = pre_el.text().collect();
    (lang, text)
}

fn detect_lang_class(el: ElementRef<'_>) -> Option<String> {
    for class in el.value().classes() {
        if let Some(rest) = class
            .strip_prefix("language-")
            .or_else(|| class.strip_prefix("lang-"))
            && !rest.is_empty()
        {
            return Some(sanitize_inline_text(rest));
        }
    }
    None
}

pub(crate) fn should_skip_element(el: ElementRef<'_>) -> bool {
    let val = el.value();
    let tag = val.name().to_ascii_lowercase();
    if matches!(
        tag.as_str(),
        "script"
            | "style"
            | "noscript"
            | "svg"
            | "template"
            | "iframe"
            | "head"
            | "meta"
            | "link"
            | "title"
            | "base"
            | "object"
            | "embed"
            | "audio"
            | "video"
            | "canvas"
            | "dialog"
    ) {
        return true;
    }

    if val.attr("hidden").is_some() {
        return true;
    }

    if val
        .attr("aria-hidden")
        .is_some_and(|v| v.trim().eq_ignore_ascii_case("true"))
    {
        return true;
    }

    if let Some(style) = val.attr("style") {
        let compact: String = style
            .chars()
            .filter(|c| !c.is_ascii_whitespace())
            .collect::<String>()
            .to_ascii_lowercase();
        if compact.contains("display:none") || compact.contains("visibility:hidden") {
            return true;
        }
    }

    false
}

fn collect_link_text_from_block<'a>(
    block: &'a Block,
    link_id: usize,
    out: &mut Vec<&'a str>,
) {
    match block {
        Block::Heading { spans, .. } | Block::Paragraph(spans) | Block::Quote(spans) => {
            for s in spans {
                if s.link_id == Some(link_id) {
                    out.push(&s.text);
                }
            }
        }
        Block::List { items, .. } => {
            for item in items {
                for s in item {
                    if s.link_id == Some(link_id) {
                        out.push(&s.text);
                    }
                }
            }
        }
        Block::Table { headers, rows } => {
            for cell in headers {
                for s in cell {
                    if s.link_id == Some(link_id) {
                        out.push(&s.text);
                    }
                }
            }
            for row in rows {
                for cell in row {
                    for s in cell {
                        if s.link_id == Some(link_id) {
                            out.push(&s.text);
                        }
                    }
                }
            }
        }
        Block::CodeBlock { .. } | Block::FormControl { .. } | Block::Rule => {}
    }
}
