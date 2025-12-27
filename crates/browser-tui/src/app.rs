use browser_core::{Document, normalize_target};
use browser_widgets::{AddressBar, DocumentLayout, DocumentView, LayoutCache, StatusBar};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::{
    Frame,
    layout::{Constraint, Direction, Layout},
};
use url::Url;

const HORIZONTAL_STEP: usize = 4;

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
    ScrollLeft(usize),
    ScrollRight(usize),
    ScrollHorizontalReset,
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
    pub doc_version: u64,
    pub layout_cache: LayoutCache,
    pub scroll_y: usize,
    pub scroll_x: usize,
    pub viewport_width: u16,
    pub viewport_height: u16,
    pub status_message: String,
    pub loading: bool,
    pub spinner_frame: usize,
    pub active_request_id: u64,
    pub pending_key: Option<char>,
    pub should_quit: bool,
}

impl AppState {
    pub fn new(terminal_width: u16, terminal_height: u16) -> Self {
        let (viewport_width, viewport_height) = compute_viewport_inner(terminal_width, terminal_height);
        let document = Document::welcome();
        let layout_cache = LayoutCache::new(1, viewport_width, &document);

        Self {
            mode: Mode::Normal,
            address: "about:start".to_string(),
            current_url: None,
            document,
            doc_version: 1,
            layout_cache,
            scroll_y: 0,
            scroll_x: 0,
            viewport_width,
            viewport_height,
            status_message: "Ready".to_string(),
            loading: false,
            spinner_frame: 0,
            active_request_id: 0,
            pending_key: None,
            should_quit: false,
        }
    }

    pub fn layout(&mut self) -> &DocumentLayout {
        self.layout_cache
            .get_or_update(self.doc_version, self.viewport_width, &self.document)
    }

    pub fn current_layout(&self) -> &DocumentLayout {
        self.layout_cache.current()
    }

    fn max_scroll_y(&mut self) -> usize {
        let h = self.viewport_height;
        self.layout().max_scroll_y(h)
    }

    fn max_scroll_x(&mut self) -> usize {
        let w = self.viewport_width;
        self.layout().max_scroll_x(w)
    }

    fn half_page(&self) -> usize {
        (self.viewport_height / 2).max(1) as usize
    }

    fn full_page(&self) -> usize {
        self.viewport_height.saturating_sub(1).max(1) as usize
    }

    fn set_document(&mut self, document: Document) {
        self.document = document;
        self.doc_version = self.doc_version.wrapping_add(1);
        self.scroll_y = 0;
        self.scroll_x = 0;
        let _ = self.layout();
    }

    fn start_fetch(&mut self, url: Url) -> Command {
        self.active_request_id = self.active_request_id.wrapping_add(1);
        let request_id = self.active_request_id;
        self.address = url.to_string();
        self.current_url = Some(url.clone());
        self.loading = true;
        self.spinner_frame = 0;
        self.status_message = format!("Fetching {url}...");
        Command::Fetch { request_id, url }
    }
}

pub fn compute_viewport_inner(terminal_width: u16, terminal_height: u16) -> (u16, u16) {
    // Vertical layout: 3 (address bar) + remaining (viewport with 2 border rows) + 1 (status bar)
    let inner_w = terminal_width.saturating_sub(2).max(1);
    let inner_h = terminal_height.saturating_sub(6).max(1);
    (inner_w, inner_h)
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
        KeyCode::PageDown | KeyCode::Char(' ') => Message::ScrollDown(state.full_page()),
        KeyCode::PageUp => Message::ScrollUp(state.full_page()),
        KeyCode::Char('g') => Message::PrefixKey('g'),
        KeyCode::Home => Message::ScrollTop,
        KeyCode::Char('G') | KeyCode::End => Message::ScrollBottom,
        KeyCode::Char('h') | KeyCode::Left => Message::ScrollLeft(HORIZONTAL_STEP),
        KeyCode::Char('l') | KeyCode::Right => Message::ScrollRight(HORIZONTAL_STEP),
        KeyCode::Char('0') => Message::ScrollHorizontalReset,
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
            let max_y = state.max_scroll_y();
            state.scroll_y = state.scroll_y.saturating_add(lines).min(max_y);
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
            state.scroll_y = state.max_scroll_y();
            None
        }
        Message::ScrollLeft(cols) => {
            state.scroll_x = state.scroll_x.saturating_sub(cols);
            None
        }
        Message::ScrollRight(cols) => {
            let max_x = state.max_scroll_x();
            state.scroll_x = state.scroll_x.saturating_add(cols).min(max_x);
            None
        }
        Message::ScrollHorizontalReset => {
            state.scroll_x = 0;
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
                state.set_document(Document::error_page(&raw, &err.to_string()));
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
            let headings = document.headings.len();
            let blocks = document.blocks.len();
            state.set_document(*document);
            let rows = state.current_layout().line_count();
            state.status_message = format!("Loaded ({blocks} blocks, {rows} lines, {headings} headings)");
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
            state.set_document(Document::error_page(&target, &error));
            None
        }
        Message::PrefixKey(c) => {
            state.pending_key = Some(c);
            None
        }
        Message::Resize(w, h) => {
            let (inner_w, inner_h) = compute_viewport_inner(w, h);
            state.viewport_width = inner_w;
            state.viewport_height = inner_h;
            let max_y = state.max_scroll_y();
            let max_x = state.max_scroll_x();
            state.scroll_y = state.scroll_y.min(max_y);
            state.scroll_x = state.scroll_x.min(max_x);
            None
        }
        Message::Tick => {
            if state.loading {
                state.spinner_frame = state.spinner_frame.wrapping_add(1);
            }
            None
        }
        Message::Noop => None,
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

    let layout = state.current_layout();
    let max_scroll_y = layout.max_scroll_y(state.viewport_height);

    frame.render_widget(
        AddressBar::new(&state.address)
            .loading(state.loading)
            .spinner_frame(state.spinner_frame),
        chunks[0],
    );
    frame.render_widget(
        DocumentView::new(layout, &state.document.title).scroll(state.scroll_y, state.scroll_x),
        chunks[1],
    );
    frame.render_widget(
        StatusBar::new(state.mode.label(), &state.status_message)
            .scroll(state.scroll_y, max_scroll_y, state.scroll_x)
            .link_count(state.document.links.len())
            .loading(state.loading, state.spinner_frame),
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
    fn gg_sequence_scrolls_to_top_and_clamps_bottom() {
        let mut state = AppState::new(40, 12);
        update(&mut state, Message::ScrollBottom);
        let bottom = state.scroll_y;
        assert!(bottom > 0);

        update(&mut state, Message::ScrollDown(999));
        assert_eq!(state.scroll_y, bottom);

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
    fn horizontal_pan_clamps_and_resets_cleanly() {
        let mut state = AppState::new(30, 20);
        assert_eq!(state.scroll_x, 0);

        update(&mut state, Message::ScrollRight(10));
        assert!(state.scroll_x > 0);

        update(&mut state, Message::ScrollRight(10_000));
        let max_x = state.max_scroll_x();
        assert_eq!(state.scroll_x, max_x);

        update(&mut state, Message::ScrollHorizontalReset);
        assert_eq!(state.scroll_x, 0);
    }

    #[test]
    fn resize_recomputes_layout_and_clamps_scroll() {
        let mut state = AppState::new(40, 12);
        let initial_recomps = state.layout_cache.recomputations();
        update(&mut state, Message::ScrollBottom);

        update(&mut state, Message::Resize(100, 40));
        assert_eq!(state.layout_cache.recomputations(), initial_recomps + 1);
        assert!(state.scroll_y <= state.max_scroll_y());
    }

    #[test]
    fn spinner_ticks_only_while_loading() {
        let mut state = AppState::new(80, 24);
        update(&mut state, Message::Tick);
        assert_eq!(state.spinner_frame, 0);

        let _ = update(&mut state, Message::Navigate("https://example.com".into()));
        assert!(state.loading);
        update(&mut state, Message::Tick);
        assert_eq!(state.spinner_frame, 1);
    }

    #[test]
    fn discards_stale_page_loaded_events() {
        let mut state = AppState::new(80, 24);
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
