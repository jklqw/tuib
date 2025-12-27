use scraper::ElementRef;
use url::Url;

/// Curated built-in ad, analytics, and telemetry domains blocked when the tracker shield is active.
pub const DEFAULT_BLOCKED_DOMAINS: &[&str] = &[
    "doubleclick.net",
    "googlesyndication.com",
    "googleadservices.com",
    "google-analytics.com",
    "googletagmanager.com",
    "googletagservices.com",
    "adservice.google.com",
    "connect.facebook.net",
    "analytics.tiktok.com",
    "hotjar.com",
    "mixpanel.com",
    "segment.io",
    "cdn.segment.com",
    "scorecardresearch.com",
    "adnxs.com",
    "taboola.com",
    "outbrain.com",
    "criteo.com",
    "quantserve.com",
    "clarity.ms",
    "mc.yandex.ru",
    "matomo.cloud",
    "sentry.io",
    "newrelic.com",
    "bam.nr-data.net",
    "amazon-adsystem.com",
    "ads-twitter.com",
];

/// Curated built-in CSS element rules stripped from DOMs before layout when tracker blocking is active.
pub const DEFAULT_BLOCKED_SELECTORS: &[&str] = &[
    "[data-ad-slot]",
    "[data-ad-client]",
    ".adsbygoogle",
    ".ad-banner",
    ".ad-container",
    ".sponsored-content",
    ".cookie-banner",
    ".cookie-consent",
    "#cookie-banner",
    "#cookie-notice",
];

const TRACKING_QUERY_KEYS: &[&str] = &[
    "fbclid", "gclid", "dclid", "msclkid", "mc_cid", "mc_eid", "igshid", "_hsenc", "_hsmi",
    "yclid", "ref_src", "ref_url",
];

/// Privacy, HTTPS-Only, Referer-stripping, and tracker/ad blocking configuration.
#[derive(Debug, Clone)]
pub struct PrivacyConfig {
    /// Master switch for domain blocking, tracking-parameter stripping, and ad-element pruning.
    pub blocker_enabled: bool,
    /// Automatically upgrade `http://` URLs to `https://` (exempting loopback/`localhost`).
    pub https_only: bool,
    /// Suppress automatic HTTP `Referer` headers on navigation and redirects.
    pub strip_referer: bool,
    /// Remove known marketing/tracking query parameters (`utm_*`, `fbclid`, `gclid`, etc.).
    pub strip_tracking_params: bool,
    /// Additional user-configured tracker/ad domains (suffix matched).
    pub blocked_domains: Vec<String>,
    /// Additional user-configured simple CSS selectors (`#id`, `.class`, `tag.class`, `[attr]`).
    pub blocked_selectors: Vec<String>,
}

impl Default for PrivacyConfig {
    fn default() -> Self {
        Self {
            blocker_enabled: true,
            https_only: false,
            strip_referer: true,
            strip_tracking_params: true,
            blocked_domains: Vec::new(),
            blocked_selectors: Vec::new(),
        }
    }
}

impl PrivacyConfig {
    /// Returns the matched blocked domain rule if `url`'s host is blocked by the tracker shield.
    pub fn matched_blocked_domain(&self, url: &Url) -> Option<String> {
        if !self.blocker_enabled {
            return None;
        }
        let host = url.host_str()?.trim().to_ascii_lowercase();
        for &domain in DEFAULT_BLOCKED_DOMAINS {
            if host_matches_rule(&host, domain) {
                return Some(domain.to_string());
            }
        }
        for custom in &self.blocked_domains {
            let rule = custom.trim().trim_start_matches('.').to_ascii_lowercase();
            if !rule.is_empty() && host_matches_rule(&host, &rule) {
                return Some(rule);
            }
        }
        None
    }

    /// Upgrades `http://` to `https://` when `https_only` is enabled, preserving loopback hosts
    /// (`localhost`, `127.0.0.1`, `[::1]`, `*.local`) so local dev servers still work.
    pub fn upgrade_https_if_needed(&self, url: &Url) -> Url {
        if !self.https_only || url.scheme() != "http" {
            return url.clone();
        }
        let Some(host) = url.host_str() else {
            return url.clone();
        };
        if is_local_host(host) {
            return url.clone();
        }
        let mut upgraded = url.clone();
        let _ = upgraded.set_scheme("https");
        upgraded
    }

    /// Strips tracking query parameters (`utm_*`, `fbclid`, `gclid`, etc.) when enabled.
    pub fn strip_tracking_query_params(&self, url: &Url) -> Url {
        if !self.blocker_enabled || !self.strip_tracking_params || url.query().is_none() {
            return url.clone();
        }
        let mut kept: Vec<(String, String)> = Vec::new();
        let mut removed_any = false;
        for (k, v) in url.query_pairs() {
            let lower = k.to_ascii_lowercase();
            if lower.starts_with("utm_") || TRACKING_QUERY_KEYS.contains(&lower.as_str()) {
                removed_any = true;
            } else {
                kept.push((k.into_owned(), v.into_owned()));
            }
        }
        if !removed_any {
            return url.clone();
        }
        let mut cleaned = url.clone();
        if kept.is_empty() {
            cleaned.set_query(None);
        } else {
            let mut ser = cleaned.query_pairs_mut();
            ser.clear();
            for (k, v) in kept {
                ser.append_pair(&k, &v);
            }
        }
        cleaned
    }

    /// Returns the active list of CSS selectors to prune from HTML DOMs before layout.
    pub fn active_blocked_selectors(&self) -> Vec<String> {
        if !self.blocker_enabled {
            return Vec::new();
        }
        let mut out: Vec<String> = DEFAULT_BLOCKED_SELECTORS
            .iter()
            .map(|s| (*s).to_string())
            .collect();
        for custom in &self.blocked_selectors {
            let trimmed = custom.trim();
            if !trimmed.is_empty() {
                out.push(trimmed.to_string());
            }
        }
        out
    }
}

fn host_matches_rule(host: &str, rule: &str) -> bool {
    host == rule
        || host
            .strip_suffix(rule)
            .is_some_and(|prefix| prefix.ends_with('.'))
}

fn is_local_host(host: &str) -> bool {
    let lower = host.trim().to_ascii_lowercase();
    lower == "localhost"
        || lower == "127.0.0.1"
        || lower == "::1"
        || lower == "[::1]"
        || lower.ends_with(".localhost")
        || lower.ends_with(".local")
}

/// Fast, zero-panic CSS selector matcher for element-level ad/tracker pruning.
/// Supports `#id`, `.class`, `tag`, `tag.class`, `tag#id`, `[attr]`, and `[attr=value]`.
#[derive(Debug, Clone)]
pub enum SimpleSelectorRule {
    Id(String),
    Class(String),
    Tag(String),
    TagClass(String, String),
    TagId(String, String),
    AttrPresent(String),
    AttrEquals(String, String),
}

impl SimpleSelectorRule {
    pub fn parse(raw: &str) -> Option<Self> {
        let s = raw.trim();
        if s.is_empty() || s.contains(char::is_whitespace) {
            return None;
        }
        if let Some(inner) = s.strip_prefix('[').and_then(|r| r.strip_suffix(']')) {
            let inner = inner.trim();
            if let Some((attr, val)) = inner.split_once('=') {
                let a = attr.trim().to_ascii_lowercase();
                let v = val.trim().trim_matches(['"', '\'']).to_ascii_lowercase();
                if !a.is_empty() {
                    return Some(Self::AttrEquals(a, v));
                }
            } else if !inner.is_empty() {
                return Some(Self::AttrPresent(inner.to_ascii_lowercase()));
            }
            return None;
        }
        if let Some(id) = s.strip_prefix('#') {
            return (!id.is_empty()).then(|| Self::Id(id.to_ascii_lowercase()));
        }
        if let Some(cls) = s.strip_prefix('.') {
            return (!cls.is_empty()).then(|| Self::Class(cls.to_ascii_lowercase()));
        }
        if let Some((tag, cls)) = s.split_once('.') {
            if !tag.is_empty() && !cls.is_empty() {
                return Some(Self::TagClass(
                    tag.to_ascii_lowercase(),
                    cls.to_ascii_lowercase(),
                ));
            }
            return None;
        }
        if let Some((tag, id)) = s.split_once('#') {
            if !tag.is_empty() && !id.is_empty() {
                return Some(Self::TagId(
                    tag.to_ascii_lowercase(),
                    id.to_ascii_lowercase(),
                ));
            }
            return None;
        }
        Some(Self::Tag(s.to_ascii_lowercase()))
    }

    pub fn matches(&self, el: ElementRef<'_>) -> bool {
        let val = el.value();
        match self {
            Self::Id(id) => val
                .attr("id")
                .is_some_and(|v| v.trim().eq_ignore_ascii_case(id)),
            Self::Class(cls) => val.classes().any(|c| c.eq_ignore_ascii_case(cls)),
            Self::Tag(tag) => val.name().eq_ignore_ascii_case(tag),
            Self::TagClass(tag, cls) => {
                val.name().eq_ignore_ascii_case(tag)
                    && val.classes().any(|c| c.eq_ignore_ascii_case(cls))
            }
            Self::TagId(tag, id) => {
                val.name().eq_ignore_ascii_case(tag)
                    && val
                        .attr("id")
                        .is_some_and(|v| v.trim().eq_ignore_ascii_case(id))
            }
            Self::AttrPresent(attr) => val.attr(attr).is_some(),
            Self::AttrEquals(attr, expected) => val
                .attr(attr)
                .is_some_and(|v| v.trim().eq_ignore_ascii_case(expected)),
        }
    }
}

pub fn compile_selector_rules(selectors: &[String]) -> Vec<SimpleSelectorRule> {
    selectors
        .iter()
        .map(String::as_str)
        .filter_map(SimpleSelectorRule::parse)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_tracker_domains_and_subdomains_without_false_positives() {
        let mut cfg = PrivacyConfig::default();
        cfg.blocked_domains.push("telemetry.custom.example".into());

        let ad = Url::parse("https://pagead2.googlesyndication.com/pagead/js").unwrap();
        assert_eq!(
            cfg.matched_blocked_domain(&ad).as_deref(),
            Some("googlesyndication.com")
        );

        let custom = Url::parse("https://sub.telemetry.custom.example/ping").unwrap();
        assert_eq!(
            cfg.matched_blocked_domain(&custom).as_deref(),
            Some("telemetry.custom.example")
        );

        let safe = Url::parse("https://notdoubleclick.net/article").unwrap();
        assert!(cfg.matched_blocked_domain(&safe).is_none());

        cfg.blocker_enabled = false;
        assert!(cfg.matched_blocked_domain(&ad).is_none());
    }

    #[test]
    fn upgrades_http_to_https_except_loopback_and_strips_tracking_params() {
        let cfg = PrivacyConfig {
            https_only: true,
            ..Default::default()
        };

        let remote =
            Url::parse("http://example.com/news?id=42&utm_source=x&fbclid=abc#top").unwrap();
        let upgraded = cfg.upgrade_https_if_needed(&remote);
        assert_eq!(upgraded.scheme(), "https");
        let cleaned = cfg.strip_tracking_query_params(&upgraded);
        assert_eq!(cleaned.as_str(), "https://example.com/news?id=42#top");

        let local = Url::parse("http://127.0.0.1:8080/test").unwrap();
        assert_eq!(cfg.upgrade_https_if_needed(&local).scheme(), "http");

        let only_utm = Url::parse("https://example.com/post?utm_medium=social").unwrap();
        assert_eq!(
            cfg.strip_tracking_query_params(&only_utm).as_str(),
            "https://example.com/post"
        );
    }

    #[test]
    fn simple_selector_rules_match_ad_elements_cleanly() {
        let dom = scraper::Html::parse_fragment(concat!(
            r#"<div class="adsbygoogle" data-ad-slot="123">Ad</div>"#,
            r#"<div id="cookie-banner">Cookies</div>"#,
            r#"<p class="content">Keep</p>"#,
        ));
        let rules = compile_selector_rules(&[
            ".adsbygoogle".to_string(),
            "#cookie-banner".to_string(),
            "[data-ad-slot]".to_string(),
        ]);
        let div_sel = scraper::Selector::parse("div, p").unwrap();
        let matched: Vec<String> = dom
            .select(&div_sel)
            .filter(|el| rules.iter().any(|r| r.matches(*el)))
            .map(|el| el.text().collect::<String>())
            .collect();
        assert_eq!(matched, vec!["Ad", "Cookies"]);
    }
}
