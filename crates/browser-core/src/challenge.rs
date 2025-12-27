use std::{fs, path::Path};

use reqwest::header::HeaderMap;
use url::Url;

use crate::{error::CoreError, sanitize::sanitize_inline_text};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChallengeProvider {
    Cloudflare,
    DdosGuard,
    GenericWaf,
}

impl ChallengeProvider {
    pub fn name(self) -> &'static str {
        match self {
            ChallengeProvider::Cloudflare => "Cloudflare",
            ChallengeProvider::DdosGuard => "DDoS-Guard",
            ChallengeProvider::GenericWaf => "Bot Verification / WAF",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChallengeInfo {
    pub provider: ChallengeProvider,
    pub status: u16,
    pub url: Url,
    pub ray_id: Option<String>,
    pub detail: String,
}

/// Parsed verification credentials imported from DevTools ("Copy as cURL"),
/// a raw `Cookie:` header, a bare `cf_clearance=...` token, or a Netscape `cookies.txt` file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VerificationPayload {
    pub cookies: Vec<(String, String)>,
    pub user_agent: Option<String>,
    pub extra_headers: Vec<(String, String)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetscapeCookie {
    pub domain: String,
    pub include_subdomains: bool,
    pub path: String,
    pub secure: bool,
    pub expires_at_unix: Option<u64>,
    pub name: String,
    pub value: String,
}

/// Inspects HTTP status, response headers, and leading HTML bytes for Cloudflare Turnstile,
/// JS challenges, DDoS-Guard, or generic anti-bot interstitials.
pub fn detect_challenge(
    status: u16,
    headers: &HeaderMap,
    body_bytes: &[u8],
    url: &Url,
) -> Option<ChallengeInfo> {
    let cf_mitigated = headers
        .get("cf-mitigated")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.to_ascii_lowercase().contains("challenge"));
    let server = headers
        .get(reqwest::header::SERVER)
        .and_then(|v| v.to_str().ok())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    let ray_id = headers
        .get("cf-ray")
        .and_then(|v| v.to_str().ok())
        .map(|s| sanitize_inline_text(s).trim().to_string())
        .filter(|s| !s.is_empty());

    let sample = String::from_utf8_lossy(&body_bytes[..body_bytes.len().min(8192)]);
    let lower = sample.to_ascii_lowercase();

    if cf_mitigated {
        return Some(ChallengeInfo {
            provider: ChallengeProvider::Cloudflare,
            status,
            url: url.clone(),
            ray_id,
            detail: "Cloudflare issued an interactive/JS challenge (cf-mitigated: challenge)."
                .to_string(),
        });
    }

    let has_cf_html = lower.contains("/cdn-cgi/challenge-platform")
        || lower.contains("cf-turnstile")
        || lower.contains("_cf_chl_opt")
        || lower.contains("challenges.cloudflare.com/turnstile")
        || (lower.contains("<title>just a moment") && lower.contains("cloudflare"))
        || (lower.contains("attention required") && lower.contains("cloudflare"))
        || (lower.contains("verify you are human") && lower.contains("cloudflare"));

    if has_cf_html
        || (server.contains("cloudflare")
            && matches!(status, 403 | 429 | 503)
            && (lower.contains("just a moment")
                || lower.contains("checking your browser")
                || lower.contains("enable javascript and cookies")))
    {
        return Some(ChallengeInfo {
            provider: ChallengeProvider::Cloudflare,
            status,
            url: url.clone(),
            ray_id,
            detail: "Cloudflare Turnstile / JS verification page detected.".to_string(),
        });
    }

    if (server.contains("ddos-guard")
        || lower.contains("ddos-guard")
        || lower.contains("check.ddos-guard.net"))
        && (matches!(status, 403 | 503) || lower.contains("checking your browser"))
    {
        return Some(ChallengeInfo {
            provider: ChallengeProvider::DdosGuard,
            status,
            url: url.clone(),
            ray_id,
            detail: "DDoS-Guard browser verification challenge detected.".to_string(),
        });
    }

    if matches!(status, 403 | 429 | 503)
        && (lower.contains("enable javascript and cookies to continue")
            || lower.contains("checking if the site connection is secure")
            || lower.contains("please verify you are a human")
            || lower.contains("pardon our interruption"))
    {
        return Some(ChallengeInfo {
            provider: ChallengeProvider::GenericWaf,
            status,
            url: url.clone(),
            ray_id,
            detail: "Interactive JavaScript / cookie verification required by remote WAF."
                .to_string(),
        });
    }

    None
}

/// Parses user-supplied verification input into cookies + optional matching `User-Agent`
/// and browser fingerprint headers (`sec-ch-ua`, `accept-language`).
///
/// Accepted formats:
/// 1. DevTools **"Copy as cURL"** command (`curl 'https://...' -H 'User-Agent: ...' -b '...'`)
/// 2. Raw `Cookie: cf_clearance=...; other=...` header or `k=v; k2=v2` pairs
/// 3. Bare `cf_clearance=<token>`
pub fn parse_verification_input(raw: &str) -> Result<VerificationPayload, CoreError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(CoreError::InvalidUrl(
            "verification input is empty".to_string(),
        ));
    }

    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("curl ") || lower.starts_with("curl\t") || lower.starts_with("curl.exe ") {
        return parse_curl_command(trimmed);
    }

    // Strip optional leading `Cookie:` prefix.
    let cookie_str = if lower.starts_with("cookie:") {
        trimmed[7..].trim()
    } else {
        trimmed
    };

    let mut payload = VerificationPayload::default();
    parse_cookie_pairs_into(cookie_str, &mut payload.cookies);

    // If the user pasted a single bare token without `=`, assume it's a `cf_clearance` value.
    if payload.cookies.is_empty() && !cookie_str.contains(char::is_whitespace) {
        let clean = sanitize_inline_text(cookie_str).trim().to_string();
        if !clean.is_empty() {
            payload.cookies.push(("cf_clearance".to_string(), clean));
        }
    }

    if payload.cookies.is_empty() {
        return Err(CoreError::InvalidUrl(
            "no cookies found — paste 'Copy as cURL', a Cookie header, or cf_clearance=..."
                .to_string(),
        ));
    }

    Ok(payload)
}

fn parse_curl_command(raw: &str) -> Result<VerificationPayload, CoreError> {
    // Normalize line continuations (`\` + newline or Windows `^` + newline).
    let normalized = raw
        .replace("\\\r\n", " ")
        .replace("\\\n", " ")
        .replace("^\r\n", " ")
        .replace("^\n", " ");

    let tokens = shell_split(&normalized);
    let mut payload = VerificationPayload::default();
    let mut i = 0usize;

    while i < tokens.len() {
        let tok = tokens[i].as_str();
        match tok {
            "-H" | "--header" => {
                if let Some(hdr) = tokens.get(i + 1) {
                    apply_curl_header(hdr, &mut payload);
                    i += 2;
                    continue;
                }
            }
            "-b" | "--cookie" => {
                if let Some(cookie_val) = tokens.get(i + 1) {
                    parse_cookie_pairs_into(cookie_val, &mut payload.cookies);
                    i += 2;
                    continue;
                }
            }
            "-A" | "--user-agent" => {
                if let Some(ua) = tokens.get(i + 1) {
                    let clean = sanitize_inline_text(ua).trim().to_string();
                    if !clean.is_empty() {
                        payload.user_agent = Some(clean);
                    }
                    i += 2;
                    continue;
                }
            }
            _ => {
                if let Some(rest) = tok.strip_prefix("--header=") {
                    apply_curl_header(rest, &mut payload);
                } else if let Some(rest) = tok.strip_prefix("--cookie=") {
                    parse_cookie_pairs_into(rest, &mut payload.cookies);
                } else if let Some(rest) = tok.strip_prefix("--user-agent=") {
                    let clean = sanitize_inline_text(rest).trim().to_string();
                    if !clean.is_empty() {
                        payload.user_agent = Some(clean);
                    }
                }
            }
        }
        i += 1;
    }

    if payload.cookies.is_empty() && payload.user_agent.is_none() {
        return Err(CoreError::InvalidUrl(
            "cURL command contained neither Cookie nor User-Agent headers".to_string(),
        ));
    }

    Ok(payload)
}

fn apply_curl_header(header_line: &str, payload: &mut VerificationPayload) {
    let Some((raw_name, raw_val)) = header_line.split_once(':') else {
        return;
    };
    let name = raw_name.trim().to_ascii_lowercase();
    let val = sanitize_inline_text(raw_val).trim().to_string();
    if val.is_empty() {
        return;
    }

    match name.as_str() {
        "cookie" => parse_cookie_pairs_into(&val, &mut payload.cookies),
        "user-agent" => payload.user_agent = Some(val),
        "accept-language" | "sec-ch-ua" | "sec-ch-ua-mobile" | "sec-ch-ua-platform"
        | "sec-fetch-dest" | "sec-fetch-mode" | "sec-fetch-site" => {
            payload.extra_headers.retain(|(k, _)| k != &name);
            payload.extra_headers.push((name, val));
        }
        _ => {}
    }
}

fn parse_cookie_pairs_into(raw: &str, out: &mut Vec<(String, String)>) {
    for part in raw.split(';') {
        let trimmed = part.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some((k, v)) = trimmed.split_once('=') {
            let name = sanitize_inline_text(k).trim().to_string();
            let value = sanitize_inline_text(v).trim().to_string();
            if name.is_empty() {
                continue;
            }
            // Skip Set-Cookie attribute names if someone pasted a Set-Cookie header directly.
            let lower = name.to_ascii_lowercase();
            if matches!(
                lower.as_str(),
                "path" | "domain" | "expires" | "max-age" | "samesite" | "priority" | "partitioned"
            ) {
                continue;
            }
            out.retain(|(existing, _)| existing != &name);
            out.push((name, value));
        }
    }
}

fn shell_split(input: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut in_single = false;
    let mut in_double = false;
    let mut chars = input.chars().peekable();

    while let Some(ch) = chars.next() {
        if in_single {
            if ch == '\'' {
                in_single = false;
            } else {
                current.push(ch);
            }
            continue;
        }
        if in_double {
            if ch == '"' {
                in_double = false;
            } else if ch == '\\'
                && let Some(&nxt) = chars.peek()
                && matches!(nxt, '"' | '\\' | '$' | '`')
            {
                current.push(nxt);
                chars.next();
            } else {
                current.push(ch);
            }
            continue;
        }

        match ch {
            '\'' => in_single = true,
            '"' => in_double = true,
            '\\' => {
                if let Some(nxt) = chars.next() {
                    current.push(nxt);
                }
            }
            c if c.is_whitespace() => {
                if !current.is_empty() {
                    tokens.push(std::mem::take(&mut current));
                }
            }
            c => current.push(c),
        }
    }

    if !current.is_empty() {
        tokens.push(current);
    }
    tokens
}

/// Parses a standard Netscape `cookies.txt` file (used by browser cookie exporters
/// and `curl --cookie-jar`).
pub fn parse_netscape_cookies(content: &str) -> Vec<NetscapeCookie> {
    let mut cookies = Vec::new();
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let effective = if let Some(rest) = trimmed.strip_prefix("#HttpOnly_") {
            rest
        } else if trimmed.starts_with('#') {
            continue;
        } else {
            trimmed
        };

        let cols: Vec<&str> = effective.split('\t').collect();
        if cols.len() < 7 {
            continue;
        }
        let domain = sanitize_inline_text(cols[0])
            .trim()
            .trim_start_matches('.')
            .to_ascii_lowercase();
        let include_subdomains = cols[1].trim().eq_ignore_ascii_case("true");
        let path = sanitize_inline_text(cols[2]).trim().to_string();
        let secure = cols[3].trim().eq_ignore_ascii_case("true");
        let exp_raw = cols[4].trim().parse::<u64>().unwrap_or(0);
        let expires_at_unix = (exp_raw > 0).then_some(exp_raw);
        let name = sanitize_inline_text(cols[5]).trim().to_string();
        let value = sanitize_inline_text(cols[6]).trim().to_string();

        if !domain.is_empty() && !name.is_empty() {
            cookies.push(NetscapeCookie {
                domain,
                include_subdomains,
                path: if path.starts_with('/') {
                    path
                } else {
                    "/".to_string()
                },
                secure,
                expires_at_unix,
                name,
                value,
            });
        }
    }
    cookies
}

pub fn load_netscape_cookies_file(path: &Path) -> Result<Vec<NetscapeCookie>, CoreError> {
    let raw = fs::read_to_string(path)?;
    Ok(parse_netscape_cookies(&raw))
}

#[cfg(test)]
mod tests {
    use reqwest::header::HeaderValue;

    use super::*;

    #[test]
    fn detects_cloudflare_via_header_and_html_markers() {
        let url = Url::parse("https://codeforces.com/problemset").unwrap();
        let mut headers = HeaderMap::new();
        headers.insert("cf-mitigated", HeaderValue::from_static("challenge"));
        headers.insert("cf-ray", HeaderValue::from_static("8f123abc-LHR"));

        let info = detect_challenge(403, &headers, b"<html></html>", &url).unwrap();
        assert_eq!(info.provider, ChallengeProvider::Cloudflare);
        assert_eq!(info.ray_id.as_deref(), Some("8f123abc-LHR"));

        let html = b"<html><head><title>Just a moment...</title></head><body><div class=\"cf-turnstile\"></div></body></html>";
        let info2 = detect_challenge(403, &HeaderMap::new(), html, &url).unwrap();
        assert_eq!(info2.provider, ChallengeProvider::Cloudflare);
    }

    #[test]
    fn parses_devtools_curl_command_cookies_and_user_agent() {
        let curl = r#"curl 'https://codeforces.com/problemset' \
  -H 'User-Agent: Mozilla/5.0 (X11; Linux x86_64; rv:135.0) Gecko/20100101 Firefox/135.0' \
  -H 'Accept-Language: en-US,en;q=0.5' \
  -b 'JSESSIONID=abc; cf_clearance=tok_999_xyz'"#;

        let payload = parse_verification_input(curl).unwrap();
        assert_eq!(
            payload.user_agent.as_deref(),
            Some("Mozilla/5.0 (X11; Linux x86_64; rv:135.0) Gecko/20100101 Firefox/135.0")
        );
        assert_eq!(payload.cookies.len(), 2);
        assert!(
            payload
                .cookies
                .iter()
                .any(|(k, v)| k == "cf_clearance" && v == "tok_999_xyz")
        );
        assert!(
            payload
                .extra_headers
                .iter()
                .any(|(k, v)| k == "accept-language" && v == "en-US,en;q=0.5")
        );
    }

    #[test]
    fn parses_raw_cookie_header_and_netscape_cookies_txt() {
        let p = parse_verification_input("Cookie: cf_clearance=abc123; sid=42").unwrap();
        assert_eq!(p.cookies.len(), 2);
        assert_eq!(
            p.cookies[0],
            ("cf_clearance".to_string(), "abc123".to_string())
        );

        let netscape = "\
# Netscape HTTP Cookie File
#HttpOnly_.codeforces.com\tTRUE\t/\tTRUE\t1999999999\tcf_clearance\tnetscape_val
.github.com\tTRUE\t/\tTRUE\t0\t_gh_sess\tsess_val
";
        let parsed = parse_netscape_cookies(netscape);
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].domain, "codeforces.com");
        assert_eq!(parsed[0].name, "cf_clearance");
        assert_eq!(parsed[0].value, "netscape_val");
        assert_eq!(parsed[1].expires_at_unix, None);
    }
}
