use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};

use crate::{
    crypto::{read_protected_bytes, write_protected_bytes},
    error::CoreError,
    sanitize::sanitize_inline_text,
};

pub const DEFAULT_MAX_HISTORY_ENTRIES: usize = 2000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bookmark {
    pub url: String,
    pub title: String,
    pub added_at_unix: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GlobalHistoryEntry {
    pub url: String,
    pub title: String,
    pub visited_at_unix: u64,
    pub visit_count: u32,
}

/// Persistent bookmark store serialized as newline-delimited JSON (JSONL)
/// with restrictive `0600` Unix file permissions.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BookmarkStore {
    items: Vec<Bookmark>,
}

impl BookmarkStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn list(&self) -> &[Bookmark] {
        &self.items
    }

    pub fn contains(&self, url: &str) -> bool {
        self.items.iter().any(|b| b.url == url)
    }

    /// Inserts a bookmark at the front (most recent first), or updates its title if already present.
    /// Returns `true` if a new bookmark was added, or `false` if an existing one was updated.
    pub fn add_or_update(&mut self, url: impl Into<String>, title: impl Into<String>) -> bool {
        let url = sanitize_inline_text(&url.into()).trim().to_string();
        if url.is_empty() {
            return false;
        }
        let raw_title = sanitize_inline_text(&title.into()).trim().to_string();
        let title = if raw_title.is_empty() {
            url.clone()
        } else {
            raw_title
        };
        let now = now_unix_secs();

        if let Some(pos) = self.items.iter().position(|b| b.url == url) {
            self.items[pos].title = title;
            self.items[pos].added_at_unix = now;
            let entry = self.items.remove(pos);
            self.items.insert(0, entry);
            false
        } else {
            self.items.insert(
                0,
                Bookmark {
                    url,
                    title,
                    added_at_unix: now,
                },
            );
            true
        }
    }

    pub fn remove_by_url(&mut self, url: &str) -> bool {
        if let Some(pos) = self.items.iter().position(|b| b.url == url) {
            self.items.remove(pos);
            true
        } else {
            false
        }
    }

    /// Returns matching bookmarks ranked by fuzzy relevance (most recent first when query is empty).
    pub fn search(&self, query: &str) -> Vec<&Bookmark> {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return self.items.iter().collect();
        }

        let mut scored: Vec<(i32, usize, &Bookmark)> = self
            .items
            .iter()
            .enumerate()
            .filter_map(|(idx, b)| {
                let score = fuzzy_score_pair(trimmed, &b.title, &b.url)?;
                Some((score, idx, b))
            })
            .collect();

        scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        scored.into_iter().map(|(_, _, b)| b).collect()
    }

    pub fn load_from_file(path: &Path) -> Result<Self, CoreError> {
        if !path.exists() {
            return Ok(Self::new());
        }
        let raw = fs::read_to_string(path)?;
        let mut store = Self::new();
        for line in raw.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            if let Ok(mut b) = serde_json::from_str::<Bookmark>(trimmed) {
                b.url = sanitize_inline_text(&b.url).trim().to_string();
                b.title = sanitize_inline_text(&b.title).trim().to_string();
                if !b.url.is_empty() && !store.contains(&b.url) {
                    store.items.push(b);
                }
            }
        }
        Ok(store)
    }

    pub fn load_from_file_encrypted(
        path: &Path,
        passphrase: Option<&str>,
    ) -> Result<Self, CoreError> {
        if !path.exists() {
            return Ok(Self::new());
        }
        let bytes = read_protected_bytes(path, passphrase)?;
        let raw = String::from_utf8_lossy(&bytes);
        let mut store = Self::new();
        for line in raw.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            if let Ok(bm) = serde_json::from_str::<Bookmark>(trimmed)
                && !store.contains(&bm.url)
            {
                store.items.push(bm);
            }
        }
        Ok(store)
    }

    pub fn save_to_file_encrypted(
        &self,
        path: &Path,
        passphrase: Option<&str>,
    ) -> Result<usize, CoreError> {
        let mut out = String::new();
        let mut count = 0usize;
        for item in &self.items {
            if let Ok(line) = serde_json::to_string(item) {
                out.push_str(&line);
                out.push('\n');
                count += 1;
            }
        }
        write_protected_bytes(path, out.as_bytes(), passphrase)?;
        Ok(count)
    }

    pub fn save_to_file(&self, path: &Path) -> Result<usize, CoreError> {
        write_jsonl_private(path, &self.items)
    }
}

/// Bounded, persistent global browsing history serialized as JSONL (`0600` permissions).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GlobalHistoryStore {
    entries: Vec<GlobalHistoryEntry>,
    max_entries: usize,
}

impl Default for GlobalHistoryStore {
    fn default() -> Self {
        Self::new(DEFAULT_MAX_HISTORY_ENTRIES)
    }
}

impl GlobalHistoryStore {
    pub fn new(max_entries: usize) -> Self {
        Self {
            entries: Vec::new(),
            max_entries: max_entries.max(1),
        }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn list(&self) -> &[GlobalHistoryEntry] {
        &self.entries
    }

    /// Records a page visit (ignoring internal `about:` URLs), deduplicating by URL,
    /// incrementing `visit_count`, and promoting the URL to the front.
    pub fn record_visit(&mut self, url: &str, title: &str) -> bool {
        let url = sanitize_inline_text(url).trim().to_string();
        if url.is_empty() || url.starts_with("about:") {
            return false;
        }
        let raw_title = sanitize_inline_text(title).trim().to_string();
        let title = if raw_title.is_empty() {
            url.clone()
        } else {
            raw_title
        };
        let now = now_unix_secs();

        if let Some(pos) = self.entries.iter().position(|e| e.url == url) {
            let mut entry = self.entries.remove(pos);
            entry.title = title;
            entry.visited_at_unix = now;
            entry.visit_count = entry.visit_count.saturating_add(1);
            self.entries.insert(0, entry);
        } else {
            self.entries.insert(
                0,
                GlobalHistoryEntry {
                    url,
                    title,
                    visited_at_unix: now,
                    visit_count: 1,
                },
            );
            if self.entries.len() > self.max_entries {
                self.entries.truncate(self.max_entries);
            }
        }
        true
    }

    pub fn remove_by_url(&mut self, url: &str) -> bool {
        if let Some(pos) = self.entries.iter().position(|e| e.url == url) {
            self.entries.remove(pos);
            true
        } else {
            false
        }
    }

    pub fn clear(&mut self) -> usize {
        let count = self.entries.len();
        self.entries.clear();
        count
    }

    /// Returns matching history entries ranked by fuzzy score + visit frequency bonus.
    pub fn search(&self, query: &str) -> Vec<&GlobalHistoryEntry> {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return self.entries.iter().collect();
        }

        let mut scored: Vec<(i32, usize, &GlobalHistoryEntry)> = self
            .entries
            .iter()
            .enumerate()
            .filter_map(|(idx, e)| {
                let base = fuzzy_score_pair(trimmed, &e.title, &e.url)?;
                let freq_bonus = (e.visit_count.min(20) as i32) * 2;
                Some((base + freq_bonus, idx, e))
            })
            .collect();

        scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        scored.into_iter().map(|(_, _, e)| e).collect()
    }

    pub fn load_from_file(path: &Path) -> Result<Self, CoreError> {
        Self::load_from_file_with_cap(path, DEFAULT_MAX_HISTORY_ENTRIES)
    }

    pub fn load_from_file_with_cap(path: &Path, max_entries: usize) -> Result<Self, CoreError> {
        if !path.exists() {
            return Ok(Self::new(max_entries));
        }
        let raw = fs::read_to_string(path)?;
        let mut store = Self::new(max_entries);
        for line in raw.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            if let Ok(mut entry) = serde_json::from_str::<GlobalHistoryEntry>(trimmed) {
                entry.url = sanitize_inline_text(&entry.url).trim().to_string();
                entry.title = sanitize_inline_text(&entry.title).trim().to_string();
                if entry.url.is_empty() || entry.url.starts_with("about:") {
                    continue;
                }
                if let Some(pos) = store.entries.iter().position(|e| e.url == entry.url) {
                    if entry.visited_at_unix >= store.entries[pos].visited_at_unix {
                        store.entries[pos] = entry;
                    }
                } else {
                    store.entries.push(entry);
                }
            }
        }
        store
            .entries
            .sort_by_key(|a| std::cmp::Reverse(a.visited_at_unix));
        if store.entries.len() > store.max_entries {
            store.entries.truncate(store.max_entries);
        }
        Ok(store)
    }

    pub fn load_from_file_encrypted(
        path: &Path,
        passphrase: Option<&str>,
    ) -> Result<Self, CoreError> {
        if !path.exists() {
            return Ok(Self::new(DEFAULT_MAX_HISTORY_ENTRIES));
        }
        let bytes = read_protected_bytes(path, passphrase)?;
        let raw = String::from_utf8_lossy(&bytes);
        let mut store = Self::new(DEFAULT_MAX_HISTORY_ENTRIES);
        for line in raw.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            if let Ok(entry) = serde_json::from_str::<GlobalHistoryEntry>(trimmed) {
                store.entries.push(entry);
            }
        }
        store
            .entries
            .sort_by_key(|a| std::cmp::Reverse(a.visited_at_unix));
        store.entries.truncate(store.max_entries);
        Ok(store)
    }

    pub fn save_to_file_encrypted(
        &self,
        path: &Path,
        passphrase: Option<&str>,
    ) -> Result<usize, CoreError> {
        let mut out = String::new();
        let mut count = 0usize;
        for entry in &self.entries {
            if let Ok(line) = serde_json::to_string(entry) {
                out.push_str(&line);
                out.push('\n');
                count += 1;
            }
        }
        write_protected_bytes(path, out.as_bytes(), passphrase)?;
        Ok(count)
    }

    pub fn save_to_file(&self, path: &Path) -> Result<usize, CoreError> {
        write_jsonl_private(path, &self.entries)
    }
}

/// Scores a multi-token space-separated fuzzy query across both `title` and `url`.
/// Every whitespace-separated token must match at least one of the two fields.
pub fn fuzzy_score_pair(query: &str, title: &str, url: &str) -> Option<i32> {
    let tokens: Vec<&str> = query.split_whitespace().collect();
    if tokens.is_empty() {
        return Some(0);
    }

    let mut total = 0i32;
    for token in tokens {
        let title_score = fuzzy_score(token, title).map(|s| s + 25);
        let url_score = fuzzy_score(token, url);
        let best = match (title_score, url_score) {
            (Some(a), Some(b)) => a.max(b),
            (Some(a), None) => a,
            (None, Some(b)) => b,
            (None, None) => return None,
        };
        total += best;
    }
    Some(total)
}

/// Case-insensitive fuzzy subsequence matcher rewarding exact substrings,
/// word-boundary hits, consecutive runs, and compact matches.
pub fn fuzzy_score(needle: &str, haystack: &str) -> Option<i32> {
    let q: Vec<char> = needle.chars().flat_map(char::to_lowercase).collect();
    if q.is_empty() {
        return Some(0);
    }
    let h: Vec<char> = haystack.chars().flat_map(char::to_lowercase).collect();
    if h.len() < q.len() {
        return None;
    }

    // Fast bonus check for exact contiguous substring match.
    let q_str: String = q.iter().collect();
    let h_str: String = h.iter().collect();
    if let Some(byte_pos) = h_str.find(&q_str) {
        let char_pos = h_str[..byte_pos].chars().count();
        let boundary_bonus = if char_pos == 0 || is_word_boundary(h[char_pos - 1]) {
            40
        } else {
            0
        };
        let len_penalty = (h.len().saturating_sub(q.len())).min(60) as i32;
        return Some(200 + boundary_bonus - len_penalty);
    }

    // Greedy subsequence pass with consecutive + boundary bonuses.
    let mut qi = 0usize;
    let mut score = 0i32;
    let mut prev_match: Option<usize> = None;

    for (hi, &ch) in h.iter().enumerate() {
        if ch == q[qi] {
            score += 10;
            if hi == 0 || is_word_boundary(h[hi - 1]) {
                score += 18;
            }
            if let Some(prev) = prev_match {
                if hi == prev + 1 {
                    score += 16;
                } else {
                    score -= ((hi - prev - 1).min(8)) as i32;
                }
            }
            prev_match = Some(hi);
            qi += 1;
            if qi == q.len() {
                return Some(score);
            }
        }
    }

    None
}

fn is_word_boundary(ch: char) -> bool {
    !ch.is_alphanumeric()
}

fn write_jsonl_private<T: Serialize>(path: &Path, items: &[T]) -> Result<usize, CoreError> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(parent, fs::Permissions::from_mode(0o700));
        }
    }

    let mut opts = OpenOptions::new();
    opts.create(true).write(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }

    let mut file = opts.open(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
    }

    for item in items {
        let line = serde_json::to_string(item)
            .map_err(|e| CoreError::Io(std::io::Error::other(e.to_string())))?;
        writeln!(file, "{line}")?;
    }
    Ok(items.len())
}

fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bookmarks_persist_roundtrip_with_0600_and_fuzzy_search() {
        let mut store = BookmarkStore::new();
        assert!(store.add_or_update("https://doc.rust-lang.org/std/", "Rust Standard Library"));
        assert!(store.add_or_update("https://ratatui.rs/", "Ratatui TUI Framework"));
        // Updating existing URL returns false and keeps deduplicated
        assert!(!store.add_or_update("https://ratatui.rs/", "Ratatui Docs"));
        assert_eq!(store.len(), 2);

        let path = std::env::temp_dir().join(format!(
            "tui-browser-test-bookmarks-{}.jsonl",
            std::process::id()
        ));
        let saved = store.save_to_file(&path).unwrap();
        assert_eq!(saved, 2);

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }

        let mut loaded = BookmarkStore::load_from_file(&path).unwrap();
        let _ = fs::remove_file(&path);
        assert_eq!(loaded.len(), 2);

        // Fuzzy subsequence match "rstd" -> Rust Standard Library
        let hits = loaded.search("rstd");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].url, "https://doc.rust-lang.org/std/");

        assert!(loaded.remove_by_url("https://ratatui.rs/"));
        assert!(!loaded.contains("https://ratatui.rs/"));
        assert_eq!(loaded.len(), 1);
    }

    #[test]
    fn history_deduplicates_caps_and_ignores_about_urls() {
        let mut store = GlobalHistoryStore::new(2);
        assert!(!store.record_visit("about:start", "Start Page"));
        assert!(store.record_visit("https://a.example/", "Alpha"));
        assert!(store.record_visit("https://b.example/", "Beta"));
        assert!(store.record_visit("https://a.example/", "Alpha Updated"));
        assert_eq!(store.len(), 2);
        assert_eq!(store.list()[0].url, "https://a.example/");
        assert_eq!(store.list()[0].visit_count, 2);

        // 3rd unique URL evicts oldest ("https://b.example/")
        assert!(store.record_visit("https://c.example/", "Gamma"));
        assert_eq!(store.len(), 2);
        assert!(store.search("beta").is_empty());

        let path = std::env::temp_dir().join(format!(
            "tui-browser-test-history-{}.jsonl",
            std::process::id()
        ));
        store.save_to_file(&path).unwrap();
        let loaded = GlobalHistoryStore::load_from_file_with_cap(&path, 2).unwrap();
        let _ = fs::remove_file(&path);
        assert_eq!(loaded.len(), 2);
        assert_eq!(loaded.search("alpha").len(), 1);
    }
}
