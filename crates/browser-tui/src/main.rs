mod app;
mod cli;
mod event;
mod logging;
mod terminal;

use std::{io, process::ExitCode, time::Duration};

use browser_core::{HttpClient, HttpConfig, normalize_target};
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

    if let Err(err) = logging::init(cli.log_file) {
        eprintln!("failed to initialize logger: {err}");
        return ExitCode::FAILURE;
    }

    info!(target = ?cli.target, "starting tui-browser");
    match run_tui(client, cli.target).await {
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
    let Some(raw) = target else {
        eprintln!("--dump requires a URL or local file path");
        return ExitCode::FAILURE;
    };

    let url = match normalize_target(&raw) {
        Ok(u) => u,
        Err(err) => {
            eprintln!("error: {err}");
            return ExitCode::FAILURE;
        }
    };

    match client.load_document(&url).await {
        Ok(doc) => {
            print!("{}", doc.debug_summary());
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
    }
}

async fn run_tui(client: HttpClient, initial_target: Option<String>) -> io::Result<()> {
    let mut terminal = TerminalGuard::enter();
    let initial_height = terminal.size()?.height;
    let mut state = AppState::new(initial_height);
    let mut events = EventLoop::new(Duration::from_millis(250));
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
    }
}
