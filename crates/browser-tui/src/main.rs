mod app;
mod cli;
mod event;
mod logging;
mod terminal;

use std::{io, time::Duration};

use clap::Parser;
use tracing::info;

use crate::{
    app::{AppState, Message, map_key, update, view},
    cli::Cli,
    event::{AppEvent, Event, EventLoop},
    terminal::TerminalGuard,
};

#[tokio::main]
async fn main() -> io::Result<()> {
    let cli = Cli::parse();
    logging::init(cli.log_file)?;
    info!(target = ?cli.target, "starting tui-browser");

    let mut terminal = TerminalGuard::enter();
    let initial_height = terminal.size()?.height;
    let mut state = AppState::new(cli.target, initial_height);
    let mut events = EventLoop::new(Duration::from_millis(250));

    while !state.should_quit {
        terminal.draw(|frame| view(frame, &state))?;

        let Some(event) = events.next().await else {
            break;
        };

        let msg = match event {
            Event::Key(key) => map_key(&state, key),
            Event::Resize(w, h) => Message::Resize(w, h),
            Event::Tick => Message::Tick,
            Event::App(AppEvent::StatusNote(note)) => Message::StatusNote(note),
        };

        update(&mut state, msg);
    }

    info!("exiting cleanly");
    Ok(())
}
