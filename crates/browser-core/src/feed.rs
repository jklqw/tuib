use url::Url;

use crate::{
    document::{Anchor, Block, Document, Heading, InlineSpan, Link, fallback_title},
    sanitize::sanitize_inline_text,
};

/// Returns `true` if the leading slice of an XML document looks like an RSS or Atom feed.
pub fn looks_like_feed(xml: &str) -> bool {
    let head: String = xml
        .chars()
        .take(1024)
        .collect::<String>()
        .to_ascii_lowercase();
    head.contains("<rss") || head.contains("<feed") || head.contains("<rdf:rdf")
}

/// Parses an RSS 2.0 or Atom XML feed into a clean, navigable [`Document`] IR
/// with clickable entry links, timestamps, and sanitized plain-text summaries.
pub fn parse_feed(xml: &str, page_url: Option<&Url>) -> Document {
    let is_atom = detect_atom(xml);
    if is_atom {
        parse_atom(xml, page_url)
    } else {
        parse_rss(xml, page_url)
    }
}

fn detect_atom(xml: &str) -> bool {
    let head: String = xml
        .chars()
        .take(1024)
        .collect::<String>()
        .to_ascii_lowercase();
    head.contains("<feed") && !head.contains("<rss")
}

fn parse_rss(xml: &str, page_url: Option<&Url>) -> Document {
    let channel = extract_first_tag_body(xml, "channel").unwrap_or(xml);
    let header_slice = channel.split("<item").next().unwrap_or(channel);

    let title = extract_first_tag_text(header_slice, "title")
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| fallback_title(page_url, "RSS Feed"));
    let description = extract_first_tag_text(header_slice, "description");
    let site_link = extract_first_tag_text(header_slice, "link")
        .and_then(|raw| resolve_feed_url(&raw, page_url));

    let items = extract_all_elements(channel, "item");
    let mut builder = FeedDocBuilder::new(page_url, title, "RSS", description, site_link);

    for item in items.into_iter().take(200) {
        let item_title = extract_first_tag_text(item, "title")
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "(Untitled item)".to_string());
        let item_link = extract_first_tag_text(item, "link")
            .or_else(|| extract_first_tag_text(item, "guid"))
            .and_then(|raw| resolve_feed_url(&raw, page_url));
        let published = extract_first_tag_text(item, "pubDate")
            .or_else(|| extract_first_tag_text(item, "dc:date"));
        let summary = extract_first_tag_text(item, "description")
            .or_else(|| extract_first_tag_text(item, "content:encoded"))
            .map(|s| strip_html_tags(&s));

        builder.push_entry(item_title, item_link, published, summary);
    }

    builder.finish(xml.to_string())
}

fn parse_atom(xml: &str, page_url: Option<&Url>) -> Document {
    let header_slice = xml.split("<entry").next().unwrap_or(xml);

    let title = extract_first_tag_text(header_slice, "title")
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| fallback_title(page_url, "Atom Feed"));
    let subtitle = extract_first_tag_text(header_slice, "subtitle");
    let site_link = extract_atom_link(header_slice, page_url);

    let entries = extract_all_elements(xml, "entry");
    let mut builder = FeedDocBuilder::new(page_url, title, "Atom", subtitle, site_link);

    for entry in entries.into_iter().take(200) {
        let entry_title = extract_first_tag_text(entry, "title")
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "(Untitled entry)".to_string());
        let entry_link = extract_atom_link(entry, page_url);
        let updated = extract_first_tag_text(entry, "published")
            .or_else(|| extract_first_tag_text(entry, "updated"));
        let summary = extract_first_tag_text(entry, "summary")
            .or_else(|| extract_first_tag_text(entry, "content"))
            .map(|s| strip_html_tags(&s));

        builder.push_entry(entry_title, entry_link, updated, summary);
    }

    builder.finish(xml.to_string())
}

struct FeedDocBuilder {
    url: Option<Url>,
    title: String,
    blocks: Vec<Block>,
    links: Vec<Link>,
    headings: Vec<Heading>,
    anchors: Vec<Anchor>,
    entry_count: usize,
}

impl FeedDocBuilder {
    fn new(
        page_url: Option<&Url>,
        title: String,
        kind: &str,
        description: Option<String>,
        site_link: Option<Url>,
    ) -> Self {
        let mut builder = Self {
            url: page_url.cloned(),
            title: title.clone(),
            blocks: Vec::new(),
            links: Vec::new(),
            headings: Vec::new(),
            anchors: Vec::new(),
            entry_count: 0,
        };

        builder.headings.push(Heading {
            level: 1,
            text: title.clone(),
            block_index: 0,
            fragment: Some("top".to_string()),
        });
        builder.anchors.push(Anchor {
            id: "top".to_string(),
            block_index: 0,
        });
        builder.blocks.push(Block::Heading {
            level: 1,
            spans: vec![InlineSpan::plain(format!("{title} [{kind}]"))],
            fragment: Some("top".to_string()),
        });

        let mut meta_spans = Vec::new();
        if let Some(desc) = description
            .map(|d| strip_html_tags(&d))
            .filter(|s| !s.is_empty())
        {
            meta_spans.push(InlineSpan::italic(desc));
        }
        if let Some(href) = site_link {
            if !meta_spans.is_empty() {
                meta_spans.push(InlineSpan::plain(" — "));
            }
            let id = builder.links.len();
            builder.links.push(Link {
                id,
                href,
                text: "Visit Website".to_string(),
            });
            meta_spans.push(InlineSpan::link("Visit Website", id));
        }
        if !meta_spans.is_empty() {
            builder.blocks.push(Block::Paragraph(meta_spans));
        }
        builder.blocks.push(Block::Rule);
        builder
    }

    fn push_entry(
        &mut self,
        title: String,
        href: Option<Url>,
        date: Option<String>,
        summary: Option<String>,
    ) {
        self.entry_count += 1;
        let frag = format!("entry-{}", self.entry_count);
        let block_index = self.blocks.len();

        let spans = if let Some(url) = href {
            let id = self.links.len();
            self.links.push(Link {
                id,
                href: url,
                text: title.clone(),
            });
            vec![InlineSpan::link(title.clone(), id)]
        } else {
            vec![InlineSpan::plain(title.clone())]
        };

        self.headings.push(Heading {
            level: 2,
            text: title,
            block_index,
            fragment: Some(frag.clone()),
        });
        self.anchors.push(Anchor {
            id: frag.clone(),
            block_index,
        });
        self.blocks.push(Block::Heading {
            level: 2,
            spans,
            fragment: Some(frag),
        });

        if let Some(d) = date.filter(|s| !s.is_empty()) {
            self.blocks
                .push(Block::Paragraph(vec![InlineSpan::code(d)]));
        }

        if let Some(body) = summary.filter(|s| !s.is_empty()) {
            let clipped = truncate_chars(&body, 600);
            self.blocks
                .push(Block::Quote(vec![InlineSpan::plain(clipped)]));
        }
    }

    fn finish(mut self, raw_xml: String) -> Document {
        if self.entry_count == 0 {
            self.blocks.push(Block::Paragraph(vec![InlineSpan::italic(
                "This feed contains no items.",
            )]));
        }
        Document {
            url: self.url,
            title: self.title,
            blocks: self.blocks,
            links: self.links,
            headings: self.headings,
            anchors: self.anchors,
            forms: Vec::new(),
            form_fields: Vec::new(),
            source_html: Some(raw_xml),
        }
    }
}

fn resolve_feed_url(raw: &str, base: Option<&Url>) -> Option<Url> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(abs) = Url::parse(trimmed)
        && matches!(abs.scheme(), "http" | "https")
    {
        return Some(abs);
    }
    base.and_then(|b| b.join(trimmed).ok())
        .filter(|u| matches!(u.scheme(), "http" | "https"))
}

fn extract_all_elements<'a>(xml: &'a str, tag: &str) -> Vec<&'a str> {
    let lower = xml.to_ascii_lowercase();
    let open_pat = format!("<{}", tag.to_ascii_lowercase());
    let close_pat = format!("</{}>", tag.to_ascii_lowercase());
    let mut results = Vec::new();
    let mut cursor = 0usize;

    while let Some(rel_start) = lower[cursor..].find(&open_pat) {
        let start = cursor + rel_start;
        let after_name = start + open_pat.len();
        let next_byte = lower.as_bytes().get(after_name).copied();
        if !matches!(next_byte, Some(b'>' | b' ' | b'\t' | b'\r' | b'\n' | b'/')) {
            cursor = after_name;
            continue;
        }
        let Some(rel_open_end) = lower[after_name..].find('>') else {
            break;
        };
        let content_start = after_name + rel_open_end + 1;
        if lower.as_bytes().get(content_start.saturating_sub(2)) == Some(&b'/') {
            cursor = content_start;
            continue;
        }
        let Some(rel_close) = lower[content_start..].find(&close_pat) else {
            break;
        };
        let content_end = content_start + rel_close;
        results.push(&xml[content_start..content_end]);
        cursor = content_end + close_pat.len();
    }

    results
}

fn extract_first_tag_body<'a>(xml: &'a str, tag: &str) -> Option<&'a str> {
    extract_all_elements(xml, tag).into_iter().next()
}

fn extract_first_tag_text(xml: &str, tag: &str) -> Option<String> {
    let body = extract_first_tag_body(xml, tag)?;
    let decoded = decode_xml_text(body);
    let collapsed = decoded.split_whitespace().collect::<Vec<_>>().join(" ");
    let clean = sanitize_inline_text(&collapsed);
    (!clean.is_empty()).then_some(clean)
}

fn extract_atom_link(xml: &str, base: Option<&Url>) -> Option<Url> {
    let lower = xml.to_ascii_lowercase();
    let mut cursor = 0usize;
    let mut fallback: Option<Url> = None;

    while let Some(rel) = lower[cursor..].find("<link") {
        let start = cursor + rel;
        let after = start + 5;
        let next_b = lower.as_bytes().get(after).copied();
        if !matches!(next_b, Some(b' ' | b'\t' | b'\r' | b'\n' | b'>' | b'/')) {
            cursor = after;
            continue;
        }
        let Some(rel_end) = xml[after..].find('>') else {
            break;
        };
        let tag_attrs = &xml[after..after + rel_end];
        cursor = after + rel_end + 1;

        let Some(href_raw) = extract_attr(tag_attrs, "href") else {
            continue;
        };
        let decoded_href = decode_xml_entities(&href_raw);
        let Some(url) = resolve_feed_url(&decoded_href, base) else {
            continue;
        };

        let rel_attr = extract_attr(tag_attrs, "rel")
            .map(|r| r.to_ascii_lowercase())
            .unwrap_or_else(|| "alternate".to_string());
        if rel_attr == "alternate" {
            return Some(url);
        }
        if fallback.is_none() && rel_attr != "self" {
            fallback = Some(url);
        }
    }

    fallback
}

fn extract_attr(attrs: &str, name: &str) -> Option<String> {
    let lower = attrs.to_ascii_lowercase();
    let pat = format!("{}=", name.to_ascii_lowercase());
    let mut pos = 0usize;
    while let Some(rel) = lower[pos..].find(&pat) {
        let start = pos + rel;
        let boundary_ok = start == 0 || lower.as_bytes()[start - 1].is_ascii_whitespace();
        if !boundary_ok {
            pos = start + pat.len();
            continue;
        }
        let rest = attrs[start + pat.len()..].trim_start();
        if let Some(after_q) = rest.strip_prefix('"') {
            let end = after_q.find('"')?;
            return Some(after_q[..end].to_string());
        }
        if let Some(after_q) = rest.strip_prefix('\'') {
            let end = after_q.find('\'')?;
            return Some(after_q[..end].to_string());
        }
        let end = rest
            .find(|c: char| c.is_ascii_whitespace() || c == '/' || c == '>')
            .unwrap_or(rest.len());
        return Some(rest[..end].to_string());
    }
    None
}

fn decode_xml_text(raw: &str) -> String {
    let mut s = raw.trim().to_string();
    // Unwrap CDATA sections (`<![CDATA[...]]>`)
    while let Some(start) = s.find("<![CDATA[") {
        let rest = &s[start + 9..];
        let Some(end) = rest.find("]]>") else {
            break;
        };
        let inner = rest[..end].to_string();
        s.replace_range(start..start + 9 + end + 3, &inner);
    }
    decode_xml_entities(&s)
}

fn decode_xml_entities(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after = &rest[amp + 1..];
        if let Some(semi) = after.find(';')
            && semi <= 12
        {
            let entity = &after[..semi];
            let decoded = match entity {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                "nbsp" => Some(' '),
                num if num.starts_with("#x") || num.starts_with("#X") => {
                    u32::from_str_radix(&num[2..], 16)
                        .ok()
                        .and_then(char::from_u32)
                }
                num if num.starts_with('#') => {
                    num[1..].parse::<u32>().ok().and_then(char::from_u32)
                }
                _ => None,
            };
            if let Some(ch) = decoded {
                out.push(ch);
                rest = &after[semi + 1..];
                continue;
            }
        }
        out.push('&');
        rest = after;
    }
    out.push_str(rest);
    out
}

fn strip_html_tags(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut in_tag = false;
    let mut tag_buf = String::new();
    for ch in input.chars() {
        match ch {
            '<' => {
                in_tag = true;
                tag_buf.clear();
            }
            '>' if in_tag => {
                in_tag = false;
                let tag_name = tag_buf
                    .trim_start_matches('/')
                    .split(|c: char| c.is_ascii_whitespace() || c == '/')
                    .next()
                    .unwrap_or("")
                    .to_ascii_lowercase();
                if matches!(
                    tag_name.as_str(),
                    "p" | "br"
                        | "div"
                        | "li"
                        | "ul"
                        | "ol"
                        | "tr"
                        | "td"
                        | "th"
                        | "h1"
                        | "h2"
                        | "h3"
                        | "h4"
                        | "h5"
                        | "h6"
                        | "blockquote"
                        | "pre"
                        | "hr"
                        | "section"
                        | "article"
                ) {
                    out.push(' ');
                }
            }
            _ if in_tag => tag_buf.push(ch),
            _ => out.push(ch),
        }
    }
    let collapsed = out.split_whitespace().collect::<Vec<_>>().join(" ");
    sanitize_inline_text(&collapsed)
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    let mut chars = text.chars();
    let collected: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{collected}…")
    } else {
        collected
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_rss_and_atom_feeds_with_cdata_and_entities() {
        let rss = r#"<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0"><channel>
  <title>Rust &amp; Systems News</title>
  <link>https://systems.example.org/</link>
  <description>Weekly engineering notes</description>
  <item>
    <title><![CDATA[Building a Fast <TUI> Browser]]></title>
    <link>https://systems.example.org/tui</link>
    <pubDate>Sun, 27 Dec 2026 10:00:00 GMT</pubDate>
    <description>&lt;p&gt;Zero-JS terminal browsing in &lt;b&gt;Rust&lt;/b&gt;.&lt;/p&gt;</description>
  </item>
</channel></rss>"#;

        assert!(looks_like_feed(rss));
        let base = Url::parse("https://systems.example.org/feed.xml").unwrap();
        let doc = parse_feed(rss, Some(&base));
        assert_eq!(doc.title, "Rust & Systems News");
        assert_eq!(doc.links.len(), 2);
        assert_eq!(doc.links[0].href.as_str(), "https://systems.example.org/");
        assert_eq!(
            doc.links[1].href.as_str(),
            "https://systems.example.org/tui"
        );
        let summary = doc.debug_summary();
        assert!(summary.contains("Building a Fast <TUI> Browser"));
        assert!(summary.contains("Zero-JS terminal browsing in Rust."));

        let atom = r#"<?xml version="1.0" encoding="utf-8"?>
<feed xmlns="http://www.w3.org/2005/Atom">
  <title>Kernel Releases</title>
  <link href="https://kernel.example.org/feed.atom" rel="self"/>
  <link href="https://kernel.example.org/" rel="alternate"/>
  <entry>
    <title>Release 7.0</title>
    <link href="/releases/7.0" rel="alternate"/>
    <updated>2026-12-27T12:00:00Z</updated>
    <summary>Performance &amp; security improvements.</summary>
  </entry>
</feed>"#;
        let atom_base = Url::parse("https://kernel.example.org/feed.atom").unwrap();
        let adoc = parse_feed(atom, Some(&atom_base));
        assert_eq!(adoc.title, "Kernel Releases");
        assert_eq!(
            adoc.links[1].href.as_str(),
            "https://kernel.example.org/releases/7.0"
        );
    }
}
