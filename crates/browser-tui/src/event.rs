use std::time::Duration;

use browser_core::{ChallengeInfo, Document};
use crossterm::event::{Event as CrosstermEvent, EventStream, KeyEvent, KeyEventKind, MouseEvent};
use futures::StreamExt;
use tokio::{sync::mpsc, task::JoinHandle};

/// Background application events delivered from async workers back to the TEA loop.
#[derive(Debug)]
pub enum AppEvent {
    PageLoaded {
        tab_id: u64,
        request_id: u64,
        document: Box<Document>,
        from_cache: bool,
        revalidated: bool,
        challenge: Option<ChallengeInfo>,
    },
    LoadFailed {
        tab_id: u64,
        request_id: u64,
        target: String,
        error: String,
    },
    ClipboardPasted(String),
    VerificationApplied {
        tab_id: u64,
        summary: String,
    },
    StatusNote(String),
}

#[derive(Debug)]
pub enum Event {
    Key(KeyEvent),
    Mouse(MouseEvent),
    Resize(u16, u16),
    Tick,
    App(AppEvent),
}

pub struct EventLoop {
    tx: mpsc::UnboundedSender<Event>,
    rx: mpsc::UnboundedReceiver<Event>,
    task: JoinHandle<()>,
}

impl EventLoop {
    pub fn new(tick_rate: Duration) -> Self {
        let (tx, rx) = mpsc::unbounded_channel();
        let input_tx = tx.clone();

        let task = tokio::spawn(async move {
            let mut reader = EventStream::new();
            let mut ticker = tokio::time::interval(tick_rate);

            loop {
                tokio::select! {
                    _ = ticker.tick() => {
                        if input_tx.send(Event::Tick).is_err() {
                            break;
                        }
                    }
                    maybe_event = reader.next() => {
                        match maybe_event {
                            Some(Ok(CrosstermEvent::Key(key)))
                                if key.kind == KeyEventKind::Press =>
                            {
                                if input_tx.send(Event::Key(key)).is_err() {
                                    break;
                                }
                            }
                            Some(Ok(CrosstermEvent::Mouse(mouse))) => {
                                if input_tx.send(Event::Mouse(mouse)).is_err() {
                                    break;
                                }
                            }
                            Some(Ok(CrosstermEvent::Resize(w, h))) => {
                                if input_tx.send(Event::Resize(w, h)).is_err() {
                                    break;
                                }
                            }
                            Some(Err(_)) | None => break,
                            _ => {}
                        }
                    }
                }
            }
        });

        Self { tx, rx, task }
    }

    pub fn sender(&self) -> mpsc::UnboundedSender<Event> {
        self.tx.clone()
    }

    pub async fn next(&mut self) -> Option<Event> {
        self.rx.recv().await
    }
}

impl Drop for EventLoop {
    fn drop(&mut self) {
        self.task.abort();
    }
}
