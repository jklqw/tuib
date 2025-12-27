use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};

use browser_core::{
    CacheConfig, CachePolicy, CoreError, Form, FormControlKind, FormField, FormMethod, HttpClient,
    HttpConfig, build_submission,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};
use url::Url;

/// Spawns a minimal in-process HTTP/1.1 test server covering HTML, redirects,
/// cookies, ETag 304 revalidation, Cache-Control: no-store, POST forms, Atom feeds,
/// streaming downloads, and oversized payload rejection.
async fn spawn_test_server() -> (Url, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let hits = Arc::new(AtomicUsize::new(0));
    let hits_clone = hits.clone();

    tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                break;
            };
            let hits = hits_clone.clone();
            tokio::spawn(async move {
                let mut buf = vec![0u8; 8192];
                let n = stream.read(&mut buf).await.unwrap_or(0);
                if n == 0 {
                    return;
                }
                let req = String::from_utf8_lossy(&buf[..n]);
                let mut lines = req.lines();
                let request_line = lines.next().unwrap_or("");
                let mut parts = request_line.split_whitespace();
                let method = parts.next().unwrap_or("GET");
                let path = parts.next().unwrap_or("/");

                let mut headers_lower = Vec::new();
                for line in lines {
                    if line.is_empty() {
                        break;
                    }
                    headers_lower.push(line.to_ascii_lowercase());
                }
                let body = req.split_once("\r\n\r\n").map(|(_, b)| b).unwrap_or("");

                let response: Vec<u8> = match (method, path) {
                    ("GET", "/login") => {
                        b"HTTP/1.1 302 Found\r\nLocation: /profile\r\nSet-Cookie: session=ok123; Path=/\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec()
                    }
                    ("GET", "/profile") => {
                        let authed = headers_lower
                            .iter()
                            .any(|h| h.starts_with("cookie:") && h.contains("session=ok123"));
                        let html = if authed {
                            "<html><head><title>Profile</title></head><body><h1>Welcome Back</h1></body></html>"
                        } else {
                            "<html><head><title>Guest</title></head><body><h1>Please Login</h1></body></html>"
                        };
                        format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nCache-Control: no-store\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            html.len(),
                            html
                        )
                        .into_bytes()
                    }
                    ("GET", "/cached") => {
                        hits.fetch_add(1, Ordering::SeqCst);
                        let inm = headers_lower
                            .iter()
                            .any(|h| h.starts_with("if-none-match:") && h.contains("\"v1\""));
                        if inm {
                            b"HTTP/1.1 304 Not Modified\r\nETag: \"v1\"\r\nCache-Control: max-age=60\r\nConnection: close\r\n\r\n".to_vec()
                        } else {
                            let html = "<html><head><title>Cached Page</title></head><body><p>Fresh Body</p></body></html>";
                            format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nETag: \"v1\"\r\nCache-Control: max-age=60\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                                html.len(),
                                html
                            )
                            .into_bytes()
                        }
                    }
                    ("POST", "/submit") => {
                        let html = format!(
                            "<html><head><title>Submitted</title></head><body><p>Body: {body}</p></body></html>"
                        );
                        format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            html.len(),
                            html
                        )
                        .into_bytes()
                    }
                    ("GET", "/feed.atom") => {
                        let xml = r#"<?xml version="1.0"?><feed xmlns="http://www.w3.org/2005/Atom"><title>Test Atom</title><entry><title>Item One</title><link href="/item1" rel="alternate"/><summary>Hello feed</summary></entry></feed>"#;
                        format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/atom+xml\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            xml.len(),
                            xml
                        )
                        .into_bytes()
                    }
                    ("GET", "/artifact.bin") => {
                        let payload = b"BINARY-DOWNLOAD-OK";
                        let mut out = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            payload.len()
                        )
                        .into_bytes();
                        out.extend_from_slice(payload);
                        out
                    }
                    ("GET", "/cf-protected") => {
                        let has_clearance = headers_lower
                            .iter()
                            .any(|h| h.starts_with("cookie:") && h.contains("cf_clearance=verified_tok"));
                        let has_browser_ua = headers_lower
                            .iter()
                            .any(|h| h.starts_with("user-agent:") && h.contains("Firefox/135.0"));
                        if has_clearance && has_browser_ua {
                            let html = "<html><head><title>Verified Access</title></head><body><h1>Passed Cloudflare</h1></body></html>";
                            format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                                html.len(),
                                html
                            )
                            .into_bytes()
                        } else {
                            let html = "<html><head><title>Just a moment...</title></head><body><div class=\"cf-turnstile\">Checking your browser</div></body></html>";
                            format!(
                                "HTTP/1.1 403 Forbidden\r\nServer: cloudflare\r\ncf-mitigated: challenge\r\ncf-ray: 9a1b2c3d-LHR\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                                html.len(),
                                html
                            )
                            .into_bytes()
                        }
                    }
                    ("GET", "/huge") => {
                        let payload = vec![b'x'; 2048];
                        let mut out = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            payload.len()
                        )
                        .into_bytes();
                        out.extend_from_slice(&payload);
                        out
                    }
                    _ => b"HTTP/1.1 404 Not Found\r\nContent-Type: text/plain\r\nContent-Length: 9\r\nConnection: close\r\n\r\nNot Found".to_vec(),
                };

                let _ = stream.write_all(&response).await;
                let _ = stream.shutdown().await;
            });
        }
    });

    (Url::parse(&format!("http://{addr}/")).unwrap(), hits)
}

#[tokio::test]
async fn end_to_end_http_cookies_cache_304_forms_feeds_downloads_and_caps() {
    let (base, cached_hits) = spawn_test_server().await;
    let client = HttpClient::new(HttpConfig {
        max_response_bytes: 1024,
        max_download_bytes: 1024,
        cache: CacheConfig::default(),
        ..Default::default()
    })
    .unwrap();

    // 1. Redirect + Set-Cookie + Cookie roundtrip
    let login_res = client
        .load_document_with_policy(&base.join("login").unwrap(), CachePolicy::Default)
        .await
        .unwrap();
    assert_eq!(login_res.document.title, "Profile");
    assert!(login_res.document.debug_summary().contains("Welcome Back"));
    assert_eq!(client.cookie_count(), 1);

    // 2. Cache hit + ETag 304 revalidation on Reload
    let cached_url = base.join("cached").unwrap();
    let r1 = client
        .load_document_with_policy(&cached_url, CachePolicy::Default)
        .await
        .unwrap();
    assert!(!r1.from_cache);
    assert_eq!(cached_hits.load(Ordering::SeqCst), 1);

    let r2 = client
        .load_document_with_policy(&cached_url, CachePolicy::Default)
        .await
        .unwrap();
    assert!(r2.from_cache);
    assert!(!r2.revalidated);
    assert_eq!(cached_hits.load(Ordering::SeqCst), 1);

    let r3 = client
        .load_document_with_policy(&cached_url, CachePolicy::Reload)
        .await
        .unwrap();
    assert!(r3.from_cache);
    assert!(r3.revalidated);
    assert_eq!(cached_hits.load(Ordering::SeqCst), 2);

    // 3. POST form submission
    let form = Form {
        id: 0,
        action: base.join("submit").unwrap(),
        method: FormMethod::Post,
    };
    let fields = vec![FormField {
        id: 0,
        form_id: 0,
        name: "msg".to_string(),
        label: "Message".to_string(),
        kind: FormControlKind::Text {
            value: "hello world".to_string(),
            placeholder: String::new(),
        },
    }];
    let sub = build_submission(&form, &fields, None).unwrap();
    let post_res = client.submit_form(&sub).await.unwrap();
    assert_eq!(post_res.document.title, "Submitted");
    assert!(
        post_res
            .document
            .debug_summary()
            .contains("msg=hello+world")
    );

    // 4. Atom feed auto-detection & rendering
    let feed_doc = client
        .load_document(&base.join("feed.atom").unwrap())
        .await
        .unwrap();
    assert_eq!(feed_doc.title, "Test Atom");
    assert_eq!(feed_doc.links.len(), 1);
    assert_eq!(feed_doc.links[0].href, base.join("item1").unwrap());

    // 5. Streaming download + oversized cap + 404 status
    let dl_dir = std::env::temp_dir().join(format!("tui-browser-e2e-dl-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dl_dir);
    let (saved_path, bytes) = client
        .download_to_dir(&base.join("artifact.bin").unwrap(), &dl_dir)
        .await
        .unwrap();
    assert_eq!(bytes, 18);
    assert_eq!(std::fs::read(&saved_path).unwrap(), b"BINARY-DOWNLOAD-OK");
    let _ = std::fs::remove_dir_all(&dl_dir);

    let huge_err = client
        .load_document(&base.join("huge").unwrap())
        .await
        .unwrap_err();
    assert!(matches!(
        huge_err,
        CoreError::ResponseTooLarge { limit_bytes: 1024 }
    ));

    let not_found_err = client
        .load_document(&base.join("missing").unwrap())
        .await
        .unwrap_err();
    assert!(matches!(
        not_found_err,
        CoreError::HttpStatus { status: 404, .. }
    ));

    // Local RSS fixture file loads cleanly via file:// URL too
    let rss_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("rss_feed.xml");
    // 6. Cloudflare challenge detection -> DevTools cURL verification -> verified reload!
    let cf_url = base.join("cf-protected").unwrap();
    let blocked = client
        .load_document_with_policy(&cf_url, CachePolicy::Default)
        .await
        .unwrap();
    assert!(blocked.challenge.is_some());
    assert_eq!(blocked.status, 403);
    assert!(blocked.document.title.starts_with("Verify:"));

    let curl = "curl 'http://127.0.0.1/cf-protected' -H 'User-Agent: Mozilla/5.0 Firefox/135.0' -b 'cf_clearance=verified_tok'";
    let payload = browser_core::parse_verification_input(curl).unwrap();
    let summary = client.apply_verification(&cf_url, &payload).unwrap();
    assert_eq!(summary.cookies_imported, 1);
    assert!(summary.user_agent_updated);

    let verified = client
        .load_document_with_policy(&cf_url, CachePolicy::Reload)
        .await
        .unwrap();
    assert!(verified.challenge.is_none());
    assert_eq!(verified.document.title, "Verified Access");
    assert!(
        verified
            .document
            .debug_summary()
            .contains("Passed Cloudflare")
    );

    let rss_doc = client
        .load_document(&Url::from_file_path(rss_path).unwrap())
        .await
        .unwrap();
    assert_eq!(rss_doc.title, "Minimal Web Weekly");
    assert_eq!(rss_doc.links.len(), 3);
}

#[tokio::test]
async fn privacy_shield_blocks_tracker_domains_and_toggles_live() {
    let client = HttpClient::with_defaults().unwrap();
    let tracker = Url::parse("https://pagead2.googlesyndication.com/pagead/js").unwrap();
    let err = client.load_document(&tracker).await.unwrap_err();
    assert!(matches!(
        err,
        browser_core::CoreError::BlockedByTracker { .. }
    ));

    assert!(client.toggle_https_only());
    assert!(!client.toggle_tracker_blocker());
    assert!(client.toggle_tracker_blocker());
    assert!(!client.shutdown_cdp().await);
}
