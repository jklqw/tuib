use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::Path,
    sync::{Arc, Mutex},
    time::{SystemTime, UNIX_EPOCH},
};

use reqwest::{cookie::CookieStore, header::HeaderValue};
use url::Url;

use crate::{
    challenge::NetscapeCookie,
    crypto::{read_protected_bytes, write_protected_bytes},
    error::CoreError,
};

const DEFAULT_MAX_COOKIES: usize = 1024;
const DEFAULT_MAX_PER_DOMAIN: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredCookie {
    pub name: String,
    pub value: String,
    pub domain: String,
    pub host_only: bool,
    pub path: String,
    pub secure: bool,
    pub http_only: bool,
    /// Unix timestamp in seconds. `None` marks a session-only cookie (never persisted to disk).
    pub expires_at_unix: Option<u64>,
}

impl StoredCookie {
    pub fn is_expired(&self, now_unix: u64) -> bool {
        self.expires_at_unix.is_some_and(|exp| now_unix >= exp)
    }

    pub fn is_persistent(&self) -> bool {
        self.expires_at_unix.is_some()
    }

    fn matches_url(&self, url: &Url, now_unix: u64) -> bool {
        if self.is_expired(now_unix) {
            return false;
        }
        if self.secure && url.scheme() != "https" {
            return false;
        }
        let Some(host) = url.host_str() else {
            return false;
        };
        let req_host = host.to_ascii_lowercase();
        let domain_ok = if self.host_only {
            req_host == self.domain
        } else {
            domain_matches(&req_host, &self.domain)
        };
        if !domain_ok {
            return false;
        }
        path_matches(url.path(), &self.path)
    }
}

/// Lightweight, privacy-first cookie jar (ephemeral in-memory by default,
/// with opt-in `0600` disk persistence for non-session cookies).
#[derive(Debug, Clone)]
pub struct CookieJar {
    cookies: Vec<StoredCookie>,
    max_cookies: usize,
    max_per_domain: usize,
}

impl Default for CookieJar {
    fn default() -> Self {
        Self::new()
    }
}

impl CookieJar {
    pub fn new() -> Self {
        Self {
            cookies: Vec::new(),
            max_cookies: DEFAULT_MAX_COOKIES,
            max_per_domain: DEFAULT_MAX_PER_DOMAIN,
        }
    }

    pub fn len(&self) -> usize {
        self.cookies.len()
    }

    pub fn is_empty(&self) -> bool {
        self.cookies.is_empty()
    }

    pub fn clear(&mut self) -> usize {
        let count = self.cookies.len();
        self.cookies.clear();
        count
    }

    pub fn prune_expired(&mut self) {
        let now = now_unix_secs();
        self.cookies.retain(|c| !c.is_expired(now));
    }

    /// Parses a single `Set-Cookie` header value scoped to `url` and inserts/updates or deletes it.
    pub fn insert_from_header(&mut self, header: &str, url: &Url) {
        self.insert_from_header_at(header, url, now_unix_secs());
    }

    pub(crate) fn insert_from_header_at(&mut self, header: &str, url: &Url, now_unix: u64) {
        let Some(req_host) = url.host_str().map(str::to_ascii_lowercase) else {
            return;
        };

        let mut parts = header.split(';');
        let Some(name_value) = parts.next() else {
            return;
        };
        let Some((raw_name, raw_value)) = name_value.split_once('=') else {
            return;
        };
        let name = raw_name.trim();
        let value = raw_value.trim();
        if name.is_empty() || contains_control_or_sep(name) || value.chars().any(char::is_control) {
            return;
        }

        let mut domain = req_host.clone();
        let mut host_only = true;
        let mut path = default_cookie_path(url.path());
        let mut secure = false;
        let mut http_only = false;
        let mut expires_at_unix: Option<u64> = None;
        let mut max_age_set = false;
        let mut delete_now = false;

        for attr in parts {
            let attr = attr.trim();
            if attr.is_empty() {
                continue;
            }
            if let Some((k, v)) = attr.split_once('=') {
                let key = k.trim().to_ascii_lowercase();
                let val = v.trim();
                match key.as_str() {
                    "domain" => {
                        let cleaned = val.trim_start_matches('.').to_ascii_lowercase();
                        if cleaned.is_empty() || !domain_matches(&req_host, &cleaned) {
                            // Reject cross-domain cookie injection attempts.
                            return;
                        }
                        // Reject single-label public suffix attempts like "com" unless exact host.
                        if !cleaned.contains('.') && cleaned != req_host {
                            return;
                        }
                        domain = cleaned;
                        host_only = false;
                    }
                    "path" => {
                        if val.starts_with('/') {
                            path = val.to_string();
                        }
                    }
                    "max-age" => {
                        if let Ok(secs) = val.parse::<i64>() {
                            max_age_set = true;
                            if secs <= 0 {
                                delete_now = true;
                                expires_at_unix = Some(0);
                            } else {
                                expires_at_unix = Some(now_unix.saturating_add(secs as u64));
                            }
                        }
                    }
                    "expires" => {
                        // RFC 6265: Max-Age takes precedence over Expires.
                        if !max_age_set && let Some(ts) = parse_http_date_unix(val) {
                            if ts <= now_unix {
                                delete_now = true;
                            }
                            expires_at_unix = Some(ts);
                        }
                    }
                    _ => {}
                }
            } else {
                let flag = attr.to_ascii_lowercase();
                match flag.as_str() {
                    "secure" => secure = true,
                    "httponly" => http_only = true,
                    _ => {}
                }
            }
        }

        // Remove any existing cookie with matching (name, domain, path).
        self.cookies
            .retain(|c| !(c.name == name && c.domain == domain && c.path == path));

        if delete_now {
            return;
        }

        let cookie = StoredCookie {
            name: name.to_string(),
            value: value.to_string(),
            domain: domain.clone(),
            host_only,
            path,
            secure,
            http_only,
            expires_at_unix,
        };

        // Enforce per-domain cap (evict oldest cookie for this domain).
        let domain_count = self.cookies.iter().filter(|c| c.domain == domain).count();
        if domain_count >= self.max_per_domain
            && let Some(pos) = self.cookies.iter().position(|c| c.domain == domain)
        {
            self.cookies.remove(pos);
        }

        // Enforce global cap.
        if self.cookies.len() >= self.max_cookies {
            self.cookies.remove(0);
        }

        self.cookies.push(cookie);
    }

    /// Formats the `Cookie` request header value for `url` (pruning expired entries).
    pub fn cookie_header_for(&mut self, url: &Url) -> Option<String> {
        self.cookie_header_for_at(url, now_unix_secs())
    }

    pub(crate) fn cookie_header_for_at(&mut self, url: &Url, now_unix: u64) -> Option<String> {
        self.cookies.retain(|c| !c.is_expired(now_unix));

        let mut matched: Vec<&StoredCookie> = self
            .cookies
            .iter()
            .filter(|c| c.matches_url(url, now_unix))
            .collect();
        if matched.is_empty() {
            return None;
        }

        // RFC 6265: longer paths appear earlier.
        matched.sort_by_key(|a| std::cmp::Reverse(a.path.len()));
        let joined = matched
            .iter()
            .map(|c| format!("{}={}", c.name, c.value))
            .collect::<Vec<_>>()
            .join("; ");
        Some(joined)
    }

    /// Persists non-expired, non-session cookies to `path` with restrictive `0600` permissions on Unix.
    pub fn load_from_file_encrypted(
        path: &Path,
        passphrase: Option<&str>,
    ) -> Result<Self, CoreError> {
        if !path.exists() {
            return Ok(Self::new());
        }
        let bytes = read_protected_bytes(path, passphrase)?;
        let raw = String::from_utf8_lossy(&bytes);
        let mut jar = Self::new();
        let now = now_unix_secs();
        for line in raw.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            let parts: Vec<&str> = trimmed.split('\t').collect();
            if parts.len() < 7 {
                continue;
            }
            let domain = parts[0].trim_start_matches('.').to_ascii_lowercase();
            let host_only = !parts[1].eq_ignore_ascii_case("TRUE");
            let path_val = parts[2].to_string();
            let secure = parts[3].eq_ignore_ascii_case("TRUE");
            let exp: u64 = parts[4].parse().unwrap_or(0);
            let expires_at_unix = (exp > 0).then_some(exp);
            let name = parts[5].to_string();
            let value = parts[6].to_string();
            if name.is_empty() || domain.is_empty() {
                continue;
            }
            if expires_at_unix.is_some_and(|e| e <= now) {
                continue;
            }
            jar.cookies.push(StoredCookie {
                name,
                value,
                domain,
                path: path_val,
                host_only,
                secure,
                http_only: false,
                expires_at_unix,
            });
        }
        Ok(jar)
    }

    pub fn save_to_file_encrypted(
        &self,
        path: &Path,
        passphrase: Option<&str>,
    ) -> Result<usize, CoreError> {
        let now = now_unix_secs();
        let mut out = String::from("# Netscape HTTP Cookie File (tui-browser)\n");
        let mut count = 0usize;
        for c in &self.cookies {
            if c.expires_at_unix.is_some_and(|e| e <= now) {
                continue;
            }
            let dom = if c.host_only {
                c.domain.clone()
            } else {
                format!(".{}", c.domain)
            };
            let include_sub = if c.host_only { "FALSE" } else { "TRUE" };
            let secure = if c.secure { "TRUE" } else { "FALSE" };
            let exp = c.expires_at_unix.unwrap_or(0);
            out.push_str(&format!(
                "{dom}\t{include_sub}\t{}\t{secure}\t{exp}\t{}\t{}\n",
                c.path, c.name, c.value
            ));
            count += 1;
        }
        write_protected_bytes(path, out.as_bytes(), passphrase)?;
        Ok(count)
    }

    pub fn save_to_file(&self, path: &Path) -> Result<usize, CoreError> {
        let now = now_unix_secs();
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)?;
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

        writeln!(file, "# tui-browser cookies v1 (tab-separated)")?;
        let mut saved = 0usize;
        for c in &self.cookies {
            let Some(exp) = c.expires_at_unix else {
                continue; // Never persist session-only cookies to disk.
            };
            if c.is_expired(now) {
                continue;
            }
            writeln!(
                file,
                "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
                escape_field(&c.domain),
                if c.host_only { "1" } else { "0" },
                escape_field(&c.path),
                if c.secure { "1" } else { "0" },
                if c.http_only { "1" } else { "0" },
                exp,
                escape_field(&c.name),
                escape_field(&c.value),
            )?;
            saved += 1;
        }
        Ok(saved)
    }

    /// Loads non-expired persistent cookies from `path`. Returns an empty jar if the file does not exist.
    pub fn load_from_file(path: &Path) -> Result<Self, CoreError> {
        if !path.exists() {
            return Ok(Self::new());
        }
        let raw = fs::read_to_string(path)?;
        let now = now_unix_secs();
        let mut jar = Self::new();

        for line in raw.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            let cols: Vec<&str> = line.split('\t').collect();
            if cols.len() != 8 {
                continue;
            }
            let Ok(exp) = cols[5].parse::<u64>() else {
                continue;
            };
            if now >= exp {
                continue;
            }
            let cookie = StoredCookie {
                domain: unescape_field(cols[0]),
                host_only: cols[1] == "1",
                path: unescape_field(cols[2]),
                secure: cols[3] == "1",
                http_only: cols[4] == "1",
                expires_at_unix: Some(exp),
                name: unescape_field(cols[6]),
                value: unescape_field(cols[7]),
            };
            if !cookie.name.is_empty()
                && !cookie.domain.is_empty()
                && jar.cookies.len() < jar.max_cookies
            {
                jar.cookies.push(cookie);
            }
        }

        Ok(jar)
    }
}

/// Thread-safe [`CookieJar`] adapter implementing [`reqwest::cookie::CookieStore`]
/// so cookies are applied automatically across redirects and concurrent tab fetches.
#[derive(Debug, Clone, Default)]
pub struct SharedCookieJar {
    inner: Arc<Mutex<CookieJar>>,
}

impl SharedCookieJar {
    pub fn new(jar: CookieJar) -> Self {
        Self {
            inner: Arc::new(Mutex::new(jar)),
        }
    }

    pub fn len(&self) -> usize {
        self.inner.lock().map(|j| j.len()).unwrap_or(0)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn clear(&self) -> usize {
        self.inner.lock().map(|mut j| j.clear()).unwrap_or(0)
    }

    pub fn save_to_file_encrypted(
        &self,
        path: &Path,
        passphrase: Option<&str>,
    ) -> Result<usize, CoreError> {
        let guard = self
            .inner
            .lock()
            .map_err(|_| CoreError::Http("cookie jar lock poisoned".to_string()))?;
        guard.save_to_file_encrypted(path, passphrase)
    }

    pub fn save_to_file(&self, path: &Path) -> Result<usize, CoreError> {
        let jar = self
            .inner
            .lock()
            .map_err(|_| CoreError::Http("cookie jar lock poisoned".to_string()))?;
        jar.save_to_file(path)
    }

    /// Inserts verified browser cookies (such as `cf_clearance`) scoped to `url`'s host.
    pub fn insert_verified_cookies(&self, url: &Url, pairs: &[(String, String)]) -> usize {
        let Ok(mut jar) = self.inner.lock() else {
            return 0;
        };
        let Some(host) = url.host_str().map(str::to_ascii_lowercase) else {
            return 0;
        };
        let secure = url.scheme() == "https";
        let now = now_unix_secs();
        let mut inserted = 0usize;

        for (name, value) in pairs {
            if name.is_empty()
                || contains_control_or_sep(name)
                || value.chars().any(char::is_control)
            {
                continue;
            }
            // Scope clearance cookies across subdomains of the registrable host when possible.
            let domain = registrable_cookie_domain(&host);
            let host_only = domain == host && !domain.contains('.');
            let expires = if name.eq_ignore_ascii_case("cf_clearance") {
                Some(now.saturating_add(45 * 60))
            } else {
                None
            };

            jar.cookies
                .retain(|c| !(c.name == *name && (c.domain == domain || c.domain == host)));
            if jar.cookies.len() >= jar.max_cookies {
                jar.cookies.remove(0);
            }
            jar.cookies.push(StoredCookie {
                name: name.clone(),
                value: value.clone(),
                domain,
                host_only,
                path: "/".to_string(),
                secure,
                http_only: true,
                expires_at_unix: expires,
            });
            inserted += 1;
        }
        inserted
    }

    /// Imports cookies parsed from a standard Netscape `cookies.txt` file.
    pub fn import_netscape_cookies(&self, imported: &[NetscapeCookie]) -> usize {
        let Ok(mut jar) = self.inner.lock() else {
            return 0;
        };
        let now = now_unix_secs();
        let mut count = 0usize;
        for c in imported {
            if c.expires_at_unix.is_some_and(|exp| now >= exp) {
                continue;
            }
            if c.name.is_empty()
                || contains_control_or_sep(&c.name)
                || c.value.chars().any(char::is_control)
            {
                continue;
            }
            jar.cookies
                .retain(|e| !(e.name == c.name && e.domain == c.domain && e.path == c.path));
            if jar.cookies.len() >= jar.max_cookies {
                jar.cookies.remove(0);
            }
            jar.cookies.push(StoredCookie {
                name: c.name.clone(),
                value: c.value.clone(),
                domain: c.domain.clone(),
                host_only: !c.include_subdomains,
                path: c.path.clone(),
                secure: c.secure,
                http_only: false,
                expires_at_unix: c.expires_at_unix,
            });
            count += 1;
        }
        count
    }
}

fn registrable_cookie_domain(host: &str) -> String {
    if host.parse::<std::net::IpAddr>().is_ok() {
        return host.to_string();
    }
    let parts: Vec<&str> = host.split('.').collect();
    if parts.len() >= 3 && parts[0] == "www" {
        parts[1..].join(".")
    } else {
        host.to_string()
    }
}

impl CookieStore for SharedCookieJar {
    fn set_cookies(&self, cookie_headers: &mut dyn Iterator<Item = &HeaderValue>, url: &Url) {
        let Ok(mut jar) = self.inner.lock() else {
            return;
        };
        for header in cookie_headers {
            if let Ok(raw) = header.to_str() {
                jar.insert_from_header(raw, url);
            }
        }
    }

    fn cookies(&self, url: &Url) -> Option<HeaderValue> {
        let mut jar = self.inner.lock().ok()?;
        let header = jar.cookie_header_for(url)?;
        HeaderValue::from_str(&header).ok()
    }
}

fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn contains_control_or_sep(s: &str) -> bool {
    s.chars()
        .any(|c| c.is_control() || matches!(c, ' ' | '\t' | ';' | '='))
}

fn domain_matches(req_host: &str, cookie_domain: &str) -> bool {
    if req_host == cookie_domain {
        return true;
    }
    // Reject IP literal suffix matching.
    if req_host.parse::<std::net::IpAddr>().is_ok() {
        return false;
    }
    req_host.len() > cookie_domain.len()
        && req_host.ends_with(cookie_domain)
        && req_host.as_bytes()[req_host.len() - cookie_domain.len() - 1] == b'.'
}

fn default_cookie_path(req_path: &str) -> String {
    if !req_path.starts_with('/') {
        return "/".to_string();
    }
    match req_path.rfind('/') {
        Some(0) | None => "/".to_string(),
        Some(idx) => req_path[..idx].to_string(),
    }
}

fn path_matches(req_path: &str, cookie_path: &str) -> bool {
    let req = if req_path.is_empty() { "/" } else { req_path };
    if req == cookie_path {
        return true;
    }
    if req.starts_with(cookie_path) {
        if cookie_path.ends_with('/') {
            return true;
        }
        return req.as_bytes().get(cookie_path.len()) == Some(&b'/');
    }
    false
}

fn escape_field(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('\t', "\\t")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
}

fn unescape_field(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('t') => out.push('\t'),
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some('\\') => out.push('\\'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Parses standard RFC 1123 / IMF-fixdate HTTP timestamps into Unix epoch seconds
/// (e.g. `Sun, 06 Nov 1994 08:49:37 GMT` or `Wed, 21 Oct 2026 07:28:00 GMT`).
pub(crate) fn parse_http_date_unix(input: &str) -> Option<u64> {
    let trimmed = input.trim();
    let after_comma = trimmed
        .split_once(',')
        .map(|(_, rest)| rest.trim())
        .unwrap_or(trimmed);

    // Replace '-' with ' ' to also handle RFC 850 ("06-Nov-94 08:49:37 GMT").
    let normalized = after_comma.replace('-', " ");
    let parts: Vec<&str> = normalized.split_whitespace().collect();
    if parts.len() < 4 {
        return None;
    }

    let day: u32 = parts[0].parse().ok()?;
    let month: u32 = match parts[1].to_ascii_lowercase().as_str() {
        "jan" => 1,
        "feb" => 2,
        "mar" => 3,
        "apr" => 4,
        "may" => 5,
        "jun" => 6,
        "jul" => 7,
        "aug" => 8,
        "sep" => 9,
        "oct" => 10,
        "nov" => 11,
        "dec" => 12,
        _ => return None,
    };
    let mut year: i64 = parts[2].parse().ok()?;
    if year < 100 {
        year += if year >= 70 { 1900 } else { 2000 };
    }
    if year < 1970 || !(1..=31).contains(&day) {
        return None;
    }

    let hms: Vec<&str> = parts[3].split(':').collect();
    if hms.len() != 3 {
        return None;
    }
    let hour: u64 = hms[0].parse().ok()?;
    let min: u64 = hms[1].parse().ok()?;
    let sec: u64 = hms[2].parse().ok()?;
    if hour > 23 || min > 59 || sec > 60 {
        return None;
    }

    let days = days_from_civil(year, month, day)?;
    Some((days as u64) * 86_400 + hour * 3600 + min * 60 + sec)
}

/// Howard Hinnant's civil-from-days inverse: days since 1970-01-01.
fn days_from_civil(year: i64, month: u32, day: u32) -> Option<i64> {
    let y = year - if month <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u64;
    let m = month as u64;
    let d = day as u64;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let total = era * 146_097 + (doe as i64) - 719_468;
    (total >= 0).then_some(total)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stores_matches_subdomain_path_secure_and_deletes_on_max_age_zero() {
        let mut jar = CookieJar::new();
        let login_url = Url::parse("https://auth.example.com/app/login").unwrap();
        let now = 1_700_000_000;

        jar.insert_from_header_at(
            "sid=xyz123; Domain=example.com; Path=/app; Secure; HttpOnly; Max-Age=3600",
            &login_url,
            now,
        );
        jar.insert_from_header_at("hostonly=1; Path=/", &login_url, now);
        // Cross-domain injection must be rejected silently
        jar.insert_from_header_at("evil=1; Domain=other.org; Path=/", &login_url, now);

        assert_eq!(jar.len(), 2);

        // Matching HTTPS subdomain + path gets sid
        let sub = Url::parse("https://news.example.com/app/feed").unwrap();
        assert_eq!(
            jar.cookie_header_for_at(&sub, now + 10).as_deref(),
            Some("sid=xyz123")
        );

        // Plain HTTP must NOT receive Secure cookie
        let insecure = Url::parse("http://news.example.com/app/feed").unwrap();
        assert_eq!(jar.cookie_header_for_at(&insecure, now + 10), None);

        // Exact origin gets both, with longer path first
        let same = Url::parse("https://auth.example.com/app/home").unwrap();
        assert_eq!(
            jar.cookie_header_for_at(&same, now + 10).as_deref(),
            Some("sid=xyz123; hostonly=1")
        );

        // Max-Age=0 deletes sid
        jar.insert_from_header_at(
            "sid=; Domain=example.com; Path=/app; Max-Age=0",
            &login_url,
            now + 20,
        );
        assert_eq!(
            jar.cookie_header_for_at(&same, now + 20).as_deref(),
            Some("hostonly=1")
        );
    }

    #[test]
    fn parses_rfc1123_expires_dates_accurately() {
        assert_eq!(
            parse_http_date_unix("Sun, 06 Nov 1994 08:49:37 GMT"),
            Some(784_111_777)
        );
        assert_eq!(
            parse_http_date_unix("Thu, 01 Jan 1970 00:00:00 GMT"),
            Some(0)
        );
    }

    #[test]
    fn disk_persistence_saves_only_persistent_cookies_with_0600_permissions() {
        let mut jar = CookieJar::new();
        let url = Url::parse("https://example.com/").unwrap();
        let future = now_unix_secs() + 86_400;

        jar.insert_from_header("session_tok=ephemeral; Path=/", &url);
        jar.insert_from_header("persist=keepme; Path=/; Max-Age=86400; Secure", &url);
        assert_eq!(jar.len(), 2);

        let path = std::env::temp_dir().join(format!(
            "tui-browser-test-cookies-{}.tsv",
            std::process::id()
        ));
        let saved = jar.save_to_file(&path).unwrap();
        assert_eq!(saved, 1);

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }

        let mut loaded = CookieJar::load_from_file(&path).unwrap();
        let _ = fs::remove_file(&path);
        assert_eq!(loaded.len(), 1);
        assert_eq!(
            loaded.cookie_header_for_at(&url, future - 10).as_deref(),
            Some("persist=keepme")
        );
    }
}
