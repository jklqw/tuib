use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
};

use url::Url;

use crate::{
    document::{Block, Document, InlineSpan},
    error::CoreError,
    sanitize::sanitize_inline_text,
};

/// Export format supported by [`export_document`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportFormat {
    Markdown,
    PlainText,
}

impl ExportFormat {
    pub fn extension(self) -> &'static str {
        match self {
            ExportFormat::Markdown => "md",
            ExportFormat::PlainText => "txt",
        }
    }
}

/// Converts a [`Document`] IR into clean Markdown (`.md`) or plain text (`.txt`).
pub fn export_document(doc: &Document, format: ExportFormat) -> String {
    match format {
        ExportFormat::Markdown => to_markdown(doc),
        ExportFormat::PlainText => to_plain_text(doc),
    }
}

/// Renders `doc` as clean GitHub-style Markdown, resolving inline link IDs
/// and preserving headings, lists, blockquotes, fenced code blocks, and tables.
pub fn to_markdown(doc: &Document) -> String {
    let mut out = String::new();

    if let Some(ref url) = doc.url
        && matches!(url.scheme(), "http" | "https" | "file")
    {
        out.push_str(&format!("<!-- Source: {} -->\n\n", url.as_str()));
    }

    for block in &doc.blocks {
        match block {
            Block::Heading { level, spans, .. } => {
                let hashes = "#".repeat((*level).clamp(1, 6) as usize);
                let content = render_spans_markdown(spans, &doc.links);
                out.push_str(&format!("{hashes} {content}\n\n"));
            }
            Block::Paragraph(spans) => {
                out.push_str(&render_spans_markdown(spans, &doc.links));
                out.push_str("\n\n");
            }
            Block::List { ordered, items } => {
                for (idx, item) in items.iter().enumerate() {
                    let marker = if *ordered {
                        format!("{}. ", idx + 1)
                    } else {
                        "- ".to_string()
                    };
                    out.push_str(&marker);
                    out.push_str(&render_spans_markdown(item, &doc.links));
                    out.push('\n');
                }
                out.push('\n');
            }
            Block::Quote(spans) => {
                let body = render_spans_markdown(spans, &doc.links);
                for line in body.lines() {
                    out.push_str(&format!("> {line}\n"));
                }
                out.push('\n');
            }
            Block::CodeBlock { lang, content } => {
                let info = lang.as_deref().unwrap_or("");
                let fence = choose_code_fence(content);
                out.push_str(&format!("{fence}{info}\n{content}\n{fence}\n\n"));
            }
            Block::MathBlock { raw, rendered } => {
                let body = if raw.trim().is_empty() {
                    rendered.as_str()
                } else {
                    raw.as_str()
                };
                out.push_str(&format!("$$\n{body}\n$$\n\n"));
            }
            Block::Image { url, alt, .. } => {
                out.push_str(&format!("![{alt}]({url})\n\n"));
            }
            Block::Table { headers, rows } => {
                let col_count = rows
                    .iter()
                    .map(Vec::len)
                    .max()
                    .unwrap_or(0)
                    .max(headers.len());
                if col_count == 0 {
                    continue;
                }
                if !headers.is_empty() {
                    let row_str = (0..col_count)
                        .map(|i| {
                            headers
                                .get(i)
                                .map(|c| escape_md_cell(&render_spans_markdown(c, &doc.links)))
                                .unwrap_or_default()
                        })
                        .collect::<Vec<_>>()
                        .join(" | ");
                    let sep = vec!["---"; col_count].join(" | ");
                    out.push_str(&format!("| {row_str} |\n| {sep} |\n"));
                } else {
                    let empty = vec![""; col_count].join(" | ");
                    let sep = vec!["---"; col_count].join(" | ");
                    out.push_str(&format!("| {empty} |\n| {sep} |\n"));
                }
                for row in rows {
                    let row_str = (0..col_count)
                        .map(|i| {
                            row.get(i)
                                .map(|c| escape_md_cell(&render_spans_markdown(c, &doc.links)))
                                .unwrap_or_default()
                        })
                        .collect::<Vec<_>>()
                        .join(" | ");
                    out.push_str(&format!("| {row_str} |\n"));
                }
                out.push('\n');
            }
            Block::NavBar(items) => {
                let joined = items
                    .iter()
                    .map(|spans| render_spans_markdown(spans, &doc.links))
                    .collect::<Vec<_>>()
                    .join(" · ");
                out.push_str(&joined);
                out.push_str("\n\n");
            }
            Block::FormControl { field_id } => {
                if let Some(field) = doc.form_fields.get(*field_id)
                    && field.kind.is_visible()
                {
                    out.push_str(&format!("*[Form control: {}]*\n\n", field.display_label()));
                }
            }
            Block::Rule => {
                out.push_str("---\n\n");
            }
        }
    }

    out.trim_end().to_string() + "\n"
}

/// Renders `doc` as clean readable plain text with a reference link index appended.
pub fn to_plain_text(doc: &Document) -> String {
    let mut out = String::new();
    out.push_str(&doc.title);
    out.push('\n');
    if let Some(ref url) = doc.url {
        out.push_str(url.as_str());
        out.push('\n');
    }
    out.push_str(&"=".repeat(doc.title.chars().count().clamp(8, 72)));
    out.push_str("\n\n");

    for block in &doc.blocks {
        match block {
            Block::Heading { level, spans, .. } => {
                let text = render_spans_plain(spans, true);
                out.push_str(&text);
                out.push('\n');
                let underline = if *level == 1 { '=' } else { '-' };
                out.push_str(
                    &underline
                        .to_string()
                        .repeat(text.chars().count().clamp(4, 72)),
                );
                out.push_str("\n\n");
            }
            Block::Paragraph(spans) => {
                out.push_str(&render_spans_plain(spans, true));
                out.push_str("\n\n");
            }
            Block::List { ordered, items } => {
                for (idx, item) in items.iter().enumerate() {
                    let marker = if *ordered {
                        format!("{}. ", idx + 1)
                    } else {
                        "* ".to_string()
                    };
                    out.push_str(&marker);
                    out.push_str(&render_spans_plain(item, true));
                    out.push('\n');
                }
                out.push('\n');
            }
            Block::Quote(spans) => {
                out.push_str("| ");
                out.push_str(&render_spans_plain(spans, true));
                out.push_str("\n\n");
            }
            Block::CodeBlock { content, .. } => {
                for line in content.lines() {
                    out.push_str("    ");
                    out.push_str(line);
                    out.push('\n');
                }
                out.push('\n');
            }
            Block::MathBlock { rendered, .. } => {
                for line in rendered.lines() {
                    out.push_str("    ");
                    out.push_str(line);
                    out.push('\n');
                }
                out.push('\n');
            }
            Block::Image { url, alt, .. } => {
                let label = if alt.is_empty() {
                    "image"
                } else {
                    alt.as_str()
                };
                out.push_str(&format!("[img: {label}] ({url})\n\n"));
            }
            Block::Table { headers, rows } => {
                if !headers.is_empty() {
                    let h = headers
                        .iter()
                        .map(|c| render_spans_plain(c, true))
                        .collect::<Vec<_>>()
                        .join(" | ");
                    out.push_str(&h);
                    out.push('\n');
                    out.push_str(&"-".repeat(h.chars().count().clamp(4, 72)));
                    out.push('\n');
                }
                for row in rows {
                    let r = row
                        .iter()
                        .map(|c| render_spans_plain(c, true))
                        .collect::<Vec<_>>()
                        .join(" | ");
                    out.push_str(&r);
                    out.push('\n');
                }
                out.push('\n');
            }
            Block::NavBar(items) => {
                let joined = items
                    .iter()
                    .map(|spans| render_spans_plain(spans, true))
                    .collect::<Vec<_>>()
                    .join(" | ");
                out.push_str(&joined);
                out.push_str("\n\n");
            }
            Block::FormControl { .. } => {}
            Block::Rule => {
                out.push_str("----------------------------------------\n\n");
            }
        }
    }

    if !doc.links.is_empty() {
        out.push_str("References\n----------\n");
        for link in &doc.links {
            out.push_str(&format!("[{}] {}\n", link.id + 1, link.href));
        }
    }

    out.trim_end().to_string() + "\n"
}

fn render_spans_markdown(spans: &[InlineSpan], links: &[crate::document::Link]) -> String {
    let mut out = String::new();
    let mut i = 0usize;
    while i < spans.len() {
        if let Some(link_id) = spans[i].link_id {
            let mut inner = String::new();
            while i < spans.len() && spans[i].link_id == Some(link_id) {
                inner.push_str(&format_styled_md(&spans[i]));
                i += 1;
            }
            if let Some(link) = links.get(link_id) {
                out.push_str(&format!("[{inner}]({})", link.href.as_str()));
            } else {
                out.push_str(&inner);
            }
        } else {
            out.push_str(&format_styled_md(&spans[i]));
            i += 1;
        }
    }
    out
}

fn format_styled_md(span: &InlineSpan) -> String {
    let mut text = span.text.clone();
    if span.style.code {
        let ticks = if text.contains('`') { "``" } else { "`" };
        text = format!("{ticks}{text}{ticks}");
    }
    if span.style.bold && span.style.italic {
        format!("***{text}***")
    } else if span.style.bold {
        format!("**{text}**")
    } else if span.style.italic {
        format!("*{text}*")
    } else {
        text
    }
}

fn render_spans_plain(spans: &[InlineSpan], append_link_refs: bool) -> String {
    let mut out = String::new();
    let mut i = 0usize;
    while i < spans.len() {
        if let Some(link_id) = spans[i].link_id {
            while i < spans.len() && spans[i].link_id == Some(link_id) {
                out.push_str(&spans[i].text);
                i += 1;
            }
            if append_link_refs {
                out.push_str(&format!("[{}]", link_id + 1));
            }
        } else {
            out.push_str(&spans[i].text);
            i += 1;
        }
    }
    out
}

fn choose_code_fence(content: &str) -> &'static str {
    if content.contains("```") {
        "````"
    } else {
        "```"
    }
}

fn escape_md_cell(cell: &str) -> String {
    cell.replace('|', "\\|").replace('\n', " ")
}

/// Derives a safe filesystem filename stem from a page title or URL (stripping
/// directory traversal, control characters, BiDi overrides, and OS-reserved symbols).
pub fn sanitize_filename(raw: &str, max_stem_len: usize) -> String {
    let cleaned = sanitize_inline_text(raw);
    let mut out = String::with_capacity(cleaned.len().min(max_stem_len));
    let mut last_dash = false;

    for ch in cleaned.chars() {
        let allowed = ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-');
        if allowed {
            out.push(ch.to_ascii_lowercase());
            last_dash = ch == '-';
        } else if (ch.is_whitespace() || matches!(ch, '.' | '/' | '\\' | ':' | '|' | '?'))
            && !last_dash
            && !out.is_empty()
        {
            out.push('-');
            last_dash = true;
        }
        if out.len() >= max_stem_len {
            break;
        }
    }

    let trimmed = out.trim_matches(['-', '_', '.']).to_string();
    if trimmed.is_empty() {
        "page".to_string()
    } else {
        trimmed
    }
}

/// Derives a safe download filename from a target URL's final path segment,
/// rejecting path traversal (`..`, `/`, `\`) and leading dots.
pub fn safe_download_filename(url: &Url, fallback_ext: Option<&str>) -> String {
    let segment = url
        .path_segments()
        .and_then(|mut segs| segs.next_back())
        .unwrap_or("")
        .trim();

    let clean = sanitize_inline_text(segment);
    let base = clean
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("")
        .trim_matches(['.', ' ', '\t']);

    let mut safe = String::new();
    for ch in base.chars() {
        if ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-') {
            safe.push(ch);
        } else {
            safe.push('_');
        }
        if safe.len() >= 120 {
            break;
        }
    }
    let safe = safe.trim_matches(['.', '_', '-']).to_string();
    if !safe.is_empty() && safe != "." && safe != ".." {
        return safe;
    }

    let host_stem = url
        .host_str()
        .map(|h| sanitize_filename(h, 48))
        .unwrap_or_else(|| "download".to_string());
    match fallback_ext {
        Some(ext) if !ext.is_empty() => format!("{host_stem}.{ext}"),
        _ => host_stem,
    }
}

/// Returns a non-colliding file path inside `dir` by appending `-1`, `-2`, ... if `filename` exists.
pub fn unique_output_path(dir: &Path, filename: &str) -> PathBuf {
    let candidate = dir.join(filename);
    if !candidate.exists() {
        return candidate;
    }

    let (stem, ext) = match filename.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() && !e.is_empty() => (s, Some(e)),
        _ => (filename, None),
    };

    for idx in 1..10_000 {
        let numbered = match ext {
            Some(e) => format!("{stem}-{idx}.{e}"),
            None => format!("{stem}-{idx}"),
        };
        let next = dir.join(numbered);
        if !next.exists() {
            return next;
        }
    }

    dir.join(format!("{stem}-copy"))
}

/// Writes exported content cleanly to `path`, creating parent directories if needed.
pub fn write_export_file(path: &Path, content: &str) -> Result<(), CoreError> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    let mut file = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(path)?;
    file.write_all(content.as_bytes())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::html::parse_html;

    #[test]
    fn exports_markdown_and_plain_text_with_links_tables_and_code() {
        let html = r#"<!DOCTYPE html><html><head><title>Export Test</title></head><body>
            <h1>Hello World</h1>
            <p>Visit <a href="/docs"><strong>the docs</strong></a> and run <code>cargo test</code>.</p>
            <table>
              <tr><th>Key</th><th>Value</th></tr>
              <tr><td>a|b</td><td>1</td></tr>
            </table>
            <pre><code class="language-rust">fn main() {}</code></pre>
        </body></html>"#;
        let url = Url::parse("https://example.com/guide").unwrap();
        let doc = parse_html(html, Some(&url));

        let md = export_document(&doc, ExportFormat::Markdown);
        assert!(md.contains("<!-- Source: https://example.com/guide -->"));
        assert!(md.contains("# Hello World"));
        assert!(md.contains("[**the docs**](https://example.com/docs)"));
        assert!(md.contains("`cargo test`"));
        assert!(md.contains("| a\\|b | 1 |"));
        assert!(md.contains("```rust\nfn main() {}\n```"));

        let txt = export_document(&doc, ExportFormat::PlainText);
        assert!(txt.contains("Hello World"));
        assert!(txt.contains("the docs[1]"));
        assert!(txt.contains("[1] https://example.com/docs"));
    }

    #[test]
    fn sanitizes_filenames_against_traversal_and_control_chars() {
        assert_eq!(
            sanitize_filename("../../etc/passwd\x1b[31m!?", 64),
            "etc-passwd"
        );
        let u = Url::parse("https://example.org/files/report%20v2.pdf").unwrap();
        assert_eq!(safe_download_filename(&u, Some("bin")), "report_20v2.pdf");

        let root = Url::parse("https://example.org/").unwrap();
        assert_eq!(
            safe_download_filename(&root, Some("html")),
            "example-org.html"
        );
    }

    #[test]
    fn unique_output_path_avoids_overwriting_existing_files() {
        let dir = std::env::temp_dir().join(format!("tui-browser-uniq-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let p0 = unique_output_path(&dir, "note.md");
        assert_eq!(p0, dir.join("note.md"));
        fs::write(&p0, "first").unwrap();

        let p1 = unique_output_path(&dir, "note.md");
        assert_eq!(p1, dir.join("note-1.md"));

        let _ = fs::remove_dir_all(&dir);
    }
}
