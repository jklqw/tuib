use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

use url::Url;

use crate::http::FetchResponse;

pub const DEFAULT_CACHE_MAX_ENTRIES: usize = 64;
pub const DEFAULT_CACHE_MAX_BYTES: usize = 16 * 1024 * 1024; // 16 MiB
const DEFAULT_HEURISTIC_TTL_SECS: u64 = 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CachePolicy {
    /// Serve fresh entries; conditionally revalidate stale entries with `ETag` / `Last-Modified`.
    Default,
    /// Prefer cached entries immediately (even if stale) for instant Back/Forward history navigation.
    PreferCache,
    /// Force network check (conditional revalidation if validator exists, otherwise full fetch).
    Reload,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CacheConfig {
    pub enabled: bool,
    pub max_entries: usize,
    pub max_bytes: usize,
}

impl Default for CacheConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            max_entries: DEFAULT_CACHE_MAX_ENTRIES,
            max_bytes: DEFAULT_CACHE_MAX_BYTES,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CacheStats {
    pub entries: usize,
    pub bytes: usize,
    pub hits: usize,
    pub misses: usize,
    pub revalidations: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CacheControl {
    pub no_store: bool,
    pub no_cache: bool,
    pub must_revalidate: bool,
    pub max_age: Option<u64>,
}

impl CacheControl {
    pub fn parse(header: Option<&str>) -> Self {
        let Some(raw) = header else {
            return Self::default();
        };
        let mut cc = Self::default();
        for directive in raw.split(',') {
            let part = directive.trim();
            if part.is_empty() {
                continue;
            }
            if let Some((k, v)) = part.split_once('=') {
                let key = k.trim().to_ascii_lowercase();
                let val = v.trim().trim_matches('"');
                if key == "max-age"
                    && let Ok(secs) = val.parse::<u64>()
                {
                    cc.max_age = Some(secs);
                }
            } else {
                match part.to_ascii_lowercase().as_str() {
                    "no-store" => cc.no_store = true,
                    "no-cache" => cc.no_cache = true,
                    "must-revalidate" => cc.must_revalidate = true,
                    _ => {}
                }
            }
        }
        cc
    }
}

#[derive(Debug, Clone, Default)]
pub struct CacheResponseHeaders {
    pub cache_control: CacheControl,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
}

#[derive(Debug, Clone)]
pub enum CacheLookup {
    Fresh(FetchResponse),
    Revalidate {
        response: FetchResponse,
        etag: Option<String>,
        last_modified: Option<String>,
    },
    Miss,
}

#[derive(Debug, Clone)]
struct CacheEntry {
    response: FetchResponse,
    etag: Option<String>,
    last_modified: Option<String>,
    no_cache: bool,
    expires_at: Instant,
    size_bytes: usize,
    last_used: u64,
}

impl CacheEntry {
    fn has_validator(&self) -> bool {
        self.etag.is_some() || self.last_modified.is_some()
    }
}

/// Bounded in-memory LRU HTTP response cache honoring `Cache-Control`, `ETag`,
/// and `Last-Modified` conditional revalidation (`304 Not Modified`).
#[derive(Debug)]
pub struct HttpCache {
    config: CacheConfig,
    entries: HashMap<String, CacheEntry>,
    total_bytes: usize,
    access_seq: u64,
    hits: usize,
    misses: usize,
    revalidations: usize,
}

impl HttpCache {
    pub fn new(config: CacheConfig) -> Self {
        Self {
            config,
            entries: HashMap::new(),
            total_bytes: 0,
            access_seq: 0,
            hits: 0,
            misses: 0,
            revalidations: 0,
        }
    }

    pub fn stats(&self) -> CacheStats {
        CacheStats {
            entries: self.entries.len(),
            bytes: self.total_bytes,
            hits: self.hits,
            misses: self.misses,
            revalidations: self.revalidations,
        }
    }

    pub fn clear(&mut self) -> usize {
        let removed = self.entries.len();
        self.entries.clear();
        self.total_bytes = 0;
        removed
    }

    pub fn invalidate(&mut self, url: &Url) {
        let key = cache_key(url);
        if let Some(removed) = self.entries.remove(&key) {
            self.total_bytes = self.total_bytes.saturating_sub(removed.size_bytes);
        }
    }

    pub fn lookup(&mut self, url: &Url, policy: CachePolicy) -> CacheLookup {
        self.lookup_at(url, policy, Instant::now())
    }

    pub(crate) fn lookup_at(
        &mut self,
        url: &Url,
        policy: CachePolicy,
        now: Instant,
    ) -> CacheLookup {
        if !self.config.enabled {
            self.misses += 1;
            return CacheLookup::Miss;
        }

        let key = cache_key(url);
        let Some(entry) = self.entries.get_mut(&key) else {
            self.misses += 1;
            return CacheLookup::Miss;
        };

        self.access_seq = self.access_seq.wrapping_add(1);
        entry.last_used = self.access_seq;

        match policy {
            CachePolicy::PreferCache => {
                self.hits += 1;
                CacheLookup::Fresh(entry.response.clone())
            }
            CachePolicy::Reload => {
                if entry.has_validator() {
                    CacheLookup::Revalidate {
                        response: entry.response.clone(),
                        etag: entry.etag.clone(),
                        last_modified: entry.last_modified.clone(),
                    }
                } else {
                    self.misses += 1;
                    CacheLookup::Miss
                }
            }
            CachePolicy::Default => {
                if !entry.no_cache && now < entry.expires_at {
                    self.hits += 1;
                    CacheLookup::Fresh(entry.response.clone())
                } else if entry.has_validator() {
                    CacheLookup::Revalidate {
                        response: entry.response.clone(),
                        etag: entry.etag.clone(),
                        last_modified: entry.last_modified.clone(),
                    }
                } else {
                    self.misses += 1;
                    CacheLookup::Miss
                }
            }
        }
    }

    pub fn store(
        &mut self,
        request_url: &Url,
        response: &FetchResponse,
        headers: &CacheResponseHeaders,
    ) {
        self.store_at(request_url, response, headers, Instant::now());
    }

    pub(crate) fn store_at(
        &mut self,
        request_url: &Url,
        response: &FetchResponse,
        headers: &CacheResponseHeaders,
        now: Instant,
    ) {
        if !self.config.enabled || headers.cache_control.no_store || response.status != 200 {
            return;
        }
        let size_bytes = response.bytes.len();
        if size_bytes > self.config.max_bytes || self.config.max_entries == 0 {
            return;
        }

        let key = cache_key(request_url);
        if let Some(prev) = self.entries.remove(&key) {
            self.total_bytes = self.total_bytes.saturating_sub(prev.size_bytes);
        }

        // Evict LRU entries until both entry-count and byte budgets are satisfied.
        while !self.entries.is_empty()
            && (self.entries.len() >= self.config.max_entries
                || self.total_bytes.saturating_add(size_bytes) > self.config.max_bytes)
        {
            self.evict_lru();
        }

        let ttl_secs = if headers.cache_control.no_cache {
            0
        } else {
            headers
                .cache_control
                .max_age
                .unwrap_or(DEFAULT_HEURISTIC_TTL_SECS)
        };

        self.access_seq = self.access_seq.wrapping_add(1);
        self.total_bytes = self.total_bytes.saturating_add(size_bytes);
        self.entries.insert(
            key,
            CacheEntry {
                response: response.clone(),
                etag: headers.etag.clone(),
                last_modified: headers.last_modified.clone(),
                no_cache: headers.cache_control.no_cache,
                expires_at: now + Duration::from_secs(ttl_secs),
                size_bytes,
                last_used: self.access_seq,
            },
        );
    }

    /// Updates freshness and validators after an HTTP `304 Not Modified` response
    /// and returns the cached [`FetchResponse`].
    pub fn refresh_not_modified(
        &mut self,
        request_url: &Url,
        headers: &CacheResponseHeaders,
    ) -> Option<FetchResponse> {
        self.refresh_not_modified_at(request_url, headers, Instant::now())
    }

    pub(crate) fn refresh_not_modified_at(
        &mut self,
        request_url: &Url,
        headers: &CacheResponseHeaders,
        now: Instant,
    ) -> Option<FetchResponse> {
        let key = cache_key(request_url);
        let entry = self.entries.get_mut(&key)?;
        if headers.etag.is_some() {
            entry.etag = headers.etag.clone();
        }
        if headers.last_modified.is_some() {
            entry.last_modified = headers.last_modified.clone();
        }
        entry.no_cache = headers.cache_control.no_cache;
        let ttl_secs = if headers.cache_control.no_cache {
            0
        } else {
            headers
                .cache_control
                .max_age
                .unwrap_or(DEFAULT_HEURISTIC_TTL_SECS)
        };
        entry.expires_at = now + Duration::from_secs(ttl_secs);
        self.access_seq = self.access_seq.wrapping_add(1);
        entry.last_used = self.access_seq;
        self.revalidations += 1;
        Some(entry.response.clone())
    }

    fn evict_lru(&mut self) {
        let oldest_key = self
            .entries
            .iter()
            .min_by_key(|(_, e)| e.last_used)
            .map(|(k, _)| k.clone());
        if let Some(key) = oldest_key
            && let Some(removed) = self.entries.remove(&key)
        {
            self.total_bytes = self.total_bytes.saturating_sub(removed.size_bytes);
        }
    }
}

pub fn cache_key(url: &Url) -> String {
    let mut normalized = url.clone();
    normalized.set_fragment(None);
    normalized.into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::ContentType;

    fn sample_response(url: &Url, body: &[u8]) -> FetchResponse {
        FetchResponse {
            final_url: url.clone(),
            status: 200,
            content_type: ContentType::Html,
            charset: Some("utf-8".to_string()),
            bytes: body.to_vec(),
        }
    }

    #[test]
    fn respects_cache_control_freshness_no_store_and_304_revalidation() {
        let mut cache = HttpCache::new(CacheConfig::default());
        let now = Instant::now();

        // no-store must never be cached
        let private_url = Url::parse("https://bank.example/account").unwrap();
        cache.store_at(
            &private_url,
            &sample_response(&private_url, b"<p>secret</p>"),
            &CacheResponseHeaders {
                cache_control: CacheControl::parse(Some("private, no-store")),
                etag: Some("\"v1\"".to_string()),
                last_modified: None,
            },
            now,
        );
        assert!(matches!(
            cache.lookup_at(&private_url, CachePolicy::Default, now),
            CacheLookup::Miss
        ));

        // max-age=30 with ETag: fresh before 30s, revalidates after 30s, PreferCache still serves fresh
        let doc_url = Url::parse("https://docs.example/guide#section-2").unwrap();
        let headers = CacheResponseHeaders {
            cache_control: CacheControl::parse(Some("public, max-age=30")),
            etag: Some("\"etag-42\"".to_string()),
            last_modified: None,
        };
        cache.store_at(
            &doc_url,
            &sample_response(&doc_url, b"<h1>Guide</h1>"),
            &headers,
            now,
        );

        // Fragment stripped: lookup without fragment hits cache
        let bare = Url::parse("https://docs.example/guide").unwrap();
        assert!(matches!(
            cache.lookup_at(&bare, CachePolicy::Default, now + Duration::from_secs(10)),
            CacheLookup::Fresh(_)
        ));

        // After expiry, Default asks to revalidate with ETag
        let stale_lookup =
            cache.lookup_at(&bare, CachePolicy::Default, now + Duration::from_secs(45));
        assert!(matches!(
            stale_lookup,
            CacheLookup::Revalidate { ref etag, .. } if etag.as_deref() == Some("\"etag-42\"")
        ));

        // PreferCache (Back/Forward) still serves cached response immediately
        assert!(matches!(
            cache.lookup_at(
                &bare,
                CachePolicy::PreferCache,
                now + Duration::from_secs(45)
            ),
            CacheLookup::Fresh(_)
        ));

        // 304 Not Modified refreshes freshness window
        let refreshed = cache
            .refresh_not_modified_at(&bare, &headers, now + Duration::from_secs(45))
            .unwrap();
        assert_eq!(refreshed.bytes, b"<h1>Guide</h1>");
        assert!(matches!(
            cache.lookup_at(&bare, CachePolicy::Default, now + Duration::from_secs(60)),
            CacheLookup::Fresh(_)
        ));
        assert_eq!(cache.stats().revalidations, 1);
    }

    #[test]
    fn evicts_least_recently_used_entries_by_count_and_bytes() {
        let mut cache = HttpCache::new(CacheConfig {
            enabled: true,
            max_entries: 2,
            max_bytes: 100,
        });
        let now = Instant::now();
        let u1 = Url::parse("https://a.example/1").unwrap();
        let u2 = Url::parse("https://a.example/2").unwrap();
        let u3 = Url::parse("https://a.example/3").unwrap();
        let hdrs = CacheResponseHeaders::default();

        cache.store_at(&u1, &sample_response(&u1, &[b'a'; 30]), &hdrs, now);
        cache.store_at(&u2, &sample_response(&u2, &[b'b'; 30]), &hdrs, now);

        // Touch u1 so u2 becomes the LRU victim
        let _ = cache.lookup_at(&u1, CachePolicy::Default, now);
        cache.store_at(&u3, &sample_response(&u3, &[b'c'; 30]), &hdrs, now);

        assert_eq!(cache.stats().entries, 2);
        assert!(matches!(
            cache.lookup_at(&u2, CachePolicy::Default, now),
            CacheLookup::Miss
        ));
        assert!(matches!(
            cache.lookup_at(&u1, CachePolicy::Default, now),
            CacheLookup::Fresh(_)
        ));
        assert!(matches!(
            cache.lookup_at(&u3, CachePolicy::Default, now),
            CacheLookup::Fresh(_)
        ));
    }
}
