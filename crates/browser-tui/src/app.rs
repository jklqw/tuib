use browser_core::{Document, normalize_target};
use browser_widgets::{AddressBar, StatusBar, Viewport};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::{
    Frame,
    layout::{Constraint, Direction, Layout},
};
use url::Url;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Normal,
}

impl Mode {
    pub fn label(self) -> &'static str {
        match self {
            Mode::Normal => "NORMAL",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Fetch { request_id: u64, url: Url },
}

#[derive(Debug)]
pub enum Message {
    Quit,
    ScrollDown(usize),
    ScrollUp(usize),
    ScrollTop,
    ScrollBottom,
    Reload,
    Navigate(String),
    PageLoaded {
        request_id: u64,
        document: Box<Document>,
    },
    LoadFailed {
        request_id: u64,
        target: String,
        error: String,
    },
    PrefixKey(char),
    Resize(u16, u16),
    Tick,
    Noop,
}

#[derive(Debug)]
pub struct AppState {
    pub mode: Mode,
    pub address: String,
    pub current_url: Option<Url>,
    pub document: Document,
    pub scroll_y: usize,
    pub viewport_height: u16,
    pub status_message: String,
    pub loading: bool,
    pub active_request_id: u64,
    pub pending_key: Option<char>,
    pub should_quit: bool,
}

impl AppState {
    pub fn new(terminal_height: u16) -> Self {
        Self {
            mode: Mode::Normal,
            address: "about:start".to_string(),
            current_url: None,
            document: Document::welcome(),
            scroll_y: 0,
            viewport_height: terminal_height.saturating_sub(4).max(1),
            status_message: "Ready".to_string(),
            loading: false,
            active_request_id: 0,
            pending_key: None,
            should_quit: false,
        }
    }

    fn max_scroll(&self) -> usize {
        let total_lines = Viewport::render_lines(&self.document).len();
        total_lines.saturating_sub(self.viewport_height.saturating_sub(2) as usize)
    }

    fn half_page(&self) -> usize {
        (self.viewport_height / 2).max(1) as usize
    }

    fn start_fetch(&mut self, url: Url) -> Command {
        self.active_request_id = self.active_request_id.wrapping_add(1);
        let request_id = self.active_request_id;
        self.address = url.to_string();
        self.current_url = Some(url.clone());
        self.loading = true;
        self.status_message = format!("Fetching {url}...");
        Command::Fetch { request_id, url }
    }
}

pub fn map_key(state: &AppState, key: KeyEvent) -> Message {
    if key.modifiers.contains(KeyModifiers::CONTROL) {
        return match key.code {
            KeyCode::Char('c') => Message::Quit,
            KeyCode::Char('d') => Message::ScrollDown(state.half_page()),
            KeyCode::Char('u') => Message::ScrollUp(state.half_page()),
            _ => Message::Noop,
        };
    }

    if state.pending_key == Some('g') {
        return match key.code {
            KeyCode::Char('g') => Message::ScrollTop,
            _ => Message::Noop,
        };
    }

    match key.code {
        KeyCode::Char('q') => Message::Quit,
        KeyCode::Char('j') | KeyCode::Down => Message::ScrollDown(1),
        KeyCode::Char('k') | KeyCode::Up => Message::ScrollUp(1),
        KeyCode::PageDown => Message::ScrollDown(state.viewport_height as usize),
        KeyCode::PageUp => Message::ScrollUp(state.viewport_height as usize),
        KeyCode::Char('g') => Message::PrefixKey('g'),
        KeyCode::Char('G') => Message::ScrollBottom,
        KeyCode::Char('r') => Message::Reload,
        _ => Message::Noop,
    }
}

pub fn update(state: &mut AppState, msg: Message) -> Option<Command> {
    if !matches!(msg, Message::PrefixKey(_)) {
        state.pending_key = None;
    }

    match msg {
        Message::Quit => {
            state.should_quit = true;
            None
        }
        Message::ScrollDown(lines) => {
            state.scroll_y = state.scroll_y.saturating_add(lines).min(state.max_scroll());
            None
        }
        Message::ScrollUp(lines) => {
            state.scroll_y = state.scroll_y.saturating_sub(lines);
            None
        }
        Message::ScrollTop => {
            state.scroll_y = 0;
            None
        }
        Message::ScrollBottom => {
            state.scroll_y = state.max_scroll();
            None
        }
        Message::Reload => {
            if let Some(url) = state.current_url.clone() {
                Some(state.start_fetch(url))
            } else {
                state.status_message = "Nothing to reload".to_string();
                None
            }
        }
        Message::Navigate(raw) => match normalize_target(&raw) {
            Ok(url) => Some(state.start_fetch(url)),
            Err(err) => {
                state.address = raw.clone();
                state.loading = false;
                state.status_message = err.to_string();
                state.document = Document::error_page(&raw, &err.to_string());
                state.scroll_y = 0;
                None
            }
        },
        Message::PageLoaded {
            request_id,
            document,
        } => {
            if request_id != state.active_request_id {
                return None;
            }
            if let Some(url) = &document.url {
                state.address = url.to_string();
                state.current_url = Some(url.clone());
            }
            state.status_message = format!(
                "Loaded ({} blocks, {} headings)",
                document.blocks.len(),
                document.headings.len()
            );
            state.document = *document;
            state.scroll_y = 0;
            state.loading = false;
            None
        }
        Message::LoadFailed {
            request_id,
            target,
            error,
        } => {
            if request_id != state.active_request_id {
                return None;
            }
            state.loading = false;
            state.status_message = format!("Error: {error}");
            state.document = Document::error_page(&target, &error);
            state.scroll_y = 0;
            None
        }
        Message::PrefixKey(c) => {
            state.pending_key = Some(c);
            None
        }
        Message::Resize(_, h) => {
            state.viewport_height = h.saturating_sub(4).max(1);
            state.scroll_y = state.scroll_y.min(state.max_scroll());
            None
        }
        Message::Tick | Message::Noop => None,
    }
}

pub fn view(frame: &mut Frame, state: &AppState) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),
            Constraint::Min(1),
            Constraint::Length(1),
        ])
        .split(frame.area());

    frame.render_widget(
        AddressBar::new(&state.address).loading(state.loading),
        chunks[0],
    );
    frame.render_widget(Viewport::new(&state.document, state.scroll_y), chunks[1]);
    frame.render_widget(
        StatusBar::new(
            state.mode.label(),
            &state.status_message,
            state.scroll_y,
            state.document.links.len(),
        ),
        chunks[2],
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    #[test]
    fn gg_sequence_scrolls_to_top() {
        let mut state = AppState::new(10);
        update(&mut state, Message::ScrollDown(5));
        assert!(state.scroll_y > 0);

        let first = map_key(&state, key(KeyCode::Char('g')));
        assert!(matches!(first, Message::PrefixKey('g')));
        update(&mut state, first);

        let second = map_key(&state, key(KeyCode::Char('g')));
        assert!(matches!(second, Message::ScrollTop));
        update(&mut state, second);

        assert_eq!(state.scroll_y, 0);
        assert_eq!(state.pending_key, None);
    }

    #[test]
    fn discards_stale_page_loaded_events() {
        let mut state = AppState::new(24);
        let cmd1 = update(&mut state, Message::Navigate("https://a.example".into())).unwrap();
        let cmd2 = update(&mut state, Message::Navigate("https://b.example".into())).unwrap();

        let Command::Fetch { request_id: id1, .. } = cmd1;
        let Command::Fetch { request_id: id2, .. } = cmd2;
        assert_ne!(id1, id2);

        let mut stale_doc = Document::welcome();
        stale_doc.title = "Stale".to_string();
        update(
            &mut state,
            Message::PageLoaded {
                request_id: id1,
                document: Box::new(stale_doc),
            },
        );
        assert!(state.loading);
        assert_ne!(state.document.title, "Stale");

        let mut fresh_doc = Document::welcome();
        fresh_doc.title = "Fresh".to_string();
        update(
            &mut state,
            Message::PageLoaded {
                request_id: id2,
                document: Box::new(fresh_doc),
            },
        );
        assert!(!state.loading);
        assert_eq!(state.document.title, "Fresh");
    }
}
