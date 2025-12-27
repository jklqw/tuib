use std::{fs::File, io::Read, time::Duration};

use encoding_rs::Encoding;
use reqwest::redirect::Policy;
use url::Url;

use crate::{document::Document, error::CoreError, forms::{FormMethod, FormSubmission}, html::parse_html};

pub const DEFAULT_USER_AGENT: &str = "tui-browser/0.1 (minimal terminal browser)";
pub const DEFAULT_MAX_RESPONSE_BYTES: usize = 5 * 1024 * 1024; // 5 MiB

#[derive(Debug, Clone)]
pub struct HttpConfig {
    pub user_agent: String,
    pub connect_timeout: Duration,
    pub request_timeout: Duration,
    pub max_redirects: usize,
    pub max_response_bytes: usize,
}

impl Default for HttpConfig {
    fn default() -> Self {
        Self {
            user_agent: DEFAULT_USER_AGENT.to_string(),
            connect_timeout: Duration::from_secs(10),
            request_timeout: Duration::from_secs(20),
            max_redirects: 10,
            max_response_bytes: DEFAULT_MAX_RESPONSE_BYTES,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ContentType {
    Html,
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
            Some("application/json") => ContentType::Json,
            Some(m) if m.ends_with("+json") => ContentType::Json,
            Some(m)
                if m.starts_with("text/")
                    || m == "application/xml"
                    || m.ends_with("+xml") =>
            {
                ContentType::PlainText(m.to_string())
            }
            Some("") | None => sniff_content_type(sample),
            Some(other) => ContentType::Binary(other.to_string()),
        };

        (kind, charset)
    }

    pub fn from_file_extension(url: &Url, sample: &[u8]) -> Self {
        let ext = url
            .path()
            .rsplit('.')
            .next()
            .map(str::to_ascii_lowercase);

        match ext.as_deref() {
            Some("html") | Some("htm") | Some("xhtml") => ContentType::Html,
            Some("json") => ContentType::Json,
            Some("txt") | Some("md") | Some("rs") | Some("toml") | Some("xml") | Some("csv") => {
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
    /// Decodes the raw response bytes into UTF-8 text using HTTP charset headers,
    /// HTML `<meta charset>` sniffing, or UTF-8 fallback.
    pub fn decode_text(&self) -> String {
        let label = self
            .charset
            .as_deref()
            .or_else(|| {
                if self.content_type == ContentType::Html {
                    sniff_html_meta_charset(&self.bytes)
                } else {
                    None
                }
            });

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

    /// Converts the fetched payload into a render-agnostic [`Document`] IR.
    pub fn into_document(self) -> Result<Document, CoreError> {
        match &self.content_type {
            ContentType::Html => {
                let text = self.decode_text();
                Ok(parse_html(&text, Some(&self.final_url)))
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

/// Scans the leading 2 KiB of an HTML document for `<meta charset="...">` or
/// `<meta http-equiv="content-type" content="...; charset=...">`.
fn sniff_html_meta_charset(bytes: &[u8]) -> Option<&str> {
    let head_len = bytes.len().min(2048);
    let head = std::str::from_utf8(&bytes[..head_len]).ok()?;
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
        Some(label)
    }
}

#[derive(Debug, Clone)]
pub struct HttpClient {
    client: reqwest::Client,
    config: HttpConfig,
}

impl HttpClient {
    pub fn new(config: HttpConfig) -> Result<Self, CoreError> {
        let client = reqwest::Client::builder()
            .user_agent(&config.user_agent)
            .connect_timeout(config.connect_timeout)
            .timeout(config.request_timeout)
            .redirect(Policy::limited(config.max_redirects))
            .build()
            .map_err(|e| CoreError::Http(e.to_string()))?;

        Ok(Self { client, config })
    }

    pub fn with_defaults() -> Result<Self, CoreError> {
        Self::new(HttpConfig::default())
    }

    /// Fetches either an `http(s)://` URL or a local `file://` URL with strict size caps.
    pub async fn fetch(&self, url: &Url) -> Result<FetchResponse, CoreError> {
        match url.scheme() {
            "http" | "https" => self.fetch_http(url).await,
            "file" => self.fetch_file(url).await,
            other => Err(CoreError::UnsupportedScheme(other.to_string())),
        }
    }

    /// Fetches a URL and parses it into a [`Document`] IR.
    pub async fn load_document(&self, url: &Url) -> Result<Document, CoreError> {
        let response = self.fetch(url).await?;
        response.into_document()
    }

    /// Submits a serialized HTML form (`GET` query or `POST` `application/x-www-form-urlencoded`)
    /// and parses the response into a [`Document`] IR.
    pub async fn submit_form(&self, submission: &FormSubmission) -> Result<Document, CoreError> {
        match submission.method {
            FormMethod::Get => self.load_document(&submission.url).await,
            FormMethod::Post => {
                if !matches!(submission.url.scheme(), "http" | "https") {
                    return Err(CoreError::UnsupportedScheme(
                        submission.url.scheme().to_string(),
                    ));
                }
                let body = submission.body.clone().unwrap_or_default();
                let response = self
                    .client
                    .post(submission.url.as_str())
                    .header(
                        reqwest::header::ACCEPT,
                        "text/html,application/xhtml+xml,text/plain;q=0.9,application/json;q=0.8,*/*;q=0.1",
                    )
                    .header(
                        reqwest::header::CONTENT_TYPE,
                        "application/x-www-form-urlencoded",
                    )
                    .body(body)
                    .send()
                    .await
                    .map_err(|e| CoreError::Http(e.to_string()))?;
                let fetched = self.consume_http_response(response).await?;
                fetched.into_document()
            }
        }
    }

    async fn fetch_http(&self, url: &Url) -> Result<FetchResponse, CoreError> {
        let response = self
            .client
            .get(url.as_str())
            .header(
                reqwest::header::ACCEPT,
                "text/html,application/xhtml+xml,text/plain;q=0.9,application/json;q=0.8,*/*;q=0.1",
            )
            .send()
            .await
            .map_err(|e| CoreError::Http(e.to_string()))?;
        self.consume_http_response(response).await
    }

    async fn consume_http_response(
        &self,
        mut response: reqwest::Response,
    ) -> Result<FetchResponse, CoreError> {
        let status = response.status().as_u16();
        let final_url = response.url().clone();

        if let Some(len) = response.content_length()
            && len as usize > self.config.max_response_bytes
        {
            return Err(CoreError::ResponseTooLarge {
                limit_bytes: self.config.max_response_bytes,
            });
        }

        let content_type_header = response
            .headers()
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

        let (content_type, charset) =
            ContentType::from_header_and_bytes(content_type_header.as_deref(), &bytes);

        if status >= 400 && content_type != ContentType::Html {
            return Err(CoreError::HttpStatus {
                status,
                url: final_url.to_string(),
            });
        }

        Ok(FetchResponse {
            final_url,
            status,
            content_type,
            charset,
            bytes,
        })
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
        // 0xE9 is 'é' in Windows-1252 / ISO-8859-1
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
