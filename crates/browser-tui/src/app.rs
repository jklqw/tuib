use browser_core::{Document, normalize_target};
use browser_widgets::{AddressBar, StatusBar, Viewport};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::{
    Frame,
    layout::{Constraint, Direction, Layout},
};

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
pub enum Message {
    Quit,
    ScrollDown(usize),
    ScrollUp(usize),
    ScrollTop,
    ScrollBottom,
    PrefixKey(char),
    Resize(u16, u16),
    StatusNote(String),
    Tick,
    Noop,
}

#[derive(Debug)]
pub struct AppState {
    pub mode: Mode,
    pub address: String,
    pub document: Document,
    pub scroll_y: usize,
    pub viewport_height: u16,
    pub status_message: String,
    pub pending_key: Option<char>,
    pub should_quit: bool,
}

impl AppState {
    pub fn new(initial_target: Option<String>, terminal_height: u16) -> Self {
        let (address, status_message) = match initial_target {
            Some(raw) => match normalize_target(&raw) {
                Ok(url) => (
                    url.to_string(),
                    "Target normalized — HTTP fetching lands in Phase 1".to_string(),
                ),
                Err(err) => (raw, err.to_string()),
            },
            None => ("about:start".to_string(), "Ready".to_string()),
        };

        Self {
            mode: Mode::Normal,
            address,
            document: Document::welcome(),
            scroll_y: 0,
            viewport_height: terminal_height.saturating_sub(4).max(1),
            status_message,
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
        _ => Message::Noop,
    }
}

pub fn update(state: &mut AppState, msg: Message) {
    if !matches!(msg, Message::PrefixKey(_)) {
        state.pending_key = None;
    }

    match msg {
        Message::Quit => state.should_quit = true,
        Message::ScrollDown(lines) => {
            state.scroll_y = state.scroll_y.saturating_add(lines).min(state.max_scroll());
        }
        Message::ScrollUp(lines) => {
            state.scroll_y = state.scroll_y.saturating_sub(lines);
        }
        Message::ScrollTop => state.scroll_y = 0,
        Message::ScrollBottom => state.scroll_y = state.max_scroll(),
        Message::PrefixKey(c) => state.pending_key = Some(c),
        Message::Resize(_, h) => {
            state.viewport_height = h.saturating_sub(4).max(1);
            state.scroll_y = state.scroll_y.min(state.max_scroll());
        }
        Message::StatusNote(note) => state.status_message = note,
        Message::Tick | Message::Noop => {}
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

    frame.render_widget(AddressBar::new(&state.address), chunks[0]);
    frame.render_widget(Viewport::new(&state.document, state.scroll_y), chunks[1]);
    frame.render_widget(
        StatusBar::new(state.mode.label(), &state.status_message, state.scroll_y),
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
        let mut state = AppState::new(None, 10);
        update(&mut state, Message::ScrollDown(5));
        assert!(state.scroll_y > 0);

        let first = map_key(&state, key(KeyCode::Char('g')));
        assert_eq!(first, Message::PrefixKey('g'));
        update(&mut state, first);

        let second = map_key(&state, key(KeyCode::Char('g')));
        assert_eq!(second, Message::ScrollTop);
        update(&mut state, second);

        assert_eq!(state.scroll_y, 0);
        assert_eq!(state.pending_key, None);
    }

    #[test]
    fn quit_sets_exit_flag() {
        let mut state = AppState::new(None, 24);
        update(&mut state, Message::Quit);
        assert!(state.should_quit);
    }
}
