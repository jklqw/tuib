use std::{
    env, fs,
    net::TcpListener,
    path::{Path, PathBuf},
    process::Stdio,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use serde_json::{Value, json};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
    process::{Child, Command},
    time::{sleep, timeout},
};
use url::Url;

use crate::{challenge::NetscapeCookie, error::CoreError, sanitize::sanitize_inline_text};

pub const DEFAULT_CDP_TIMEOUT_SECS: u64 = 25;
const CDP_POLL_INTERVAL: Duration = Duration::from_millis(600);
const MAX_WS_FRAME_BYTES: usize = 16 * 1024 * 1024;

/// Configuration for local Chromium CDP verification and optional FlareSolverr proxy fallback.
#[derive(Debug, Clone)]
pub struct CdpConfig {
    /// Automatically invoke CDP / solver proxy whenever Cloudflare or WAF challenges a page.
    pub auto_solve: bool,
    /// Optional explicit path to a Chromium/Chrome/Brave/Edge executable.
    pub binary: Option<PathBuf>,
    /// Persistent Chromium user-data directory so clearance cookies & browser state persist.
    pub profile_dir: Option<PathBuf>,
    /// Run Chromium in `--headless=new` mode (set `false` to click interactive Turnstile boxes).
    pub headless: bool,
    /// Maximum wait time for a challenge to clear before timing out.
    pub timeout: Duration,
    /// Keep one headless Chromium process warm across CDP fetches to eliminate cold-start lag.
    pub keep_alive: bool,
    /// Optional HTTP/SOCKS5 proxy URL forwarded to Chromium via `--proxy-server`.
    pub proxy: Option<String>,
    /// Optional FlareSolverr-compatible HTTP proxy URL (e.g. `http://127.0.0.1:8191/v1`).
    pub solver_url: Option<String>,
}

impl Default for CdpConfig {
    fn default() -> Self {
        Self {
            auto_solve: false,
            binary: None,
            profile_dir: None,
            headless: true,
            timeout: Duration::from_secs(DEFAULT_CDP_TIMEOUT_SECS),
            keep_alive: true,
            proxy: None,
            solver_url: None,
        }
    }
}

/// Manages a reusable background headless Chromium instance so consecutive CDP fetches
/// reuse the same warm browser process and open/close isolated tabs per request.
#[derive(Debug, Default)]
pub struct PersistentCdpManager {
    active: Option<RunningChromium>,
}

#[derive(Debug)]
struct RunningChromium {
    child: Child,
    port: u16,
    binary: PathBuf,
    proxy: Option<String>,
}

impl Drop for PersistentCdpManager {
    fn drop(&mut self) {
        if let Some(ref mut running) = self.active {
            let _ = running.child.start_kill();
        }
    }
}

impl PersistentCdpManager {
    pub fn new() -> Self {
        Self { active: None }
    }

    pub fn is_running(&mut self) -> bool {
        if let Some(ref mut running) = self.active {
            match running.child.try_wait() {
                Ok(None) => return true,
                _ => self.active = None,
            }
        }
        false
    }

    pub async fn shutdown(&mut self) -> bool {
        if let Some(mut running) = self.active.take() {
            let _ = running.child.kill().await;
            return true;
        }
        false
    }

    /// Solves `url` using the persistent headless Chromium instance when `config.keep_alive && config.headless`,
    /// or falls back to an ephemeral Chromium instance (or configured solver proxy) otherwise.
    pub async fn solve_url(
        &mut self,
        url: &Url,
        config: &CdpConfig,
    ) -> Result<CdpSolveResult, CoreError> {
        if !matches!(url.scheme(), "http" | "https") {
            return Err(CoreError::UnsupportedScheme(url.scheme().to_string()));
        }

        if let Some(ref solver_url) = config.solver_url
            && !solver_url.trim().is_empty()
        {
            return solve_via_proxy(url, solver_url.trim(), config.timeout).await;
        }

        if !config.keep_alive || !config.headless {
            return solve_via_local_chromium(url, config).await;
        }

        let port = self.ensure_warm_chromium(config).await?;
        let http = local_cdp_http_client()?;
        let (target_id, ws_url) = open_cdp_tab(&http, port, Duration::from_secs(6)).await?;
        let result = run_cdp_session_inner(&ws_url, url, config.timeout, true, false).await;
        close_cdp_tab(&http, port, &target_id).await;

        match result {
            Ok(mut solved) => {
                solved.engine_label = "Chromium CDP (warm keep-alive)".to_string();
                Ok(solved)
            }
            Err(err) => {
                if !self.is_running() {
                    self.active = None;
                }
                Err(err)
            }
        }
    }

    async fn ensure_warm_chromium(&mut self, config: &CdpConfig) -> Result<u16, CoreError> {
        let binary = discover_chromium_binary(config.binary.as_deref()).ok_or_else(|| {
            CoreError::Http(
                "no Chromium/Chrome binary found (install chromium/google-chrome or set --cdp-binary)"
                    .to_string(),
            )
        })?;

        let needs_restart = match self.active.as_mut() {
            Some(running) => {
                let exited = !matches!(running.child.try_wait(), Ok(None));
                exited || running.binary != binary || running.proxy != config.proxy
            }
            None => true,
        };

        if !needs_restart && let Some(ref running) = self.active {
            return Ok(running.port);
        }

        let _ = self.shutdown().await;
        let port = pick_loopback_port()?;
        let profile_dir = prepare_profile_dir(config.profile_dir.as_deref())?;
        let child = spawn_chromium_process(
            &binary,
            port,
            &profile_dir,
            true,
            config.proxy.as_deref(),
        )?;

        let http = local_cdp_http_client()?;
        let ready = wait_for_cdp_ready(&http, port, Duration::from_secs(10)).await;
        if let Err(err) = ready {
            let mut c = child;
            let _ = c.kill().await;
            return Err(err);
        }

        self.active = Some(RunningChromium {
            child,
            port,
            binary,
            proxy: config.proxy.clone(),
        });
        Ok(port)
    }
}

/// Output captured from a verified Chromium CDP or solver-proxy session.
#[derive(Debug, Clone)]
pub struct CdpSolveResult {
    pub final_url: Url,
    pub html: String,
    pub user_agent: Option<String>,
    pub cookies: Vec<NetscapeCookie>,
    pub engine_label: String,
}

/// Solves a challenged URL using either the configured FlareSolverr-compatible proxy
/// (`CdpConfig::solver_url`) or a local Chromium instance controlled directly over CDP.
pub async fn solve_challenge_url(
    url: &Url,
    config: &CdpConfig,
) -> Result<CdpSolveResult, CoreError> {
    if !matches!(url.scheme(), "http" | "https") {
        return Err(CoreError::UnsupportedScheme(url.scheme().to_string()));
    }

    if let Some(ref solver_url) = config.solver_url
        && !solver_url.trim().is_empty()
    {
        return solve_via_proxy(url, solver_url.trim(), config.timeout).await;
    }

    solve_via_local_chromium(url, config).await
}

/// Discovers a locally installed Chromium/Chrome/Brave/Edge executable without invoking a shell.
pub fn discover_chromium_binary(custom: Option<&Path>) -> Option<PathBuf> {
    if let Some(path) = custom {
        if path.is_file() {
            return Some(path.to_path_buf());
        }
        return None;
    }

    for env_key in ["TUI_BROWSER_CHROME", "CHROME_BIN", "CHROMIUM_BIN"] {
        if let Ok(val) = env::var(env_key) {
            let p = PathBuf::from(val.trim());
            if p.is_file() {
                return Some(p);
            }
        }
    }

    let names: &[&str] = if cfg!(target_os = "windows") {
        &["chrome.exe", "chromium.exe", "msedge.exe", "brave.exe"]
    } else {
        &[
            "chromium",
            "chromium-browser",
            "google-chrome",
            "google-chrome-stable",
            "brave-browser",
            "brave",
            "microsoft-edge",
            "microsoft-edge-stable",
            "vivaldi",
        ]
    };

    if let Some(path_var) = env::var_os("PATH") {
        for dir in env::split_paths(&path_var) {
            for name in names {
                let candidate = dir.join(name);
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
    }

    let static_paths: &[&str] = if cfg!(target_os = "macos") {
        &[
            "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
            "/Applications/Chromium.app/Contents/MacOS/Chromium",
            "/Applications/Brave Browser.app/Contents/MacOS/Brave Browser",
            "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
        ]
    } else if cfg!(target_os = "windows") {
        &[
            r"C:\Program Files\Google\Chrome\Application\chrome.exe",
            r"C:\Program Files (x86)\Google\Chrome\Application\chrome.exe",
            r"C:\Program Files\Chromium\Application\chrome.exe",
            r"C:\Program Files\BraveSoftware\Brave-Browser\Application\brave.exe",
            r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
        ]
    } else {
        &[
            "/usr/bin/chromium",
            "/usr/bin/chromium-browser",
            "/usr/bin/google-chrome",
            "/usr/bin/google-chrome-stable",
            "/usr/bin/brave-browser",
            "/snap/bin/chromium",
        ]
    };

    for raw in static_paths {
        let p = PathBuf::from(raw);
        if p.is_file() {
            return Some(p);
        }
    }

    None
}

/// Checks whether a DOM HTML snapshot still represents a Cloudflare, DDoS-Guard,
/// or generic anti-bot verification interstitial.
pub fn is_challenge_html(html: &str) -> bool {
    let head: String = html.chars().take(12_000).collect();
    let head = head.to_ascii_lowercase();

    head.contains("<title>just a moment")
        || head.contains("cf-turnstile")
        || head.contains("/cdn-cgi/challenge-platform")
        || head.contains("_cf_chl_opt")
        || head.contains("challenges.cloudflare.com/turnstile")
        || (head.contains("attention required") && head.contains("cloudflare"))
        || (head.contains("verify you are human") && head.contains("cloudflare"))
        || head.contains("checking if the site connection is secure")
        || head.contains("enable javascript and cookies to continue")
        || (head.contains("ddos-guard") && head.contains("checking your browser"))
}

struct ChildGuard {
    child: Child,
}

impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = self.child.start_kill();
    }
}

async fn solve_via_local_chromium(
    url: &Url,
    config: &CdpConfig,
) -> Result<CdpSolveResult, CoreError> {
    let binary = discover_chromium_binary(config.binary.as_deref()).ok_or_else(|| {
        CoreError::Http(
            "no Chromium/Chrome binary found (install chromium/google-chrome or set --cdp-binary)"
                .to_string(),
        )
    })?;

    let port = pick_loopback_port()?;
    let profile_dir = prepare_profile_dir(config.profile_dir.as_deref())?;
    let child = spawn_chromium_process(
        &binary,
        port,
        &profile_dir,
        config.headless,
        config.proxy.as_deref(),
    )?;
    let mut guard = ChildGuard { child };

    let http = local_cdp_http_client()?;
    let ws_url = wait_for_cdp_page_ws(&http, port, Duration::from_secs(10)).await?;
    let effective_timeout = if config.headless {
        config.timeout
    } else {
        config.timeout.max(Duration::from_secs(60))
    };

    let result = run_cdp_session(&ws_url, url, effective_timeout, config.headless).await;
    let _ = guard.child.kill().await;
    result
}

fn spawn_chromium_process(
    binary: &Path,
    port: u16,
    profile_dir: &Path,
    headless: bool,
    proxy: Option<&str>,
) -> Result<Child, CoreError> {
    let mut cmd = Command::new(binary);
    if headless {
        cmd.arg("--headless=new");
    }
    if let Some(proxy_url) = proxy
        && !proxy_url.trim().is_empty()
    {
        cmd.arg(format!("--proxy-server={}", proxy_url.trim()));
    }
    cmd.arg("--disable-blink-features=AutomationControlled")
        .arg("--no-first-run")
        .arg("--no-default-browser-check")
        .arg("--disable-infobars")
        .arg("--disable-background-networking")
        .arg("--disable-sync")
        .arg("--disable-dev-shm-usage")
        .arg("--window-size=1366,768")
        .arg("--lang=en-US")
        .arg("--remote-debugging-address=127.0.0.1")
        .arg(format!("--remote-debugging-port={port}"))
        .arg(format!("--user-data-dir={}", profile_dir.display()))
        .arg("about:blank")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());

    cmd.spawn().map_err(|e| {
        CoreError::Http(format!(
            "failed to launch Chromium ({}): {e}",
            binary.display()
        ))
    })
}

fn local_cdp_http_client() -> Result<reqwest::Client, CoreError> {
    reqwest::Client::builder()
        .no_proxy()
        .connect_timeout(Duration::from_secs(2))
        .timeout(Duration::from_secs(4))
        .build()
        .map_err(|e| CoreError::Http(e.to_string()))
}

async fn wait_for_cdp_ready(
    http: &reqwest::Client,
    port: u16,
    max_wait: Duration,
) -> Result<(), CoreError> {
    let deadline = Instant::now() + max_wait;
    let ver_url = format!("http://127.0.0.1:{port}/json/version");
    while Instant::now() < deadline {
        if let Ok(resp) = http.get(&ver_url).send().await
            && resp.status().is_success()
        {
            return Ok(());
        }
        sleep(Duration::from_millis(120)).await;
    }
    Err(CoreError::Http(format!(
        "timed out waiting for Chromium CDP on 127.0.0.1:{port}"
    )))
}

async fn open_cdp_tab(
    http: &reqwest::Client,
    port: u16,
    max_wait: Duration,
) -> Result<(String, String), CoreError> {
    let deadline = Instant::now() + max_wait;
    let new_url = format!("http://127.0.0.1:{port}/json/new?about:blank");
    while Instant::now() < deadline {
        if let Ok(resp) = http.put(&new_url).send().await
            && resp.status().is_success()
            && let Ok(text) = resp.text().await
            && let Ok(val) = serde_json::from_str::<Value>(&text)
            && let Some(id) = val.get("id").and_then(Value::as_str)
            && let Some(ws) = val.get("webSocketDebuggerUrl").and_then(Value::as_str)
        {
            return Ok((id.to_string(), ws.to_string()));
        }
        sleep(Duration::from_millis(120)).await;
    }
    Err(CoreError::Http(format!(
        "failed to open isolated Chromium tab on 127.0.0.1:{port}"
    )))
}

async fn close_cdp_tab(http: &reqwest::Client, port: u16, target_id: &str) {
    let close_url = format!("http://127.0.0.1:{port}/json/close/{target_id}");
    let _ = http.get(&close_url).send().await;
}

fn pick_loopback_port() -> Result<u16, CoreError> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let port = listener.local_addr()?.port();
    drop(listener);
    Ok(port)
}

fn prepare_profile_dir(custom: Option<&Path>) -> Result<PathBuf, CoreError> {
    let dir = match custom {
        Some(p) => p.to_path_buf(),
        None => env::temp_dir().join("tui-browser-cdp-profile"),
    };
    fs::create_dir_all(&dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&dir, fs::Permissions::from_mode(0o700));
    }
    Ok(dir)
}

async fn wait_for_cdp_page_ws(
    http: &reqwest::Client,
    port: u16,
    max_wait: Duration,
) -> Result<String, CoreError> {
    let deadline = Instant::now() + max_wait;
    let list_url = format!("http://127.0.0.1:{port}/json/list");
    let new_url = format!("http://127.0.0.1:{port}/json/new?about:blank");

    while Instant::now() < deadline {
        if let Ok(resp) = http.get(&list_url).send().await
            && resp.status().is_success()
            && let Ok(text) = resp.text().await
            && let Ok(Value::Array(targets)) = serde_json::from_str::<Value>(&text)
        {
            for target in &targets {
                let is_page = target.get("type").and_then(Value::as_str) == Some("page");
                if is_page
                    && let Some(ws) = target.get("webSocketDebuggerUrl").and_then(Value::as_str)
                {
                    return Ok(ws.to_string());
                }
            }
            // No page target yet; ask Chrome to create one (PUT is required by Chrome 111+).
            if let Ok(new_resp) = http.put(&new_url).send().await
                && let Ok(new_text) = new_resp.text().await
                && let Ok(val) = serde_json::from_str::<Value>(&new_text)
                && let Some(ws) = val.get("webSocketDebuggerUrl").and_then(Value::as_str)
            {
                return Ok(ws.to_string());
            }
        }
        sleep(Duration::from_millis(150)).await;
    }

    Err(CoreError::Http(format!(
        "timed out waiting for Chromium CDP on 127.0.0.1:{port}"
    )))
}

/// Runs a zero-`Runtime.enable` Chrome DevTools Protocol session over `ws_url` to navigate
/// to `target_url`, wait for any Cloudflare/WAF challenge to clear, and capture the rendered
/// DOM HTML, real `User-Agent`, and all cookies (including `HttpOnly` `cf_clearance`).
pub async fn run_cdp_session(
    ws_url: &str,
    target_url: &Url,
    max_wait: Duration,
    headless: bool,
) -> Result<CdpSolveResult, CoreError> {
    run_cdp_session_inner(ws_url, target_url, max_wait, headless, true).await
}

async fn run_cdp_session_inner(
    ws_url: &str,
    target_url: &Url,
    max_wait: Duration,
    headless: bool,
    close_browser: bool,
) -> Result<CdpSolveResult, CoreError> {
    let mut cdp = CdpSession::connect(ws_url).await?;

    // 1. Inspect real Chromium User-Agent and strip `HeadlessChrome` if an older binary is used.
    let mut clean_ua = None;
    if let Ok(ver) = cdp.call("Browser.getVersion", json!({})).await
        && let Some(raw_ua) = ver.get("userAgent").and_then(Value::as_str)
    {
        let sanitized = sanitize_inline_text(&raw_ua.replace("HeadlessChrome/", "Chrome/"));
        if raw_ua.contains("HeadlessChrome/") {
            let platform = if cfg!(target_os = "macos") {
                "MacIntel"
            } else if cfg!(target_os = "windows") {
                "Win32"
            } else {
                "Linux x86_64"
            };
            let _ = cdp
                .call(
                    "Emulation.setUserAgentOverride",
                    json!({
                        "userAgent": sanitized,
                        "acceptLanguage": "en-US,en;q=0.9",
                        "platform": platform,
                    }),
                )
                .await;
        }
        clean_ua = Some(sanitized);
    }

    // 2. Enable only Page, Network, and DOM — intentionally NEVER calling `Runtime.enable`
    //    so modern CDP Runtime.enable detectors stay silent.
    let _ = cdp.call("Page.enable", json!({})).await;
    let _ = cdp.call("Network.enable", json!({})).await;
    let _ = cdp.call("DOM.enable", json!({})).await;

    // 3. Navigate to the challenged URL.
    let _ = cdp
        .call("Page.navigate", json!({ "url": target_url.as_str() }))
        .await?;

    // 4. Poll DOM + cookies until the challenge clears (or deadline expires).
    let start = Instant::now();
    let deadline = start + max_wait;
    let mut saw_challenge = false;
    let mut last_html = String::new();
    let mut last_url = target_url.clone();
    let mut last_cookies: Vec<NetscapeCookie> = Vec::new();

    while Instant::now() < deadline {
        sleep(CDP_POLL_INTERVAL).await;

        if let Ok(hist) = cdp.call("Page.getNavigationHistory", json!({})).await
            && let Some(current_url) = extract_current_nav_url(&hist)
        {
            last_url = current_url;
        }

        if let Ok(cookies_val) = cdp.call("Network.getAllCookies", json!({})).await {
            last_cookies = parse_cdp_cookies(&cookies_val);
        }

        if let Ok(doc_val) = cdp
            .call("DOM.getDocument", json!({ "depth": -1, "pierce": true }))
            .await
            && let Some(node_id) = doc_val.pointer("/root/nodeId").and_then(Value::as_i64)
            && let Ok(html_val) = cdp
                .call("DOM.getOuterHTML", json!({ "nodeId": node_id }))
                .await
            && let Some(outer) = html_val.get("outerHTML").and_then(Value::as_str)
        {
            last_html = outer.to_string();
        }

        if last_html.len() < 80 {
            continue;
        }

        if is_challenge_html(&last_html) {
            saw_challenge = true;
            continue;
        }

        let has_clearance = last_cookies
            .iter()
            .any(|c| c.name.eq_ignore_ascii_case("cf_clearance"));

        // If we transitioned off a challenge, give the destination page one short settle tick.
        if saw_challenge {
            sleep(CDP_POLL_INTERVAL).await;
            if let Ok(hist) = cdp.call("Page.getNavigationHistory", json!({})).await
                && let Some(current_url) = extract_current_nav_url(&hist)
            {
                last_url = current_url;
            }
            if let Ok(cookies_val) = cdp.call("Network.getAllCookies", json!({})).await {
                last_cookies = parse_cdp_cookies(&cookies_val);
            }
            if let Ok(doc_val) = cdp
                .call("DOM.getDocument", json!({ "depth": -1, "pierce": true }))
                .await
                && let Some(node_id) = doc_val.pointer("/root/nodeId").and_then(Value::as_i64)
                && let Ok(html_val) = cdp
                    .call("DOM.getOuterHTML", json!({ "nodeId": node_id }))
                    .await
                && let Some(outer) = html_val.get("outerHTML").and_then(Value::as_str)
                && !is_challenge_html(outer)
            {
                last_html = outer.to_string();
            }
        } else if !has_clearance && start.elapsed() < Duration::from_millis(1200) {
            // Brief settle on initial load in case an inline JS redirect triggers a challenge.
            continue;
        }

        if close_browser {
            let _ = cdp.call("Browser.close", json!({})).await;
        }
        let mode_str = if headless { "headless" } else { "visible" };
        return Ok(CdpSolveResult {
            final_url: last_url,
            html: last_html,
            user_agent: clean_ua,
            cookies: last_cookies,
            engine_label: format!("Chromium CDP ({mode_str})"),
        });
    }

    if close_browser {
        let _ = cdp.call("Browser.close", json!({})).await;
    }
    if is_challenge_html(&last_html) {
        let hint = if headless {
            "Cloudflare interactive challenge did not auto-clear in headless mode (try V -> Ctrl+i for visible CDP window)"
        } else {
            "Cloudflare verification timed out before challenge cleared"
        };
        return Err(CoreError::Http(hint.to_string()));
    }

    if !last_html.is_empty() {
        let mode_str = if headless { "headless" } else { "visible" };
        return Ok(CdpSolveResult {
            final_url: last_url,
            html: last_html,
            user_agent: clean_ua,
            cookies: last_cookies,
            engine_label: format!("Chromium CDP ({mode_str})"),
        });
    }

    Err(CoreError::Http(
        "Chromium CDP timed out before page rendered".to_string(),
    ))
}

fn extract_current_nav_url(hist: &Value) -> Option<Url> {
    let idx = hist.get("currentIndex")?.as_u64()? as usize;
    let entries = hist.get("entries")?.as_array()?;
    let raw = entries.get(idx)?.get("url")?.as_str()?;
    Url::parse(raw)
        .ok()
        .filter(|u| matches!(u.scheme(), "http" | "https"))
}

fn parse_cdp_cookies(val: &Value) -> Vec<NetscapeCookie> {
    let Some(arr) = val.get("cookies").and_then(Value::as_array) else {
        return Vec::new();
    };
    arr.iter()
        .filter_map(|c| {
            let name = sanitize_inline_text(c.get("name")?.as_str()?)
                .trim()
                .to_string();
            let value = sanitize_inline_text(c.get("value")?.as_str()?)
                .trim()
                .to_string();
            let raw_domain = sanitize_inline_text(c.get("domain")?.as_str()?)
                .trim()
                .to_ascii_lowercase();
            let include_subdomains = raw_domain.starts_with('.');
            let domain = raw_domain.trim_start_matches('.').to_string();
            let path = c
                .get("path")
                .and_then(Value::as_str)
                .map(|p| sanitize_inline_text(p).trim().to_string())
                .filter(|p| p.starts_with('/'))
                .unwrap_or_else(|| "/".to_string());
            let secure = c.get("secure").and_then(Value::as_bool).unwrap_or(false);
            let exp_f = c.get("expires").and_then(Value::as_f64).unwrap_or(-1.0);
            let expires_at_unix = if exp_f > 0.0 {
                Some(exp_f as u64)
            } else {
                None
            };
            if name.is_empty() || domain.is_empty() {
                return None;
            }
            Some(NetscapeCookie {
                domain,
                include_subdomains,
                path,
                secure,
                expires_at_unix,
                name,
                value,
            })
        })
        .collect()
}

/// Optional FlareSolverr-compatible `POST /v1` solver client (zero extra dependencies).
pub async fn solve_via_proxy(
    url: &Url,
    solver_url: &str,
    max_wait: Duration,
) -> Result<CdpSolveResult, CoreError> {
    let http = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(5))
        .timeout(max_wait + Duration::from_secs(10))
        .build()
        .map_err(|e| CoreError::Http(e.to_string()))?;

    let body = json!({
        "cmd": "request.get",
        "url": url.as_str(),
        "maxTimeout": max_wait.as_millis() as u64,
    });

    let resp = http
        .post(solver_url)
        .header(reqwest::header::CONTENT_TYPE, "application/json")
        .body(body.to_string())
        .send()
        .await
        .map_err(|e| CoreError::Http(format!("solver proxy error: {e}")))?;

    let status = resp.status().as_u16();
    let text = resp
        .text()
        .await
        .map_err(|e| CoreError::Http(format!("solver proxy read error: {e}")))?;
    if status >= 400 {
        return Err(CoreError::Http(format!(
            "solver proxy returned HTTP {status}"
        )));
    }

    let parsed: Value = serde_json::from_str(&text)
        .map_err(|e| CoreError::Http(format!("invalid solver JSON: {e}")))?;
    if parsed.get("status").and_then(Value::as_str) != Some("ok") {
        let msg = parsed
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("solver did not return status=ok");
        return Err(CoreError::Http(format!("solver proxy failed: {msg}")));
    }

    let solution = parsed
        .get("solution")
        .ok_or_else(|| CoreError::Http("solver response missing 'solution'".to_string()))?;
    let html = solution
        .get("response")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let final_url = solution
        .get("url")
        .and_then(Value::as_str)
        .and_then(|u| Url::parse(u).ok())
        .unwrap_or_else(|| url.clone());
    let user_agent = solution
        .get("userAgent")
        .and_then(Value::as_str)
        .map(|s| sanitize_inline_text(s).trim().to_string())
        .filter(|s| !s.is_empty());
    let cookies = parse_cdp_cookies(solution);

    Ok(CdpSolveResult {
        final_url,
        html,
        user_agent,
        cookies,
        engine_label: "Solver proxy".to_string(),
    })
}

struct CdpSession {
    ws: WsClient,
    next_id: u64,
}

impl CdpSession {
    async fn connect(ws_url: &str) -> Result<Self, CoreError> {
        let ws = WsClient::connect(ws_url).await?;
        Ok(Self { ws, next_id: 1 })
    }

    async fn call(&mut self, method: &str, params: Value) -> Result<Value, CoreError> {
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1);
        let req = json!({
            "id": id,
            "method": method,
            "params": params,
        });
        self.ws.send_text(&req.to_string()).await?;

        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(CoreError::Http(format!("CDP call '{method}' timed out")));
            }
            let raw = timeout(remaining, self.ws.recv_text())
                .await
                .map_err(|_| CoreError::Http(format!("CDP call '{method}' timed out")))??;

            let Ok(msg) = serde_json::from_str::<Value>(&raw) else {
                continue;
            };
            if msg.get("id").and_then(Value::as_u64) == Some(id) {
                if let Some(err) = msg.get("error") {
                    let detail = err
                        .get("message")
                        .and_then(Value::as_str)
                        .unwrap_or("unknown CDP error");
                    return Err(CoreError::Http(format!("CDP '{method}' error: {detail}")));
                }
                return Ok(msg.get("result").cloned().unwrap_or(Value::Null));
            }
            // Ignore asynchronous CDP events while awaiting our RPC response id.
        }
    }
}

/// Minimal zero-dependency RFC 6455 WebSocket client over loopback `TcpStream` for local CDP.
struct WsClient {
    stream: TcpStream,
    mask_seed: u64,
}

impl WsClient {
    async fn connect(ws_url: &str) -> Result<Self, CoreError> {
        let parsed = Url::parse(ws_url).map_err(|_| CoreError::InvalidUrl(ws_url.to_string()))?;
        if parsed.scheme() != "ws" {
            return Err(CoreError::UnsupportedScheme(parsed.scheme().to_string()));
        }
        let Some(host) = parsed.host_str() else {
            return Err(CoreError::InvalidUrl(ws_url.to_string()));
        };
        let port = parsed.port().unwrap_or(80);
        let path_and_query = match parsed.query() {
            Some(q) => format!("{}?{q}", parsed.path()),
            None => parsed.path().to_string(),
        };

        let mut stream = TcpStream::connect((host, port))
            .await
            .map_err(|e| CoreError::Http(format!("CDP WebSocket connect failed: {e}")))?;

        let seed = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0x5eed_cafe_1234_5678);
        let mut key_bytes = [0u8; 16];
        let mut s = seed;
        for b in &mut key_bytes {
            s = s
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            *b = (s >> 32) as u8;
        }
        let ws_key = base64_encode(&key_bytes);

        let handshake = format!(
            "GET {path_and_query} HTTP/1.1\r\n\
             Host: {host}:{port}\r\n\
             Upgrade: websocket\r\n\
             Connection: Upgrade\r\n\
             Sec-WebSocket-Key: {ws_key}\r\n\
             Sec-WebSocket-Version: 13\r\n\r\n"
        );
        stream.write_all(handshake.as_bytes()).await?;

        // Read HTTP upgrade headers byte-by-byte until `\r\n\r\n` so we never over-read WS frames.
        let mut header_buf = Vec::with_capacity(256);
        let mut byte = [0u8; 1];
        while header_buf.len() < 8192 {
            let n = stream.read(&mut byte).await?;
            if n == 0 {
                return Err(CoreError::Http(
                    "CDP WebSocket closed during handshake".to_string(),
                ));
            }
            header_buf.push(byte[0]);
            if header_buf.ends_with(b"\r\n\r\n") {
                break;
            }
        }

        let resp_str = String::from_utf8_lossy(&header_buf);
        let status_line = resp_str.lines().next().unwrap_or("");
        if !status_line.contains(" 101 ") {
            return Err(CoreError::Http(format!(
                "CDP WebSocket upgrade rejected: {status_line}"
            )));
        }

        Ok(Self {
            stream,
            mask_seed: s,
        })
    }

    fn next_mask(&mut self) -> [u8; 4] {
        self.mask_seed = self
            .mask_seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((self.mask_seed >> 24) as u32).to_be_bytes()
    }

    async fn send_frame(&mut self, opcode: u8, payload: &[u8]) -> Result<(), CoreError> {
        let mask = self.next_mask();
        let len = payload.len();
        let mut header = Vec::with_capacity(14);
        header.push(0x80 | (opcode & 0x0f)); // FIN = 1
        if len < 126 {
            header.push(0x80 | (len as u8));
        } else if len <= 65_535 {
            header.push(0x80 | 126);
            header.extend_from_slice(&(len as u16).to_be_bytes());
        } else {
            header.push(0x80 | 127);
            header.extend_from_slice(&(len as u64).to_be_bytes());
        }
        header.extend_from_slice(&mask);

        let mut masked = Vec::with_capacity(len);
        for (i, &b) in payload.iter().enumerate() {
            masked.push(b ^ mask[i % 4]);
        }

        self.stream.write_all(&header).await?;
        self.stream.write_all(&masked).await?;
        Ok(())
    }

    async fn send_text(&mut self, text: &str) -> Result<(), CoreError> {
        self.send_frame(0x1, text.as_bytes()).await
    }

    async fn recv_text(&mut self) -> Result<String, CoreError> {
        let mut assembled = Vec::new();
        let mut collecting = false;

        loop {
            let mut head = [0u8; 2];
            self.stream.read_exact(&mut head).await?;
            let fin = (head[0] & 0x80) != 0;
            let opcode = head[0] & 0x0f;
            let masked = (head[1] & 0x80) != 0;
            let mut payload_len = (head[1] & 0x7f) as u64;

            if payload_len == 126 {
                let mut ext = [0u8; 2];
                self.stream.read_exact(&mut ext).await?;
                payload_len = u16::from_be_bytes(ext) as u64;
            } else if payload_len == 127 {
                let mut ext = [0u8; 8];
                self.stream.read_exact(&mut ext).await?;
                payload_len = u64::from_be_bytes(ext);
            }

            if payload_len as usize > MAX_WS_FRAME_BYTES {
                return Err(CoreError::ResponseTooLarge {
                    limit_bytes: MAX_WS_FRAME_BYTES,
                });
            }

            let mask = if masked {
                let mut m = [0u8; 4];
                self.stream.read_exact(&mut m).await?;
                Some(m)
            } else {
                None
            };

            let mut payload = vec![0u8; payload_len as usize];
            if !payload.is_empty() {
                self.stream.read_exact(&mut payload).await?;
            }
            if let Some(m) = mask {
                for (i, b) in payload.iter_mut().enumerate() {
                    *b ^= m[i % 4];
                }
            }

            match opcode {
                0x8 => {
                    return Err(CoreError::Http("CDP WebSocket closed by peer".to_string()));
                }
                0x9 => {
                    // Ping -> Pong
                    self.send_frame(0xA, &payload).await?;
                }
                0xA => {
                    // Pong -> ignore
                }
                0x1 => {
                    assembled.clear();
                    assembled.extend_from_slice(&payload);
                    if fin {
                        return Ok(String::from_utf8_lossy(&assembled).into_owned());
                    }
                    collecting = true;
                }
                0x0 if collecting => {
                    assembled.extend_from_slice(&payload);
                    if fin {
                        return Ok(String::from_utf8_lossy(&assembled).into_owned());
                    }
                }
                _ => {}
            }
        }
    }
}

fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3f) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((triple >> 6) & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(triple & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use std::sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    };

    use tokio::net::TcpListener as AsyncTcpListener;

    use super::*;

    async fn read_ws_client_frame(stream: &mut TcpStream) -> Option<String> {
        let mut head = [0u8; 2];
        stream.read_exact(&mut head).await.ok()?;
        let masked = (head[1] & 0x80) != 0;
        let mut len = (head[1] & 0x7f) as usize;
        if len == 126 {
            let mut ext = [0u8; 2];
            stream.read_exact(&mut ext).await.ok()?;
            len = u16::from_be_bytes(ext) as usize;
        } else if len == 127 {
            let mut ext = [0u8; 8];
            stream.read_exact(&mut ext).await.ok()?;
            len = u64::from_be_bytes(ext) as usize;
        }
        let mut mask = [0u8; 4];
        if masked {
            stream.read_exact(&mut mask).await.ok()?;
        }
        let mut data = vec![0u8; len];
        stream.read_exact(&mut data).await.ok()?;
        if masked {
            for (i, b) in data.iter_mut().enumerate() {
                *b ^= mask[i % 4];
            }
        }
        String::from_utf8(data).ok()
    }

    async fn write_ws_server_text(stream: &mut TcpStream, text: &str) {
        let bytes = text.as_bytes();
        let mut frame = Vec::with_capacity(bytes.len() + 10);
        frame.push(0x81);
        if bytes.len() < 126 {
            frame.push(bytes.len() as u8);
        } else {
            frame.push(126);
            frame.extend_from_slice(&(bytes.len() as u16).to_be_bytes());
        }
        frame.extend_from_slice(bytes);
        let _ = stream.write_all(&frame).await;
    }

    #[tokio::test]
    async fn cdp_session_solves_challenge_over_ws_without_calling_runtime_enable() {
        let listener = AsyncTcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let saw_runtime_enable = Arc::new(AtomicBool::new(false));
        let saw_rt_clone = saw_runtime_enable.clone();
        let dom_polls = Arc::new(AtomicUsize::new(0));
        let polls_clone = dom_polls.clone();

        tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut req_buf = vec![0u8; 2048];
            let _ = stream.read(&mut req_buf).await.unwrap();
            let upgrade = concat!(
                "HTTP/1.1 101 Switching Protocols\r\n",
                "Upgrade: websocket\r\n",
                "Connection: Upgrade\r\n",
                "Sec-WebSocket-Accept: dummy\r\n\r\n",
            );
            stream.write_all(upgrade.as_bytes()).await.unwrap();

            while let Some(raw) = read_ws_client_frame(&mut stream).await {
                let msg: Value = serde_json::from_str(&raw).unwrap();
                let id = msg["id"].as_u64().unwrap();
                let method = msg["method"].as_str().unwrap();
                if method == "Runtime.enable" {
                    saw_rt_clone.store(true, Ordering::SeqCst);
                }

                let result = match method {
                    "Browser.getVersion" => json!({
                        "userAgent": "Mozilla/5.0 (X11; Linux x86_64) HeadlessChrome/136.0.0.0 Safari/537.36"
                    }),
                    "Page.getNavigationHistory" => json!({
                        "currentIndex": 0,
                        "entries": [{ "url": "https://codeforces.com/problemset" }]
                    }),
                    "DOM.getDocument" => json!({ "root": { "nodeId": 1 } }),
                    "DOM.getOuterHTML" => {
                        let count = polls_clone.fetch_add(1, Ordering::SeqCst);
                        if count == 0 {
                            json!({
                                "outerHTML": "<html><head><title>Just a moment...</title></head><body><div class=\"cf-turnstile\">Checking...</div></body></html>"
                            })
                        } else {
                            json!({
                                "outerHTML": "<html><head><title>Problemset - Codeforces</title></head><body><h1>4A Watermelon</h1><p>Passed Cloudflare via CDP.</p></body></html>"
                            })
                        }
                    }
                    "Network.getAllCookies" => json!({
                        "cookies": [{
                            "name": "cf_clearance",
                            "value": "cdp_verified_tok",
                            "domain": ".codeforces.com",
                            "path": "/",
                            "secure": true,
                            "expires": 1999999999.0
                        }]
                    }),
                    _ => json!({}),
                };

                let resp = json!({ "id": id, "result": result }).to_string();
                write_ws_server_text(&mut stream, &resp).await;
                if method == "Browser.close" {
                    break;
                }
            }
        });

        let ws_url = format!("ws://{addr}/devtools/page/1");
        let target = Url::parse("https://codeforces.com/problemset").unwrap();
        let solved = run_cdp_session(&ws_url, &target, Duration::from_secs(10), true)
            .await
            .unwrap();

        assert!(!saw_runtime_enable.load(Ordering::SeqCst));
        assert!(dom_polls.load(Ordering::SeqCst) >= 2);
        assert!(solved.html.contains("4A Watermelon"));
        assert_eq!(
            solved.user_agent.as_deref(),
            Some("Mozilla/5.0 (X11; Linux x86_64) Chrome/136.0.0.0 Safari/537.36")
        );
        assert!(
            solved
                .cookies
                .iter()
                .any(|c| c.name == "cf_clearance" && c.value == "cdp_verified_tok")
        );
    }

    #[tokio::test]
    async fn flaresolverr_proxy_parses_html_cookies_and_user_agent() {
        let listener = AsyncTcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut buf = vec![0u8; 4096];
            let _ = stream.read(&mut buf).await;
            let body = json!({
                "status": "ok",
                "solution": {
                    "url": "https://cf.example/ok",
                    "userAgent": "Mozilla/5.0 Chrome/136.0.0.0",
                    "response": "<html><head><title>Solved</title></head><body><p>Proxy OK</p></body></html>",
                    "cookies": [{
                        "name": "cf_clearance",
                        "value": "proxy_tok",
                        "domain": ".cf.example",
                        "path": "/",
                        "secure": true
                    }]
                }
            })
            .to_string();
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(resp.as_bytes()).await;
        });

        let target = Url::parse("https://cf.example/").unwrap();
        let proxy = format!("http://{addr}/v1");
        let solved = solve_via_proxy(&target, &proxy, Duration::from_secs(5))
            .await
            .unwrap();
        assert_eq!(solved.final_url.as_str(), "https://cf.example/ok");
        assert!(solved.html.contains("Proxy OK"));
        assert_eq!(
            solved.user_agent.as_deref(),
            Some("Mozilla/5.0 Chrome/136.0.0.0")
        );
        assert_eq!(solved.cookies.len(), 1);
    }

    #[test]
    fn base64_encodes_rfc4648_vectors_and_detects_challenge_html() {
        assert_eq!(base64_encode(b"foobar"), "Zm9vYmFy");
        assert_eq!(base64_encode(b"foo"), "Zm9v");
        assert!(is_challenge_html(
            "<html><head><title>Just a moment...</title></head></html>"
        ));
        assert!(!is_challenge_html(
            "<html><head><title>Codeforces</title></head><body><h1>Hello</h1></body></html>"
        ));
    }
}
