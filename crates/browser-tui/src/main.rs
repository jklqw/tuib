mod app;
mod cli;
mod event;
mod external;
mod logging;
mod terminal;

use std::{io, process::ExitCode, time::Duration};

use browser_core::{Document, HttpClient, HttpConfig, normalize_target};
use browser_widgets::DocumentLayout;
use clap::Parser;
use tokio::task::JoinHandle;
use tracing::{error, info};

use crate::{
    app::{AppState, Command, Message, map_key, update, view},
    cli::Cli,
    event::{AppEvent, Event, EventLoop},
    terminal::TerminalGuard,
};

#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();

    let http_config = HttpConfig {
        request_timeout: Duration::from_secs(cli.timeout_secs),
        max_response_bytes: cli.max_bytes,
        ..Default::default()
    };

    let client = match HttpClient::new(http_config) {
        Ok(c) => c,
        Err(err) => {
            eprintln!("failed to initialize HTTP client: {err}");
            return ExitCode::FAILURE;
        }
    };

    if cli.dump {
        return run_dump(&client, cli.target).await;
    }

    if let Some(width) = cli.dump_layout {
        return run_dump_layout(&client, cli.target, width).await;
    }

    if let Err(err) = logging::init(cli.log_file) {
        eprintln!("failed to initialize logger: {err}");
        return ExitCode::FAILURE;
    }

    info!(target = ?cli.target, "starting tui-browser");
    match run_tui(client, cli.target, cli.search_engine).await {
        Ok(()) => {
            info!("exiting cleanly");
            ExitCode::SUCCESS
        }
        Err(err) => {
            error!(error = %err, "fatal TUI error");
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
    }
}

async fn run_dump(client: &HttpClient, target: Option<String>) -> ExitCode {
    let doc = match load_target_or_welcome(client, target).await {
        Ok(d) => d,
        Err(msg) => {
            eprintln!("error: {msg}");
            return ExitCode::FAILURE;
        }
    };
    print!("{}", doc.debug_summary());
    ExitCode::SUCCESS
}

async fn run_dump_layout(client: &HttpClient, target: Option<String>, width: u16) -> ExitCode {
    let doc = match load_target_or_welcome(client, target).await {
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

async fn load_target_or_welcome(
    client: &HttpClient,
    target: Option<String>,
) -> Result<Document, String> {
    let Some(raw) = target else {
        return Ok(Document::welcome());
    };
    let url = normalize_target(&raw).map_err(|e| e.to_string())?;
    client
        .load_document(&url)
        .await
        .map_err(|e| e.to_string())
}

async fn run_tui(
    client: HttpClient,
    initial_target: Option<String>,
    search_engine: String,
) -> io::Result<()> {
    let mut terminal = TerminalGuard::enter();
    let initial_size = terminal.size()?;
    let mut state = AppState::with_search_engine(
        initial_size.width,
        initial_size.height,
        search_engine,
    );
    let mut events = EventLoop::new(Duration::from_millis(100));
    let mut inflight: Option<JoinHandle<()>> = None;

    if let Some(target) = initial_target
        && let Some(cmd) = update(&mut state, Message::Navigate(target))
    {
        spawn_command(cmd, &client, events.sender(), &mut inflight);
    }

    while !state.should_quit {
        terminal.draw(|frame| view(frame, &state))?;

        let Some(event) = events.next().await else {
            break;
        };

        let msg = match event {
            Event::Key(key) => map_key(&state, key),
            Event::Resize(w, h) => Message::Resize(w, h),
            Event::Tick => Message::Tick,
            Event::App(AppEvent::PageLoaded {
                request_id,
                document,
            }) => Message::PageLoaded {
                request_id,
                document,
            },
            Event::App(AppEvent::LoadFailed {
                request_id,
                target,
                error,
            }) => Message::LoadFailed {
                request_id,
                target,
                error,
            },
            Event::App(AppEvent::StatusNote(note)) => Message::StatusNote(note),
        };

        if let Some(cmd) = update(&mut state, msg) {
            spawn_command(cmd, &client, events.sender(), &mut inflight);
        }
    }

    if let Some(handle) = inflight {
        handle.abort();
    }
    Ok(())
}

fn spawn_command(
    cmd: Command,
    client: &HttpClient,
    tx: tokio::sync::mpsc::UnboundedSender<Event>,
    inflight: &mut Option<JoinHandle<()>>,
) {
    match cmd {
        Command::Fetch { request_id, url } => {
            if let Some(prev) = inflight.take() {
                prev.abort();
            }
            let client = client.clone();
            let target = url.to_string();
            info!(request_id, url = %url, "starting background fetch");

            *inflight = Some(tokio::spawn(async move {
                let app_event = match client.load_document(&url).await {
                    Ok(doc) => AppEvent::PageLoaded {
                        request_id,
                        document: Box::new(doc),
                    },
                    Err(err) => AppEvent::LoadFailed {
                        request_id,
                        target,
                        error: err.to_string(),
                    },
                };
                let _ = tx.send(Event::App(app_event));
            }));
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
        Command::OpenExternal { url } => {
            tokio::task::spawn_blocking(move || {
                let note = match external::open_external(&url) {
                    Ok(()) => format!("Opened externally: {url}"),
                    Err(err) => err,
                };
                let _ = tx.send(Event::App(AppEvent::StatusNote(note)));
            });
        }
    }
}
