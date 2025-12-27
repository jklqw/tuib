use browser_core::{
    DEFAULT_SEARCH_ENGINE_TEMPLATE, Document, History, is_same_document_url, resolve_address_input,
};
use browser_widgets::{
    AddressBar, DocumentLayout, DocumentView, HintMatch, LayoutCache, LinkHint, StatusBar,
    generate_visible_hints, match_hints,
};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::{
    Frame,
    layout::{Constraint, Direction, Layout},
    style::Color,
};
use url::Url;

const HORIZONTAL_STEP: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Normal,
    AddressInput,
    LinkHints,
}

impl Mode {
    pub fn label(self) -> &'static str {
        match self {
            Mode::Normal => "NORMAL",
            Mode::AddressInput => "ADDRESS",
            Mode::LinkHints => "HINTS",
        }
    }

    pub fn color(self) -> Color {
        match self {
            Mode::Normal => Color::Cyan,
            Mode::AddressInput => Color::Green,
            Mode::LinkHints => Color::Yellow,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct AddressInputState {
    pub buffer: String,
    pub cursor: usize, // char index in buffer
}

impl AddressInputState {
    pub fn open_with(&mut self, initial: &str) {
        self.buffer = initial.to_string();
        self.cursor = self.buffer.chars().count();
    }

    fn byte_index(&self) -> usize {
        self.buffer
            .char_indices()
            .nth(self.cursor)
            .map(|(idx, _)| idx)
            .unwrap_or(self.buffer.len())
    }

    pub fn insert_char(&mut self, ch: char) {
        let idx = self.byte_index();
        self.buffer.insert(idx, ch);
        self.cursor += 1;
    }

    pub fn backspace(&mut self) {
        if self.cursor == 0 {
            return;
        }
        self.cursor -= 1;
        let idx = self.byte_index();
        self.buffer.remove(idx);
    }

    pub fn delete(&mut self) {
        let len = self.buffer.chars().count();
        if self.cursor >= len {
            return;
        }
        let idx = self.byte_index();
        self.buffer.remove(idx);
    }

    pub fn move_left(&mut self) {
        self.cursor = self.cursor.saturating_sub(1);
    }

    pub fn move_right(&mut self) {
        let len = self.buffer.chars().count();
        self.cursor = (self.cursor + 1).min(len);
    }

    pub fn move_home(&mut self) {
        self.cursor = 0;
    }

    pub fn move_end(&mut self) {
        self.cursor = self.buffer.chars().count();
    }

    pub fn clear(&mut self) {
        self.buffer.clear();
        self.cursor = 0;
    }

    pub fn delete_word_backward(&mut self) {
        if self.cursor == 0 {
            return;
        }
        let chars: Vec<char> = self.buffer.chars().collect();
        let mut new_cursor = self.cursor;
        while new_cursor > 0 && chars[new_cursor - 1].is_whitespace() {
            new_cursor -= 1;
        }
        while new_cursor > 0 && !chars[new_cursor - 1].is_whitespace() {
            new_cursor -= 1;
        }
        let mut rebuilt = String::new();
        for ch in &chars[..new_cursor] {
            rebuilt.push(*ch);
        }
        for ch in &chars[self.cursor..] {
            rebuilt.push(*ch);
        }
        self.buffer = rebuilt;
        self.cursor = new_cursor;
    }
}

#[derive(Debug, Clone, Default)]
pub struct LinkHintsState {
    pub hints: Vec<LinkHint>,
    pub typed: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct PendingRestore {
    scroll_y: usize,
    scroll_x: usize,
    focused_link: Option<usize>,
    fragment: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Fetch { request_id: u64, url: Url },
    CopyToClipboard { text: String, label: String },
    OpenExternal { url: String },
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
    FocusNextLink,
    FocusPrevLink,
    FollowFocusedLink,
    ClearFocus,
    EnterLinkHints,
    HintChar(char),
    HintBackspace,
    CancelMode,
    OpenAddressBar,
    AddressChar(char),
    AddressBackspace,
    AddressDelete,
    AddressLeft,
    AddressRight,
    AddressHome,
    AddressEnd,
    AddressClear,
    AddressDeleteWord,
    AddressSubmit,
    HistoryBack,
    HistoryForward,
    CopyCurrentUrl,
    CopyFocusedLinkUrl,
    OpenExternalTarget,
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
    StatusNote(String),
    PrefixKey(char),
    Resize(u16, u16),
    Tick,
    Noop,
}

#[derive(Debug)]
pub struct AppState {
    pub mode: Mode,
    pub address: String,
    pub address_input: AddressInputState,
    pub link_hints: LinkHintsState,
    pub search_engine_template: String,
    pub current_url: Option<Url>,
    pub history: History,
    pub document: Document,
    pub doc_version: u64,
    pub layout_cache: LayoutCache,
    pub scroll_y: usize,
    pub scroll_x: usize,
    pub focused_link: Option<usize>,
    pub viewport_width: u16,
    pub viewport_height: u16,
    pub status_message: String,
    pub loading: bool,
    pub spinner_frame: usize,
    pub active_request_id: u64,
    pending_restore: Option<PendingRestore>,
    pub pending_key: Option<char>,
    pub should_quit: bool,
}

impl AppState {
    pub fn new(terminal_width: u16, terminal_height: u16) -> Self {
        Self::with_search_engine(
            terminal_width,
            terminal_height,
            DEFAULT_SEARCH_ENGINE_TEMPLATE.to_string(),
        )
    }

    pub fn with_search_engine(
        terminal_width: u16,
        terminal_height: u16,
        search_engine_template: String,
    ) -> Self {
        let (viewport_width, viewport_height) =
            compute_viewport_inner(terminal_width, terminal_height);
        let document = Document::welcome();
        let start_url = document.url.clone();
        let mut history = History::new();
        if let Some(ref url) = start_url {
            history.push(url.clone(), &document.title);
        }
        let layout_cache = LayoutCache::new(1, viewport_width, &document);

        Self {
            mode: Mode::Normal,
            address: start_url
                .as_ref()
                .map(Url::to_string)
                .unwrap_or_else(|| "about:start".to_string()),
            address_input: AddressInputState::default(),
            link_hints: LinkHintsState::default(),
            search_engine_template,
            current_url: start_url,
            history,
            document,
            doc_version: 1,
            layout_cache,
            scroll_y: 0,
            scroll_x: 0,
            focused_link: None,
            viewport_width,
            viewport_height,
            status_message: "Ready".to_string(),
            loading: false,
            spinner_frame: 0,
            active_request_id: 0,
            pending_restore: None,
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

    pub fn focused_link_href(&self) -> Option<&str> {
        let id = self.focused_link?;
        self.document.links.get(id).map(|l| l.href.as_str())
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
        self.focused_link = None;
        let _ = self.layout();
    }

    fn save_current_history_view(&mut self) {
        self.history.save_current_view(
            Some(&self.document.title),
            self.scroll_y,
            self.scroll_x,
            self.focused_link,
        );
    }

    /// Navigates to a resolved URL, handling `about:start`, same-document `#fragment`
    /// jumps (zero refetch), or spawning a background fetch.
    fn navigate_to_url(&mut self, target: Url, record_history: bool, restore: Option<PendingRestore>) -> Option<Command> {
        self.mode = Mode::Normal;
        self.link_hints.hints.clear();
        self.link_hints.typed.clear();

        if record_history {
            self.save_current_history_view();
        }

        // Same-document `#fragment` jump without re-fetching.
        if let Some(ref current) = self.current_url
            && is_same_document_url(current, &target)
            && !self.loading
        {
            if record_history {
                self.history.push(target.clone(), &self.document.title);
            }
            self.address = target.to_string();
            self.current_url = Some(target.clone());
            self.focused_link = restore.as_ref().and_then(|r| r.focused_link);

            if let Some(ref restore_state) = restore {
                let max_y = self.max_scroll_y();
                let max_x = self.max_scroll_x();
                self.scroll_y = restore_state.scroll_y.min(max_y);
                self.scroll_x = restore_state.scroll_x.min(max_x);
                self.status_message = "Restored view".to_string();
            } else if let Some(fragment) = target.fragment() {
                self.jump_to_fragment(fragment);
            } else {
                self.scroll_y = 0;
                self.scroll_x = 0;
                self.status_message = "Jumped to top".to_string();
            }
            return None;
        }

        // Built-in `about:start` page (instant, no HTTP request).
        if target.scheme() == "about" && target.path() == "start" {
            // Cancel any stale in-flight request by bumping active_request_id.
            self.active_request_id = self.active_request_id.wrapping_add(1);
            self.loading = false;
            let doc = Document::welcome();
            if record_history {
                self.history.push(target.clone(), &doc.title);
            }
            self.address = target.to_string();
            self.current_url = Some(target.clone());
            self.set_document(doc);

            if let Some(restore_state) = restore {
                let max_y = self.max_scroll_y();
                let max_x = self.max_scroll_x();
                self.scroll_y = restore_state.scroll_y.min(max_y);
                self.scroll_x = restore_state.scroll_x.min(max_x);
                self.focused_link = restore_state
                    .focused_link
                    .filter(|&id| id < self.document.links.len());
            } else if let Some(fragment) = target.fragment() {
                self.jump_to_fragment(fragment);
            } else {
                self.status_message = "Loaded Start Page".to_string();
            }
            return None;
        }

        if record_history {
            self.history.push(target.clone(), target.as_str());
        }

        let pending = restore.or_else(|| {
            target.fragment().map(|f| PendingRestore {
                scroll_y: 0,
                scroll_x: 0,
                focused_link: None,
                fragment: Some(f.to_string()),
            })
        });
        self.pending_restore = pending;

        Some(self.start_fetch(target))
    }

    fn jump_to_fragment(&mut self, fragment: &str) {
        if fragment.is_empty() {
            self.scroll_y = 0;
            self.status_message = "Jumped to top".to_string();
            return;
        }
        let max_y = self.max_scroll_y();
        if let Some(row) = self.current_layout().row_for_anchor(fragment) {
            self.scroll_y = row.min(max_y);
            self.status_message = format!("Jumped to #{fragment}");
        } else {
            self.status_message = format!("Anchor #{fragment} not found");
        }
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

    fn cycle_link(&mut self, forward: bool) {
        let total = self.document.links.len();
        if total == 0 {
            self.focused_link = None;
            self.status_message = "No links on this page".to_string();
            return;
        }

        let next_id = match self.focused_link {
            Some(cur) if forward => (cur + 1) % total,
            Some(cur) => (cur + total - 1) % total,
            None => {
                // Pick the first (or last) visible link in the current viewport first.
                let visible = self
                    .current_layout()
                    .visible_links(self.scroll_y, self.viewport_height);
                if forward {
                    visible.first().map(|l| l.link_id).unwrap_or(0)
                } else {
                    visible.last().map(|l| l.link_id).unwrap_or(total - 1)
                }
            }
        };

        self.focused_link = Some(next_id);
        self.ensure_link_visible(next_id);
    }

    fn ensure_link_visible(&mut self, link_id: usize) {
        let row = self
            .current_layout()
            .links
            .iter()
            .find(|ls| ls.link_id == link_id)
            .map(|ls| ls.row);
        let Some(row) = row else {
            return;
        };

        let vh = self.viewport_height as usize;
        let max_y = self.max_scroll_y();
        if row < self.scroll_y {
            self.scroll_y = row.min(max_y);
        } else if row >= self.scroll_y.saturating_add(vh) {
            self.scroll_y = row.saturating_add(1).saturating_sub(vh).min(max_y);
        }
    }

    fn follow_link_by_id(&mut self, link_id: usize) -> Option<Command> {
        let href = self.document.links.get(link_id)?.href.clone();
        self.navigate_to_url(href, true, None)
    }
}

pub fn compute_viewport_inner(terminal_width: u16, terminal_height: u16) -> (u16, u16) {
    let inner_w = terminal_width.saturating_sub(2).max(1);
    let inner_h = terminal_height.saturating_sub(6).max(1);
    (inner_w, inner_h)
}

pub fn map_key(state: &AppState, key: KeyEvent) -> Message {
    // Ctrl+c always exits cleanly regardless of mode.
    if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
        return Message::Quit;
    }

    match state.mode {
        Mode::AddressInput => map_address_key(key),
        Mode::LinkHints => map_hint_key(key),
        Mode::Normal => map_normal_key(state, key),
    }
}

fn map_address_key(key: KeyEvent) -> Message {
    if key.modifiers.contains(KeyModifiers::CONTROL) {
        return match key.code {
            KeyCode::Char('a') => Message::AddressHome,
            KeyCode::Char('e') => Message::AddressEnd,
            KeyCode::Char('u') => Message::AddressClear,
            KeyCode::Char('w') => Message::AddressDeleteWord,
            KeyCode::Char('l') => Message::CancelMode,
            _ => Message::Noop,
        };
    }

    match key.code {
        KeyCode::Esc => Message::CancelMode,
        KeyCode::Enter => Message::AddressSubmit,
        KeyCode::Backspace => Message::AddressBackspace,
        KeyCode::Delete => Message::AddressDelete,
        KeyCode::Left => Message::AddressLeft,
        KeyCode::Right => Message::AddressRight,
        KeyCode::Home => Message::AddressHome,
        KeyCode::End => Message::AddressEnd,
        KeyCode::Char(c) => Message::AddressChar(c),
        _ => Message::Noop,
    }
}

fn map_hint_key(key: KeyEvent) -> Message {
    match key.code {
        KeyCode::Esc => Message::CancelMode,
        KeyCode::Backspace => Message::HintBackspace,
        KeyCode::Char(c) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
            Message::HintChar(c.to_ascii_lowercase())
        }
        _ => Message::Noop,
    }
}

fn map_normal_key(state: &AppState, key: KeyEvent) -> Message {
    if key.modifiers.contains(KeyModifiers::CONTROL) {
        return match key.code {
            KeyCode::Char('d') => Message::ScrollDown(state.half_page()),
            KeyCode::Char('u') => Message::ScrollUp(state.half_page()),
            KeyCode::Char('l') => Message::OpenAddressBar,
            _ => Message::Noop,
        };
    }

    if key.modifiers.contains(KeyModifiers::ALT) {
        return match key.code {
            KeyCode::Left => Message::HistoryBack,
            KeyCode::Right => Message::HistoryForward,
            _ => Message::Noop,
        };
    }

    if state.pending_key == Some('g') {
        return match key.code {
            KeyCode::Char('g') => Message::ScrollTop,
            KeyCode::Char('x') => Message::OpenExternalTarget,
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
        KeyCode::Tab if key.modifiers.contains(KeyModifiers::SHIFT) => Message::FocusPrevLink,
        KeyCode::Tab => Message::FocusNextLink,
        KeyCode::BackTab => Message::FocusPrevLink,
        KeyCode::Enter => Message::FollowFocusedLink,
        KeyCode::Esc => Message::ClearFocus,
        KeyCode::Char('f') => Message::EnterLinkHints,
        KeyCode::Char('o') => Message::OpenAddressBar,
        KeyCode::Char('H') => Message::HistoryBack,
        KeyCode::Char('L') => Message::HistoryForward,
        KeyCode::Char('y') => Message::CopyCurrentUrl,
        KeyCode::Char('Y') => Message::CopyFocusedLinkUrl,
        KeyCode::Char('O') => Message::OpenExternalTarget,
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
        Message::FocusNextLink => {
            state.cycle_link(true);
            None
        }
        Message::FocusPrevLink => {
            state.cycle_link(false);
            None
        }
        Message::FollowFocusedLink => {
            if let Some(link_id) = state.focused_link {
                state.follow_link_by_id(link_id)
            } else {
                state.status_message = "No link focused (press Tab or f)".to_string();
                None
            }
        }
        Message::ClearFocus => {
            state.focused_link = None;
            state.status_message = "Ready".to_string();
            None
        }
        Message::EnterLinkHints => {
            let hints = generate_visible_hints(
                state.current_layout(),
                state.scroll_y,
                state.viewport_height,
            );
            if hints.is_empty() {
                state.status_message = "No visible links to hint".to_string();
                None
            } else {
                state.link_hints.hints = hints;
                state.link_hints.typed.clear();
                state.mode = Mode::LinkHints;
                None
            }
        }
        Message::HintChar(c) => {
            state.link_hints.typed.push(c);
            match match_hints(&state.link_hints.hints, &state.link_hints.typed) {
                HintMatch::Exact(link_id) => {
                    state.mode = Mode::Normal;
                    state.link_hints.hints.clear();
                    state.link_hints.typed.clear();
                    state.focused_link = Some(link_id);
                    state.follow_link_by_id(link_id)
                }
                HintMatch::Partial(_) => None,
                HintMatch::None => {
                    let typed = std::mem::take(&mut state.link_hints.typed);
                    state.link_hints.hints.clear();
                    state.mode = Mode::Normal;
                    state.status_message = format!("No hint matching '{typed}'");
                    None
                }
            }
        }
        Message::HintBackspace => {
            state.link_hints.typed.pop();
            None
        }
        Message::CancelMode => {
            state.mode = Mode::Normal;
            state.link_hints.hints.clear();
            state.link_hints.typed.clear();
            state.status_message = "Cancelled".to_string();
            None
        }
        Message::OpenAddressBar => {
            let initial = if state.address == "about:start" {
                ""
            } else {
                state.address.as_str()
            };
            state.address_input.open_with(initial);
            state.mode = Mode::AddressInput;
            None
        }
        Message::AddressChar(c) => {
            state.address_input.insert_char(c);
            None
        }
        Message::AddressBackspace => {
            state.address_input.backspace();
            None
        }
        Message::AddressDelete => {
            state.address_input.delete();
            None
        }
        Message::AddressLeft => {
            state.address_input.move_left();
            None
        }
        Message::AddressRight => {
            state.address_input.move_right();
            None
        }
        Message::AddressHome => {
            state.address_input.move_home();
            None
        }
        Message::AddressEnd => {
            state.address_input.move_end();
            None
        }
        Message::AddressClear => {
            state.address_input.clear();
            None
        }
        Message::AddressDeleteWord => {
            state.address_input.delete_word_backward();
            None
        }
        Message::AddressSubmit => {
            let raw = state.address_input.buffer.trim().to_string();
            state.mode = Mode::Normal;
            if raw.is_empty() {
                state.status_message = "Cancelled".to_string();
                return None;
            }
            update(state, Message::Navigate(raw))
        }
        Message::HistoryBack => {
            if !state.history.can_go_back() {
                state.status_message = "At start of history".to_string();
                return None;
            }
            state.save_current_history_view();
            let entry = state.history.go_back().cloned()?;
            let restore = PendingRestore {
                scroll_y: entry.scroll_y,
                scroll_x: entry.scroll_x,
                focused_link: entry.focused_link,
                fragment: None,
            };
            state.navigate_to_url(entry.url, false, Some(restore))
        }
        Message::HistoryForward => {
            if !state.history.can_go_forward() {
                state.status_message = "At end of history".to_string();
                return None;
            }
            state.save_current_history_view();
            let entry = state.history.go_forward().cloned()?;
            let restore = PendingRestore {
                scroll_y: entry.scroll_y,
                scroll_x: entry.scroll_x,
                focused_link: entry.focused_link,
                fragment: None,
            };
            state.navigate_to_url(entry.url, false, Some(restore))
        }
        Message::CopyCurrentUrl => Some(Command::CopyToClipboard {
            text: state.address.clone(),
            label: "Page URL".to_string(),
        }),
        Message::CopyFocusedLinkUrl => {
            if let Some(href) = state.focused_link_href() {
                Some(Command::CopyToClipboard {
                    text: href.to_string(),
                    label: "Link URL".to_string(),
                })
            } else {
                state.status_message = "No link focused to copy".to_string();
                None
            }
        }
        Message::OpenExternalTarget => {
            let target = state
                .focused_link_href()
                .map(str::to_string)
                .unwrap_or_else(|| state.address.clone());
            if target.starts_with("about:") {
                state.status_message = "Cannot open internal about: page externally".to_string();
                None
            } else {
                Some(Command::OpenExternal { url: target })
            }
        }
        Message::Reload => {
            if let Some(url) = state.current_url.clone() {
                if url.scheme() == "about" {
                    state.status_message = "Start Page reloaded".to_string();
                    None
                } else {
                    state.pending_restore = Some(PendingRestore {
                        scroll_y: state.scroll_y,
                        scroll_x: state.scroll_x,
                        focused_link: state.focused_link,
                        fragment: None,
                    });
                    Some(state.start_fetch(url))
                }
            } else {
                state.status_message = "Nothing to reload".to_string();
                None
            }
        }
        Message::Navigate(raw) => {
            let trimmed = raw.trim();
            if trimmed.to_ascii_lowercase().starts_with("about:start")
                && let Ok(start) = Url::parse(trimmed)
            {
                return state.navigate_to_url(start, true, None);
            }
            match resolve_address_input(&raw, &state.search_engine_template) {
                Ok(url) => state.navigate_to_url(url, true, None),
                Err(err) => {
                    state.address = raw.clone();
                    state.loading = false;
                    state.status_message = err.to_string();
                    state.set_document(Document::error_page(&raw, &err.to_string()));
                    None
                }
            }
        }
        Message::PageLoaded {
            request_id,
            document,
        } => {
            if request_id != state.active_request_id {
                return None;
            }
            let final_url = document.url.clone();
            if let Some(ref url) = final_url {
                state.address = url.to_string();
                state.current_url = Some(url.clone());
            }
            let title = document.title.clone();
            let headings = document.headings.len();
            let blocks = document.blocks.len();
            state.history.update_current_metadata(final_url.as_ref(), &title);
            state.set_document(*document);

            let rows = state.current_layout().line_count();
            state.status_message =
                format!("Loaded ({blocks} blocks, {rows} lines, {headings} headings)");

            if let Some(restore) = state.pending_restore.take() {
                if let Some(ref frag) = restore.fragment {
                    state.jump_to_fragment(frag);
                } else {
                    let max_y = state.max_scroll_y();
                    let max_x = state.max_scroll_x();
                    state.scroll_y = restore.scroll_y.min(max_y);
                    state.scroll_x = restore.scroll_x.min(max_x);
                    state.focused_link = restore
                        .focused_link
                        .filter(|&id| id < state.document.links.len());
                }
            }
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
            state.pending_restore = None;
            state.status_message = format!("Error: {error}");
            state.set_document(Document::error_page(&target, &error));
            None
        }
        Message::StatusNote(note) => {
            state.status_message = note;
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
            if state.mode == Mode::LinkHints {
                state.link_hints.hints = generate_visible_hints(
                    state.current_layout(),
                    state.scroll_y,
                    state.viewport_height,
                );
                state.link_hints.typed.clear();
            }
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

    let bar_text = if state.mode == Mode::AddressInput {
        state.address_input.buffer.as_str()
    } else {
        state.address.as_str()
    };

    let address_bar = AddressBar::new(bar_text)
        .editing(state.mode == Mode::AddressInput, state.address_input.cursor)
        .loading(state.loading)
        .spinner_frame(state.spinner_frame)
        .history(state.history.can_go_back(), state.history.can_go_forward());

    if let Some((cx, cy)) = address_bar.cursor_position(chunks[0]) {
        frame.set_cursor_position((cx, cy));
    }

    frame.render_widget(address_bar, chunks[0]);

    let hints_slice = if state.mode == Mode::LinkHints {
        state.link_hints.hints.as_slice()
    } else {
        &[]
    };

    frame.render_widget(
        DocumentView::new(layout, &state.document.title)
            .scroll(state.scroll_y, state.scroll_x)
            .focused_link(state.focused_link)
            .hints(hints_slice, &state.link_hints.typed),
        chunks[1],
    );

    let link_preview = if state.mode == Mode::Normal {
        state.focused_link_href()
    } else {
        None
    };
    let hint_input = if state.mode == Mode::LinkHints {
        Some(state.link_hints.typed.as_str())
    } else {
        None
    };

    frame.render_widget(
        StatusBar::new(state.mode.label(), &state.status_message)
            .mode_color(state.mode.color())
            .link_preview(link_preview)
            .hint_input(hint_input)
            .scroll(state.scroll_y, max_scroll_y, state.scroll_x)
            .link_count(state.document.links.len())
            .loading(state.loading, state.spinner_frame),
        chunks[2],
    );
}

#[cfg(test)]
mod tests {
    use browser_core::{Anchor, Block, InlineSpan, Link};

    use super::*;

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    fn make_linked_page(n: usize) -> Document {
        let url = Url::parse(&format!("https://site.example/page/{n}")).unwrap();
        let next_url = Url::parse(&format!("https://site.example/page/{}", n + 1)).unwrap();
        let frag_url = Url::parse(&format!("https://site.example/page/{n}#bottom")).unwrap();
        let mut blocks = vec![
            Block::Heading {
                level: 1,
                spans: vec![InlineSpan::plain(format!("Page {n}"))],
                fragment: Some("top".to_string()),
            },
            Block::Paragraph(vec![
                InlineSpan::link(format!("Next Page {}", n + 1), 0),
                InlineSpan::plain(" | "),
                InlineSpan::link("Jump to Bottom", 1),
            ]),
        ];
        for i in 0..25 {
            blocks.push(Block::Paragraph(vec![InlineSpan::plain(format!(
                "Filler line {i} on page {n}."
            ))]));
        }
        let bottom_idx = blocks.len();
        blocks.push(Block::Heading {
            level: 2,
            spans: vec![InlineSpan::plain("Bottom Section")],
            fragment: Some("bottom".to_string()),
        });

        Document {
            url: Some(url),
            title: format!("Page {n}"),
            blocks,
            links: vec![
                Link {
                    id: 0,
                    href: next_url,
                    text: format!("Next Page {}", n + 1),
                },
                Link {
                    id: 1,
                    href: frag_url,
                    text: "Jump to Bottom".to_string(),
                },
            ],
            headings: Vec::new(),
            anchors: vec![
                Anchor {
                    id: "top".to_string(),
                    block_index: 0,
                },
                Anchor {
                    id: "bottom".to_string(),
                    block_index: bottom_idx,
                },
            ],
        }
    }

    #[test]
    fn follows_nested_links_via_tab_and_hints_jumps_anchor_and_restores_history() {
        let mut state = AppState::new(80, 14);

        // Load Page 1
        let cmd = update(&mut state, Message::Navigate("https://site.example/page/1".into()))
            .expect("expected fetch");
        let Command::Fetch { request_id, .. } = cmd else {
            panic!("expected fetch");
        };
        update(
            &mut state,
            Message::PageLoaded {
                request_id,
                document: Box::new(make_linked_page(1)),
            },
        );

        // Focus link 0 via Tab, then scroll Page 1 to a distinct non-zero offset before following
        update(&mut state, Message::FocusNextLink);
        assert_eq!(state.focused_link, Some(0));
        update(&mut state, Message::ScrollDown(9));
        let page1_scroll = state.scroll_y;
        assert!(page1_scroll > 0);

        // Follow 5 nested links alternating between Tab+Enter and LinkHints (`f`)
        for target_page in 2..=6 {
            let cmd = if target_page % 2 == 0 {
                update(&mut state, Message::FollowFocusedLink).expect("expected fetch")
            } else {
                update(&mut state, Message::ScrollTop);
                update(&mut state, Message::EnterLinkHints);
                assert_eq!(state.mode, Mode::LinkHints);
                let label = state.link_hints.hints[0].label.clone();
                let mut produced = None;
                for ch in label.chars() {
                    produced = update(&mut state, Message::HintChar(ch));
                }
                produced.expect("hint exact match should produce fetch")
            };

            let Command::Fetch { request_id, url } = cmd else {
                panic!("expected fetch");
            };
            assert_eq!(url.as_str(), format!("https://site.example/page/{target_page}"));
            update(
                &mut state,
                Message::PageLoaded {
                    request_id,
                    document: Box::new(make_linked_page(target_page)),
                },
            );
            assert_eq!(state.document.title, format!("Page {target_page}"));
            update(&mut state, Message::FocusNextLink);
        }

        // Jump to in-page `#bottom` anchor without triggering any HTTP fetch!
        update(&mut state, Message::ScrollTop);
        update(&mut state, Message::FocusNextLink); // link 1 -> #bottom
        assert_eq!(state.focused_link, Some(1));
        let anchor_cmd = update(&mut state, Message::FollowFocusedLink);
        assert!(anchor_cmd.is_none(), "fragment jump must not re-fetch");
        assert!(state.scroll_y > 10, "viewport should scroll to #bottom");
        assert!(state.address.ends_with("#bottom"));

        // Go back from `#bottom` to top of Page 6 (same document, no fetch)
        assert!(update(&mut state, Message::HistoryBack).is_none());
        assert_eq!(state.scroll_y, 0);

        // Walk back to Page 1 and confirm scroll & focused link restore accurately
        for expected_page in (1..=5).rev() {
            let cmd = update(&mut state, Message::HistoryBack).expect("expected fetch");
            let Command::Fetch { request_id, url } = cmd else {
                panic!("expected fetch");
            };
            assert_eq!(url.as_str(), format!("https://site.example/page/{expected_page}"));
            update(
                &mut state,
                Message::PageLoaded {
                    request_id,
                    document: Box::new(make_linked_page(expected_page)),
                },
            );
        }

        assert_eq!(state.document.title, "Page 1");
        assert_eq!(state.scroll_y, page1_scroll);
        assert_eq!(state.focused_link, Some(0));

        // Forward back to Page 2
        let fwd_cmd = update(&mut state, Message::HistoryForward).expect("expected fetch");
        assert!(matches!(fwd_cmd, Command::Fetch { url, .. } if url.as_str().ends_with("/page/2")));
    }

    #[test]
    fn modes_isolate_keys_so_typing_q_does_not_quit() {
        let mut state = AppState::new(80, 24);

        // AddressInput mode
        update(&mut state, Message::OpenAddressBar);
        assert_eq!(state.mode, Mode::AddressInput);
        let msg = map_key(&state, key(KeyCode::Char('q')));
        update(&mut state, msg);
        assert!(!state.should_quit);
        assert_eq!(state.address_input.buffer, "q");

        // Submit plain query -> falls back to search engine
        update(&mut state, Message::AddressChar(' '));
        update(&mut state, Message::AddressChar('r'));
        let cmd = update(&mut state, Message::AddressSubmit).expect("expected search fetch");
        assert!(matches!(
            cmd,
            Command::Fetch { url, .. } if url.as_str().contains("duckduckgo.com") && url.as_str().contains("q+r")
        ));
        assert_eq!(state.mode, Mode::Normal);

        // LinkHints mode
        update(&mut state, Message::EnterLinkHints);
        assert_eq!(state.mode, Mode::LinkHints);
        let hint_msg = map_key(&state, key(KeyCode::Char('q')));
        assert!(matches!(hint_msg, Message::HintChar('q')));
        assert!(!state.should_quit);
    }

    #[test]
    fn discards_stale_page_loaded_events() {
        let mut state = AppState::new(80, 24);
        let cmd1 = update(&mut state, Message::Navigate("https://a.example".into())).unwrap();
        let cmd2 = update(&mut state, Message::Navigate("https://b.example".into())).unwrap();

        let Command::Fetch { request_id: id1, .. } = cmd1 else {
            panic!("expected fetch");
        };
        let Command::Fetch { request_id: id2, .. } = cmd2 else {
            panic!("expected fetch");
        };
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
