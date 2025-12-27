use std::{
    fs,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};
use url::Url;

use crate::{
    crypto::{read_protected_bytes, write_protected_bytes},
    document::{Anchor, Block, Document, Heading, InlineSpan, Link, SpanStyle},
    error::CoreError,
    export::{sanitize_filename, to_plain_text},
    sanitize::sanitize_inline_text,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedEntry {
    pub id: String,
    pub title: String,
    pub url: String,
    pub saved_at_unix: u64,
    pub html_filename: String,
    pub excerpt: String,
}

/// Persistent offline reading archive stored under `<data_dir>/saved/`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedArchive {
    pub entries: Vec<SavedEntry>,
}

impl SavedArchive {
    pub fn load_from_dir(dir: &Path, passphrase: Option<&str>) -> Result<Self, CoreError> {
        let index_path = dir.join("index.json");
        if !index_path.exists() {
            return Ok(Self::default());
        }
        let bytes = read_protected_bytes(&index_path, passphrase)?;
        let text = String::from_utf8_lossy(&bytes);
        let archive: Self = serde_json::from_str(&text)
            .map_err(|e| CoreError::Io(std::io::Error::other(e.to_string())))?;
        Ok(archive)
    }

    pub fn save_index(&self, dir: &Path, passphrase: Option<&str>) -> Result<(), CoreError> {
        fs::create_dir_all(dir)?;
        let index_path = dir.join("index.json");
        let json = serde_json::to_string_pretty(self)
            .map_err(|e| CoreError::Io(std::io::Error::other(e.to_string())))?;
        write_protected_bytes(&index_path, json.as_bytes(), passphrase)
    }

    /// Saves a self-contained HTML snapshot of `doc` into `dir` and records it in `index.json`.
    pub fn save_document(
        &mut self,
        dir: &Path,
        doc: &Document,
        passphrase: Option<&str>,
    ) -> Result<SavedEntry, CoreError> {
        fs::create_dir_all(dir)?;
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let slug = sanitize_filename(&doc.title, 60);
        let id = format!("{slug}-{now}");
        let html_filename = format!("{id}.html");
        let snapshot_path = dir.join(&html_filename);

        let html_body = match &doc.source_html {
            Some(src) if !src.trim().is_empty() => src.clone(),
            _ => {
                let plain = to_plain_text(doc);
                let escaped = plain
                    .replace('&', "&amp;")
                    .replace('<', "&lt;")
                    .replace('>', "&gt;");
                format!(
                    "<!DOCTYPE html><html><head><meta charset=\"utf-8\"><title>{}</title></head><body><pre>{escaped}</pre></body></html>",
                    doc.title
                )
            }
        };

        // Snapshot HTML is saved as a local file (`0600`) so clicking it in `about:saved` opens directly.
        write_protected_bytes(&snapshot_path, html_body.as_bytes(), None)?;

        let plain_preview = to_plain_text(doc);
        let excerpt: String = sanitize_inline_text(&plain_preview)
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(140)
            .collect();

        let entry = SavedEntry {
            id: id.clone(),
            title: sanitize_inline_text(&doc.title),
            url: doc
                .url
                .as_ref()
                .map(Url::to_string)
                .unwrap_or_else(|| "about:start".to_string()),
            saved_at_unix: now,
            html_filename,
            excerpt,
        };

        self.entries
            .retain(|e| e.url != entry.url || e.id != entry.id);
        self.entries.insert(0, entry.clone());
        self.save_index(dir, passphrase)?;
        Ok(entry)
    }

    pub fn remove_entry(
        &mut self,
        dir: &Path,
        id: &str,
        passphrase: Option<&str>,
    ) -> Result<bool, CoreError> {
        let Some(pos) = self.entries.iter().position(|e| e.id == id) else {
            return Ok(false);
        };
        let removed = self.entries.remove(pos);
        let _ = fs::remove_file(dir.join(&removed.html_filename));
        self.save_index(dir, passphrase)?;
        Ok(true)
    }

    pub fn snapshot_path(&self, dir: &Path, entry: &SavedEntry) -> PathBuf {
        dir.join(&entry.html_filename)
    }

    /// Renders the built-in `about:saved` offline reading archive page.
    pub fn to_document(&self, dir: &Path) -> Document {
        let mut links = Vec::new();
        let mut blocks = vec![
            Block::Heading {
                level: 1,
                spans: vec![InlineSpan::plain("Offline Reading Archive (about:saved)")],
                fragment: Some("top".to_string()),
            },
            Block::Paragraph(vec![
                InlineSpan::bold("Saved snapshots: "),
                InlineSpan::code(self.entries.len().to_string()),
                InlineSpan::plain("  ·  Press "),
                InlineSpan::code("A"),
                InlineSpan::plain(" (or "),
                InlineSpan::code(":save-offline"),
                InlineSpan::plain(") on any page to archive it for offline reading."),
            ]),
        ];

        if self.entries.is_empty() {
            blocks.push(Block::Quote(vec![InlineSpan::italic(
                "No offline pages saved yet. Visit any page and press 'A' or run ':save-offline'.",
            )]));
        } else {
            let mut rows = Vec::new();
            for entry in &self.entries {
                let path = self.snapshot_path(dir, entry);
                let title_cell = match Url::from_file_path(&path) {
                    Ok(file_url) => {
                        let id = links.len();
                        links.push(Link {
                            id,
                            href: file_url,
                            text: entry.title.clone(),
                        });
                        vec![InlineSpan {
                            text: entry.title.clone(),
                            style: SpanStyle::default(),
                            link_id: Some(id),
                        }]
                    }
                    Err(()) => vec![InlineSpan::plain(entry.title.clone())],
                };
                rows.push(vec![
                    title_cell,
                    vec![InlineSpan::code(entry.id.clone())],
                    vec![InlineSpan::italic(entry.url.clone())],
                ]);
            }
            blocks.push(Block::Table {
                headers: vec![
                    vec![InlineSpan::bold("Snapshot (Enter to open offline)")],
                    vec![InlineSpan::bold("Archive ID")],
                    vec![InlineSpan::bold("Original URL")],
                ],
                rows,
            });
        }

        Document {
            url: Url::parse("about:saved").ok(),
            title: "Offline Reading Archive".to_string(),
            blocks,
            links,
            headings: vec![Heading {
                level: 1,
                text: "Offline Reading Archive (about:saved)".to_string(),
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saves_loads_and_renders_offline_reading_archive() {
        let dir = std::env::temp_dir().join(format!("tui-browser-archive-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);

        let mut archive = SavedArchive::default();
        let doc = Document::from_plain_text(
            Some(Url::parse("https://example.org/paper").unwrap()),
            "Offline algorithm notes.",
        );
        let entry = archive
            .save_document(&dir, &doc, Some("test-pass"))
            .unwrap();
        assert!(dir.join(&entry.html_filename).exists());

        let reloaded = SavedArchive::load_from_dir(&dir, Some("test-pass")).unwrap();
        assert_eq!(reloaded.entries.len(), 1);
        let page = reloaded.to_document(&dir);
        assert_eq!(page.title, "Offline Reading Archive");
        assert_eq!(page.links.len(), 1);
        assert_eq!(page.links[0].href.scheme(), "file");

        assert!(
            reloaded
                .clone()
                .remove_entry(&dir, &entry.id, Some("test-pass"))
                .unwrap()
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
