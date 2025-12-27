mod app;
mod cli;
mod config;
mod event;
mod external;
mod logging;
mod palette;
mod tabs;
mod terminal;

use std::{collections::HashMap, io, path::PathBuf, process::ExitCode, time::Duration};

use browser_core::{
    BookmarkStore, CacheConfig, CdpConfig, Document, ExportFormat, GlobalHistoryStore, HttpClient,
    HttpConfig, ImageProtocol, PrivacyConfig, SavedArchive, SessionSnapshot, export_document,
    normalize_target, parse_verification_input, sanitize_filename, unique_output_path,
    write_export_file,
};
use browser_widgets::{DocumentLayout, Theme, ThemePreset, ToastLevel};
use clap::Parser;
use tokio::task::JoinHandle;
use tracing::{error, info, warn};

use crate::{
    app::{AppState, Command, Message, map_key, map_mouse, update, view},
    cli::Cli,
    config::{ResolvedKeybindings, load_config, render_default_config_toml},
    event::{AppEvent, Event, EventLoop},
    terminal::TerminalGuard,
};

#[derive(Debug, Clone)]
struct StoragePaths {
    bookmarks: PathBuf,
    history: PathBuf,
    session: PathBuf,
    saved_dir: PathBuf,
    downloads: PathBuf,
    passphrase: Option<String>,
}

impl StoragePaths {
    fn new(data_dir: PathBuf, download_dir: PathBuf, passphrase: Option<String>) -> Self {
        Self {
            bookmarks: data_dir.join("bookmarks.jsonl"),
            history: data_dir.join("history.jsonl"),
            session: data_dir.join("session.json"),
            saved_dir: data_dir.join("saved"),
            downloads: download_dir,
            passphrase,
        }
    }

    fn default_data_dir() -> PathBuf {
        dirs::data_local_dir()
            .unwrap_or_else(std::env::temp_dir)
            .join("tui-browser")
    }

    fn default_download_dir() -> PathBuf {
        dirs::download_dir()
            .or_else(dirs::home_dir)
            .unwrap_or_else(|| PathBuf::from("."))
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();

    if cli.print_default_config {
        print!("{}", render_default_config_toml());
        return ExitCode::SUCCESS;
    }

    let loaded_cfg = load_config(cli.config.as_deref());
    let cfg = loaded_cfg.config;
    let mut startup_warnings = loaded_cfg.warnings;

    let (theme_preset, mut theme, theme_warnings) = cfg.resolve_theme(cli.theme.as_deref());
    theme.bidi_shaping = !cli.no_bidi && cfg.bidi_shaping;
    startup_warnings.extend(theme_warnings);

    let (keybindings, key_warnings) = cfg.resolve_keybindings();
    startup_warnings.extend(key_warnings);

    let cache_enabled = !cli.no_cache && cfg.cache_enabled;
    let cache_max_mb = cli.cache_max_mb.unwrap_or(cfg.cache_max_mb);
    let timeout_secs = cli.timeout_secs.unwrap_or(cfg.timeout_secs);
    let max_bytes = cli.max_bytes.unwrap_or(cfg.max_response_bytes);
    let cookie_file = cli.cookie_file.or(cfg.cookie_file);
    let search_engine = cli.search_engine.unwrap_or(cfg.search_engine);
    let record_history = !cli.no_history && cfg.record_history;
    let mouse_enabled = !cli.no_mouse && cfg.mouse_enabled;
    let restore_session = !cli.no_session && cfg.restore_session;
    let cli_target_explicit = cli.target.is_some();

    let initial_target = cli.target.or_else(|| {
        let hp = cfg.homepage.trim();
        if hp.is_empty() || hp.eq_ignore_ascii_case("about:start") {
            None
        } else {
            Some(hp.to_string())
        }
    });

    let cache_config = CacheConfig {
        enabled: cache_enabled,
        max_bytes: cache_max_mb.saturating_mul(1024 * 1024),
        ..Default::default()
    };

    let data_dir = cli.data_dir.unwrap_or_else(StoragePaths::default_data_dir);
    let pass_env_name = cli
        .passphrase_env
        .as_deref()
        .or(cfg.passphrase_env.as_deref())
        .unwrap_or("TUI_BROWSER_PASSPHRASE");
    let storage_passphrase = std::env::var(pass_env_name)
        .ok()
        .filter(|p| !p.is_empty());

    let proxy = cli.proxy.clone().or(cfg.proxy.clone());
    let privacy = PrivacyConfig {
        blocker_enabled: !cli.no_blocker && cfg.tracker_blocker,
        https_only: cli.https_only || cfg.https_only,
        strip_referer: cfg.strip_referer,
        strip_tracking_params: cfg.strip_tracking_params,
        blocked_domains: cfg.blocked_domains.clone(),
        blocked_selectors: cfg.blocked_selectors.clone(),
    };

    let cdp_config = CdpConfig {
        auto_solve: cli.auto_cdp || cfg.cdp_auto,
        binary: cli.cdp_binary.clone().or(cfg.cdp_binary.clone()),
        profile_dir: Some(data_dir.join("cdp-profile")),
        headless: !(cli.cdp_visible || cfg.cdp_visible),
        timeout: Duration::from_secs(cfg.cdp_timeout_secs.max(5)),
        keep_alive: !cli.no_cdp_keep_alive && cfg.cdp_keep_alive,
        proxy: proxy.clone(),
        solver_url: cli.solver_url.clone().or(cfg.challenge_solver_url.clone()),
    };

    let proto_raw = cli
        .image_protocol
        .as_deref()
        .unwrap_or(&cfg.image_protocol);
    let image_protocol = match ImageProtocol::from_name(proto_raw) {
        Some(p) => p,
        None => {
            startup_warnings.push(format!(
                "Unknown image protocol '{proto_raw}'; falling back to 'auto'"
            ));
            ImageProtocol::Auto
        }
    };

    let http_config = HttpConfig {
        user_agent: cfg.user_agent,
        request_timeout: Duration::from_secs(timeout_secs),
        max_response_bytes: max_bytes,
        cache: cache_config,
        cookie_file: cookie_file.clone(),
        cookie_passphrase: storage_passphrase.clone(),
        cdp: cdp_config,
        proxy,
        privacy,
        images_enabled: cli.images || cfg.images_enabled,
        image_protocol,
        native_site_apis: !cli.no_native_apis && cfg.native_site_apis,
        ..Default::default()
    };

    let client = match HttpClient::new(http_config) {
        Ok(c) => c,
        Err(err) => {
            eprintln!("failed to initialize HTTP client: {err}");
            return ExitCode::FAILURE;
        }
    };

    if let Some(ref import_path) = cli.import_cookies {
        match client.import_netscape_cookies(import_path) {
            Ok(count) => info!(count, path = %import_path.display(), "imported Netscape cookies"),
            Err(err) => startup_warnings.push(format!(
                "Failed to import cookies from {}: {err}",
                import_path.display()
            )),
        }
    }

    if cli.dump {
        return run_dump(&client, initial_target, cli.reader).await;
    }
    if let Some(width) = cli.dump_layout {
        return run_dump_layout(&client, initial_target, width, cli.reader).await;
    }
    if cli.export_md {
        return run_export(&client, initial_target, cli.reader, ExportFormat::Markdown).await;
    }
    if cli.export_txt {
        return run_export(&client, initial_target, cli.reader, ExportFormat::PlainText).await;
    }

    if let Err(err) = logging::init(cli.log_file) {
        eprintln!("failed to initialize logger: {err}");
        return ExitCode::FAILURE;
    }

    for w in &startup_warnings {
        warn!(warning = %w, "configuration warning");
    }

    let download_dir = cli
        .download_dir
        .or(cfg.download_dir)
        .unwrap_or_else(StoragePaths::default_download_dir);
    let storage_paths = StoragePaths::new(data_dir, download_dir, storage_passphrase);

    info!(
        target = ?initial_target,
        theme = theme.name,
        mouse_enabled,
        restore_session,
        "starting tui-browser"
    );
    let exit = match run_tui(
        client.clone(),
        initial_target,
        cli_target_explicit,
        search_engine,
        storage_paths,
        record_history,
        mouse_enabled,
        restore_session,
        theme_preset,
        theme,
        keybindings,
        cfg.external_opener,
        cfg.bangs,
        startup_warnings,
    )
    .await
    {
        Ok(()) => {
            info!("exiting cleanly");
            ExitCode::SUCCESS
        }
        Err(err) => {
            error!(error = %err, "fatal TUI error");
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
    };

    let _ = client.shutdown_cdp().await;
    persist_cookies_if_configured(&client, cookie_file.as_ref());
    exit
}

fn persist_cookies_if_configured(client: &HttpClient, cookie_file: Option<&PathBuf>) {
    let Some(path) = cookie_file else {
        return;
    };
    match client.save_cookies(path) {
        Ok(saved) => info!(saved, path = %path.display(), "persisted cookies"),
        Err(err) => warn!(error = %err, path = %path.display(), "failed to persist cookies"),
    }
}

async fn run_dump(client: &HttpClient, target: Option<String>, reader: bool) -> ExitCode {
    let doc = match load_target_or_welcome(client, target, reader).await {
        Ok(d) => d,
        Err(msg) => {
            eprintln!("error: {msg}");
            return ExitCode::FAILURE;
        }
    };
    print!("{}", doc.debug_summary());
    ExitCode::SUCCESS
}

async fn run_dump_layout(
    client: &HttpClient,
    target: Option<String>,
    width: u16,
    reader: bool,
) -> ExitCode {
    let doc = match load_target_or_welcome(client, target, reader).await {
        Ok(d) => d,
        Err(msg) => {
            eprintln!("error: {msg}");
            return ExitCode::FAILURE;
        }
    };
    let layout = DocumentLayout::compute(&doc, width.max(1));
    println!(
        "Title: {} | Width: {} | Lines: {} | Links: {} | Headings: {}",
        doc.title,
        width.max(1),
        layout.line_count(),
        layout.links.len(),
        layout.headings.len()
    );
    print!("{}", layout.dump_text());
    ExitCode::SUCCESS
}

async fn run_export(
    client: &HttpClient,
    target: Option<String>,
    reader: bool,
    format: ExportFormat,
) -> ExitCode {
    let doc = match load_target_or_welcome(client, target, reader).await {
        Ok(d) => d,
        Err(msg) => {
            eprintln!("error: {msg}");
            return ExitCode::FAILURE;
        }
    };
    print!("{}", export_document(&doc, format));
    ExitCode::SUCCESS
}

async fn load_target_or_welcome(
    client: &HttpClient,
    target: Option<String>,
    reader: bool,
) -> Result<Document, String> {
    let doc = match target {
        None => Document::welcome(),
        Some(raw) => {
            let url = normalize_target(&raw).map_err(|e| e.to_string())?;
            client
                .load_document(&url)
                .await
                .map_err(|e| e.to_string())?
        }
    };
    if reader {
        Ok(doc.to_reader_mode().unwrap_or(doc))
    } else {
        Ok(doc)
    }
}

#[allow(clippy::too_many_arguments)]
async fn run_tui(
    client: HttpClient,
    initial_target: Option<String>,
    cli_target_explicit: bool,
    search_engine: String,
    storage_paths: StoragePaths,
    record_history: bool,
    mouse_enabled: bool,
    restore_session: bool,
    theme_preset: ThemePreset,
    theme: Theme,
    keybindings: ResolvedKeybindings,
    external_opener: Option<String>,
    bangs: HashMap<String, String>,
    startup_warnings: Vec<String>,
) -> io::Result<()> {
    let pass = storage_paths.passphrase.as_deref();
    let bookmarks = match BookmarkStore::load_from_file_encrypted(&storage_paths.bookmarks, pass) {
        Ok(store) => store,
        Err(err) => {
            warn!(error = %err, "failed to load bookmarks; starting empty");
            BookmarkStore::new()
        }
    };
    let global_history =
        match GlobalHistoryStore::load_from_file_encrypted(&storage_paths.history, pass) {
        Ok(store) => store,
        Err(err) => {
            warn!(error = %err, "failed to load global history; starting empty");
            GlobalHistoryStore::default()
        }
    };

    let mut terminal = TerminalGuard::enter(mouse_enabled);
    let initial_size = terminal.size()?;
    let mut state = AppState::with_runtime(
        initial_size.width,
        initial_size.height,
        search_engine,
        bookmarks,
        global_history,
        record_history,
        theme_preset,
        theme,
        keybindings,
    )
    .with_bangs(bangs);

    if let Some(first_warning) = startup_warnings.first() {
        state.status_message = first_warning.clone();
        state.push_toast(first_warning.clone(), ToastLevel::Warning);
    }

    let mut events = EventLoop::new(Duration::from_millis(100));
    let mut inflight: HashMap<u64, JoinHandle<()>> = HashMap::new();

    let mut restored_any = false;
    if restore_session && !cli_target_explicit {
        match SessionSnapshot::load_from_file_encrypted(&storage_paths.session, pass) {
            Ok(snap) if !snap.tabs.is_empty() => {
                restored_any = true;
                for cmd in state.restore_session(snap) {
                    spawn_command(
                        cmd,
                        &client,
                        &storage_paths,
                        external_opener.as_deref(),
                        events.sender(),
                        &mut inflight,
                    );
                }
            }
            Ok(_) => {}
            Err(err) => warn!(error = %err, "failed to load saved session"),
        }
    }

    if !restored_any
        && let Some(target) = initial_target
        && let Some(cmd) = update(&mut state, Message::Navigate(target))
    {
        spawn_command(
            cmd,
            &client,
            &storage_paths,
            external_opener.as_deref(),
            events.sender(),
            &mut inflight,
        );
    }

    while !state.should_quit {
        terminal.draw(|frame| view(frame, &state))?;

        let Some(event) = events.next().await else {
            break;
        };

        let msg = match event {
            Event::Key(key) => map_key(&state, key),
            Event::Mouse(mouse) => {
                if mouse_enabled {
                    map_mouse(&state, mouse)
                } else {
                    Message::Noop
                }
            }
            Event::Resize(w, h) => Message::Resize(w, h),
            Event::Tick => Message::Tick,
            Event::App(AppEvent::PageLoaded {
                tab_id,
                request_id,
                document,
                from_cache,
                revalidated,
                challenge,
            }) => Message::PageLoaded {
                tab_id,
                request_id,
                document,
                from_cache,
                revalidated,
                challenge,
            },
            Event::App(AppEvent::LoadFailed {
                tab_id,
                request_id,
                target,
                error,
            }) => Message::LoadFailed {
                tab_id,
                request_id,
                target,
                error,
            },
            Event::App(AppEvent::ClipboardPasted(text)) => Message::VerifyClipboardLoaded(text),
            Event::App(AppEvent::VerificationApplied { tab_id, summary }) => {
                Message::VerificationApplied { tab_id, summary }
            }
            Event::App(AppEvent::StatusNote(note)) => Message::StatusNote(note),
        };

        if let Some(cmd) = update(&mut state, msg) {
            spawn_command(
                cmd,
                &client,
                &storage_paths,
                external_opener.as_deref(),
                events.sender(),
                &mut inflight,
            );
        }
    }

    for (_, handle) in inflight.drain() {
        handle.abort();
    }

    if restore_session {
        let snap = state.to_session_snapshot();
        if let Err(err) = snap
            .save_to_file_encrypted(&storage_paths.session, storage_paths.passphrase.as_deref())
        {
            warn!(error = %err, "failed to save session snapshot");
        }
    }

    Ok(())
}

fn spawn_command(
    cmd: Command,
    client: &HttpClient,
    storage_paths: &StoragePaths,
    external_opener: Option<&str>,
    tx: tokio::sync::mpsc::UnboundedSender<Event>,
    inflight: &mut HashMap<u64, JoinHandle<()>>,
) {
    match cmd {
        Command::Fetch {
            tab_id,
            request_id,
            url,
            cache_policy,
        } => {
            if let Some(prev) = inflight.remove(&tab_id) {
                prev.abort();
            }
            let client = client.clone();
            let target = url.to_string();
            info!(tab_id, request_id, url = %url, policy = ?cache_policy, "starting background fetch");

            let handle = tokio::spawn(async move {
                let app_event = match client.load_document_with_policy(&url, cache_policy).await {
                    Ok(res) => AppEvent::PageLoaded {
                        tab_id,
                        request_id,
                        document: Box::new(res.document),
                        from_cache: res.from_cache,
                        revalidated: res.revalidated,
                        challenge: res.challenge,
                    },
                    Err(err) => AppEvent::LoadFailed {
                        tab_id,
                        request_id,
                        target,
                        error: err.to_string(),
                    },
                };
                let _ = tx.send(Event::App(app_event));
            });
            inflight.insert(tab_id, handle);
        }
        Command::SubmitForm {
            tab_id,
            request_id,
            submission,
        } => {
            if let Some(prev) = inflight.remove(&tab_id) {
                prev.abort();
            }
            let client = client.clone();
            let target = submission.url.to_string();
            info!(
                tab_id,
                request_id,
                url = %submission.url,
                method = submission.method.as_str(),
                "submitting form"
            );

            let handle = tokio::spawn(async move {
                let app_event = match client.submit_form(&submission).await {
                    Ok(res) => AppEvent::PageLoaded {
                        tab_id,
                        request_id,
                        document: Box::new(res.document),
                        from_cache: res.from_cache,
                        revalidated: res.revalidated,
                        challenge: res.challenge,
                    },
                    Err(err) => AppEvent::LoadFailed {
                        tab_id,
                        request_id,
                        target,
                        error: err.to_string(),
                    },
                };
                let _ = tx.send(Event::App(app_event));
            });
            inflight.insert(tab_id, handle);
        }
        Command::AbortTabFetch { tab_id } => {
            if let Some(handle) = inflight.remove(&tab_id) {
                handle.abort();
            }
        }
        Command::ClearCache => {
            let removed = client.clear_cache();
            let stats = client.cache_stats();
            let _ = tx.send(Event::App(AppEvent::StatusNote(format!(
                "Cleared {removed} cached pages (hits: {}, 304s: {})",
                stats.hits, stats.revalidations
            ))));
        }
        Command::ClearCookies => {
            let removed = client.clear_cookies();
            let _ = tx.send(Event::App(AppEvent::StatusNote(format!(
                "Cleared {removed} session cookies"
            ))));
        }
        Command::PersistBookmarks(store) => {
            let path = storage_paths.bookmarks.clone();
            let pass = storage_paths.passphrase.clone();
            tokio::task::spawn_blocking(move || {
                if let Err(err) = store.save_to_file_encrypted(&path, pass.as_deref()) {
                    warn!(error = %err, path = %path.display(), "failed to save bookmarks");
                    let _ = tx.send(Event::App(AppEvent::StatusNote(format!(
                        "Bookmark save failed: {err}"
                    ))));
                }
            });
        }
        Command::PersistHistory(store) => {
            let path = storage_paths.history.clone();
            let pass = storage_paths.passphrase.clone();
            tokio::task::spawn_blocking(move || {
                if let Err(err) = store.save_to_file_encrypted(&path, pass.as_deref()) {
                    warn!(error = %err, path = %path.display(), "failed to save global history");
                }
            });
        }
        Command::ExportDocument { format, document } => {
            let out_dir = storage_paths.downloads.clone();
            tokio::task::spawn_blocking(move || {
                let stem = sanitize_filename(&document.title, 64);
                let filename = format!("{stem}.{}", format.extension());
                let dest = unique_output_path(&out_dir, &filename);
                let content = export_document(&document, format);
                let note = match write_export_file(&dest, &content) {
                    Ok(()) => format!("Saved {}", dest.display()),
                    Err(err) => format!("Export failed: {err}"),
                };
                let _ = tx.send(Event::App(AppEvent::StatusNote(note)));
            });
        }
        Command::DownloadUrl { url } => {
            let client = client.clone();
            let out_dir = storage_paths.downloads.clone();
            tokio::spawn(async move {
                let note = match client.download_to_dir(&url, &out_dir).await {
                    Ok((path, bytes)) => {
                        let kb = (bytes as f64) / 1024.0;
                        format!("Downloaded {} ({kb:.1} KiB)", path.display())
                    }
                    Err(err) => format!("Download failed: {err}"),
                };
                let _ = tx.send(Event::App(AppEvent::StatusNote(note)));
            });
        }
        Command::CopyToClipboard { text, label } => {
            tokio::task::spawn_blocking(move || {
                let note = match external::copy_to_clipboard(&text) {
                    Ok(tool) => format!("{label} copied via {tool}"),
                    Err(err) => format!("Clipboard error: {err}"),
                };
                let _ = tx.send(Event::App(AppEvent::StatusNote(note)));
            });
        }
        Command::PasteClipboard => {
            tokio::task::spawn_blocking(move || match external::paste_from_clipboard() {
                Ok(text) => {
                    let _ = tx.send(Event::App(AppEvent::ClipboardPasted(text)));
                }
                Err(err) => {
                    let _ = tx.send(Event::App(AppEvent::StatusNote(format!(
                        "Clipboard error: {err}"
                    ))));
                }
            });
        }
        Command::SolveWithCdp {
            tab_id,
            request_id,
            url,
            visible,
        } => {
            if let Some(old) = inflight.remove(&tab_id) {
                old.abort();
            }
            let client = client.clone();
            let target_str = url.to_string();
            info!(tab_id, request_id, url = %url, visible, "starting CDP verification");
            let handle = tokio::spawn(async move {
                match client.solve_with_cdp(&url, Some(visible)).await {
                    Ok((res, summary)) => {
                        let _ = tx.send(Event::App(AppEvent::PageLoaded {
                            tab_id,
                            request_id,
                            document: Box::new(res.document),
                            from_cache: false,
                            revalidated: false,
                            challenge: None,
                        }));
                        let _ = tx.send(Event::App(AppEvent::StatusNote(summary)));
                    }
                    Err(err) => {
                        let _ = tx.send(Event::App(AppEvent::LoadFailed {
                            tab_id,
                            request_id,
                            target: target_str,
                            error: format!("CDP verification failed: {err}"),
                        }));
                    }
                }
            });
            inflight.insert(tab_id, handle);
        }
        Command::StopCdp => {
            let client = client.clone();
            tokio::spawn(async move {
                let stopped = client.shutdown_cdp().await;
                let msg = if stopped {
                    "Stopped persistent Chromium CDP background process".to_string()
                } else {
                    "No persistent Chromium CDP process is currently running".to_string()
                };
                let _ = tx.send(Event::App(AppEvent::StatusNote(msg)));
            });
        }
        Command::ToggleHttpsOnly => {
            let enabled = client.toggle_https_only();
            let state_label = if enabled { "ON" } else { "OFF" };
            let _ = tx.send(Event::App(AppEvent::StatusNote(format!(
                "HTTPS-Only upgrade: {state_label}"
            ))));
        }
        Command::ToggleBlocker => {
            let enabled = client.toggle_tracker_blocker();
            let state_label = if enabled { "ON" } else { "OFF" };
            let _ = tx.send(Event::App(AppEvent::StatusNote(format!(
                "Tracker & ad blocker: {state_label}"
            ))));
        }
        Command::ShowPrivacyStatus => {
            let p = client.privacy_snapshot();
            let proxy = client.proxy_url().unwrap_or("direct");
            let msg = format!(
                "Privacy: blocker={} | https-only={} | strip-referer={} | proxy={proxy}",
                if p.blocker_enabled { "ON" } else { "OFF" },
                if p.https_only { "ON" } else { "OFF" },
                if p.strip_referer { "ON" } else { "OFF" },
            );
            let _ = tx.send(Event::App(AppEvent::StatusNote(msg)));
        }
        Command::ToggleImages {
            tab_id,
            request_id,
            mut document,
        } => {
            let enabled = client.toggle_images();
            let proto = client.image_protocol().resolve();
            if enabled {
                let client = client.clone();
                tokio::spawn(async move {
                    let count = client.fetch_document_images(&mut document).await;
                    if count > 0 {
                        let _ = tx.send(Event::App(AppEvent::PageLoaded {
                            tab_id,
                            request_id,
                            document,
                            from_cache: true,
                            revalidated: false,
                            challenge: None,
                        }));
                    }
                    let _ = tx.send(Event::App(AppEvent::StatusNote(format!(
                        "Inline images: ON ({}, loaded {count} image(s))",
                        proto.name()
                    ))));
                });
            } else {
                let _ = tx.send(Event::App(AppEvent::StatusNote(
                    "Inline images: OFF".to_string(),
                )));
            }
        }
        Command::SetImageProtocol(proto) => {
            client.set_image_protocol(proto);
            let resolved = proto.resolve();
            let _ = tx.send(Event::App(AppEvent::StatusNote(format!(
                "Image protocol set to '{}' (resolved: {})",
                proto.name(),
                resolved.name()
            ))));
        }
        Command::PipeDocument {
            tab_id,
            request_id,
            cmd_line,
            stdin_text,
        } => {
            tokio::task::spawn_blocking(move || {
                match external::pipe_text_to_command(&cmd_line, &stdin_text) {
                    Ok(stdout) => {
                        let mut doc = Document::from_plain_text(None, &stdout);
                        doc.title = format!("Pipe: {cmd_line}");
                        let _ = tx.send(Event::App(AppEvent::PageLoaded {
                            tab_id,
                            request_id,
                            document: Box::new(doc),
                            from_cache: false,
                            revalidated: false,
                            challenge: None,
                        }));
                    }
                    Err(err) => {
                        let _ = tx.send(Event::App(AppEvent::LoadFailed {
                            tab_id,
                            request_id,
                            target: format!("pipe:{cmd_line}"),
                            error: err,
                        }));
                    }
                }
            });
        }
        Command::SaveOffline { document } => {
            let saved_dir = storage_paths.saved_dir.clone();
            let pass = storage_paths.passphrase.clone();
            tokio::task::spawn_blocking(move || {
                let mut archive =
                    SavedArchive::load_from_dir(&saved_dir, pass.as_deref()).unwrap_or_default();
                let note = match archive.save_document(&saved_dir, &document, pass.as_deref()) {
                    Ok(entry) => format!("Archived '{}' offline (open about:saved)", entry.title),
                    Err(err) => format!("Offline archive failed: {err}"),
                };
                let _ = tx.send(Event::App(AppEvent::StatusNote(note)));
            });
        }
        Command::OpenSavedArchive { tab_id, request_id } => {
            let saved_dir = storage_paths.saved_dir.clone();
            let pass = storage_paths.passphrase.clone();
            tokio::task::spawn_blocking(move || {
                let archive =
                    SavedArchive::load_from_dir(&saved_dir, pass.as_deref()).unwrap_or_default();
                let doc = archive.to_document(&saved_dir);
                let _ = tx.send(Event::App(AppEvent::PageLoaded {
                    tab_id,
                    request_id,
                    document: Box::new(doc),
                    from_cache: true,
                    revalidated: false,
                    challenge: None,
                }));
            });
        }
        Command::ApplyVerification {
            tab_id,
            url,
            raw_input,
        } => {
            let client = client.clone();
            tokio::task::spawn_blocking(move || {
                let event = if let Some(path_str) = raw_input.strip_prefix('@') {
                    let path = PathBuf::from(path_str.trim());
                    match client.import_netscape_cookies(&path) {
                        Ok(count) => AppEvent::VerificationApplied {
                            tab_id,
                            summary: format!(
                                "Imported {count} cookie(s) from {} — reloading",
                                path.display()
                            ),
                        },
                        Err(err) => AppEvent::StatusNote(format!("Cookie import error: {err}")),
                    }
                } else {
                    match parse_verification_input(&raw_input)
                        .and_then(|payload| client.apply_verification(&url, &payload))
                    {
                        Ok(summary) => {
                            let ua_note = if summary.user_agent_updated {
                                " + matched User-Agent"
                            } else {
                                ""
                            };
                            AppEvent::VerificationApplied {
                                tab_id,
                                summary: format!(
                                    "Verified {} ({} cookie(s){ua_note}) — reloading",
                                    summary.host, summary.cookies_imported
                                ),
                            }
                        }
                        Err(err) => AppEvent::StatusNote(format!("Verification error: {err}")),
                    }
                };
                let _ = tx.send(Event::App(event));
            });
        }
        Command::OpenExternal { url } => {
            let custom = external_opener.map(str::to_string);
            tokio::task::spawn_blocking(move || {
                let note = match external::open_external(&url, custom.as_deref()) {
                    Ok(()) => format!("Opened externally: {url}"),
                    Err(err) => err,
                };
                let _ = tx.send(Event::App(AppEvent::StatusNote(note)));
            });
        }
    }
}
