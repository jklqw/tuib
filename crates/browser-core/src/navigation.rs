use std::path::Path;
use url::Url;

use crate::error::CoreError;

/// Default lightweight HTML-only search engine template used when address-bar input
/// is plain search text rather than a URL or local file path.
pub const DEFAULT_SEARCH_ENGINE_TEMPLATE: &str = "https://lite.duckduckgo.com/lite/?q={query}";

/// Resolves interactive address-bar input into a target [`Url`]:
/// 1. Explicit valid URLs (`https://...`, `http://...`, `file://...`) pass through directly.
/// 2. Existing local file paths resolve to `file://...`.
/// 3. Bare domains (`example.com/docs`) and `localhost[:port]` default to `https://` (`http://` for localhost).
/// 4. Everything else falls back to `search_template` with `{query}` percent-encoded.
pub fn resolve_address_input(raw: &str, search_template: &str) -> Result<Url, CoreError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(CoreError::InvalidUrl("address input is empty".to_string()));
    }

    // 1. Explicit URL with a recognized scheme (avoid misclassifying "foo:bar" search text).
    if let Ok(url) = Url::parse(trimmed)
        && matches!(url.scheme(), "http" | "https" | "file")
    {
        return Ok(url);
    }

    // 2. Existing local file path.
    let path = Path::new(trimmed);
    if path.exists() {
        let canonical = std::fs::canonicalize(path)?;
        return Url::from_file_path(canonical)
            .map_err(|_| CoreError::InvalidUrl(trimmed.to_string()));
    }

    // 3. Bare host/domain without whitespace.
    if !trimmed.contains(char::is_whitespace) {
        let lower = trimmed.to_ascii_lowercase();
        if lower == "localhost"
            || lower.starts_with("localhost:")
            || lower.starts_with("localhost/")
            || lower.starts_with("127.0.0.1")
        {
            if let Ok(url) = Url::parse(&format!("http://{trimmed}"))
                && url.host_str().is_some()
            {
                return Ok(url);
            }
        } else if looks_like_bare_domain(trimmed)
            && let Ok(url) = Url::parse(&format!("https://{trimmed}"))
            && url.host_str().is_some()
        {
            return Ok(url);
        }
    }

    // 4. Plain text search query fallback.
    let encoded = percent_encode_query(trimmed);
    let search_url = if search_template.contains("{query}") {
        search_template.replace("{query}", &encoded)
    } else {
        format!("{search_template}{encoded}")
    };

    Url::parse(&search_url).map_err(|_| CoreError::InvalidUrl(trimmed.to_string()))
}

fn looks_like_bare_domain(input: &str) -> bool {
    let host_part = input
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("");
    let host_only = host_part.split(':').next().unwrap_or("");
    if host_only.is_empty() || host_only.starts_with('.') || host_only.ends_with('.') {
        return false;
    }
    let Some((_, tld)) = host_only.rsplit_once('.') else {
        return false;
    };
    tld.len() >= 2 && tld.chars().all(|c| c.is_ascii_alphanumeric())
}

pub(crate) fn percent_encode_query(input: &str) -> String {
    let mut out = String::with_capacity(input.len() * 2);
    for byte in input.as_bytes() {
        match *byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*byte as char);
            }
            b' ' => out.push('+'),
            b => {
                out.push('%');
                out.push(hex_nibble(b >> 4));
                out.push(hex_nibble(b & 0x0f));
            }
        }
    }
    out
}

fn hex_nibble(n: u8) -> char {
    match n {
        0..=9 => (b'0' + n) as char,
        10..=15 => (b'A' + (n - 10)) as char,
        _ => '0',
    }
}

/// Returns `true` when `current` and `target` refer to the exact same resource
/// ignoring URL `#fragment` identifiers, allowing instant in-page anchor jumps.
pub fn is_same_document_url(current: &Url, target: &Url) -> bool {
    let mut a = current.clone();
    let mut b = target.clone();
    a.set_fragment(None);
    b.set_fragment(None);
    a == b
}

/// A single navigation state entry stored in per-tab [`History`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryEntry {
    pub url: Url,
    pub title: String,
    pub scroll_y: usize,
    pub scroll_x: usize,
    pub focused_link: Option<usize>,
}

impl HistoryEntry {
    pub fn new(url: Url, title: impl Into<String>) -> Self {
        Self {
            url,
            title: title.into(),
            scroll_y: 0,
            scroll_x: 0,
            focused_link: None,
        }
    }
}

/// Linear per-tab navigation stack preserving scroll offsets and focused links
/// across back/forward traversal.
#[derive(Debug, Clone, Default)]
pub struct History {
    entries: Vec<HistoryEntry>,
    cursor: Option<usize>,
}

impl History {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn current(&self) -> Option<&HistoryEntry> {
        self.cursor.and_then(|idx| self.entries.get(idx))
    }

    pub fn current_mut(&mut self) -> Option<&mut HistoryEntry> {
        self.cursor.and_then(|idx| self.entries.get_mut(idx))
    }

    pub fn can_go_back(&self) -> bool {
        self.cursor.is_some_and(|idx| idx > 0)
    }

    pub fn can_go_forward(&self) -> bool {
        self.cursor
            .is_some_and(|idx| idx + 1 < self.entries.len())
    }

    /// Saves the current page's scroll offsets, focused link, and title in place.
    pub fn save_current_view(
        &mut self,
        title: Option<&str>,
        scroll_y: usize,
        scroll_x: usize,
        focused_link: Option<usize>,
    ) {
        if let Some(entry) = self.current_mut() {
            if let Some(t) = title {
                entry.title = t.to_string();
            }
            entry.scroll_y = scroll_y;
            entry.scroll_x = scroll_x;
            entry.focused_link = focused_link;
        }
    }

    /// Records a newly visited URL, clearing any forward stack past the current cursor.
    /// Avoids pushing a redundant entry when navigating to the exact same URL as current.
    pub fn push(&mut self, url: Url, title: impl Into<String>) {
        if let Some(cur) = self.current_mut()
            && cur.url == url
        {
            cur.title = title.into();
            return;
        }

        if let Some(idx) = self.cursor {
            self.entries.truncate(idx + 1);
        } else {
            self.entries.clear();
        }

        self.entries.push(HistoryEntry::new(url, title));
        self.cursor = Some(self.entries.len() - 1);
    }

    /// Moves the history cursor backward by one step and returns the target entry.
    pub fn go_back(&mut self) -> Option<&HistoryEntry> {
        let idx = self.cursor?;
        if idx == 0 {
            return None;
        }
        self.cursor = Some(idx - 1);
        self.entries.get(idx - 1)
    }

    /// Moves the history cursor forward by one step and returns the target entry.
    pub fn go_forward(&mut self) -> Option<&HistoryEntry> {
        let idx = self.cursor?;
        if idx + 1 >= self.entries.len() {
            return None;
        }
        self.cursor = Some(idx + 1);
        self.entries.get(idx + 1)
    }

    /// Updates the current entry's final redirected URL and page title after a load completes.
    pub fn update_current_metadata(&mut self, final_url: Option<&Url>, title: &str) {
        if let Some(entry) = self.current_mut() {
            if let Some(u) = final_url {
                entry.url = u.clone();
            }
            entry.title = title.to_string();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_urls_domains_localhost_and_search_queries() {
        let tpl = DEFAULT_SEARCH_ENGINE_TEMPLATE;

        let u1 = resolve_address_input("https://rust-lang.org/learn", tpl).unwrap();
        assert_eq!(u1.as_str(), "https://rust-lang.org/learn");

        let u2 = resolve_address_input("example.com/guide", tpl).unwrap();
        assert_eq!(u2.as_str(), "https://example.com/guide");

        let u3 = resolve_address_input("localhost:3000/api", tpl).unwrap();
        assert_eq!(u3.as_str(), "http://localhost:3000/api");

        let u4 = resolve_address_input("rust ratatui tutorial", tpl).unwrap();
        assert_eq!(
            u4.as_str(),
            "https://lite.duckduckgo.com/lite/?q=rust+ratatui+tutorial"
        );

        let u5 = resolve_address_input("c++ & rust?", tpl).unwrap();
        assert_eq!(
            u5.as_str(),
            "https://lite.duckduckgo.com/lite/?q=c%2B%2B+%26+rust%3F"
        );
    }

    #[test]
    fn detects_same_document_fragment_navigation() {
        let a = Url::parse("https://example.com/docs?v=2#intro").unwrap();
        let b = Url::parse("https://example.com/docs?v=2#details").unwrap();
        let c = Url::parse("https://example.com/docs?v=3#details").unwrap();

        assert!(is_same_document_url(&a, &b));
        assert!(!is_same_document_url(&a, &c));
    }

    #[test]
    fn history_preserves_scroll_and_focus_across_back_forward_and_truncates_on_branch() {
        let mut h = History::new();
        assert!(!h.can_go_back());
        assert!(!h.can_go_forward());

        let u1 = Url::parse("https://a.example/").unwrap();
        let u2 = Url::parse("https://b.example/").unwrap();
        let u3 = Url::parse("https://c.example/").unwrap();

        h.push(u1.clone(), "A");
        h.save_current_view(None, 42, 4, Some(3));

        h.push(u2.clone(), "B");
        h.save_current_view(None, 15, 0, Some(1));

        assert!(h.can_go_back());
        assert!(!h.can_go_forward());

        let back = h.go_back().unwrap();
        assert_eq!(back.url, u1);
        assert_eq!(back.scroll_y, 42);
        assert_eq!(back.scroll_x, 4);
        assert_eq!(back.focused_link, Some(3));
        assert!(h.can_go_forward());

        let fwd = h.go_forward().unwrap();
        assert_eq!(fwd.url, u2);
        assert_eq!(fwd.scroll_y, 15);
        assert_eq!(fwd.focused_link, Some(1));

        // Go back and branch to a new URL: forward entry B should be truncated.
        let _ = h.go_back();
        h.push(u3.clone(), "C");
        assert!(!h.can_go_forward());
        assert_eq!(h.len(), 2);
        assert_eq!(h.current().unwrap().url, u3);
    }
}
