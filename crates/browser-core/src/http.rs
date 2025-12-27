use std::{
    collections::HashMap,
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};

use encoding_rs::Encoding;
use reqwest::{
    header::{HeaderName, HeaderValue},
    redirect::Policy,
};
use url::Url;

use crate::{
    blocker::PrivacyConfig,
    cache::{
        CacheConfig, CacheControl, CacheLookup, CachePolicy, CacheResponseHeaders, CacheStats,
        HttpCache,
    },
    cdp::{CdpConfig, PersistentCdpManager},
    challenge::{ChallengeInfo, VerificationPayload, detect_challenge, load_netscape_cookies_file},
    cookies::{CookieJar, SharedCookieJar},
    document::Document,
    error::CoreError,
    export::{safe_download_filename, unique_output_path},
    feed::{looks_like_feed, parse_feed},
    forms::{FormMethod, FormSubmission},
    github::{
        build_blob_document_from_raw, build_diff_document_from_raw, raw_github_diff_url,
        raw_github_url,
    },
    html::{ParseOptions, parse_html_with_options},
    media::{
        DEFAULT_IMAGE_MAX_HEIGHT, DEFAULT_IMAGE_MAX_WIDTH, ImageProtocol, MAX_INLINE_IMAGE_BYTES,
        MAX_INLINE_IMAGES_PER_PAGE, decode_image_bytes,
    },
    sites::{
        CodeforcesApiRoute, classify_codeforces_api_route, codeforces_api_endpoint,
        parse_codeforces_contests_json, parse_codeforces_problemset_json,
        parse_codeforces_profile_json, parse_codeforces_submissions_json,
    },
};

pub const DEFAULT_USER_AGENT: &str = "tui-browser/2.0 (minimal terminal browser)";
pub const DEFAULT_MAX_RESPONSE_BYTES: usize = 5 * 1024 * 1024; // 5 MiB
pub const DEFAULT_MAX_DOWNLOAD_BYTES: usize = 50 * 1024 * 1024; // 50 MiB

#[derive(Debug, Clone)]
pub struct HttpConfig {
    pub user_agent: String,
    pub connect_timeout: Duration,
    pub request_timeout: Duration,
    pub max_redirects: usize,
    pub max_response_bytes: usize,
    pub max_download_bytes: usize,
    pub cache: CacheConfig,
    /// Opt-in cookie persistence path. `None` keeps cookies strictly ephemeral in memory.
    pub cookie_file: Option<PathBuf>,
    /// Optional passphrase for encrypting persisted cookies.
    pub cookie_passphrase: Option<String>,
    /// Local Chromium CDP and optional FlareSolverr proxy configuration for Cloudflare/WAF.
    pub cdp: CdpConfig,
    /// Optional HTTP, HTTPS, or SOCKS5 proxy URL (e.g. `socks5h://127.0.0.1:9050`).
    pub proxy: Option<String>,
    /// Privacy, HTTPS-Only upgrade, Referer stripping, and tracker/ad blocker configuration.
    pub privacy: PrivacyConfig,
    /// Fetch and decode inline `<img>` graphics for terminal rendering (opt-in).
    pub images_enabled: bool,
    /// Preferred terminal image protocol (`auto`, `halfblock`, `kitty`, `sixel`).
    pub image_protocol: ImageProtocol,
    /// Use fast native site APIs (e.g. Codeforces JSON API) where available.
    pub native_site_apis: bool,
}

impl Default for HttpConfig {
    fn default() -> Self {
        Self {
            user_agent: DEFAULT_USER_AGENT.to_string(),
            connect_timeout: Duration::from_secs(10),
            request_timeout: Duration::from_secs(20),
            max_redirects: 10,
            max_response_bytes: DEFAULT_MAX_RESPONSE_BYTES,
            max_download_bytes: DEFAULT_MAX_DOWNLOAD_BYTES,
            cache: CacheConfig::default(),
            cookie_file: None,
            cookie_passphrase: None,
            cdp: CdpConfig::default(),
            proxy: None,
            privacy: PrivacyConfig::default(),
            images_enabled: false,
            image_protocol: ImageProtocol::Auto,
            native_site_apis: true,
        }
    }
}

#[derive(Debug, Clone, Default)]
struct HostProfile {
    user_agent: Option<String>,
    extra_headers: Vec<(String, String)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerificationSummary {
    pub host: String,
    pub cookies_imported: usize,
    pub user_agent_updated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ContentType {
    Html,
    Feed,
    PlainText(String),
    Json,
    Binary(String),
}

impl ContentType {
    pub fn from_header_and_bytes(header: Option<&str>, sample: &[u8]) -> (Self, Option<String>) {
        let mut charset = None;
        let media_type = header.map(|raw| {
            let mut parts = raw.split(';');
            let mime = parts.next().unwrap_or("").trim().to_ascii_lowercase();
            for param in parts {
                if let Some((k, v)) = param.split_once('=')
                    && k.trim().eq_ignore_ascii_case("charset")
                {
                    let cleaned = v.trim().trim_matches('"').trim_matches('\'');
                    if !cleaned.is_empty() {
                        charset = Some(cleaned.to_string());
                    }
                }
            }
            mime
        });

        let kind = match media_type.as_deref() {
            Some("text/html") | Some("application/xhtml+xml") => ContentType::Html,
            Some("application/rss+xml") | Some("application/atom+xml") => ContentType::Feed,
            Some("application/json") => ContentType::Json,
            Some(m) if m.ends_with("+json") => ContentType::Json,
            Some(m) if m == "application/xml" || m == "text/xml" || m.ends_with("+xml") => {
                let sample_text = String::from_utf8_lossy(&sample[..sample.len().min(1024)]);
                if looks_like_feed(&sample_text) {
                    ContentType::Feed
                } else {
                    ContentType::PlainText(m.to_string())
                }
            }
            Some(m) if m.starts_with("text/") => ContentType::PlainText(m.to_string()),
            Some("") | None => sniff_content_type(sample),
            Some(other) => ContentType::Binary(other.to_string()),
        };

        (kind, charset)
    }

    pub fn from_file_extension(url: &Url, sample: &[u8]) -> Self {
        let ext = url.path().rsplit('.').next().map(str::to_ascii_lowercase);

        match ext.as_deref() {
            Some("html") | Some("htm") | Some("xhtml") => ContentType::Html,
            Some("rss") | Some("atom") => ContentType::Feed,
            Some("xml") => {
                let sample_text = String::from_utf8_lossy(&sample[..sample.len().min(1024)]);
                if looks_like_feed(&sample_text) {
                    ContentType::Feed
                } else {
                    ContentType::PlainText("application/xml".to_string())
                }
            }
            Some("json") => ContentType::Json,
            Some("txt") | Some("md") | Some("rs") | Some("toml") | Some("csv") => {
                ContentType::PlainText("text/plain".to_string())
            }
            Some("png") | Some("jpg") | Some("jpeg") | Some("gif") | Some("webp") | Some("pdf")
            | Some("zip") | Some("gz") => {
                ContentType::Binary(format!("application/{}", ext.unwrap_or_default()))
            }
            _ => sniff_content_type(sample),
        }
    }
}

fn sniff_content_type(sample: &[u8]) -> ContentType {
    let prefix = &sample[..sample.len().min(512)];
    if prefix.contains(&0) {
        return ContentType::Binary("application/octet-stream".to_string());
    }

    let trimmed = prefix
        .iter()
        .copied()
        .skip_while(|b| b.is_ascii_whitespace())
        .take(64)
        .collect::<Vec<u8>>();

    let lower = String::from_utf8_lossy(&trimmed).to_ascii_lowercase();
    if lower.starts_with("<!doctype html")
        || lower.starts_with("<html")
        || lower.starts_with("<head")
        || lower.starts_with("<body")
        || lower.starts_with("<div")
        || lower.starts_with("<h1")
        || lower.starts_with("<p>")
    {
        ContentType::Html
    } else if looks_like_feed(&lower) {
        ContentType::Feed
    } else if lower.starts_with('{') || lower.starts_with('[') {
        ContentType::Json
    } else {
        ContentType::PlainText("text/plain".to_string())
    }
}

#[derive(Debug, Clone)]
pub struct FetchResponse {
    pub final_url: Url,
    pub status: u16,
    pub content_type: ContentType,
    pub charset: Option<String>,
    pub bytes: Vec<u8>,
}

impl FetchResponse {
    pub fn decode_text(&self) -> String {
        let sniffed = if self.charset.is_none() && self.content_type == ContentType::Html {
            sniff_html_meta_charset(&self.bytes)
        } else {
            None
        };
        let label = self.charset.as_deref().or(sniffed.as_deref());

        if let Some(label) = label
            && let Some(encoding) = Encoding::for_label(label.as_bytes())
        {
            let (decoded, _, _) = encoding.decode(&self.bytes);
            return decoded.into_owned();
        }

        if let Some((encoding, bom_len)) = Encoding::for_bom(&self.bytes) {
            let (decoded, _, _) = encoding.decode(&self.bytes[bom_len..]);
            return decoded.into_owned();
        }

        String::from_utf8_lossy(&self.bytes).into_owned()
    }

    pub fn into_document(self) -> Result<Document, CoreError> {
        self.into_document_with_options(ParseOptions::default())
    }

    pub fn into_document_with_options(self, options: ParseOptions) -> Result<Document, CoreError> {
        match &self.content_type {
            ContentType::Html => {
                let text = self.decode_text();
                Ok(parse_html_with_options(
                    &text,
                    Some(&self.final_url),
                    options,
                ))
            }
            ContentType::Feed => {
                let text = self.decode_text();
                Ok(parse_feed(&text, Some(&self.final_url)))
            }
            ContentType::PlainText(_) => {
                let text = self.decode_text();
                Ok(Document::from_plain_text(Some(self.final_url), &text))
            }
            ContentType::Json => {
                let text = self.decode_text();
                Ok(Document::from_code(Some(self.final_url), "json", &text))
            }
            ContentType::Binary(mime) => Err(CoreError::UnsupportedContentType {
                mime: mime.clone(),
                size_bytes: self.bytes.len(),
            }),
        }
    }
}

/// Parsed document paired with HTTP cache and anti-bot challenge telemetry.
#[derive(Debug, Clone)]
pub struct LoadResult {
    pub document: Document,
    pub status: u16,
    pub from_cache: bool,
    pub revalidated: bool,
    pub challenge: Option<ChallengeInfo>,
}

fn sniff_html_meta_charset(bytes: &[u8]) -> Option<String> {
    let head_len = bytes.len().min(2048);
    let head = String::from_utf8_lossy(&bytes[..head_len]);
    let lower = head.to_ascii_lowercase();

    let idx = lower.find("charset=")?;
    let rest = &head[idx + "charset=".len()..];
    let rest = rest.trim_start();
    let (quoted, rest) = if let Some(stripped) = rest.strip_prefix('"') {
        (Some('"'), stripped)
    } else if let Some(stripped) = rest.strip_prefix('\'') {
        (Some('\''), stripped)
    } else {
        (None, rest)
    };

    let end = match quoted {
        Some(q) => rest.find(q)?,
        None => rest
            .find(|c: char| c.is_ascii_whitespace() || matches!(c, ';' | '>' | '"' | '\'' | '/'))
            .unwrap_or(rest.len()),
    };

    let label = rest[..end].trim();
    if label.is_empty() {
        None
    } else {
        Some(label.to_string())
    }
}

fn extract_cache_headers(headers: &reqwest::header::HeaderMap) -> CacheResponseHeaders {
    let cc_raw = headers
        .get(reqwest::header::CACHE_CONTROL)
        .and_then(|v| v.to_str().ok());
    let etag = headers
        .get(reqwest::header::ETAG)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let last_modified = headers
        .get(reqwest::header::LAST_MODIFIED)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    CacheResponseHeaders {
        cache_control: CacheControl::parse(cc_raw),
        etag,
        last_modified,
    }
}

#[derive(Debug, Clone)]
pub struct HttpClient {
    client: reqwest::Client,
    config: HttpConfig,
    cookies: SharedCookieJar,
    cache: Arc<Mutex<HttpCache>>,
    host_profiles: Arc<Mutex<HashMap<String, HostProfile>>>,
    privacy: Arc<Mutex<PrivacyConfig>>,
    images_enabled: Arc<std::sync::atomic::AtomicBool>,
    image_protocol: Arc<Mutex<ImageProtocol>>,
    cdp_manager: Arc<tokio::sync::Mutex<PersistentCdpManager>>,
}

impl HttpClient {
    pub fn new(mut config: HttpConfig) -> Result<Self, CoreError> {
        if config.cdp.proxy.is_none() && config.proxy.is_some() {
            config.cdp.proxy = config.proxy.clone();
        }
        let jar = match &config.cookie_file {
            Some(path) => {
                CookieJar::load_from_file_encrypted(path, config.cookie_passphrase.as_deref())?
            }
            None => CookieJar::new(),
        };
        let cookies = SharedCookieJar::new(jar);
        let cache = Arc::new(Mutex::new(HttpCache::new(config.cache)));

        let mut builder = reqwest::Client::builder()
            .user_agent(&config.user_agent)
            .connect_timeout(config.connect_timeout)
            .timeout(config.request_timeout)
            .redirect(Policy::limited(config.max_redirects))
            .referer(!config.privacy.strip_referer)
            .cookie_provider(Arc::new(cookies.clone()));

        if let Some(ref proxy_url) = config.proxy
            && !proxy_url.trim().is_empty()
        {
            let proxy = reqwest::Proxy::all(proxy_url.trim())
                .map_err(|e| CoreError::Http(format!("invalid proxy '{proxy_url}': {e}")))?;
            builder = builder.proxy(proxy);
        }

        let client = builder
            .build()
            .map_err(|e| CoreError::Http(e.to_string()))?;
        let privacy = Arc::new(Mutex::new(config.privacy.clone()));
        let images_enabled = Arc::new(std::sync::atomic::AtomicBool::new(config.images_enabled));
        let image_protocol = Arc::new(Mutex::new(config.image_protocol));

        Ok(Self {
            client,
            config,
            cookies,
            cache,
            host_profiles: Arc::new(Mutex::new(HashMap::new())),
            privacy,
            images_enabled,
            image_protocol,
            cdp_manager: Arc::new(tokio::sync::Mutex::new(PersistentCdpManager::new())),
        })
    }

    pub fn toggle_https_only(&self) -> bool {
        if let Ok(mut p) = self.privacy.lock() {
            p.https_only = !p.https_only;
            return p.https_only;
        }
        false
    }

    pub fn toggle_tracker_blocker(&self) -> bool {
        if let Ok(mut p) = self.privacy.lock() {
            p.blocker_enabled = !p.blocker_enabled;
            return p.blocker_enabled;
        }
        false
    }

    pub fn privacy_snapshot(&self) -> PrivacyConfig {
        self.privacy
            .lock()
            .map(|p| p.clone())
            .unwrap_or_else(|_| self.config.privacy.clone())
    }

    pub fn proxy_url(&self) -> Option<&str> {
        self.config.proxy.as_deref()
    }

    pub fn images_enabled(&self) -> bool {
        self.images_enabled
            .load(std::sync::atomic::Ordering::Relaxed)
    }

    pub fn toggle_images(&self) -> bool {
        let prev = self
            .images_enabled
            .fetch_xor(true, std::sync::atomic::Ordering::Relaxed);
        !prev
    }

    pub fn image_protocol(&self) -> ImageProtocol {
        self.image_protocol
            .lock()
            .map(|p| *p)
            .unwrap_or(ImageProtocol::Auto)
    }

    pub fn set_image_protocol(&self, proto: ImageProtocol) {
        if let Ok(mut guard) = self.image_protocol.lock() {
            *guard = proto;
        }
    }

    /// Fetches and decodes up to [`MAX_INLINE_IMAGES_PER_PAGE`] `Block::Image` entries on `doc`,
    /// respecting tracker blocking, proxy settings, and [`MAX_INLINE_IMAGE_BYTES`].
    pub async fn fetch_document_images(&self, doc: &mut Document) -> usize {
        let mut loaded = 0usize;
        for block in &mut doc.blocks {
            if loaded >= MAX_INLINE_IMAGES_PER_PAGE {
                break;
            }
            let crate::document::Block::Image { url, pixels, .. } = block else {
                continue;
            };
            if pixels.is_some() {
                continue;
            }
            if let Ok(bytes) = self.fetch_image_bytes(url).await
                && let Ok(decoded) =
                    decode_image_bytes(&bytes, DEFAULT_IMAGE_MAX_WIDTH, DEFAULT_IMAGE_MAX_HEIGHT)
            {
                *pixels = Some(decoded);
                loaded += 1;
            }
        }
        loaded
    }

    async fn fetch_image_bytes(&self, url: &Url) -> Result<Vec<u8>, CoreError> {
        match url.scheme() {
            "file" => {
                let path = url
                    .to_file_path()
                    .map_err(|_| CoreError::InvalidUrl(url.to_string()))?;
                let bytes = tokio::task::spawn_blocking(move || fs::read(&path))
                    .await
                    .map_err(|e| CoreError::Http(e.to_string()))??;
                if bytes.len() > MAX_INLINE_IMAGE_BYTES {
                    return Err(CoreError::ResponseTooLarge {
                        limit_bytes: MAX_INLINE_IMAGE_BYTES,
                    });
                }
                Ok(bytes)
            }
            "http" | "https" => {
                let target = self.prepare_network_url(url)?;
                let mut resp = self
                    .apply_browser_headers(self.client.get(target.as_str()), &target)
                    .send()
                    .await
                    .map_err(|e| CoreError::Http(e.to_string()))?;
                if resp.status().as_u16() >= 400 {
                    return Err(CoreError::HttpStatus {
                        status: resp.status().as_u16(),
                        url: target.to_string(),
                    });
                }
                let mut buf = Vec::new();
                while let Some(chunk) = resp
                    .chunk()
                    .await
                    .map_err(|e| CoreError::Http(e.to_string()))?
                {
                    if buf.len().saturating_add(chunk.len()) > MAX_INLINE_IMAGE_BYTES {
                        return Err(CoreError::ResponseTooLarge {
                            limit_bytes: MAX_INLINE_IMAGE_BYTES,
                        });
                    }
                    buf.extend_from_slice(&chunk);
                }
                Ok(buf)
            }
            other => Err(CoreError::UnsupportedScheme(other.to_string())),
        }
    }

    async fn try_load_codeforces_api(&self, url: &Url) -> Option<LoadResult> {
        if !self.config.native_site_apis {
            return None;
        }
        let route = classify_codeforces_api_route(url)?;
        let api_url = codeforces_api_endpoint(&route)?;
        let (resp, from_cache, revalidated, None) = self
            .fetch_http_cached(&api_url, CachePolicy::Default)
            .await
            .ok()?
        else {
            return None;
        };
        if resp.status != 200 {
            return None;
        }
        let body = resp.decode_text();
        let doc = match route {
            CodeforcesApiRoute::Contests => parse_codeforces_contests_json(url, &body)?,
            CodeforcesApiRoute::Problemset { ref tags } => {
                parse_codeforces_problemset_json(url, &body, tags.as_deref())?
            }
            CodeforcesApiRoute::Profile { ref handle } => {
                let sub_url = codeforces_api_endpoint(&CodeforcesApiRoute::Submissions {
                    handle: handle.clone(),
                });
                let sub_body = if let Some(su) = sub_url {
                    self.fetch_http_cached(&su, CachePolicy::Default)
                        .await
                        .ok()
                        .and_then(|(r, _, _, ch)| {
                            (ch.is_none() && r.status == 200).then(|| r.decode_text())
                        })
                } else {
                    None
                };
                parse_codeforces_profile_json(url, &body, sub_body.as_deref())?
            }
            CodeforcesApiRoute::Submissions { ref handle } => {
                parse_codeforces_submissions_json(url, handle, &body)?
            }
        };
        Some(LoadResult {
            document: doc,
            status: 200,
            from_cache,
            revalidated,
            challenge: None,
        })
    }

    /// Stops any warm background Chromium CDP process cleanly.
    pub async fn shutdown_cdp(&self) -> bool {
        let mut mgr = self.cdp_manager.lock().await;
        mgr.shutdown().await
    }

    fn prepare_network_url(&self, url: &Url) -> Result<Url, CoreError> {
        let privacy = self.privacy_snapshot();
        if let Some(rule) = privacy.matched_blocked_domain(url) {
            return Err(CoreError::BlockedByTracker { host: rule });
        }
        let cleaned = privacy.strip_tracking_query_params(url);
        Ok(privacy.upgrade_https_if_needed(&cleaned))
    }

    fn active_parse_options(&self) -> ParseOptions {
        let privacy = self.privacy_snapshot();
        ParseOptions {
            blocked_selectors: privacy.active_blocked_selectors(),
            ..Default::default()
        }
    }

    pub fn with_defaults() -> Result<Self, CoreError> {
        Self::new(HttpConfig::default())
    }

    pub fn cache_stats(&self) -> CacheStats {
        self.cache.lock().map(|c| c.stats()).unwrap_or_default()
    }

    pub fn clear_cache(&self) -> usize {
        self.cache.lock().map(|mut c| c.clear()).unwrap_or(0)
    }

    pub fn cookie_count(&self) -> usize {
        self.cookies.len()
    }

    pub fn clear_cookies(&self) -> usize {
        if let Ok(mut profiles) = self.host_profiles.lock() {
            profiles.clear();
        }
        self.cookies.clear()
    }

    pub fn save_cookies(&self, path: &Path) -> Result<usize, CoreError> {
        self.cookies
            .save_to_file_encrypted(path, self.config.cookie_passphrase.as_deref())
    }

    /// Imports cookies from a standard Netscape `cookies.txt` file into the active cookie jar.
    pub fn import_netscape_cookies(&self, path: &Path) -> Result<usize, CoreError> {
        let imported = load_netscape_cookies_file(path)?;
        Ok(self.cookies.import_netscape_cookies(&imported))
    }

    /// Applies verification credentials (cookies + optional matching `User-Agent` and browser
    /// headers) for `url`'s host so Cloudflare / WAF `cf_clearance` cookies are accepted.
    pub fn apply_verification(
        &self,
        url: &Url,
        payload: &VerificationPayload,
    ) -> Result<VerificationSummary, CoreError> {
        let host = url
            .host_str()
            .map(str::to_ascii_lowercase)
            .ok_or_else(|| CoreError::InvalidUrl(url.to_string()))?;

        let cookies_imported = self.cookies.insert_verified_cookies(url, &payload.cookies);

        let mut user_agent_updated = false;
        if (payload.user_agent.is_some() || !payload.extra_headers.is_empty())
            && let Ok(mut profiles) = self.host_profiles.lock()
        {
            let key = profile_key(&host);
            let entry = profiles.entry(key).or_default();
            if let Some(ref ua) = payload.user_agent {
                entry.user_agent = Some(ua.clone());
                user_agent_updated = true;
            }
            if !payload.extra_headers.is_empty() {
                entry.extra_headers = payload.extra_headers.clone();
            }
        }

        if let Ok(mut cache) = self.cache.lock() {
            cache.invalidate(url);
        }

        Ok(VerificationSummary {
            host,
            cookies_imported,
            user_agent_updated,
        })
    }

    /// Solves a challenged URL via local headless/visible Chromium CDP (or configured solver proxy),
    /// imports all captured cookies + matching `User-Agent`, and returns the rendered [`Document`].
    pub async fn solve_with_cdp(
        &self,
        url: &Url,
        visible_override: Option<bool>,
    ) -> Result<(LoadResult, String), CoreError> {
        let mut cfg = self.config.cdp.clone();
        if let Some(visible) = visible_override {
            cfg.headless = !visible;
        }
        let target = self.prepare_network_url(url)?;
        let solved = {
            let mut mgr = self.cdp_manager.lock().await;
            mgr.solve_url(&target, &cfg).await?
        };

        let imported = self.cookies.import_netscape_cookies(&solved.cookies);
        if let Some(ref ua) = solved.user_agent
            && let Some(host) = solved.final_url.host_str().map(str::to_ascii_lowercase)
            && let Ok(mut profiles) = self.host_profiles.lock()
        {
            let entry = profiles.entry(profile_key(&host)).or_default();
            entry.user_agent = Some(ua.clone());
        }

        if let Ok(mut cache) = self.cache.lock() {
            cache.invalidate(url);
            cache.invalidate(&solved.final_url);
        }

        let mut document = parse_html_with_options(
            &solved.html,
            Some(&solved.final_url),
            self.active_parse_options(),
        );
        if self.images_enabled() {
            let _ = self.fetch_document_images(&mut document).await;
        }
        let summary = format!(
            "Verified via {} ({imported} cookie(s) imported)",
            solved.engine_label
        );
        Ok((
            LoadResult {
                document,
                status: 200,
                from_cache: false,
                revalidated: false,
                challenge: None,
            },
            summary,
        ))
    }

    /// Returns the active verified `User-Agent` override for `url`'s host, if set.
    pub fn verified_user_agent_for(&self, url: &Url) -> Option<String> {
        let host = url.host_str()?.to_ascii_lowercase();
        let key = profile_key(&host);
        self.host_profiles
            .lock()
            .ok()?
            .get(&key)
            .and_then(|p| p.user_agent.clone())
    }

    fn apply_browser_headers(
        &self,
        mut req: reqwest::RequestBuilder,
        url: &Url,
    ) -> reqwest::RequestBuilder {
        req = req
            .header(
                reqwest::header::ACCEPT,
                "text/html,application/xhtml+xml,application/atom+xml;q=0.9,application/rss+xml;q=0.9,text/plain;q=0.8,application/json;q=0.8,*/*;q=0.1",
            )
            .header(reqwest::header::ACCEPT_LANGUAGE, "en-US,en;q=0.9")
            .header("Upgrade-Insecure-Requests", "1");

        if let Some(host) = url.host_str().map(str::to_ascii_lowercase) {
            let key = profile_key(&host);
            if let Ok(profiles) = self.host_profiles.lock()
                && let Some(profile) = profiles.get(&key)
            {
                if let Some(ref ua) = profile.user_agent {
                    req = req.header(reqwest::header::USER_AGENT, ua);
                }
                for (name, val) in &profile.extra_headers {
                    if let (Ok(hn), Ok(hv)) = (
                        HeaderName::from_bytes(name.as_bytes()),
                        HeaderValue::from_str(val),
                    ) {
                        req = req.header(hn, hv);
                    }
                }
            }
        }

        req
    }

    /// Streams a remote `http(s)://` resource directly to `output_dir`, deriving a safe
    /// non-colliding filename and enforcing `max_download_bytes`.
    pub async fn download_to_dir(
        &self,
        url: &Url,
        output_dir: &Path,
    ) -> Result<(PathBuf, u64), CoreError> {
        if !matches!(url.scheme(), "http" | "https") {
            return Err(CoreError::UnsupportedScheme(url.scheme().to_string()));
        }
        let url = self.prepare_network_url(url)?;

        let mut response = self
            .apply_browser_headers(self.client.get(url.as_str()), &url)
            .send()
            .await
            .map_err(|e| CoreError::Http(e.to_string()))?;

        let status = response.status().as_u16();
        let final_url = response.url().clone();
        if status >= 400 {
            return Err(CoreError::HttpStatus {
                status,
                url: final_url.to_string(),
            });
        }

        let max_bytes = self.config.max_download_bytes;
        if let Some(len) = response.content_length()
            && len as usize > max_bytes
        {
            return Err(CoreError::ResponseTooLarge {
                limit_bytes: max_bytes,
            });
        }

        let ext_hint = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .and_then(|raw| {
                let mime = raw.split(';').next()?.trim().to_ascii_lowercase();
                match mime.as_str() {
                    "text/html" => Some("html"),
                    "text/plain" => Some("txt"),
                    "application/json" => Some("json"),
                    "application/pdf" => Some("pdf"),
                    "image/png" => Some("png"),
                    "image/jpeg" => Some("jpg"),
                    _ => None,
                }
            });

        let filename = safe_download_filename(&final_url, ext_hint);
        fs::create_dir_all(output_dir)?;
        let dest = unique_output_path(output_dir, &filename);

        let mut file = File::create(&dest)?;
        let mut written: u64 = 0;

        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|e| CoreError::Http(e.to_string()))?
        {
            written = written.saturating_add(chunk.len() as u64);
            if written as usize > max_bytes {
                drop(file);
                let _ = fs::remove_file(&dest);
                return Err(CoreError::ResponseTooLarge {
                    limit_bytes: max_bytes,
                });
            }
            file.write_all(&chunk)?;
        }

        Ok((dest, written))
    }

    pub async fn fetch(&self, url: &Url) -> Result<FetchResponse, CoreError> {
        let (resp, _, _, _) = self.fetch_with_policy(url, CachePolicy::Default).await?;
        Ok(resp)
    }

    pub async fn fetch_with_policy(
        &self,
        url: &Url,
        policy: CachePolicy,
    ) -> Result<(FetchResponse, bool, bool, Option<ChallengeInfo>), CoreError> {
        match url.scheme() {
            "http" | "https" => self.fetch_http_cached(url, policy).await,
            "file" => Ok((self.fetch_file(url).await?, false, false, None)),
            other => Err(CoreError::UnsupportedScheme(other.to_string())),
        }
    }

    pub async fn load_document(&self, url: &Url) -> Result<Document, CoreError> {
        let result = self
            .load_document_with_policy(url, CachePolicy::Default)
            .await?;
        Ok(result.document)
    }

    pub async fn load_document_with_policy(
        &self,
        url: &Url,
        policy: CachePolicy,
    ) -> Result<LoadResult, CoreError> {
        if let Some(cf_res) = self.try_load_codeforces_api(url).await {
            return Ok(cf_res);
        }

        let (response, from_cache, revalidated, challenge) =
            self.fetch_with_policy(url, policy).await?;
        let status = response.status;

        if let Some(mut info) = challenge {
            let auto_enabled = self.config.cdp.auto_solve || self.config.cdp.solver_url.is_some();
            if auto_enabled {
                match self.solve_with_cdp(&info.url, None).await {
                    Ok((solved_res, _)) => return Ok(solved_res),
                    Err(err) => {
                        info.detail = format!("{} (Auto-CDP failed: {err})", info.detail);
                    }
                }
            }
            return Ok(LoadResult {
                document: Document::challenge_page(&info),
                status,
                from_cache: false,
                revalidated: false,
                challenge: Some(info),
            });
        }

        let final_url = response.final_url.clone();
        let mut document = response.into_document_with_options(self.active_parse_options())?;
        if self.images_enabled() {
            let _ = self.fetch_document_images(&mut document).await;
        }

        // If this is a GitHub blob URL and the HTML lacked embedded code lines (e.g., JS-only shell),
        // transparently fall back to `raw.githubusercontent.com` for crisp source viewing.
        if let Some(raw_url) = raw_github_url(&final_url)
            && !document
                .blocks
                .iter()
                .any(|b| matches!(b, crate::document::Block::CodeBlock { .. }))
            && let Ok((raw_resp, _, _, None)) =
                self.fetch_http_cached(&raw_url, CachePolicy::Default).await
            && raw_resp.status == 200
        {
            let raw_text = raw_resp.decode_text();
            if let Some(blob_doc) = build_blob_document_from_raw(&final_url, &raw_text) {
                return Ok(LoadResult {
                    document: blob_doc,
                    status,
                    from_cache,
                    revalidated,
                    challenge: None,
                });
            }
        }

        // If this is a GitHub commit or PR `/files` page without inline diff hunks,
        // transparently fetch the raw `.diff` URL for syntax-highlighted diff rendering.
        if let Some(diff_url) = raw_github_diff_url(&final_url)
            && !document.blocks.iter().any(|b| {
                matches!(
                    b,
                    crate::document::Block::CodeBlock { lang: Some(l), .. } if l == "diff"
                )
            })
            && let Ok((diff_resp, _, _, None)) = self
                .fetch_http_cached(&diff_url, CachePolicy::Default)
                .await
            && diff_resp.status == 200
        {
            let diff_text = diff_resp.decode_text();
            if let Some(diff_doc) = build_diff_document_from_raw(&final_url, &diff_text) {
                return Ok(LoadResult {
                    document: diff_doc,
                    status,
                    from_cache,
                    revalidated,
                    challenge: None,
                });
            }
        }

        Ok(LoadResult {
            document,
            status,
            from_cache,
            revalidated,
            challenge: None,
        })
    }

    pub async fn submit_form(&self, submission: &FormSubmission) -> Result<LoadResult, CoreError> {
        match submission.method {
            FormMethod::Get => {
                self.load_document_with_policy(&submission.url, CachePolicy::Default)
                    .await
            }
            FormMethod::Post => {
                if !matches!(submission.url.scheme(), "http" | "https") {
                    return Err(CoreError::UnsupportedScheme(
                        submission.url.scheme().to_string(),
                    ));
                }
                let post_url = self.prepare_network_url(&submission.url)?;
                if let Ok(mut cache) = self.cache.lock() {
                    cache.invalidate(&post_url);
                }

                let body = submission.body.clone().unwrap_or_default();
                let response = self
                    .apply_browser_headers(self.client.post(post_url.as_str()), &post_url)
                    .header(
                        reqwest::header::CONTENT_TYPE,
                        "application/x-www-form-urlencoded",
                    )
                    .body(body)
                    .send()
                    .await
                    .map_err(|e| CoreError::Http(e.to_string()))?;
                let (fetched, _, challenge) = self.consume_http_response(response).await?;
                let status = fetched.status;
                if let Some(info) = challenge {
                    return Ok(LoadResult {
                        document: Document::challenge_page(&info),
                        status,
                        from_cache: false,
                        revalidated: false,
                        challenge: Some(info),
                    });
                }
                let document = fetched.into_document_with_options(self.active_parse_options())?;
                Ok(LoadResult {
                    document,
                    status,
                    from_cache: false,
                    revalidated: false,
                    challenge: None,
                })
            }
        }
    }

    async fn fetch_http_cached(
        &self,
        url: &Url,
        policy: CachePolicy,
    ) -> Result<(FetchResponse, bool, bool, Option<ChallengeInfo>), CoreError> {
        let clean_url = self.prepare_network_url(url)?;
        let url = &clean_url;
        let lookup = self
            .cache
            .lock()
            .map(|mut c| c.lookup(url, policy))
            .unwrap_or(CacheLookup::Miss);

        let validators = match lookup {
            CacheLookup::Fresh(resp) => return Ok((resp, true, false, None)),
            CacheLookup::Revalidate {
                response,
                etag,
                last_modified,
            } => Some((response, etag, last_modified)),
            CacheLookup::Miss => None,
        };

        let mut req = self.apply_browser_headers(self.client.get(url.as_str()), url);

        if let Some((_, ref etag, ref last_modified)) = validators {
            if let Some(tag) = etag {
                req = req.header(reqwest::header::IF_NONE_MATCH, tag);
            }
            if let Some(lm) = last_modified {
                req = req.header(reqwest::header::IF_MODIFIED_SINCE, lm);
            }
        }

        let response = req
            .send()
            .await
            .map_err(|e| CoreError::Http(e.to_string()))?;

        if response.status() == reqwest::StatusCode::NOT_MODIFIED
            && let Some((cached_fallback, _, _)) = validators
        {
            let hdrs = extract_cache_headers(response.headers());
            let refreshed = self
                .cache
                .lock()
                .ok()
                .and_then(|mut c| c.refresh_not_modified(url, &hdrs))
                .unwrap_or(cached_fallback);
            return Ok((refreshed, true, true, None));
        }

        let (fetched, cache_headers, challenge) = self.consume_http_response(response).await?;
        if challenge.is_none()
            && let Ok(mut cache) = self.cache.lock()
        {
            cache.store(url, &fetched, &cache_headers);
            if fetched.final_url != *url {
                cache.store(&fetched.final_url, &fetched, &cache_headers);
            }
        }

        Ok((fetched, false, false, challenge))
    }

    async fn consume_http_response(
        &self,
        mut response: reqwest::Response,
    ) -> Result<(FetchResponse, CacheResponseHeaders, Option<ChallengeInfo>), CoreError> {
        let status = response.status().as_u16();
        let final_url = response.url().clone();
        let resp_headers = response.headers().clone();
        let cache_headers = extract_cache_headers(&resp_headers);

        if let Some(len) = response.content_length()
            && len as usize > self.config.max_response_bytes
        {
            return Err(CoreError::ResponseTooLarge {
                limit_bytes: self.config.max_response_bytes,
            });
        }

        let content_type_header = resp_headers
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);

        let mut bytes = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|e| CoreError::Http(e.to_string()))?
        {
            if bytes.len().saturating_add(chunk.len()) > self.config.max_response_bytes {
                return Err(CoreError::ResponseTooLarge {
                    limit_bytes: self.config.max_response_bytes,
                });
            }
            bytes.extend_from_slice(&chunk);
        }

        let challenge = detect_challenge(status, &resp_headers, &bytes, &final_url);
        let (content_type, charset) =
            ContentType::from_header_and_bytes(content_type_header.as_deref(), &bytes);

        if challenge.is_none() && status >= 400 && content_type != ContentType::Html {
            return Err(CoreError::HttpStatus {
                status,
                url: final_url.to_string(),
            });
        }

        Ok((
            FetchResponse {
                final_url,
                status,
                content_type,
                charset,
                bytes,
            },
            cache_headers,
            challenge,
        ))
    }

    async fn fetch_file(&self, url: &Url) -> Result<FetchResponse, CoreError> {
        let path = url
            .to_file_path()
            .map_err(|_| CoreError::InvalidUrl(url.to_string()))?;
        let max_bytes = self.config.max_response_bytes;
        let final_url = url.clone();

        let bytes = tokio::task::spawn_blocking(move || -> Result<Vec<u8>, CoreError> {
            let file = File::open(&path)?;
            let mut limited = file.take((max_bytes + 1) as u64);
            let mut buf = Vec::new();
            limited.read_to_end(&mut buf)?;
            if buf.len() > max_bytes {
                return Err(CoreError::ResponseTooLarge {
                    limit_bytes: max_bytes,
                });
            }
            Ok(buf)
        })
        .await
        .map_err(|e| CoreError::Http(format!("file read task failed: {e}")))??;

        let content_type = ContentType::from_file_extension(&final_url, &bytes);
        Ok(FetchResponse {
            final_url,
            status: 200,
            content_type,
            charset: None,
            bytes,
        })
    }
}

fn profile_key(host: &str) -> String {
    host.strip_prefix("www.").unwrap_or(host).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_content_type_and_charset() {
        let (ct, cs) = ContentType::from_header_and_bytes(
            Some("text/html; charset=ISO-8859-1"),
            b"<html></html>",
        );
        assert_eq!(ct, ContentType::Html);
        assert_eq!(cs.as_deref(), Some("ISO-8859-1"));

        let (ct, _) = ContentType::from_header_and_bytes(Some("application/ld+json"), b"{}");
        assert_eq!(ct, ContentType::Json);

        let (ct, _) = ContentType::from_header_and_bytes(Some("image/png"), b"\x89PNG");
        assert_eq!(ct, ContentType::Binary("image/png".to_string()));
    }

    #[test]
    fn decodes_windows_1252_via_meta_charset() {
        let resp = FetchResponse {
            final_url: Url::parse("https://example.com/").unwrap(),
            status: 200,
            content_type: ContentType::Html,
            charset: None,
            bytes: b"<meta charset=\"windows-1252\"><p>Caf\xe9</p>".to_vec(),
        };
        assert!(resp.decode_text().contains("Café"));
    }

    #[test]
    fn binary_payload_returns_unsupported_error() {
        let resp = FetchResponse {
            final_url: Url::parse("https://example.com/file.pdf").unwrap(),
            status: 200,
            content_type: ContentType::Binary("application/pdf".to_string()),
            charset: None,
            bytes: vec![0x25, 0x50, 0x44, 0x46],
        };
        let err = resp.into_document().unwrap_err();
        assert!(matches!(
            err,
            CoreError::UnsupportedContentType { ref mime, size_bytes: 4 }
            if mime == "application/pdf"
        ));
    }
}
