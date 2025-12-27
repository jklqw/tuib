use std::collections::HashMap;

use browser_core::{
    Block as DocBlock, BookmarkStore, CachePolicy, ChallengeInfo, Document, ExportFormat,
    FormControlKind, FormSubmission, GlobalHistoryStore, ImageProtocol, SessionSnapshot,
    build_submission, is_same_document_url, resolve_address_input_with_bangs, select_radio,
    toggle_checkbox,
};
use browser_widgets::{
    AddressBar, AddressBarHit, DocumentView, HelpModal, HintMatch, LinkHint, OutlinePane,
    PickerItem, PickerModal, StatusBar, TabBar, Theme, ThemePreset, Toast, ToastLevel, VerifyModal,
    generate_visible_hints, match_hints,
};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::{
    Frame,
    layout::{Constraint, Direction, Layout, Rect},
    style::Color,
};
use url::Url;

use crate::{
    config::{BindableAction, ResolvedKeybindings},
    palette::{PaletteAction, complete_command, parse_command},
    tabs::{PendingRestore, TabManager},
};

const HORIZONTAL_STEP: usize = 4;
const OUTLINE_PANE_WIDTH: u16 = 28;
const MIN_WIDTH_FOR_OUTLINE: u16 = 50;
const DEFAULT_TOAST_TICKS: u8 = 30; // ~3 seconds at 100ms tick rate

/// Strict focus owner within Normal mode (Basalt-style pane routing).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FocusTarget {
    Document,
    Outline,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PickerKind {
    Bookmarks,
    History,
}

impl PickerKind {
    pub fn label(self) -> &'static str {
        match self {
            PickerKind::Bookmarks => "Bookmarks",
            PickerKind::History => "Global History",
        }
    }

    pub fn toggled(self) -> Self {
        match self {
            PickerKind::Bookmarks => PickerKind::History,
            PickerKind::History => PickerKind::Bookmarks,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct PickerState {
    pub query: String,
    pub selected: usize,
}

#[derive(Debug, Clone, Default)]
pub struct VerifyState {
    pub buffer: String,
}

#[derive(Debug, Clone, Default)]
pub struct CommandPaletteState {
    pub buffer: String,
    pub history: Vec<String>,
    pub history_idx: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToastState {
    pub message: String,
    pub level: ToastLevel,
    pub ttl_ticks: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Normal,
    AddressInput,
    LinkHints { open_in_new_tab: bool },
    SearchInput,
    FormInput { field_id: usize },
    Picker { kind: PickerKind },
    Help { scroll: usize },
    Verify,
    CommandInput,
    VisualSelect { anchor: usize, cursor: usize },
}

impl Mode {
    pub fn label(self, focus: FocusTarget) -> &'static str {
        match self {
            Mode::Normal => match focus {
                FocusTarget::Document => "NORMAL",
                FocusTarget::Outline => "OUTLINE",
            },
            Mode::AddressInput => "ADDRESS",
            Mode::LinkHints {
                open_in_new_tab: false,
            } => "HINTS",
            Mode::LinkHints {
                open_in_new_tab: true,
            } => "HINTS+TAB",
            Mode::SearchInput => "SEARCH",
            Mode::FormInput { .. } => "FORM EDIT",
            Mode::Picker {
                kind: PickerKind::Bookmarks,
            } => "BOOKMARKS",
            Mode::Picker {
                kind: PickerKind::History,
            } => "HISTORY",
            Mode::Help { .. } => "HELP",
            Mode::Verify => "VERIFY",
            Mode::CommandInput => "COMMAND",
            Mode::VisualSelect { .. } => "VISUAL",
        }
    }

    pub fn color(self, focus: FocusTarget) -> Color {
        match self {
            Mode::Normal => match focus {
                FocusTarget::Document => Color::Cyan,
                FocusTarget::Outline => Color::Blue,
            },
            Mode::AddressInput => Color::Green,
            Mode::LinkHints { .. } => Color::Yellow,
            Mode::SearchInput => Color::Magenta,
            Mode::FormInput { .. } => Color::Green,
            Mode::Picker { .. } => Color::LightMagenta,
            Mode::Help { .. } => Color::LightCyan,
            Mode::Verify => Color::Yellow,
            Mode::CommandInput => Color::Magenta,
            Mode::VisualSelect { .. } => Color::LightGreen,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct AddressInputState {
    pub buffer: String,
    pub cursor: usize,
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
pub enum Command {
    Fetch {
        tab_id: u64,
        request_id: u64,
        url: Url,
        cache_policy: CachePolicy,
    },
    SubmitForm {
        tab_id: u64,
        request_id: u64,
        submission: FormSubmission,
    },
    AbortTabFetch {
        tab_id: u64,
    },
    CopyToClipboard {
        text: String,
        label: String,
    },
    OpenExternal {
        url: String,
    },
    ClearCache,
    ClearCookies,
    PersistBookmarks(BookmarkStore),
    PersistHistory(GlobalHistoryStore),
    ExportDocument {
        format: ExportFormat,
        document: Box<Document>,
    },
    DownloadUrl {
        url: Url,
    },
    PasteClipboard,
    ApplyVerification {
        tab_id: u64,
        url: Url,
        raw_input: String,
    },
    SolveWithCdp {
        tab_id: u64,
        request_id: u64,
        url: Url,
        visible: bool,
    },
    StopCdp,
    ToggleHttpsOnly,
    ToggleBlocker,
    ShowPrivacyStatus,
    ToggleImages {
        tab_id: u64,
        request_id: u64,
        document: Box<Document>,
    },
    SetImageProtocol(ImageProtocol),
    PipeDocument {
        tab_id: u64,
        request_id: u64,
        cmd_line: String,
        stdin_text: String,
    },
    SaveOffline {
        document: Box<Document>,
    },
    OpenSavedArchive {
        tab_id: u64,
        request_id: u64,
    },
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
    OpenFocusedLinkInNewTab,
    ClearFocusOrSearch,
    EnterLinkHints {
        open_in_new_tab: bool,
    },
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
    // Tabs
    NewTab,
    CloseTab,
    ReopenClosedTab,
    NextTab,
    PrevTab,
    SelectTab(usize),
    // Outline Pane
    ToggleOutline,
    TogglePaneFocus,
    FocusOutline,
    OutlineDown,
    OutlineUp,
    OutlineTop,
    OutlineBottom,
    OutlineJump {
        return_focus: bool,
    },
    // In-page Search
    StartSearch,
    SearchChar(char),
    SearchBackspace,
    SearchCommit,
    SearchCancel,
    SearchNext,
    SearchPrev,
    // Forms (Phase 5A)
    FocusNextField,
    FocusPrevField,
    ActivateFocusedField,
    FormCycleSelect {
        forward: bool,
    },
    FormEditChar(char),
    FormEditBackspace,
    FormEditClear,
    FormEditSubmit,
    FormEditExit,
    // Bookmarks & Global History (Phase 5C)
    ToggleBookmark,
    OpenPicker(PickerKind),
    PickerChar(char),
    PickerBackspace,
    PickerClear,
    PickerDown,
    PickerUp,
    PickerSwitchKind,
    PickerSelect {
        open_in_new_tab: bool,
    },
    PickerDeleteSelected,
    PickerClose,
    // Export, Download & Mouse (Phase 7)
    ExportMarkdown,
    ExportPlainText,
    DownloadTarget,
    MouseClick {
        col: u16,
        row: u16,
    },
    MouseMiddleClick {
        col: u16,
        row: u16,
    },
    MouseScrollUp {
        col: u16,
        row: u16,
    },
    MouseScrollDown {
        col: u16,
        row: u16,
    },
    // Service Verification (Cloudflare / WAF — Phase 9 & 10 CDP)
    OpenVerifyModal,
    AutoVerifyCdp {
        visible: bool,
    },
    StopCdp,
    ToggleHttpsOnly,
    ToggleBlocker,
    ShowPrivacyStatus,
    ToggleImages,
    SetImageProtocol(ImageProtocol),
    OpenPipePrompt,
    PipeActivePage {
        cmd_line: String,
        markdown: bool,
    },
    SavePageOffline,
    OpenSavedArchive,
    VerifyChar(char),
    VerifyBackspace,
    VerifyClear,
    VerifyPasteClipboard,
    VerifyClipboardLoaded(String),
    VerifyOpenBrowser,
    VerifySubmit,
    VerifyClose,
    VerificationApplied {
        tab_id: u64,
        summary: String,
    },
    // Command Palette & Code/Visual Yank (Phase 11)
    OpenCommandPalette,
    CommandChar(char),
    CommandBackspace,
    CommandClear,
    CommandComplete,
    CommandHistoryPrev,
    CommandHistoryNext,
    CommandSubmit,
    CommandCancel,
    YankNearestCodeBlock,
    EnterVisualSelect,
    VisualMove(isize),
    VisualTop,
    VisualBottom,
    VisualYank,
    VisualCancel,
    // Help & Theme (Phase 6)
    OpenHelp,
    HelpScrollDown(usize),
    HelpScrollUp(usize),
    HelpClose,
    CycleTheme,
    SetTheme(ThemePreset),
    ToggleBidiShaping,
    // Reader Mode & View Source
    ToggleReaderMode,
    ToggleViewSource,
    // History & External
    HistoryBack,
    HistoryForward,
    CopyCurrentUrl,
    CopyFocusedLinkUrl,
    OpenExternalTarget,
    Reload,
    ClearCache,
    ClearCookies,
    Navigate(String),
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
    StatusNote(String),
    PrefixKey(char),
    Resize(u16, u16),
    Tick,
    Noop,
}

#[derive(Debug)]
pub struct AppState {
    pub mode: Mode,
    pub focus: FocusTarget,
    pub outline_open: bool,
    pub tabs: TabManager,
    pub address_input: AddressInputState,
    pub link_hints: LinkHintsState,
    pub picker: PickerState,
    pub verify: VerifyState,
    pub command_palette: CommandPaletteState,
    pub bookmarks: BookmarkStore,
    pub global_history: GlobalHistoryStore,
    pub record_global_history: bool,
    pub search_engine_template: String,
    pub bangs: HashMap<String, String>,
    pub terminal_width: u16,
    pub terminal_height: u16,
    pub viewport_width: u16,
    pub viewport_height: u16,
    pub theme_preset: ThemePreset,
    pub theme: Theme,
    pub theme_version: u64,
    pub keybindings: ResolvedKeybindings,
    pub toast: Option<ToastState>,
    pub status_message: String,
    pub spinner_frame: usize,
    pub pending_key: Option<char>,
    pub should_quit: bool,
}

impl AppState {
    #[cfg(test)]
    pub fn new(terminal_width: u16, terminal_height: u16) -> Self {
        Self::with_runtime(
            terminal_width,
            terminal_height,
            browser_core::DEFAULT_SEARCH_ENGINE_TEMPLATE.to_string(),
            BookmarkStore::new(),
            GlobalHistoryStore::default(),
            true,
            ThemePreset::Default,
            Theme::default(),
            ResolvedKeybindings::default(),
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn with_runtime(
        terminal_width: u16,
        terminal_height: u16,
        search_engine_template: String,
        bookmarks: BookmarkStore,
        global_history: GlobalHistoryStore,
        record_global_history: bool,
        theme_preset: ThemePreset,
        theme: Theme,
        keybindings: ResolvedKeybindings,
    ) -> Self {
        let (viewport_width, viewport_height) =
            compute_viewport_inner(terminal_width, terminal_height, false);
        let tabs = TabManager::new(viewport_width, 1, &theme);

        Self {
            mode: Mode::Normal,
            focus: FocusTarget::Document,
            outline_open: false,
            tabs,
            address_input: AddressInputState::default(),
            link_hints: LinkHintsState::default(),
            picker: PickerState::default(),
            verify: VerifyState::default(),
            command_palette: CommandPaletteState::default(),
            bookmarks,
            global_history,
            record_global_history,
            search_engine_template,
            bangs: HashMap::new(),
            terminal_width,
            terminal_height,
            viewport_width,
            viewport_height,
            theme_preset,
            theme,
            theme_version: 1,
            keybindings,
            toast: None,
            status_message: "Ready".to_string(),
            spinner_frame: 0,
            pending_key: None,
            should_quit: false,
        }
    }

    pub fn with_bangs(mut self, bangs: HashMap<String, String>) -> Self {
        self.bangs = bangs;
        self
    }

    pub fn push_toast(&mut self, message: impl Into<String>, level: ToastLevel) {
        let msg = message.into();
        let ttl = match level {
            ToastLevel::Warning | ToastLevel::Error => 55,
            ToastLevel::Info | ToastLevel::Success => DEFAULT_TOAST_TICKS,
        };
        self.toast = Some(ToastState {
            message: msg,
            level,
            ttl_ticks: ttl,
        });
    }

    pub fn to_session_snapshot(&self) -> SessionSnapshot {
        self.tabs.to_session_snapshot(self.outline_open)
    }

    /// Restores open tabs and outline visibility from a saved [`SessionSnapshot`],
    /// returning the list of background fetch commands to hydrate remote tabs.
    pub fn restore_session(&mut self, snap: SessionSnapshot) -> Vec<Command> {
        if snap.tabs.is_empty() {
            return Vec::new();
        }
        if snap.outline_open && self.terminal_width >= MIN_WIDTH_FOR_OUTLINE {
            self.outline_open = true;
            self.refresh_viewport_dimensions();
        }

        let mut commands = Vec::new();
        for (idx, saved) in snap.tabs.iter().enumerate() {
            let tab_id = if idx == 0 {
                self.tabs.active().id
            } else {
                self.tabs
                    .open_new_tab(self.viewport_width, self.theme_version, &self.theme, false)
            };

            if let Some(tab) = self.tabs.find_by_id_mut(tab_id) {
                tab.reader_mode = saved.reader_mode;
            }

            if let Ok(url) = Url::parse(&saved.url) {
                let restore = PendingRestore {
                    scroll_y: saved.scroll_y,
                    scroll_x: saved.scroll_x,
                    focused_link: None,
                    fragment: None,
                };
                if let Some(cmd) =
                    self.navigate_tab_to_url(tab_id, url, true, Some(restore), CachePolicy::Default)
                {
                    commands.push(cmd);
                }
            }
        }

        let target_idx = snap.active_tab.min(self.tabs.len().saturating_sub(1));
        let _ = self.tabs.switch_to(
            target_idx,
            self.viewport_width,
            self.theme_version,
            &self.theme,
        );

        let count = self.tabs.len();
        self.status_message = format!("Restored session ({count} tabs)");
        self.push_toast(
            format!("Restored {count} tab(s) from previous session"),
            ToastLevel::Info,
        );
        commands
    }

    fn frame_areas(&self) -> (Rect, Rect, Option<Rect>, Rect) {
        let area = Rect::new(0, 0, self.terminal_width, self.terminal_height);
        let rows = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(1),
                Constraint::Length(3),
                Constraint::Min(1),
                Constraint::Length(1),
            ])
            .split(area);

        if self.outline_visible() {
            let cols = Layout::default()
                .direction(Direction::Horizontal)
                .constraints([Constraint::Length(OUTLINE_PANE_WIDTH), Constraint::Min(10)])
                .split(rows[2]);
            (rows[0], rows[1], Some(cols[0]), cols[1])
        } else {
            (rows[0], rows[1], None, rows[2])
        }
    }

    pub fn picker_match_count(&self, kind: PickerKind) -> usize {
        match kind {
            PickerKind::Bookmarks => self.bookmarks.search(&self.picker.query).len(),
            PickerKind::History => self.global_history.search(&self.picker.query).len(),
        }
    }

    pub fn picker_selected_url(&self, kind: PickerKind) -> Option<String> {
        match kind {
            PickerKind::Bookmarks => {
                let list = self.bookmarks.search(&self.picker.query);
                list.get(self.picker.selected).map(|b| b.url.clone())
            }
            PickerKind::History => {
                let list = self.global_history.search(&self.picker.query);
                list.get(self.picker.selected).map(|h| h.url.clone())
            }
        }
    }

    pub fn outline_visible(&self) -> bool {
        self.outline_open && self.terminal_width >= MIN_WIDTH_FOR_OUTLINE
    }

    fn refresh_viewport_dimensions(&mut self) {
        let visible_outline = self.outline_visible();
        let (w, h) =
            compute_viewport_inner(self.terminal_width, self.terminal_height, visible_outline);
        self.viewport_width = w;
        self.viewport_height = h;
        let tv = self.theme_version;
        let theme = &self.theme;
        let tab = self.tabs.active_mut();
        let layout = tab.ensure_layout_with_theme(w, tv, theme);
        let max_y = layout.max_scroll_y(h);
        let max_x = layout.max_scroll_x(w);
        tab.scroll_y = tab.scroll_y.min(max_y);
        tab.scroll_x = tab.scroll_x.min(max_x);
        if !tab.search_query.is_empty() {
            tab.recompute_search(false);
        }
    }

    fn max_scroll_y(&mut self) -> usize {
        let w = self.viewport_width;
        let h = self.viewport_height;
        let tv = self.theme_version;
        let theme = &self.theme;
        self.tabs
            .active_mut()
            .ensure_layout_with_theme(w, tv, theme)
            .max_scroll_y(h)
    }

    fn max_scroll_x(&mut self) -> usize {
        let w = self.viewport_width;
        let tv = self.theme_version;
        let theme = &self.theme;
        self.tabs
            .active_mut()
            .ensure_layout_with_theme(w, tv, theme)
            .max_scroll_x(w)
    }

    fn half_page(&self) -> usize {
        (self.viewport_height / 2).max(1) as usize
    }

    fn full_page(&self) -> usize {
        self.viewport_height.saturating_sub(1).max(1) as usize
    }

    fn navigate_tab_to_url(
        &mut self,
        tab_id: u64,
        target: Url,
        record_history: bool,
        restore: Option<PendingRestore>,
        cache_policy: CachePolicy,
    ) -> Option<Command> {
        self.mode = Mode::Normal;
        self.link_hints.hints.clear();
        self.link_hints.typed.clear();

        let vw = self.viewport_width;
        let vh = self.viewport_height;
        let tv = self.theme_version;

        // Pre-build internal `about:*` pages before borrowing `self.tabs` mutably.
        let builtin_doc: Option<Document> = if target.scheme() == "about" {
            match target.path().to_ascii_lowercase().as_str() {
                "start" => Some(Document::welcome()),
                "about" => Some(Document::about_index()),
                "bookmarks" => Some(Document::about_bookmarks(self.bookmarks.list())),
                "history" => Some(Document::about_history(self.global_history.list())),
                _ => None,
            }
        } else {
            None
        };

        let theme = &self.theme;
        let tab = self.tabs.find_by_id_mut(tab_id)?;

        if record_history {
            tab.save_current_history_view();
        }

        // Same-document `#fragment` jump without re-fetching.
        if let Some(ref current) = tab.current_url
            && is_same_document_url(current, &target)
            && !tab.loading
        {
            if record_history {
                let title = tab.title().to_string();
                tab.history.push(target.clone(), title);
            }
            tab.address = target.to_string();
            tab.current_url = Some(target.clone());
            tab.focused_link = restore.as_ref().and_then(|r| r.focused_link);

            let msg = if let Some(ref restore_state) = restore {
                let layout = tab.ensure_layout_with_theme(vw, tv, theme);
                let max_y = layout.max_scroll_y(vh);
                let max_x = layout.max_scroll_x(vw);
                tab.scroll_y = restore_state.scroll_y.min(max_y);
                tab.scroll_x = restore_state.scroll_x.min(max_x);
                "Restored view".to_string()
            } else if let Some(fragment) = target.fragment() {
                jump_tab_to_fragment(tab, fragment, vw, vh, tv, theme)
            } else {
                tab.scroll_y = 0;
                tab.scroll_x = 0;
                "Jumped to top".to_string()
            };
            self.status_message = msg;
            return None;
        }

        if target.as_str().eq_ignore_ascii_case("about:saved") {
            tab.active_request_id = tab.active_request_id.wrapping_add(1);
            let request_id = tab.active_request_id;
            return Some(Command::OpenSavedArchive { tab_id, request_id });
        }

        // Built-in offline `about:*` pages (`about:start`, `about:about`, `about:bookmarks`, `about:history`).
        if let Some(doc) = builtin_doc {
            tab.active_request_id = tab.active_request_id.wrapping_add(1);
            tab.loading = false;
            let page_title = doc.title.clone();
            if record_history {
                tab.history.push(target.clone(), &page_title);
            }
            tab.address = target.to_string();
            tab.current_url = Some(target.clone());
            tab.reader_mode = false;
            tab.set_full_document(doc, vw, tv, theme);

            let msg = if let Some(restore_state) = restore {
                let layout = tab.ensure_layout_with_theme(vw, tv, theme);
                let max_y = layout.max_scroll_y(vh);
                let max_x = layout.max_scroll_x(vw);
                tab.scroll_y = restore_state.scroll_y.min(max_y);
                tab.scroll_x = restore_state.scroll_x.min(max_x);
                tab.focused_link = restore_state
                    .focused_link
                    .filter(|&id| id < tab.active_document().links.len());
                format!("Restored {page_title}")
            } else if let Some(fragment) = target.fragment() {
                jump_tab_to_fragment(tab, fragment, vw, vh, tv, theme)
            } else {
                format!("Loaded {page_title}")
            };
            self.status_message = msg;
            return None;
        }

        if record_history {
            tab.history.push(target.clone(), target.as_str());
        }

        let pending = restore.or_else(|| {
            target.fragment().map(|f| PendingRestore {
                scroll_y: 0,
                scroll_x: 0,
                focused_link: None,
                fragment: Some(f.to_string()),
            })
        });
        tab.pending_restore = pending;

        tab.active_request_id = tab.active_request_id.wrapping_add(1);
        let request_id = tab.active_request_id;
        tab.address = target.to_string();
        tab.current_url = Some(target.clone());
        tab.loading = true;
        self.status_message = format!("Fetching {target}...");

        Some(Command::Fetch {
            tab_id,
            request_id,
            url: target,
            cache_policy,
        })
    }

    fn cycle_link(&mut self, forward: bool) {
        let vw = self.viewport_width;
        let vh = self.viewport_height;
        let tv = self.theme_version;
        let theme = &self.theme;
        let tab = self.tabs.active_mut();
        let total = tab.active_document().links.len();
        if total == 0 {
            tab.focused_link = None;
            self.status_message = "No links on this page".to_string();
            return;
        }

        let next_id = match tab.focused_link {
            Some(cur) if forward => (cur + 1) % total,
            Some(cur) => (cur + total - 1) % total,
            None => {
                let scroll_y = tab.scroll_y;
                let visible = tab
                    .ensure_layout_with_theme(vw, tv, theme)
                    .visible_links(scroll_y, vh);
                if forward {
                    visible.first().map(|l| l.link_id).unwrap_or(0)
                } else {
                    visible.last().map(|l| l.link_id).unwrap_or(total - 1)
                }
            }
        };

        tab.focused_link = Some(next_id);
        ensure_tab_link_visible(tab, next_id, vw, vh, tv, theme);
    }

    fn follow_link_by_id(&mut self, link_id: usize, open_in_new_tab: bool) -> Option<Command> {
        let href = self
            .tabs
            .active()
            .active_document()
            .links
            .get(link_id)?
            .href
            .clone();

        if open_in_new_tab {
            let new_tab_id =
                self.tabs
                    .open_new_tab(self.viewport_width, self.theme_version, &self.theme, true);
            self.focus = FocusTarget::Document;
            self.navigate_tab_to_url(new_tab_id, href, true, None, CachePolicy::Default)
        } else {
            let tab_id = self.tabs.active().id;
            self.navigate_tab_to_url(tab_id, href, true, None, CachePolicy::Default)
        }
    }

    fn cycle_form_field(&mut self, forward: bool) {
        let vw = self.viewport_width;
        let vh = self.viewport_height;
        let tv = self.theme_version;
        let theme = &self.theme;
        let tab = self.tabs.active_mut();
        let visible_ids = tab.active_document().visible_form_field_ids();
        if visible_ids.is_empty() {
            tab.focused_field = None;
            self.status_message = "No interactive form controls on this page".to_string();
            return;
        }

        let next_id = match tab.focused_field {
            Some(cur) => {
                let pos = visible_ids.iter().position(|&id| id == cur);
                match pos {
                    Some(idx) if forward => visible_ids[(idx + 1) % visible_ids.len()],
                    Some(idx) => visible_ids[(idx + visible_ids.len() - 1) % visible_ids.len()],
                    None => visible_ids[0],
                }
            }
            None => {
                if forward {
                    visible_ids[0]
                } else {
                    *visible_ids.last().expect("non-empty")
                }
            }
        };

        tab.focused_link = None;
        tab.focused_field = Some(next_id);
        ensure_tab_field_visible(tab, next_id, vw, vh, tv, theme);

        if let Some(field) = tab.active_document().form_fields.get(next_id) {
            let hint = match &field.kind {
                FormControlKind::Text { .. } | FormControlKind::Password { .. } => {
                    "Enter to type, Ctrl+n/p next/prev"
                }
                FormControlKind::Checkbox { .. } | FormControlKind::Radio { .. } => {
                    "Enter/Space to toggle"
                }
                FormControlKind::Select { .. } => "Enter/Left/Right to cycle option",
                FormControlKind::Submit { .. } => "Enter to submit form",
                FormControlKind::Hidden { .. } => "",
            };
            self.status_message = format!("Form field '{}': {hint}", field.display_label());
        }
    }

    fn submit_form_for_field(&mut self, field_id: usize) -> Option<Command> {
        let tab_id = self.tabs.active().id;
        let (form, fields, submitter_id) = {
            let doc = self.tabs.active().active_document();
            let field = doc.form_fields.get(field_id)?;
            let form = doc.forms.get(field.form_id)?.clone();
            let submitter =
                matches!(field.kind, FormControlKind::Submit { .. }).then_some(field_id);
            (form, doc.form_fields.clone(), submitter)
        };

        let submission = match build_submission(&form, &fields, submitter_id) {
            Ok(sub) => sub,
            Err(err) => {
                self.status_message = format!("Form error: {err}");
                return None;
            }
        };

        if matches!(submission.method, browser_core::FormMethod::Get) {
            return self.navigate_tab_to_url(
                tab_id,
                submission.url,
                true,
                None,
                CachePolicy::Default,
            );
        }

        // POST submission
        self.mode = Mode::Normal;
        let tab = self.tabs.find_by_id_mut(tab_id)?;
        tab.save_current_history_view();
        tab.history
            .push(submission.url.clone(), submission.url.as_str());
        tab.active_request_id = tab.active_request_id.wrapping_add(1);
        let request_id = tab.active_request_id;
        tab.address = submission.url.to_string();
        tab.current_url = Some(submission.url.clone());
        tab.loading = true;
        self.status_message = format!("Submitting POST to {}...", submission.url);

        Some(Command::SubmitForm {
            tab_id,
            request_id,
            submission,
        })
    }

    fn step_search_match(&mut self, forward: bool) {
        let vh = self.viewport_height;
        let vw = self.viewport_width;
        let tv = self.theme_version;
        let theme = &self.theme;
        let tab = self.tabs.active_mut();
        if tab.search_matches.is_empty() {
            self.status_message = if tab.search_query.is_empty() {
                "No active search (press / to search)".to_string()
            } else {
                format!("No matches for '{}'", tab.search_query)
            };
            return;
        }

        let total = tab.search_matches.len();
        let next_idx = match tab.active_search_match {
            Some(cur) if forward => (cur + 1) % total,
            Some(cur) => (cur + total - 1) % total,
            None => 0,
        };
        tab.active_search_match = Some(next_idx);
        let row = tab.search_matches[next_idx].row;
        let max_y = tab.ensure_layout_with_theme(vw, tv, theme).max_scroll_y(vh);
        tab.scroll_y = row.min(max_y);
        self.status_message = format!("Match {}/{total} for '{}'", next_idx + 1, tab.search_query);
    }
}

fn jump_tab_to_fragment(
    tab: &mut crate::tabs::Tab,
    fragment: &str,
    vw: u16,
    vh: u16,
    tv: u64,
    theme: &Theme,
) -> String {
    if fragment.is_empty() {
        tab.scroll_y = 0;
        return "Jumped to top".to_string();
    }
    let layout = tab.ensure_layout_with_theme(vw, tv, theme);
    let max_y = layout.max_scroll_y(vh);
    if let Some(row) = layout.row_for_anchor(fragment) {
        tab.scroll_y = row.min(max_y);
        format!("Jumped to #{fragment}")
    } else {
        format!("Anchor #{fragment} not found")
    }
}

fn ensure_tab_link_visible(
    tab: &mut crate::tabs::Tab,
    link_id: usize,
    vw: u16,
    vh: u16,
    tv: u64,
    theme: &Theme,
) {
    let layout = tab.ensure_layout_with_theme(vw, tv, theme);
    let row = layout
        .links
        .iter()
        .find(|ls| ls.link_id == link_id)
        .map(|ls| ls.row);
    let Some(row) = row else {
        return;
    };

    let vh_usize = vh as usize;
    let max_y = layout.max_scroll_y(vh);
    if row < tab.scroll_y {
        tab.scroll_y = row.min(max_y);
    } else if row >= tab.scroll_y.saturating_add(vh_usize) {
        tab.scroll_y = row.saturating_add(1).saturating_sub(vh_usize).min(max_y);
    }
}

fn ensure_tab_field_visible(
    tab: &mut crate::tabs::Tab,
    field_id: usize,
    vw: u16,
    vh: u16,
    tv: u64,
    theme: &Theme,
) {
    let layout = tab.ensure_layout_with_theme(vw, tv, theme);
    let Some(row) = layout.row_for_field(field_id) else {
        return;
    };
    let vh_usize = vh as usize;
    let max_y = layout.max_scroll_y(vh);
    if row < tab.scroll_y {
        tab.scroll_y = row.min(max_y);
    } else if row >= tab.scroll_y.saturating_add(vh_usize) {
        tab.scroll_y = row.saturating_add(1).saturating_sub(vh_usize).min(max_y);
    }
}

pub fn compute_viewport_inner(
    terminal_width: u16,
    terminal_height: u16,
    outline_visible: bool,
) -> (u16, u16) {
    // Vertical layout: 1 (TabBar) + 3 (AddressBar) + remaining (body with 2 border rows) + 1 (StatusBar)
    let doc_outer_w = if outline_visible {
        terminal_width.saturating_sub(OUTLINE_PANE_WIDTH)
    } else {
        terminal_width
    };
    let inner_w = doc_outer_w.saturating_sub(2).max(1);
    let inner_h = terminal_height.saturating_sub(7).max(1);
    (inner_w, inner_h)
}

pub fn map_key(state: &AppState, key: KeyEvent) -> Message {
    if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
        return Message::Quit;
    }

    match state.mode {
        Mode::AddressInput => map_address_key(key),
        Mode::LinkHints { .. } => map_hint_key(key),
        Mode::SearchInput => map_search_key(key),
        Mode::FormInput { .. } => map_form_input_key(key),
        Mode::Picker { .. } => map_picker_key(key),
        Mode::Help { .. } => map_help_key(key),
        Mode::Verify => map_verify_key(key),
        Mode::CommandInput => map_command_key(key),
        Mode::VisualSelect { .. } => map_visual_key(state, key),
        Mode::Normal => match state.focus {
            FocusTarget::Outline => map_outline_key(state, key),
            FocusTarget::Document => map_document_key(state, key),
        },
    }
}

pub fn map_mouse(_state: &AppState, mouse: MouseEvent) -> Message {
    match mouse.kind {
        MouseEventKind::Down(MouseButton::Left) => Message::MouseClick {
            col: mouse.column,
            row: mouse.row,
        },
        MouseEventKind::Down(MouseButton::Middle) => Message::MouseMiddleClick {
            col: mouse.column,
            row: mouse.row,
        },
        MouseEventKind::ScrollUp => Message::MouseScrollUp {
            col: mouse.column,
            row: mouse.row,
        },
        MouseEventKind::ScrollDown => Message::MouseScrollDown {
            col: mouse.column,
            row: mouse.row,
        },
        _ => Message::Noop,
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

fn map_search_key(key: KeyEvent) -> Message {
    match key.code {
        KeyCode::Esc => Message::SearchCancel,
        KeyCode::Enter => Message::SearchCommit,
        KeyCode::Backspace => Message::SearchBackspace,
        KeyCode::Char(c) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
            Message::SearchChar(c)
        }
        _ => Message::Noop,
    }
}

fn map_form_input_key(key: KeyEvent) -> Message {
    if key.modifiers.contains(KeyModifiers::CONTROL) {
        return match key.code {
            KeyCode::Char('u') => Message::FormEditClear,
            _ => Message::Noop,
        };
    }
    match key.code {
        KeyCode::Esc => Message::FormEditExit,
        KeyCode::Enter => Message::FormEditSubmit,
        KeyCode::Backspace => Message::FormEditBackspace,
        KeyCode::Char(c) => Message::FormEditChar(c),
        _ => Message::Noop,
    }
}

fn map_command_key(key: KeyEvent) -> Message {
    if key.modifiers.contains(KeyModifiers::CONTROL) {
        return match key.code {
            KeyCode::Char('u') => Message::CommandClear,
            KeyCode::Char('p') => Message::CommandHistoryPrev,
            KeyCode::Char('n') => Message::CommandHistoryNext,
            _ => Message::Noop,
        };
    }

    match key.code {
        KeyCode::Esc => Message::CommandCancel,
        KeyCode::Enter => Message::CommandSubmit,
        KeyCode::Tab => Message::CommandComplete,
        KeyCode::Backspace => Message::CommandBackspace,
        KeyCode::Up => Message::CommandHistoryPrev,
        KeyCode::Down => Message::CommandHistoryNext,
        KeyCode::Char(c) => Message::CommandChar(c),
        _ => Message::Noop,
    }
}

fn map_visual_key(state: &AppState, key: KeyEvent) -> Message {
    if key.modifiers.contains(KeyModifiers::CONTROL) {
        return match key.code {
            KeyCode::Char('d') => Message::VisualMove(state.half_page() as isize),
            KeyCode::Char('u') => Message::VisualMove(-(state.half_page() as isize)),
            _ => Message::Noop,
        };
    }

    match key.code {
        KeyCode::Esc | KeyCode::Char('q') => Message::VisualCancel,
        KeyCode::Char('y') | KeyCode::Enter => Message::VisualYank,
        KeyCode::Char('j') | KeyCode::Down => Message::VisualMove(1),
        KeyCode::Char('k') | KeyCode::Up => Message::VisualMove(-1),
        KeyCode::PageDown | KeyCode::Char(' ') => Message::VisualMove(state.full_page() as isize),
        KeyCode::PageUp => Message::VisualMove(-(state.full_page() as isize)),
        KeyCode::Char('g') | KeyCode::Home => Message::VisualTop,
        KeyCode::Char('G') | KeyCode::End => Message::VisualBottom,
        _ => Message::Noop,
    }
}

fn map_verify_key(key: KeyEvent) -> Message {
    if key.modifiers.contains(KeyModifiers::CONTROL) {
        return match key.code {
            KeyCode::Char('a') => Message::AutoVerifyCdp { visible: false },
            KeyCode::Char('i') => Message::AutoVerifyCdp { visible: true },
            KeyCode::Char('v') | KeyCode::Char('p') => Message::VerifyPasteClipboard,
            KeyCode::Char('o') => Message::VerifyOpenBrowser,
            KeyCode::Char('u') => Message::VerifyClear,
            _ => Message::Noop,
        };
    }

    match key.code {
        KeyCode::Esc => Message::VerifyClose,
        KeyCode::Enter => Message::VerifySubmit,
        KeyCode::Backspace => Message::VerifyBackspace,
        KeyCode::Char(c) => Message::VerifyChar(c),
        _ => Message::Noop,
    }
}

fn map_help_key(key: KeyEvent) -> Message {
    match key.code {
        KeyCode::Esc | KeyCode::Char('?') | KeyCode::Char('q') => Message::HelpClose,
        KeyCode::Char('j') | KeyCode::Down => Message::HelpScrollDown(1),
        KeyCode::Char('k') | KeyCode::Up => Message::HelpScrollUp(1),
        KeyCode::PageDown | KeyCode::Char(' ') => Message::HelpScrollDown(10),
        KeyCode::PageUp => Message::HelpScrollUp(10),
        _ => Message::Noop,
    }
}

fn action_to_message(action: BindableAction) -> Message {
    match action {
        BindableAction::Quit => Message::Quit,
        BindableAction::Reload => Message::Reload,
        BindableAction::OpenAddressBar => Message::OpenAddressBar,
        BindableAction::ToggleOutline => Message::ToggleOutline,
        BindableAction::ToggleReaderMode => Message::ToggleReaderMode,
        BindableAction::NewTab => Message::NewTab,
        BindableAction::CloseTab => Message::CloseTab,
        BindableAction::OpenBookmarks => Message::OpenPicker(PickerKind::Bookmarks),
        BindableAction::OpenHistory => Message::OpenPicker(PickerKind::History),
        BindableAction::ToggleBookmark => Message::ToggleBookmark,
        BindableAction::CycleTheme => Message::CycleTheme,
        BindableAction::OpenHelp => Message::OpenHelp,
        BindableAction::ExportMarkdown => Message::ExportMarkdown,
        BindableAction::ExportPlainText => Message::ExportPlainText,
        BindableAction::DownloadTarget => Message::DownloadTarget,
        BindableAction::ToggleViewSource => Message::ToggleViewSource,
        BindableAction::OpenVerify => Message::OpenVerifyModal,
        BindableAction::OpenCommandPalette => Message::OpenCommandPalette,
        BindableAction::YankCodeBlock => Message::YankNearestCodeBlock,
        BindableAction::VisualSelect => Message::EnterVisualSelect,
        BindableAction::ToggleImages => Message::ToggleImages,
    }
}

fn map_picker_key(key: KeyEvent) -> Message {
    if key.modifiers.contains(KeyModifiers::CONTROL) {
        return match key.code {
            KeyCode::Char('n') => Message::PickerDown,
            KeyCode::Char('p') => Message::PickerUp,
            KeyCode::Char('u') => Message::PickerClear,
            KeyCode::Char('d') => Message::PickerDeleteSelected,
            KeyCode::Char('t') => Message::PickerSelect {
                open_in_new_tab: true,
            },
            _ => Message::Noop,
        };
    }

    match key.code {
        KeyCode::Esc => Message::PickerClose,
        KeyCode::Down => Message::PickerDown,
        KeyCode::Up => Message::PickerUp,
        KeyCode::Tab | KeyCode::BackTab => Message::PickerSwitchKind,
        KeyCode::Enter => Message::PickerSelect {
            open_in_new_tab: key.modifiers.contains(KeyModifiers::ALT),
        },
        KeyCode::Delete => Message::PickerDeleteSelected,
        KeyCode::Backspace => Message::PickerBackspace,
        KeyCode::Char(c) => Message::PickerChar(c),
        _ => Message::Noop,
    }
}

fn map_outline_key(state: &AppState, key: KeyEvent) -> Message {
    if key.modifiers.contains(KeyModifiers::CONTROL) {
        return match key.code {
            KeyCode::Char('o') => Message::TogglePaneFocus,
            KeyCode::Char('l') => Message::OpenAddressBar,
            KeyCode::Char('w') => Message::CloseTab,
            KeyCode::Char('n') => Message::FocusNextField,
            KeyCode::Char('p') => Message::FocusPrevField,
            KeyCode::Char('h') => Message::OpenPicker(PickerKind::History),
            KeyCode::Char('s') => Message::ExportPlainText,
            _ => Message::Noop,
        };
    }

    if state.pending_key == Some('g') {
        return match key.code {
            KeyCode::Char('g') => Message::OutlineTop,
            KeyCode::Char('t') => Message::NextTab,
            KeyCode::Char('T') => Message::PrevTab,
            _ => Message::Noop,
        };
    }

    if let KeyCode::Char(c) = key.code
        && let Some(&action) = state.keybindings.overrides.get(&c)
    {
        return action_to_message(action);
    }

    match key.code {
        KeyCode::Char('q') => Message::Quit,
        KeyCode::Char(':') => Message::OpenCommandPalette,
        KeyCode::Char('?') => Message::OpenHelp,
        KeyCode::Char('T') => Message::CycleTheme,
        KeyCode::Char('S') => Message::ExportMarkdown,
        KeyCode::Char('D') => Message::DownloadTarget,
        KeyCode::Char('j') | KeyCode::Down => Message::OutlineDown,
        KeyCode::Char('k') | KeyCode::Up => Message::OutlineUp,
        KeyCode::Char('g') => Message::PrefixKey('g'),
        KeyCode::Home => Message::OutlineTop,
        KeyCode::Char('G') | KeyCode::End => Message::OutlineBottom,
        KeyCode::Enter => Message::OutlineJump { return_focus: true },
        KeyCode::Char(' ') => Message::OutlineJump {
            return_focus: false,
        },
        KeyCode::Char('b') => Message::ToggleOutline,
        KeyCode::Char('B') => Message::OpenPicker(PickerKind::Bookmarks),
        KeyCode::Char('m') => Message::ToggleBookmark,
        KeyCode::Esc | KeyCode::Tab | KeyCode::Right | KeyCode::Char('l') => {
            Message::TogglePaneFocus
        }
        _ => Message::Noop,
    }
}

fn map_document_key(state: &AppState, key: KeyEvent) -> Message {
    if key.modifiers.contains(KeyModifiers::CONTROL) {
        return match key.code {
            KeyCode::Char('d') => Message::ScrollDown(state.half_page()),
            KeyCode::Char('u') => Message::ScrollUp(state.half_page()),
            KeyCode::Char('l') => Message::OpenAddressBar,
            KeyCode::Char('o') => Message::TogglePaneFocus,
            KeyCode::Char('w') => Message::CloseTab,
            KeyCode::Char('n') => Message::FocusNextField,
            KeyCode::Char('p') => Message::FocusPrevField,
            KeyCode::Char('h') => Message::OpenPicker(PickerKind::History),
            _ => Message::Noop,
        };
    }

    if key.modifiers.contains(KeyModifiers::ALT) {
        return match key.code {
            KeyCode::Left => Message::HistoryBack,
            KeyCode::Right => Message::HistoryForward,
            KeyCode::Char(c) if ('1'..='9').contains(&c) => {
                Message::SelectTab((c as u8 - b'1') as usize)
            }
            _ => Message::Noop,
        };
    }

    if state.pending_key == Some('g') {
        return match key.code {
            KeyCode::Char('g') => Message::ScrollTop,
            KeyCode::Char('t') => Message::NextTab,
            KeyCode::Char('T') => Message::PrevTab,
            KeyCode::Char('f') => Message::OpenFocusedLinkInNewTab,
            KeyCode::Char('o') => Message::FocusOutline,
            KeyCode::Char('x') => Message::OpenExternalTarget,
            KeyCode::Char('c') => Message::ClearCache,
            KeyCode::Char('C') => Message::ClearCookies,
            KeyCode::Char('h') => Message::OpenPicker(PickerKind::History),
            KeyCode::Char('s') => Message::ExportPlainText,
            KeyCode::Char('V') => Message::AutoVerifyCdp { visible: false },
            KeyCode::Char('y') => Message::YankNearestCodeBlock,
            KeyCode::Char('v') => Message::EnterVisualSelect,
            _ => Message::Noop,
        };
    }

    if let KeyCode::Char(c) = key.code
        && let Some(&action) = state.keybindings.overrides.get(&c)
    {
        return action_to_message(action);
    }

    match key.code {
        KeyCode::Char('q') => Message::Quit,
        KeyCode::Char('?') => Message::OpenHelp,
        KeyCode::Char('T') => Message::CycleTheme,
        KeyCode::Char('S') => Message::ExportMarkdown,
        KeyCode::Char('D') => Message::DownloadTarget,
        KeyCode::Char('B') => Message::OpenPicker(PickerKind::Bookmarks),
        KeyCode::Char('m') => Message::ToggleBookmark,
        KeyCode::Char('j') | KeyCode::Down => Message::ScrollDown(1),
        KeyCode::Char('k') | KeyCode::Up => Message::ScrollUp(1),
        KeyCode::PageDown | KeyCode::Char(' ') => Message::ScrollDown(state.full_page()),
        KeyCode::PageUp => Message::ScrollUp(state.full_page()),
        KeyCode::Char('g') => Message::PrefixKey('g'),
        KeyCode::Home => Message::ScrollTop,
        KeyCode::Char('G') | KeyCode::End => Message::ScrollBottom,
        KeyCode::Char('h') | KeyCode::Left => {
            if is_focused_select(state) {
                Message::FormCycleSelect { forward: false }
            } else {
                Message::ScrollLeft(HORIZONTAL_STEP)
            }
        }
        KeyCode::Char('l') | KeyCode::Right => {
            if is_focused_select(state) {
                Message::FormCycleSelect { forward: true }
            } else {
                Message::ScrollRight(HORIZONTAL_STEP)
            }
        }
        KeyCode::Char('0') => Message::ScrollHorizontalReset,
        KeyCode::Char('i') => Message::FocusNextField,
        KeyCode::Char('I') => Message::ToggleImages,
        KeyCode::Tab if key.modifiers.contains(KeyModifiers::SHIFT) => Message::FocusPrevLink,
        KeyCode::Tab => Message::FocusNextLink,
        KeyCode::BackTab => Message::FocusPrevLink,
        KeyCode::Enter => {
            if state.tabs.active().focused_field.is_some() {
                Message::ActivateFocusedField
            } else {
                Message::FollowFocusedLink
            }
        }
        KeyCode::Esc => Message::ClearFocusOrSearch,
        KeyCode::Char('f') => Message::EnterLinkHints {
            open_in_new_tab: false,
        },
        KeyCode::Char('F') => Message::EnterLinkHints {
            open_in_new_tab: true,
        },
        KeyCode::Char('o') => Message::OpenAddressBar,
        KeyCode::Char('t') => Message::NewTab,
        KeyCode::Char('x') => Message::CloseTab,
        KeyCode::Char('u') => Message::ReopenClosedTab,
        KeyCode::Char(']') => Message::NextTab,
        KeyCode::Char('[') => Message::PrevTab,
        KeyCode::Char('b') => Message::ToggleOutline,
        KeyCode::Char('/') => Message::StartSearch,
        KeyCode::Char('n') => Message::SearchNext,
        KeyCode::Char('N') => Message::SearchPrev,
        KeyCode::Char('R') => Message::ToggleReaderMode,
        KeyCode::Char('v') => Message::ToggleViewSource,
        KeyCode::Char('V') => Message::OpenVerifyModal,
        KeyCode::Char('H') => Message::HistoryBack,
        KeyCode::Char('L') => Message::HistoryForward,
        KeyCode::Char(':') => Message::OpenCommandPalette,
        KeyCode::Char('|') => Message::OpenPipePrompt,
        KeyCode::Char('A') => Message::SavePageOffline,
        KeyCode::Char('c') => Message::YankNearestCodeBlock,
        KeyCode::Char('y') => Message::CopyCurrentUrl,
        KeyCode::Char('Y') => Message::CopyFocusedLinkUrl,
        KeyCode::Char('O') => Message::OpenExternalTarget,
        KeyCode::Char('r') => Message::Reload,
        _ => Message::Noop,
    }
}

fn is_focused_select(state: &AppState) -> bool {
    let tab = state.tabs.active();
    let Some(fid) = tab.focused_field else {
        return false;
    };
    tab.active_document()
        .form_fields
        .get(fid)
        .is_some_and(|f| matches!(f.kind, FormControlKind::Select { .. }))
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
            let tab = state.tabs.active_mut();
            tab.scroll_y = tab.scroll_y.saturating_add(lines).min(max_y);
            None
        }
        Message::ScrollUp(lines) => {
            let tab = state.tabs.active_mut();
            tab.scroll_y = tab.scroll_y.saturating_sub(lines);
            None
        }
        Message::ScrollTop => {
            state.tabs.active_mut().scroll_y = 0;
            None
        }
        Message::ScrollBottom => {
            let max_y = state.max_scroll_y();
            state.tabs.active_mut().scroll_y = max_y;
            None
        }
        Message::ScrollLeft(cols) => {
            let tab = state.tabs.active_mut();
            tab.scroll_x = tab.scroll_x.saturating_sub(cols);
            None
        }
        Message::ScrollRight(cols) => {
            let max_x = state.max_scroll_x();
            let tab = state.tabs.active_mut();
            tab.scroll_x = tab.scroll_x.saturating_add(cols).min(max_x);
            None
        }
        Message::ScrollHorizontalReset => {
            state.tabs.active_mut().scroll_x = 0;
            None
        }
        Message::FocusNextLink => {
            state.tabs.active_mut().focused_field = None;
            state.cycle_link(true);
            None
        }
        Message::FocusPrevLink => {
            state.tabs.active_mut().focused_field = None;
            state.cycle_link(false);
            None
        }
        Message::FollowFocusedLink => {
            if let Some(link_id) = state.tabs.active().focused_link {
                state.follow_link_by_id(link_id, false)
            } else {
                state.status_message = "No link focused (press Tab or f)".to_string();
                None
            }
        }
        Message::OpenFocusedLinkInNewTab => {
            if let Some(link_id) = state.tabs.active().focused_link {
                state.follow_link_by_id(link_id, true)
            } else {
                state.status_message = "No link focused (press Tab or F)".to_string();
                None
            }
        }
        Message::ClearFocusOrSearch => {
            let tab = state.tabs.active_mut();
            if tab.focused_field.is_some() {
                tab.focused_field = None;
                state.status_message = "Cleared form focus".to_string();
            } else if tab.focused_link.is_some() {
                tab.focused_link = None;
                state.status_message = "Cleared link focus".to_string();
            } else if !tab.search_query.is_empty() {
                tab.clear_search();
                state.status_message = "Cleared search".to_string();
            } else {
                state.status_message = "Ready".to_string();
            }
            None
        }
        Message::EnterLinkHints { open_in_new_tab } => {
            let vh = state.viewport_height;
            let tab = state.tabs.active();
            let hints = generate_visible_hints(tab.current_layout(), tab.scroll_y, vh);
            if hints.is_empty() {
                state.status_message = "No visible links to hint".to_string();
                None
            } else {
                state.link_hints.hints = hints;
                state.link_hints.typed.clear();
                state.mode = Mode::LinkHints { open_in_new_tab };
                None
            }
        }
        Message::HintChar(c) => {
            let open_in_new_tab = matches!(
                state.mode,
                Mode::LinkHints {
                    open_in_new_tab: true
                }
            );
            state.link_hints.typed.push(c);
            match match_hints(&state.link_hints.hints, &state.link_hints.typed) {
                HintMatch::Exact(link_id) => {
                    state.mode = Mode::Normal;
                    state.link_hints.hints.clear();
                    state.link_hints.typed.clear();
                    state.tabs.active_mut().focused_link = Some(link_id);
                    state.follow_link_by_id(link_id, open_in_new_tab)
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
            let initial = if state.tabs.active().address == "about:start" {
                ""
            } else {
                state.tabs.active().address.as_str()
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
        // ==================== Tabs ====================
        Message::NewTab => {
            let _ = state.tabs.open_new_tab(
                state.viewport_width,
                state.theme_version,
                &state.theme,
                true,
            );
            state.focus = FocusTarget::Document;
            state.status_message = format!("Opened tab {}", state.tabs.len());
            None
        }
        Message::CloseTab => {
            let (closed_id, closed_tab) =
                state
                    .tabs
                    .close_active(state.viewport_width, state.theme_version, &state.theme);
            state.focus = FocusTarget::Document;
            state.status_message = if closed_tab {
                format!("Closed tab ({} open, press u to reopen)", state.tabs.len())
            } else {
                "Reset tab to Start Page".to_string()
            };
            Some(Command::AbortTabFetch { tab_id: closed_id })
        }
        Message::ReopenClosedTab => {
            let Some(closed) = state.tabs.pop_closed() else {
                state.status_message = "No closed tabs to reopen".to_string();
                return None;
            };
            let new_id = state.tabs.open_new_tab(
                state.viewport_width,
                state.theme_version,
                &state.theme,
                true,
            );
            state.focus = FocusTarget::Document;
            if let Some(tab) = state.tabs.find_by_id_mut(new_id) {
                tab.reader_mode = closed.reader_mode;
            }
            if let Some(url) = closed.url {
                let restore = PendingRestore {
                    scroll_y: closed.scroll_y,
                    scroll_x: closed.scroll_x,
                    focused_link: None,
                    fragment: None,
                };
                state.navigate_tab_to_url(
                    new_id,
                    url,
                    true,
                    Some(restore),
                    CachePolicy::PreferCache,
                )
            } else {
                state.status_message = format!("Reopened '{}'", closed.title);
                None
            }
        }
        Message::NextTab => {
            if state
                .tabs
                .switch_next(state.viewport_width, state.theme_version, &state.theme)
            {
                state.focus = FocusTarget::Document;
                state.status_message = format!(
                    "Tab {}/{}: {}",
                    state.tabs.active_index() + 1,
                    state.tabs.len(),
                    state.tabs.active().title()
                );
            }
            None
        }
        Message::PrevTab => {
            if state
                .tabs
                .switch_prev(state.viewport_width, state.theme_version, &state.theme)
            {
                state.focus = FocusTarget::Document;
                state.status_message = format!(
                    "Tab {}/{}: {}",
                    state.tabs.active_index() + 1,
                    state.tabs.len(),
                    state.tabs.active().title()
                );
            }
            None
        }
        Message::SelectTab(index) => {
            if state.tabs.switch_to(
                index,
                state.viewport_width,
                state.theme_version,
                &state.theme,
            ) {
                state.focus = FocusTarget::Document;
                state.status_message = format!(
                    "Tab {}/{}: {}",
                    state.tabs.active_index() + 1,
                    state.tabs.len(),
                    state.tabs.active().title()
                );
            }
            None
        }
        // ==================== Outline Pane ====================
        Message::ToggleOutline => {
            if state.terminal_width < MIN_WIDTH_FOR_OUTLINE {
                state.status_message = format!(
                    "Terminal too narrow for Outline Pane (min {MIN_WIDTH_FOR_OUTLINE} cols)"
                );
                return None;
            }
            state.outline_open = !state.outline_open;
            if state.outline_open {
                let has_headings = !state.tabs.active().current_layout().headings.is_empty();
                state.focus = if has_headings {
                    FocusTarget::Outline
                } else {
                    FocusTarget::Document
                };
                state.status_message = "Outline Pane opened".to_string();
            } else {
                state.focus = FocusTarget::Document;
                state.status_message = "Outline Pane closed".to_string();
            }
            state.refresh_viewport_dimensions();
            None
        }
        Message::TogglePaneFocus => {
            if !state.outline_visible() {
                state.status_message = "Outline Pane is hidden (press b to open)".to_string();
                return None;
            }
            state.focus = match state.focus {
                FocusTarget::Document => FocusTarget::Outline,
                FocusTarget::Outline => FocusTarget::Document,
            };
            None
        }
        Message::FocusOutline => {
            if !state.outline_open {
                if state.terminal_width < MIN_WIDTH_FOR_OUTLINE {
                    state.status_message = "Terminal too narrow for Outline Pane".to_string();
                    return None;
                }
                state.outline_open = true;
                state.refresh_viewport_dimensions();
            }
            state.focus = FocusTarget::Outline;
            None
        }
        Message::OutlineDown => {
            let count = state.tabs.active().current_layout().headings.len();
            if count > 0 {
                let tab = state.tabs.active_mut();
                tab.outline_selected = (tab.outline_selected + 1).min(count - 1);
            }
            None
        }
        Message::OutlineUp => {
            let tab = state.tabs.active_mut();
            tab.outline_selected = tab.outline_selected.saturating_sub(1);
            None
        }
        Message::OutlineTop => {
            state.tabs.active_mut().outline_selected = 0;
            None
        }
        Message::OutlineBottom => {
            let count = state.tabs.active().current_layout().headings.len();
            if count > 0 {
                state.tabs.active_mut().outline_selected = count - 1;
            }
            None
        }
        Message::OutlineJump { return_focus } => {
            let vh = state.viewport_height;
            let vw = state.viewport_width;
            let tv = state.theme_version;
            let theme = &state.theme;
            let tab = state.tabs.active_mut();
            let selected = tab.outline_selected;
            let layout = tab.ensure_layout_with_theme(vw, tv, theme);
            let max_y = layout.max_scroll_y(vh);
            if let Some(heading) = layout.headings.get(selected).cloned() {
                tab.scroll_y = heading.row.min(max_y);
                state.status_message = format!("Jumped to H{}: {}", heading.level, heading.text);
                if return_focus {
                    state.focus = FocusTarget::Document;
                }
            }
            None
        }
        // ==================== In-Page Search ====================
        Message::StartSearch => {
            state.focus = FocusTarget::Document;
            state.mode = Mode::SearchInput;
            state.tabs.active_mut().clear_search();
            None
        }
        Message::SearchChar(c) => {
            let vw = state.viewport_width;
            let vh = state.viewport_height;
            let tv = state.theme_version;
            let theme = &state.theme;
            let tab = state.tabs.active_mut();
            tab.search_query.push(c);
            let _ = tab.ensure_layout_with_theme(vw, tv, theme);
            tab.recompute_search(true);
            let max_y = tab.current_layout().max_scroll_y(vh);
            tab.scroll_y = tab.scroll_y.min(max_y);
            None
        }
        Message::SearchBackspace => {
            let vw = state.viewport_width;
            let vh = state.viewport_height;
            let tv = state.theme_version;
            let theme = &state.theme;
            let tab = state.tabs.active_mut();
            tab.search_query.pop();
            let _ = tab.ensure_layout_with_theme(vw, tv, theme);
            tab.recompute_search(true);
            let max_y = tab.current_layout().max_scroll_y(vh);
            tab.scroll_y = tab.scroll_y.min(max_y);
            None
        }
        Message::SearchCommit => {
            state.mode = Mode::Normal;
            let tab = state.tabs.active();
            if tab.search_query.trim().is_empty() {
                state.status_message = "Search cleared".to_string();
            } else if tab.search_matches.is_empty() {
                state.status_message = format!("No matches for '{}'", tab.search_query);
            } else {
                let idx = tab.active_search_match.unwrap_or(0) + 1;
                state.status_message = format!(
                    "Found {} matches for '{}' (at {idx}/{}; n/N next/prev)",
                    tab.search_matches.len(),
                    tab.search_query,
                    tab.search_matches.len()
                );
            }
            None
        }
        Message::SearchCancel => {
            state.mode = Mode::Normal;
            state.tabs.active_mut().clear_search();
            state.status_message = "Search cancelled".to_string();
            None
        }
        Message::SearchNext => {
            state.step_search_match(true);
            None
        }
        Message::SearchPrev => {
            state.step_search_match(false);
            None
        }
        // ==================== Forms (Phase 5A) ====================
        Message::FocusNextField => {
            state.cycle_form_field(true);
            None
        }
        Message::FocusPrevField => {
            state.cycle_form_field(false);
            None
        }
        Message::ActivateFocusedField => {
            let field_id = state.tabs.active().focused_field?;
            let vw = state.viewport_width;
            let kind_tag = state
                .tabs
                .active()
                .active_document()
                .form_fields
                .get(field_id)
                .map(|f| match f.kind {
                    FormControlKind::Text { .. } | FormControlKind::Password { .. } => 0u8,
                    FormControlKind::Checkbox { .. } => 1,
                    FormControlKind::Radio { .. } => 2,
                    FormControlKind::Select { .. } => 3,
                    FormControlKind::Submit { .. } => 4,
                    FormControlKind::Hidden { .. } => 5,
                });

            match kind_tag {
                Some(0) => {
                    state.mode = Mode::FormInput { field_id };
                    state.status_message =
                        "Editing field (Enter: submit form, Esc: done, Ctrl+u: clear)".to_string();
                    None
                }
                Some(1) => {
                    let tv = state.theme_version;
                    let theme = &state.theme;
                    let tab = state.tabs.active_mut();
                    let changed =
                        toggle_checkbox(&mut tab.active_document_mut().form_fields, field_id);
                    if changed {
                        tab.invalidate_layout(vw, tv, theme);
                        state.status_message = "Toggled checkbox".to_string();
                    }
                    None
                }
                Some(2) => {
                    let tv = state.theme_version;
                    let theme = &state.theme;
                    let tab = state.tabs.active_mut();
                    let changed =
                        select_radio(&mut tab.active_document_mut().form_fields, field_id);
                    if changed {
                        tab.invalidate_layout(vw, tv, theme);
                        state.status_message = "Selected radio option".to_string();
                    }
                    None
                }
                Some(3) => {
                    let tv = state.theme_version;
                    let theme = &state.theme;
                    let tab = state.tabs.active_mut();
                    let changed = tab
                        .active_document_mut()
                        .form_fields
                        .get_mut(field_id)
                        .is_some_and(|f| f.cycle_select(true));
                    if changed {
                        tab.invalidate_layout(vw, tv, theme);
                        state.status_message = "Changed select option".to_string();
                    }
                    None
                }
                Some(4) => state.submit_form_for_field(field_id),
                _ => None,
            }
        }
        Message::FormCycleSelect { forward } => {
            let field_id = state.tabs.active().focused_field?;
            let vw = state.viewport_width;
            let tv = state.theme_version;
            let theme = &state.theme;
            let tab = state.tabs.active_mut();
            let changed = tab
                .active_document_mut()
                .form_fields
                .get_mut(field_id)
                .is_some_and(|f| f.cycle_select(forward));
            if changed {
                tab.invalidate_layout(vw, tv, theme);
                state.status_message = "Changed select option".to_string();
            }
            None
        }
        Message::FormEditChar(c) => {
            if let Mode::FormInput { field_id } = state.mode {
                let vw = state.viewport_width;
                let tv = state.theme_version;
                let theme = &state.theme;
                let tab = state.tabs.active_mut();
                if let Some(val) = tab
                    .active_document_mut()
                    .form_fields
                    .get_mut(field_id)
                    .and_then(|f| f.text_value_mut())
                {
                    val.push(c);
                    tab.invalidate_layout(vw, tv, theme);
                }
            }
            None
        }
        Message::FormEditBackspace => {
            if let Mode::FormInput { field_id } = state.mode {
                let vw = state.viewport_width;
                let tv = state.theme_version;
                let theme = &state.theme;
                let tab = state.tabs.active_mut();
                if let Some(val) = tab
                    .active_document_mut()
                    .form_fields
                    .get_mut(field_id)
                    .and_then(|f| f.text_value_mut())
                {
                    val.pop();
                    tab.invalidate_layout(vw, tv, theme);
                }
            }
            None
        }
        Message::FormEditClear => {
            if let Mode::FormInput { field_id } = state.mode {
                let vw = state.viewport_width;
                let tv = state.theme_version;
                let theme = &state.theme;
                let tab = state.tabs.active_mut();
                if let Some(val) = tab
                    .active_document_mut()
                    .form_fields
                    .get_mut(field_id)
                    .and_then(|f| f.text_value_mut())
                {
                    val.clear();
                    tab.invalidate_layout(vw, tv, theme);
                }
            }
            None
        }
        Message::FormEditExit => {
            state.mode = Mode::Normal;
            state.status_message =
                "Finished editing field (Ctrl+n next, Enter on Submit)".to_string();
            None
        }
        Message::FormEditSubmit => {
            if let Mode::FormInput { field_id } = state.mode {
                state.mode = Mode::Normal;
                state.submit_form_for_field(field_id)
            } else {
                None
            }
        }
        // ==================== Bookmarks & Global History (Phase 5C) ====================
        Message::ToggleBookmark => {
            let tab = state.tabs.active();
            let url = tab.address.clone();
            let title = tab.title().to_string();
            if url.starts_with("about:") || url.trim().is_empty() {
                state.status_message = "Cannot bookmark internal start page".to_string();
                return None;
            }
            if state.bookmarks.contains(&url) {
                state.bookmarks.remove_by_url(&url);
                let msg = format!("Removed bookmark: {title}");
                state.status_message = msg.clone();
                state.push_toast(msg, ToastLevel::Info);
            } else {
                state.bookmarks.add_or_update(url, title.clone());
                let msg = format!("Bookmark saved: {title}");
                state.status_message = msg.clone();
                state.push_toast(msg, ToastLevel::Success);
            }
            Some(Command::PersistBookmarks(state.bookmarks.clone()))
        }
        Message::OpenPicker(kind) => {
            state.picker.query.clear();
            state.picker.selected = 0;
            state.mode = Mode::Picker { kind };
            None
        }
        Message::PickerChar(c) => {
            state.picker.query.push(c);
            state.picker.selected = 0;
            None
        }
        Message::PickerBackspace => {
            state.picker.query.pop();
            state.picker.selected = 0;
            None
        }
        Message::PickerClear => {
            state.picker.query.clear();
            state.picker.selected = 0;
            None
        }
        Message::PickerDown => {
            if let Mode::Picker { kind } = state.mode {
                let count = state.picker_match_count(kind);
                if let Some(next) = (state.picker.selected + 1).checked_rem(count) {
                    state.picker.selected = next;
                }
            }
            None
        }
        Message::PickerUp => {
            if let Mode::Picker { kind } = state.mode {
                let count = state.picker_match_count(kind);
                if let Some(last) = count.checked_sub(1) {
                    state.picker.selected = if state.picker.selected == 0 {
                        last
                    } else {
                        state.picker.selected - 1
                    };
                }
            }
            None
        }
        Message::PickerSwitchKind => {
            if let Mode::Picker { kind } = state.mode {
                state.mode = Mode::Picker {
                    kind: kind.toggled(),
                };
                state.picker.selected = 0;
            }
            None
        }
        Message::PickerSelect { open_in_new_tab } => {
            let Mode::Picker { kind } = state.mode else {
                return None;
            };
            let Some(raw_url) = state.picker_selected_url(kind) else {
                state.mode = Mode::Normal;
                state.status_message = "No entry selected".to_string();
                return None;
            };
            state.mode = Mode::Normal;
            let Ok(url) = Url::parse(&raw_url) else {
                state.status_message = format!("Invalid stored URL: {raw_url}");
                return None;
            };
            if open_in_new_tab {
                let new_tab_id = state.tabs.open_new_tab(
                    state.viewport_width,
                    state.theme_version,
                    &state.theme,
                    true,
                );
                state.focus = FocusTarget::Document;
                state.navigate_tab_to_url(new_tab_id, url, true, None, CachePolicy::Default)
            } else {
                let tab_id = state.tabs.active().id;
                state.focus = FocusTarget::Document;
                state.navigate_tab_to_url(tab_id, url, true, None, CachePolicy::Default)
            }
        }
        Message::PickerDeleteSelected => {
            let Mode::Picker { kind } = state.mode else {
                return None;
            };
            let url = state.picker_selected_url(kind)?;
            match kind {
                PickerKind::Bookmarks => {
                    state.bookmarks.remove_by_url(&url);
                    let remaining = state.picker_match_count(kind);
                    if remaining == 0 {
                        state.picker.selected = 0;
                    } else if state.picker.selected >= remaining {
                        state.picker.selected = remaining - 1;
                    }
                    state.status_message = format!("Deleted bookmark: {url}");
                    Some(Command::PersistBookmarks(state.bookmarks.clone()))
                }
                PickerKind::History => {
                    state.global_history.remove_by_url(&url);
                    let remaining = state.picker_match_count(kind);
                    if remaining == 0 {
                        state.picker.selected = 0;
                    } else if state.picker.selected >= remaining {
                        state.picker.selected = remaining - 1;
                    }
                    state.status_message = format!("Removed from history: {url}");
                    Some(Command::PersistHistory(state.global_history.clone()))
                }
            }
        }
        Message::PickerClose => {
            state.mode = Mode::Normal;
            state.status_message = "Closed picker".to_string();
            None
        }
        // ==================== Export, Download & Mouse (Phase 7) ====================
        Message::ExportMarkdown => {
            let doc = state.tabs.active().active_document().clone();
            state.status_message = "Exporting Markdown...".to_string();
            Some(Command::ExportDocument {
                format: ExportFormat::Markdown,
                document: Box::new(doc),
            })
        }
        Message::ExportPlainText => {
            let doc = state.tabs.active().active_document().clone();
            state.status_message = "Exporting plain text...".to_string();
            Some(Command::ExportDocument {
                format: ExportFormat::PlainText,
                document: Box::new(doc),
            })
        }
        Message::DownloadTarget => {
            let raw = state
                .tabs
                .active()
                .focused_link_href()
                .map(str::to_string)
                .unwrap_or_else(|| state.tabs.active().address.clone());
            match Url::parse(&raw) {
                Ok(url) if matches!(url.scheme(), "http" | "https") => {
                    state.status_message = format!("Downloading {url}...");
                    state.push_toast(format!("Downloading {url}"), ToastLevel::Info);
                    Some(Command::DownloadUrl { url })
                }
                _ => {
                    let msg = "Download requires an http(s):// link or page URL".to_string();
                    state.status_message = msg.clone();
                    state.push_toast(msg, ToastLevel::Warning);
                    None
                }
            }
        }
        Message::MouseClick { col, row } => {
            let frame_area = Rect::new(0, 0, state.terminal_width, state.terminal_height);

            // 0. Floating Verify modal intercepts clicks.
            if state.mode == Mode::Verify {
                let modal = VerifyModal::modal_rect(frame_area);
                let inside = col >= modal.x
                    && col < modal.x.saturating_add(modal.width)
                    && row >= modal.y
                    && row < modal.y.saturating_add(modal.height);
                if !inside {
                    state.mode = Mode::Normal;
                }
                return None;
            }

            // 1. Floating Help modal intercepts clicks.
            if matches!(state.mode, Mode::Help { .. }) {
                let modal = HelpModal::modal_rect(frame_area);
                let inside = col >= modal.x
                    && col < modal.x.saturating_add(modal.width)
                    && row >= modal.y
                    && row < modal.y.saturating_add(modal.height);
                if !inside {
                    state.mode = Mode::Normal;
                }
                return None;
            }

            // 2. Floating Picker modal intercepts clicks.
            if let Mode::Picker { kind } = state.mode {
                let modal_rect = PickerModal::modal_rect(frame_area);
                let inside = col >= modal_rect.x
                    && col < modal_rect.x.saturating_add(modal_rect.width)
                    && row >= modal_rect.y
                    && row < modal_rect.y.saturating_add(modal_rect.height);
                if !inside {
                    state.mode = Mode::Normal;
                    return None;
                }
                let hit_idx = {
                    let items: Vec<PickerItem<'_>> = match kind {
                        PickerKind::Bookmarks => state
                            .bookmarks
                            .search(&state.picker.query)
                            .into_iter()
                            .map(|b| PickerItem {
                                title: b.title.as_str(),
                                url: b.url.as_str(),
                                meta: "★".to_string(),
                            })
                            .collect(),
                        PickerKind::History => state
                            .global_history
                            .search(&state.picker.query)
                            .into_iter()
                            .map(|h| PickerItem {
                                title: h.title.as_str(),
                                url: h.url.as_str(),
                                meta: format!("{}x", h.visit_count),
                            })
                            .collect(),
                    };
                    PickerModal::new(
                        kind.label(),
                        &state.picker.query,
                        &items,
                        state.picker.selected,
                    )
                    .item_at_row(frame_area, col, row)
                };
                if let Some(idx) = hit_idx {
                    state.picker.selected = idx;
                    return update(
                        state,
                        Message::PickerSelect {
                            open_in_new_tab: false,
                        },
                    );
                }
                return None;
            }

            let (tab_area, addr_area, outline_area, doc_area) = state.frame_areas();

            // 3. TabBar click -> switch tabs.
            let clicked_tab = {
                let items = state.tabs.tab_items();
                TabBar::new(&items, state.tabs.active_index())
                    .spinner_frame(state.spinner_frame)
                    .outline_open(state.outline_visible())
                    .tab_at_column(tab_area, col, row)
            };
            if let Some(idx) = clicked_tab {
                state.mode = Mode::Normal;
                return update(state, Message::SelectTab(idx));
            }

            // 4. AddressBar click -> Back [<], Forward [>], or focus URL editor.
            if let Some(hit) = AddressBar::hit_test(addr_area, col, row) {
                return match hit {
                    AddressBarHit::Back => update(state, Message::HistoryBack),
                    AddressBarHit::Forward => update(state, Message::HistoryForward),
                    AddressBarHit::Input => {
                        if state.mode != Mode::AddressInput {
                            update(state, Message::OpenAddressBar)
                        } else {
                            None
                        }
                    }
                };
            }

            if state.mode == Mode::AddressInput {
                state.mode = Mode::Normal;
            }

            // 5. OutlinePane click -> select & jump directly to heading.
            if let Some(o_area) = outline_area {
                let clicked_heading = {
                    let tab = state.tabs.active();
                    OutlinePane::new(&tab.current_layout().headings, tab.outline_selected)
                        .heading_at_row(o_area, col, row)
                };
                if let Some(h_idx) = clicked_heading {
                    state.tabs.active_mut().outline_selected = h_idx;
                    state.focus = FocusTarget::Outline;
                    return update(state, Message::OutlineJump { return_focus: true });
                }
            }

            // 6. DocumentView click -> focus/follow link or focus/activate form control.
            if col > doc_area.x
                && col + 1 < doc_area.x.saturating_add(doc_area.width)
                && row > doc_area.y
                && row + 1 < doc_area.y.saturating_add(doc_area.height)
            {
                state.focus = FocusTarget::Document;
                let rel_row = (row - (doc_area.y + 1)) as usize;
                let rel_col = (col - (doc_area.x + 1)) as usize;

                let (hit_link, hit_field) = {
                    let tab = state.tabs.active();
                    let abs_row = tab.scroll_y.saturating_add(rel_row);
                    let layout = tab.current_layout();
                    let line = layout.lines.get(abs_row);
                    let skip_x = if line.is_some_and(|l| l.scrollable_x) {
                        tab.scroll_x
                    } else {
                        0
                    };
                    let abs_col = rel_col.saturating_add(skip_x);
                    (
                        layout.link_at(abs_row, abs_col),
                        layout.field_at_row(abs_row),
                    )
                };

                if let Some(link_id) = hit_link {
                    state.tabs.active_mut().focused_field = None;
                    state.tabs.active_mut().focused_link = Some(link_id);
                    return state.follow_link_by_id(link_id, false);
                }
                if let Some(field_id) = hit_field {
                    state.tabs.active_mut().focused_link = None;
                    state.tabs.active_mut().focused_field = Some(field_id);
                    return update(state, Message::ActivateFocusedField);
                }
            }
            None
        }
        Message::MouseMiddleClick { col, row } => {
            if state.mode != Mode::Normal {
                return None;
            }
            let (tab_area, _, _, _) = state.frame_areas();
            let clicked_tab = {
                let items = state.tabs.tab_items();
                TabBar::new(&items, state.tabs.active_index())
                    .spinner_frame(state.spinner_frame)
                    .outline_open(state.outline_visible())
                    .tab_at_column(tab_area, col, row)
            };
            if let Some(idx) = clicked_tab
                && let Some((closed_id, closed_tab)) = state.tabs.close_tab_at(
                    idx,
                    state.viewport_width,
                    state.theme_version,
                    &state.theme,
                )
            {
                state.status_message = if closed_tab {
                    format!("Closed tab ({} open, press u to reopen)", state.tabs.len())
                } else {
                    "Reset tab to Start Page".to_string()
                };
                return Some(Command::AbortTabFetch { tab_id: closed_id });
            }
            None
        }
        Message::MouseScrollUp { col, row } => {
            match state.mode {
                Mode::Help { .. } => return update(state, Message::HelpScrollUp(3)),
                Mode::Picker { .. } => return update(state, Message::PickerUp),
                _ => {}
            }
            let (_, _, outline_area, _) = state.frame_areas();
            if let Some(o_area) = outline_area
                && col >= o_area.x
                && col < o_area.x.saturating_add(o_area.width)
                && row >= o_area.y
                && row < o_area.y.saturating_add(o_area.height)
            {
                return update(state, Message::OutlineUp);
            }
            update(state, Message::ScrollUp(3))
        }
        Message::MouseScrollDown { col, row } => {
            match state.mode {
                Mode::Help { .. } => return update(state, Message::HelpScrollDown(3)),
                Mode::Picker { .. } => return update(state, Message::PickerDown),
                _ => {}
            }
            let (_, _, outline_area, _) = state.frame_areas();
            if let Some(o_area) = outline_area
                && col >= o_area.x
                && col < o_area.x.saturating_add(o_area.width)
                && row >= o_area.y
                && row < o_area.y.saturating_add(o_area.height)
            {
                return update(state, Message::OutlineDown);
            }
            update(state, Message::ScrollDown(3))
        }
        // ==================== Service Verification (Phase 9) ====================
        Message::AutoVerifyCdp { visible } => {
            state.mode = Mode::Normal;
            let tab = state.tabs.active_mut();
            let Some(url) = tab
                .current_url
                .clone()
                .filter(|u| matches!(u.scheme(), "http" | "https"))
            else {
                let msg = "CDP verification applies to http(s):// pages".to_string();
                state.status_message = msg.clone();
                state.push_toast(msg, ToastLevel::Info);
                return None;
            };
            tab.active_request_id = tab.active_request_id.wrapping_add(1);
            let request_id = tab.active_request_id;
            let tab_id = tab.id;
            tab.loading = true;
            let label = if visible {
                "interactive Chromium CDP window"
            } else {
                "headless Chromium CDP"
            };
            let msg = format!("Verifying via {label}...");
            state.status_message = msg.clone();
            state.push_toast(msg, ToastLevel::Info);
            Some(Command::SolveWithCdp {
                tab_id,
                request_id,
                url,
                visible,
            })
        }
        Message::StopCdp => Some(Command::StopCdp),
        Message::ToggleHttpsOnly => Some(Command::ToggleHttpsOnly),
        Message::ToggleBlocker => Some(Command::ToggleBlocker),
        Message::ShowPrivacyStatus => Some(Command::ShowPrivacyStatus),
        Message::ToggleImages => {
            let tab = state.tabs.active();
            let tab_id = tab.id;
            let request_id = tab.active_request_id;
            let document = Box::new(tab.full_document.clone());
            Some(Command::ToggleImages {
                tab_id,
                request_id,
                document,
            })
        }
        Message::SetImageProtocol(proto) => Some(Command::SetImageProtocol(proto)),
        Message::OpenPipePrompt => {
            state.command_palette.buffer = "pipe ".to_string();
            state.command_palette.history_idx = None;
            state.mode = Mode::CommandInput;
            None
        }
        Message::PipeActivePage { cmd_line, markdown } => {
            let active_doc = state.tabs.active().active_document().clone();
            let stdin_text = if markdown {
                browser_core::to_markdown(&active_doc)
            } else {
                browser_core::to_plain_text(&active_doc)
            };
            let new_tab_id = state.tabs.open_new_tab(
                state.viewport_width,
                state.theme_version,
                &state.theme,
                true,
            );
            let tab = state.tabs.active_mut();
            tab.active_request_id = tab.active_request_id.wrapping_add(1);
            let request_id = tab.active_request_id;
            tab.loading = true;
            let msg = format!("Piping page to '{cmd_line}'...");
            state.status_message = msg.clone();
            state.push_toast(msg, ToastLevel::Info);
            Some(Command::PipeDocument {
                tab_id: new_tab_id,
                request_id,
                cmd_line,
                stdin_text,
            })
        }
        Message::SavePageOffline => {
            let doc = Box::new(state.tabs.active().active_document().clone());
            Some(Command::SaveOffline { document: doc })
        }
        Message::OpenSavedArchive => {
            let tab = state.tabs.active_mut();
            tab.active_request_id = tab.active_request_id.wrapping_add(1);
            let tab_id = tab.id;
            let request_id = tab.active_request_id;
            Some(Command::OpenSavedArchive { tab_id, request_id })
        }
        Message::OpenVerifyModal => {
            if state
                .tabs
                .active()
                .current_url
                .as_ref()
                .is_none_or(|u| !matches!(u.scheme(), "http" | "https"))
            {
                let msg = "Verification applies to http(s):// pages".to_string();
                state.status_message = msg.clone();
                state.push_toast(msg, ToastLevel::Info);
                return None;
            }
            state.verify.buffer.clear();
            state.mode = Mode::Verify;
            None
        }
        Message::VerifyChar(c) => {
            state.verify.buffer.push(c);
            None
        }
        Message::VerifyBackspace => {
            state.verify.buffer.pop();
            None
        }
        Message::VerifyClear => {
            state.verify.buffer.clear();
            None
        }
        Message::VerifyPasteClipboard => Some(Command::PasteClipboard),
        Message::VerifyClipboardLoaded(text) => {
            if state.mode == Mode::Verify {
                state.verify.buffer = text;
                state.push_toast(
                    format!(
                        "Pasted {} chars from clipboard — press Enter to apply",
                        state.verify.buffer.chars().count()
                    ),
                    ToastLevel::Info,
                );
            }
            None
        }
        Message::VerifyOpenBrowser => {
            let target = state.tabs.active().address.clone();
            if target.starts_with("http://") || target.starts_with("https://") {
                Some(Command::OpenExternal { url: target })
            } else {
                None
            }
        }
        Message::VerifySubmit => {
            let raw_input = state.verify.buffer.trim().to_string();
            state.mode = Mode::Normal;
            if raw_input.is_empty() {
                state.status_message = "Verification cancelled (empty input)".to_string();
                return None;
            }
            let tab = state.tabs.active();
            let url = tab.current_url.clone()?;
            let tab_id = tab.id;
            state.status_message = "Applying verification credentials...".to_string();
            Some(Command::ApplyVerification {
                tab_id,
                url,
                raw_input,
            })
        }
        Message::VerifyClose => {
            state.mode = Mode::Normal;
            state.status_message = "Closed verification modal".to_string();
            None
        }
        Message::VerificationApplied { tab_id, summary } => {
            state.status_message = summary.clone();
            state.push_toast(summary, ToastLevel::Success);
            let url = state
                .tabs
                .find_by_id_mut(tab_id)
                .and_then(|t| t.current_url.clone());
            if let Some(url) = url
                && let Some(tab) = state.tabs.find_by_id_mut(tab_id)
            {
                tab.active_request_id = tab.active_request_id.wrapping_add(1);
                let request_id = tab.active_request_id;
                tab.loading = true;
                return Some(Command::Fetch {
                    tab_id,
                    request_id,
                    url,
                    cache_policy: CachePolicy::Reload,
                });
            }
            None
        }
        // ==================== Command Palette & Code/Visual Yank (Phase 11) ====================
        Message::OpenCommandPalette => {
            state.command_palette.buffer.clear();
            state.command_palette.history_idx = None;
            state.mode = Mode::CommandInput;
            None
        }
        Message::CommandChar(c) => {
            state.command_palette.buffer.push(c);
            state.command_palette.history_idx = None;
            None
        }
        Message::CommandBackspace => {
            state.command_palette.buffer.pop();
            state.command_palette.history_idx = None;
            None
        }
        Message::CommandClear => {
            state.command_palette.buffer.clear();
            state.command_palette.history_idx = None;
            None
        }
        Message::CommandComplete => {
            if let Some(completed) = complete_command(&state.command_palette.buffer) {
                state.command_palette.buffer = completed.to_string();
            }
            None
        }
        Message::CommandHistoryPrev => {
            let len = state.command_palette.history.len();
            if len == 0 {
                return None;
            }
            let next_idx = match state.command_palette.history_idx {
                None => len - 1,
                Some(idx) => idx.saturating_sub(1),
            };
            state.command_palette.history_idx = Some(next_idx);
            state.command_palette.buffer = state.command_palette.history[next_idx].clone();
            None
        }
        Message::CommandHistoryNext => {
            let len = state.command_palette.history.len();
            if let Some(idx) = state.command_palette.history_idx {
                if idx + 1 < len {
                    let next_idx = idx + 1;
                    state.command_palette.history_idx = Some(next_idx);
                    state.command_palette.buffer = state.command_palette.history[next_idx].clone();
                } else {
                    state.command_palette.history_idx = None;
                    state.command_palette.buffer.clear();
                }
            }
            None
        }
        Message::CommandCancel => {
            state.mode = Mode::Normal;
            state.status_message = "Command cancelled".to_string();
            None
        }
        Message::CommandSubmit => {
            let raw = state.command_palette.buffer.trim().to_string();
            state.mode = Mode::Normal;
            if raw.is_empty() {
                return None;
            }
            if state
                .command_palette
                .history
                .last()
                .is_none_or(|prev| prev != &raw)
            {
                if state.command_palette.history.len() >= 100 {
                    state.command_palette.history.remove(0);
                }
                state.command_palette.history.push(raw.clone());
            }
            state.command_palette.history_idx = None;
            execute_palette_command(state, &raw)
        }
        Message::YankNearestCodeBlock => {
            let vh = state.viewport_height;
            let tab = state.tabs.active();
            let Some(block_row) = tab.current_layout().nearest_yank_block(tab.scroll_y, vh) else {
                let msg = "No code or math block found on this page".to_string();
                state.status_message = msg.clone();
                state.push_toast(msg, ToastLevel::Info);
                return None;
            };
            let label = block_row.label.clone();
            let text = match tab.active_document().blocks.get(block_row.block_index) {
                Some(DocBlock::CodeBlock { content, .. }) => content.clone(),
                Some(DocBlock::MathBlock { raw, rendered }) => {
                    if raw.trim().is_empty() {
                        rendered.clone()
                    } else {
                        raw.clone()
                    }
                }
                _ => return None,
            };
            let line_count = text.lines().count().max(1);
            let msg = format!("Yanked {label} ({line_count} lines)");
            state.status_message = msg.clone();
            state.push_toast(msg, ToastLevel::Success);
            Some(Command::CopyToClipboard { text, label })
        }
        Message::EnterVisualSelect => {
            let tab = state.tabs.active();
            let total = tab.current_layout().line_count();
            if total == 0 {
                state.status_message = "Page is empty".to_string();
                return None;
            }
            let row = tab.scroll_y.min(total - 1);
            state.focus = FocusTarget::Document;
            state.mode = Mode::VisualSelect {
                anchor: row,
                cursor: row,
            };
            state.status_message =
                "VISUAL: j/k select lines, y/Enter yank to clipboard, Esc cancel".to_string();
            None
        }
        Message::VisualMove(delta) => {
            if let Mode::VisualSelect { anchor, cursor } = state.mode {
                let total = state.tabs.active().current_layout().line_count();
                if total == 0 {
                    state.mode = Mode::Normal;
                    return None;
                }
                let next = if delta >= 0 {
                    cursor.saturating_add(delta as usize).min(total - 1)
                } else {
                    cursor.saturating_sub(delta.unsigned_abs())
                };
                state.mode = Mode::VisualSelect {
                    anchor,
                    cursor: next,
                };
                let vh = state.viewport_height.max(1) as usize;
                let max_y = state.max_scroll_y();
                let tab = state.tabs.active_mut();
                if next < tab.scroll_y {
                    tab.scroll_y = next;
                } else if next >= tab.scroll_y.saturating_add(vh) {
                    tab.scroll_y = next.saturating_sub(vh - 1).min(max_y);
                }
                let count = anchor.abs_diff(next) + 1;
                state.status_message = format!("VISUAL: {count} line(s) selected (y/Enter yank)");
            }
            None
        }
        Message::VisualTop => {
            if let Mode::VisualSelect { anchor, .. } = state.mode {
                state.mode = Mode::VisualSelect { anchor, cursor: 0 };
                state.tabs.active_mut().scroll_y = 0;
                let count = anchor + 1;
                state.status_message = format!("VISUAL: {count} line(s) selected (y/Enter yank)");
            }
            None
        }
        Message::VisualBottom => {
            if let Mode::VisualSelect { anchor, .. } = state.mode {
                let total = state.tabs.active().current_layout().line_count();
                if total > 0 {
                    let last = total - 1;
                    state.mode = Mode::VisualSelect {
                        anchor,
                        cursor: last,
                    };
                    let max_y = state.max_scroll_y();
                    state.tabs.active_mut().scroll_y = max_y;
                    let count = anchor.abs_diff(last) + 1;
                    state.status_message =
                        format!("VISUAL: {count} line(s) selected (y/Enter yank)");
                }
            }
            None
        }
        Message::VisualYank => {
            let Mode::VisualSelect { anchor, cursor } = state.mode else {
                return None;
            };
            state.mode = Mode::Normal;
            let text = state
                .tabs
                .active()
                .current_layout()
                .extract_plain_lines(anchor, cursor);
            let count = anchor.abs_diff(cursor) + 1;
            let label = format!("{count} selected line(s)");
            let msg = format!("Yanked {label}");
            state.status_message = msg.clone();
            state.push_toast(msg, ToastLevel::Success);
            Some(Command::CopyToClipboard { text, label })
        }
        Message::VisualCancel => {
            state.mode = Mode::Normal;
            state.status_message = "Exited Visual selection".to_string();
            None
        }
        // ==================== Help & Theme (Phase 6) ====================
        Message::OpenHelp => {
            state.mode = Mode::Help { scroll: 0 };
            None
        }
        Message::HelpScrollDown(lines) => {
            if let Mode::Help { scroll } = &mut state.mode {
                let max = HelpModal::line_count(state.keybindings.help_entries.len());
                *scroll = scroll.saturating_add(lines).min(max);
            }
            None
        }
        Message::HelpScrollUp(lines) => {
            if let Mode::Help { scroll } = &mut state.mode {
                *scroll = scroll.saturating_sub(lines);
            }
            None
        }
        Message::HelpClose => {
            state.mode = Mode::Normal;
            None
        }
        Message::CycleTheme => {
            let next = state.theme_preset.next();
            update(state, Message::SetTheme(next))
        }
        Message::SetTheme(preset) => {
            let preserve_bidi = state.theme.bidi_shaping;
            state.theme_preset = preset;
            state.theme = Theme::from_preset(preset);
            state.theme.bidi_shaping = preserve_bidi;
            state.theme_version = state.theme_version.wrapping_add(1);
            let w = state.viewport_width;
            let tv = state.theme_version;
            let theme = &state.theme;
            let _ = state
                .tabs
                .active_mut()
                .ensure_layout_with_theme(w, tv, theme);
            let msg = format!("Theme switched to '{}'", state.theme.name);
            state.status_message = msg.clone();
            state.push_toast(msg, ToastLevel::Info);
            None
        }
        Message::ToggleBidiShaping => {
            state.theme.bidi_shaping = !state.theme.bidi_shaping;
            state.theme_version = state.theme_version.wrapping_add(1);
            let w = state.viewport_width;
            let tv = state.theme_version;
            let theme = &state.theme;
            let _ = state
                .tabs
                .active_mut()
                .ensure_layout_with_theme(w, tv, theme);
            let label = if state.theme.bidi_shaping {
                "ON"
            } else {
                "OFF"
            };
            let msg = format!("BiDi / RTL text shaping: {label}");
            state.status_message = msg.clone();
            state.push_toast(msg, ToastLevel::Info);
            None
        }
        // ==================== Reader Mode & View Source ====================
        Message::ToggleReaderMode => {
            let vw = state.viewport_width;
            let vh = state.viewport_height;
            let tv = state.theme_version;
            let theme = &state.theme;
            match state
                .tabs
                .active_mut()
                .toggle_reader_mode(vw, vh, tv, theme)
            {
                Ok(true) => {
                    state.status_message =
                        "Reader Mode ON (press R to return to full DOM)".to_string();
                }
                Ok(false) => {
                    state.status_message = "Reader Mode OFF (full DOM restored)".to_string();
                }
                Err(msg) => {
                    state.status_message = msg.to_string();
                }
            }
            None
        }
        Message::ToggleViewSource => {
            let vw = state.viewport_width;
            let vh = state.viewport_height;
            let tv = state.theme_version;
            let theme = &state.theme;
            match state
                .tabs
                .active_mut()
                .toggle_source_view(vw, vh, tv, theme)
            {
                Ok(true) => {
                    state.status_message = "View Source ON (press v to return)".to_string();
                }
                Ok(false) => {
                    state.status_message = "View Source OFF".to_string();
                }
                Err(msg) => {
                    state.status_message = msg.to_string();
                    state.push_toast(msg, ToastLevel::Info);
                }
            }
            None
        }
        // ==================== History & External ====================
        Message::HistoryBack => {
            let tab_id = state.tabs.active().id;
            if !state.tabs.active().history.can_go_back() {
                state.status_message = "At start of history".to_string();
                return None;
            }
            state.tabs.active_mut().save_current_history_view();
            let entry = state.tabs.active_mut().history.go_back().cloned()?;
            let restore = PendingRestore {
                scroll_y: entry.scroll_y,
                scroll_x: entry.scroll_x,
                focused_link: entry.focused_link,
                fragment: None,
            };
            state.navigate_tab_to_url(
                tab_id,
                entry.url,
                false,
                Some(restore),
                CachePolicy::PreferCache,
            )
        }
        Message::HistoryForward => {
            let tab_id = state.tabs.active().id;
            if !state.tabs.active().history.can_go_forward() {
                state.status_message = "At end of history".to_string();
                return None;
            }
            state.tabs.active_mut().save_current_history_view();
            let entry = state.tabs.active_mut().history.go_forward().cloned()?;
            let restore = PendingRestore {
                scroll_y: entry.scroll_y,
                scroll_x: entry.scroll_x,
                focused_link: entry.focused_link,
                fragment: None,
            };
            state.navigate_tab_to_url(
                tab_id,
                entry.url,
                false,
                Some(restore),
                CachePolicy::PreferCache,
            )
        }
        Message::CopyCurrentUrl => Some(Command::CopyToClipboard {
            text: state.tabs.active().address.clone(),
            label: "Page URL".to_string(),
        }),
        Message::CopyFocusedLinkUrl => {
            if let Some(href) = state.tabs.active().focused_link_href() {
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
                .tabs
                .active()
                .focused_link_href()
                .map(str::to_string)
                .unwrap_or_else(|| state.tabs.active().address.clone());
            if target.starts_with("about:") {
                state.status_message = "Cannot open internal about: page externally".to_string();
                None
            } else {
                Some(Command::OpenExternal { url: target })
            }
        }
        Message::Reload => {
            let tab_id = state.tabs.active().id;
            let Some(url) = state.tabs.active().current_url.clone() else {
                state.status_message = "Nothing to reload".to_string();
                return None;
            };
            if url.scheme() == "about" {
                state.status_message = "Start Page reloaded".to_string();
                return None;
            }
            let tab = state.tabs.active_mut();
            tab.pending_restore = Some(PendingRestore {
                scroll_y: tab.scroll_y,
                scroll_x: tab.scroll_x,
                focused_link: tab.focused_link,
                fragment: None,
            });
            tab.active_request_id = tab.active_request_id.wrapping_add(1);
            let request_id = tab.active_request_id;
            tab.loading = true;
            state.status_message = format!("Reloading {url}...");
            Some(Command::Fetch {
                tab_id,
                request_id,
                url,
                cache_policy: CachePolicy::Reload,
            })
        }
        Message::ClearCache => Some(Command::ClearCache),
        Message::ClearCookies => Some(Command::ClearCookies),
        Message::Navigate(raw) => {
            let tab_id = state.tabs.active().id;
            let trimmed = raw.trim();
            if trimmed.to_ascii_lowercase().starts_with("about:")
                && let Ok(about_url) = Url::parse(trimmed)
            {
                return state.navigate_tab_to_url(
                    tab_id,
                    about_url,
                    true,
                    None,
                    CachePolicy::Default,
                );
            }
            match resolve_address_input_with_bangs(
                &raw,
                &state.search_engine_template,
                &state.bangs,
            ) {
                Ok(url) => state.navigate_tab_to_url(tab_id, url, true, None, CachePolicy::Default),
                Err(err) => {
                    let vw = state.viewport_width;
                    let tv = state.theme_version;
                    let theme = &state.theme;
                    let tab = state.tabs.active_mut();
                    tab.address = raw.clone();
                    tab.loading = false;
                    tab.set_full_document(
                        Document::error_page(&raw, &err.to_string()),
                        vw,
                        tv,
                        theme,
                    );
                    state.status_message = err.to_string();
                    None
                }
            }
        }
        Message::PageLoaded {
            tab_id,
            request_id,
            document,
            from_cache,
            revalidated,
            challenge,
        } => {
            let vw = state.viewport_width;
            let vh = state.viewport_height;
            let tv = state.theme_version;
            let theme = &state.theme;
            let is_active = state.tabs.active().id == tab_id;
            let tab = state.tabs.find_by_id_mut(tab_id)?;
            if request_id != tab.active_request_id {
                return None;
            }

            let final_url = document.url.clone();
            if let Some(ref url) = final_url {
                tab.address = url.to_string();
                tab.current_url = Some(url.clone());
            }
            let title = document.title.clone();
            tab.history
                .update_current_metadata(final_url.as_ref(), &title);
            tab.set_full_document(*document, vw, tv, theme);

            let blocks = tab.active_document().blocks.len();
            let headings = tab.active_document().headings.len();
            let rows = tab.current_layout().line_count();
            let cache_tag = if revalidated {
                " [304]"
            } else if from_cache {
                " [cached]"
            } else {
                ""
            };
            let mut status =
                format!("Loaded{cache_tag} ({blocks} blocks, {rows} lines, {headings} headings)");

            if let Some(restore) = tab.pending_restore.take() {
                if let Some(ref frag) = restore.fragment {
                    status = jump_tab_to_fragment(tab, frag, vw, vh, tv, theme);
                } else {
                    let layout = tab.ensure_layout_with_theme(vw, tv, theme);
                    let max_y = layout.max_scroll_y(vh);
                    let max_x = layout.max_scroll_x(vw);
                    tab.scroll_y = restore.scroll_y.min(max_y);
                    tab.scroll_x = restore.scroll_x.min(max_x);
                    tab.focused_link = restore
                        .focused_link
                        .filter(|&id| id < tab.active_document().links.len());
                }
            }
            tab.loading = false;
            if is_active {
                if let Some(ref info) = challenge {
                    let msg = format!(
                        "{} challenge ({}) — press 'gV' for headless CDP or 'V' for options",
                        info.provider.name(),
                        info.status
                    );
                    state.status_message = msg.clone();
                    state.push_toast(msg, ToastLevel::Warning);
                } else {
                    state.status_message = status;
                }
            }
            if challenge.is_none()
                && state.record_global_history
                && let Some(ref url) = final_url
                && matches!(url.scheme(), "http" | "https")
                && state.global_history.record_visit(url.as_str(), &title)
            {
                return Some(Command::PersistHistory(state.global_history.clone()));
            }
            None
        }
        Message::LoadFailed {
            tab_id,
            request_id,
            target,
            error,
        } => {
            let vw = state.viewport_width;
            let tv = state.theme_version;
            let theme = &state.theme;
            let is_active = state.tabs.active().id == tab_id;
            let tab = state.tabs.find_by_id_mut(tab_id)?;
            if request_id != tab.active_request_id {
                return None;
            }
            tab.loading = false;
            tab.pending_restore = None;
            tab.set_full_document(Document::error_page(&target, &error), vw, tv, theme);
            if is_active {
                state.status_message = format!("Error: {error}");
            }
            None
        }
        Message::StatusNote(note) => {
            let level = if note.to_ascii_lowercase().contains("error")
                || note.to_ascii_lowercase().contains("failed")
            {
                ToastLevel::Error
            } else {
                ToastLevel::Success
            };
            state.status_message = note.clone();
            state.push_toast(note, level);
            None
        }
        Message::PrefixKey(c) => {
            state.pending_key = Some(c);
            None
        }
        Message::Resize(w, h) => {
            state.terminal_width = w;
            state.terminal_height = h;
            if !state.outline_visible() && state.focus == FocusTarget::Outline {
                state.focus = FocusTarget::Document;
            }
            state.refresh_viewport_dimensions();
            if matches!(state.mode, Mode::LinkHints { .. }) {
                let tab = state.tabs.active();
                state.link_hints.hints = generate_visible_hints(
                    tab.current_layout(),
                    tab.scroll_y,
                    state.viewport_height,
                );
                state.link_hints.typed.clear();
            }
            None
        }
        Message::Tick => {
            if state.tabs.any_loading() {
                state.spinner_frame = state.spinner_frame.wrapping_add(1);
            }
            if let Some(ref mut toast) = state.toast {
                if toast.ttl_ticks <= 1 {
                    state.toast = None;
                } else {
                    toast.ttl_ticks -= 1;
                }
            }
            None
        }
        Message::Noop => None,
    }
}

fn execute_palette_command(state: &mut AppState, raw: &str) -> Option<Command> {
    let action = match parse_command(raw) {
        Ok(a) => a,
        Err(err) => {
            state.status_message = err.clone();
            state.push_toast(err, ToastLevel::Error);
            return None;
        }
    };

    match action {
        PaletteAction::Navigate(target) => update(state, Message::Navigate(target)),
        PaletteAction::OpenNewTab(target) => {
            let new_tab_id = state.tabs.open_new_tab(
                state.viewport_width,
                state.theme_version,
                &state.theme,
                true,
            );
            state.focus = FocusTarget::Document;
            let trimmed = target.trim();
            if trimmed.to_ascii_lowercase().starts_with("about:")
                && let Ok(about_url) = Url::parse(trimmed)
            {
                return state.navigate_tab_to_url(
                    new_tab_id,
                    about_url,
                    true,
                    None,
                    CachePolicy::Default,
                );
            }
            match resolve_address_input_with_bangs(
                trimmed,
                &state.search_engine_template,
                &state.bangs,
            ) {
                Ok(url) => {
                    state.navigate_tab_to_url(new_tab_id, url, true, None, CachePolicy::Default)
                }
                Err(err) => {
                    let msg = err.to_string();
                    state.status_message = msg.clone();
                    state.push_toast(msg, ToastLevel::Error);
                    None
                }
            }
        }
        PaletteAction::CdpVerify { visible } => update(state, Message::AutoVerifyCdp { visible }),
        PaletteAction::StopCdp => update(state, Message::StopCdp),
        PaletteAction::ToggleHttpsOnly => update(state, Message::ToggleHttpsOnly),
        PaletteAction::ToggleBlocker => update(state, Message::ToggleBlocker),
        PaletteAction::ToggleBidi => update(state, Message::ToggleBidiShaping),
        PaletteAction::ToggleImages => update(state, Message::ToggleImages),
        PaletteAction::SetImageProtocol(proto) => update(state, Message::SetImageProtocol(proto)),
        PaletteAction::Pipe { cmd, markdown } => update(
            state,
            Message::PipeActivePage {
                cmd_line: cmd,
                markdown,
            },
        ),
        PaletteAction::SaveOffline => update(state, Message::SavePageOffline),
        PaletteAction::OpenSaved => update(state, Message::OpenSavedArchive),
        PaletteAction::ShowPrivacyStatus => update(state, Message::ShowPrivacyStatus),
        PaletteAction::OpenVerify => update(state, Message::OpenVerifyModal),
        PaletteAction::Export(ExportFormat::Markdown) => update(state, Message::ExportMarkdown),
        PaletteAction::Export(ExportFormat::PlainText) => update(state, Message::ExportPlainText),
        PaletteAction::Download => update(state, Message::DownloadTarget),
        PaletteAction::SetTheme(preset) => update(state, Message::SetTheme(preset)),
        PaletteAction::CycleTheme => update(state, Message::CycleTheme),
        PaletteAction::ToggleReader => update(state, Message::ToggleReaderMode),
        PaletteAction::ToggleSource => update(state, Message::ToggleViewSource),
        PaletteAction::ToggleOutline => update(state, Message::ToggleOutline),
        PaletteAction::YankCode => update(state, Message::YankNearestCodeBlock),
        PaletteAction::EnterVisual => update(state, Message::EnterVisualSelect),
        PaletteAction::ClearCache => update(state, Message::ClearCache),
        PaletteAction::ClearCookies => update(state, Message::ClearCookies),
        PaletteAction::OpenBookmarks => update(state, Message::OpenPicker(PickerKind::Bookmarks)),
        PaletteAction::OpenHistory => update(state, Message::OpenPicker(PickerKind::History)),
        PaletteAction::OpenHelp => update(state, Message::OpenHelp),
        PaletteAction::Reload => update(state, Message::Reload),
        PaletteAction::Back => update(state, Message::HistoryBack),
        PaletteAction::Forward => update(state, Message::HistoryForward),
        PaletteAction::NewTab => update(state, Message::NewTab),
        PaletteAction::CloseTab => update(state, Message::CloseTab),
        PaletteAction::GotoLine(row) => {
            let max_y = state.max_scroll_y();
            let clamped = row.min(max_y);
            state.tabs.active_mut().scroll_y = clamped;
            state.status_message = format!("Jumped to line {}", clamped + 1);
            None
        }
        PaletteAction::Quit => update(state, Message::Quit),
    }
}

pub fn view(frame: &mut Frame, state: &AppState) {
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Length(3),
            Constraint::Min(1),
            Constraint::Length(1),
        ])
        .split(frame.area());

    let tab_items = state.tabs.tab_items();
    frame.render_widget(
        TabBar::new(&tab_items, state.tabs.active_index())
            .spinner_frame(state.spinner_frame)
            .outline_open(state.outline_visible())
            .theme(&state.theme),
        rows[0],
    );

    let tab = state.tabs.active();
    let layout = tab.current_layout();
    let max_scroll_y = layout.max_scroll_y(state.viewport_height);

    let bar_text = if state.mode == Mode::AddressInput {
        state.address_input.buffer.as_str()
    } else {
        tab.address.as_str()
    };

    let address_bar = AddressBar::new(bar_text)
        .editing(state.mode == Mode::AddressInput, state.address_input.cursor)
        .loading(tab.loading)
        .spinner_frame(state.spinner_frame)
        .history(tab.history.can_go_back(), tab.history.can_go_forward())
        .bookmarked(state.bookmarks.contains(&tab.address))
        .theme(&state.theme);

    if let Some((cx, cy)) = address_bar.cursor_position(rows[1]) {
        frame.set_cursor_position((cx, cy));
    }
    frame.render_widget(address_bar, rows[1]);

    // Body area: optionally split into [OutlinePane | DocumentView]
    let doc_area = if state.outline_visible() {
        let cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Length(OUTLINE_PANE_WIDTH), Constraint::Min(10)])
            .split(rows[2]);

        frame.render_widget(
            OutlinePane::new(&layout.headings, tab.outline_selected)
                .focused(state.mode == Mode::Normal && state.focus == FocusTarget::Outline)
                .current_scroll_y(tab.scroll_y)
                .theme(&state.theme),
            cols[0],
        );
        cols[1]
    } else {
        rows[2]
    };

    let hints_slice = if matches!(state.mode, Mode::LinkHints { .. }) {
        state.link_hints.hints.as_slice()
    } else {
        &[]
    };

    let editing_field = matches!(state.mode, Mode::FormInput { .. });
    let visual_selection = match state.mode {
        Mode::VisualSelect { anchor, cursor } => Some((anchor, cursor)),
        _ => None,
    };
    frame.render_widget(
        DocumentView::new(layout, tab.title())
            .focused(
                (state.mode == Mode::Normal || editing_field || visual_selection.is_some())
                    && state.focus == FocusTarget::Document,
            )
            .reader_mode(tab.reader_mode)
            .scroll(tab.scroll_y, tab.scroll_x)
            .focused_link(tab.focused_link)
            .focused_field(tab.focused_field, editing_field)
            .hints(hints_slice, &state.link_hints.typed)
            .search(&tab.search_matches, tab.active_search_match)
            .visual_selection(visual_selection)
            .theme(&state.theme),
        doc_area,
    );

    let link_preview = if state.mode == Mode::Normal && state.focus == FocusTarget::Document {
        tab.focused_link_href()
    } else {
        None
    };
    let hint_input = match state.mode {
        Mode::LinkHints { open_in_new_tab } => {
            Some((state.link_hints.typed.as_str(), open_in_new_tab))
        }
        _ => None,
    };
    let search_input = if state.mode == Mode::SearchInput {
        Some(tab.search_query.as_str())
    } else {
        None
    };
    let command_input = if state.mode == Mode::CommandInput {
        let suggestion = complete_command(&state.command_palette.buffer);
        Some((state.command_palette.buffer.as_str(), suggestion))
    } else {
        None
    };

    frame.render_widget(
        StatusBar::new(state.mode.label(state.focus), &state.status_message)
            .mode_color(state.mode.color(state.focus))
            .link_preview(link_preview)
            .hint_input(hint_input)
            .command_input(command_input)
            .search_input(search_input)
            .search_summary(
                &tab.search_query,
                tab.active_search_match,
                tab.search_matches.len(),
            )
            .scroll(tab.scroll_y, max_scroll_y, tab.scroll_x)
            .link_count(tab.active_document().links.len())
            .reader_mode(tab.reader_mode)
            .loading(tab.loading, state.spinner_frame)
            .theme(&state.theme),
        rows[3],
    );

    if let Mode::Picker { kind } = state.mode {
        let items: Vec<PickerItem<'_>> = match kind {
            PickerKind::Bookmarks => state
                .bookmarks
                .search(&state.picker.query)
                .into_iter()
                .map(|b| PickerItem {
                    title: b.title.as_str(),
                    url: b.url.as_str(),
                    meta: "★".to_string(),
                })
                .collect(),
            PickerKind::History => state
                .global_history
                .search(&state.picker.query)
                .into_iter()
                .map(|h| PickerItem {
                    title: h.title.as_str(),
                    url: h.url.as_str(),
                    meta: format!("{}x", h.visit_count),
                })
                .collect(),
        };

        let empty_hint = match kind {
            PickerKind::Bookmarks => "No bookmarks yet (press 'm' on any page to bookmark it)",
            PickerKind::History => "No matching global history entries",
        };

        let modal = PickerModal::new(
            kind.label(),
            &state.picker.query,
            &items,
            state.picker.selected,
        )
        .empty_hint(empty_hint)
        .theme(&state.theme);
        if let Some((cx, cy)) = modal.cursor_position(frame.area()) {
            frame.set_cursor_position((cx, cy));
        }
        frame.render_widget(modal, frame.area());
    }

    if let Mode::Help { scroll } = state.mode {
        let extra: Vec<(&str, &str)> = state
            .keybindings
            .help_entries
            .iter()
            .map(|(k, d)| (k.as_str(), *d))
            .collect();
        frame.render_widget(
            HelpModal::new(scroll, &state.theme).extra_bindings(&extra),
            frame.area(),
        );
    }

    if state.mode == Mode::Verify {
        let host = state
            .tabs
            .active()
            .current_url
            .as_ref()
            .and_then(|u| u.host_str())
            .unwrap_or("site");
        let modal = VerifyModal::new(host, &state.verify.buffer, &state.theme);
        if let Some((cx, cy)) = modal.cursor_position(frame.area()) {
            frame.set_cursor_position((cx, cy));
        }
        frame.render_widget(modal, frame.area());
    }

    if let Some(ref toast) = state.toast {
        frame.render_widget(
            Toast::new(&toast.message, toast.level, &state.theme),
            frame.area(),
        );
    }
}

#[cfg(test)]
mod tests {
    use browser_core::{
        Anchor, Block, DEFAULT_SEARCH_ENGINE_TEMPLATE, InlineSpan, Link, parse_html,
    };

    use super::*;

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    #[test]
    fn opens_12_tabs_switches_closes_and_reopens_cleanly() {
        let mut state = AppState::new(100, 24);
        assert_eq!(state.tabs.len(), 1);

        for _ in 0..11 {
            update(&mut state, Message::NewTab);
        }
        assert_eq!(state.tabs.len(), 12);
        assert_eq!(state.tabs.active_index(), 11);

        // Load a page in tab 12, close it, then reopen it via `u`.
        let cmd = update(
            &mut state,
            Message::Navigate("https://tab12.example/".into()),
        )
        .expect("expected fetch");
        assert!(matches!(cmd, Command::Fetch { .. }));

        let abort_cmd = update(&mut state, Message::CloseTab);
        assert!(matches!(abort_cmd, Some(Command::AbortTabFetch { .. })));
        assert_eq!(state.tabs.len(), 11);

        let reopen_cmd = update(&mut state, Message::ReopenClosedTab)
            .expect("reopening closed URL tab triggers fetch");
        assert!(matches!(
            reopen_cmd,
            Command::Fetch { url, .. } if url.as_str() == "https://tab12.example/"
        ));
        assert_eq!(state.tabs.len(), 12);

        // Next / prev wrap around
        update(&mut state, Message::NextTab);
        assert_eq!(state.tabs.active_index(), 0);
        update(&mut state, Message::PrevTab);
        assert_eq!(state.tabs.active_index(), 11);
    }

    #[test]
    fn outline_pane_selects_and_jumps_to_heading_and_returns_focus() {
        let mut state = AppState::new(100, 14);
        assert!(!state.outline_visible());
        assert_eq!(state.focus, FocusTarget::Document);

        update(&mut state, Message::ToggleOutline);
        assert!(state.outline_visible());
        assert_eq!(state.focus, FocusTarget::Outline);

        // Move down to H2 "Pipeline Architecture" (index 2) and jump
        update(&mut state, Message::OutlineDown);
        update(&mut state, Message::OutlineDown);
        assert_eq!(state.tabs.active().outline_selected, 2);

        update(&mut state, Message::OutlineJump { return_focus: true });
        assert_eq!(state.focus, FocusTarget::Document);
        assert!(state.tabs.active().scroll_y > 0);
    }

    #[test]
    fn live_in_page_search_finds_and_cycles_matches() {
        let mut state = AppState::new(80, 14);
        update(&mut state, Message::StartSearch);
        assert_eq!(state.mode, Mode::SearchInput);

        for ch in "tab".chars() {
            let m = map_key(&state, key(KeyCode::Char(ch)));
            update(&mut state, m);
        }
        assert!(!state.tabs.active().search_matches.is_empty());
        let total = state.tabs.active().search_matches.len();
        assert!(total >= 2);

        update(&mut state, Message::SearchCommit);
        assert_eq!(state.mode, Mode::Normal);
        let first = state.tabs.active().active_search_match.unwrap();

        update(&mut state, Message::SearchNext);
        let second = state.tabs.active().active_search_match.unwrap();
        assert_eq!(second, (first + 1) % total);

        update(&mut state, Message::SearchPrev);
        assert_eq!(state.tabs.active().active_search_match.unwrap(), first);
    }

    #[test]
    fn reader_mode_toggles_cleanly_and_reversibly_per_tab() {
        let mut state = AppState::new(100, 24);
        let html = r#"<!DOCTYPE html><html><head><title>Article</title></head><body>
            <nav><a href="/a">A</a><a href="/b">B</a><a href="/c">C</a></nav>
            <article><h1>Main Title</h1><p>This is a genuine long article paragraph with plenty of readable text, punctuation, and insight for testing Reader Mode heuristics cleanly.</p></article>
            <footer>Site Footer Boilerplate</footer>
        </body></html>"#;
        let url = Url::parse("https://news.example/post").unwrap();
        let doc = parse_html(html, Some(&url));

        let cmd = update(&mut state, Message::Navigate(url.to_string())).unwrap();
        let Command::Fetch {
            tab_id, request_id, ..
        } = cmd
        else {
            panic!("expected fetch");
        };
        update(
            &mut state,
            Message::PageLoaded {
                tab_id,
                request_id,
                document: Box::new(doc),
                from_cache: false,
                revalidated: false,
                challenge: None,
            },
        );

        assert!(!state.tabs.active().reader_mode);
        assert!(
            state
                .tabs
                .active()
                .current_layout()
                .dump_text()
                .contains("Site Footer Boilerplate")
        );

        // Toggle Reader Mode ON
        update(&mut state, Message::ToggleReaderMode);
        assert!(state.tabs.active().reader_mode);
        let reader_text = state.tabs.active().current_layout().dump_text();
        assert!(reader_text.contains("Main Title"));
        assert!(!reader_text.contains("Site Footer Boilerplate"));

        // Toggle Reader Mode OFF -> full DOM restored instantaneously
        update(&mut state, Message::ToggleReaderMode);
        assert!(!state.tabs.active().reader_mode);
        assert!(
            state
                .tabs
                .active()
                .current_layout()
                .dump_text()
                .contains("Site Footer Boilerplate")
        );
    }

    #[test]
    fn hint_new_tab_opens_link_in_fresh_tab_and_preserves_original_tab() {
        let mut state = AppState::new(80, 24);
        let orig_url = Url::parse("https://origin.example/").unwrap();
        let target_url = Url::parse("https://dest.example/").unwrap();
        let doc = Document {
            url: Some(orig_url.clone()),
            title: "Origin".to_string(),
            blocks: vec![Block::Paragraph(vec![InlineSpan::link("Go Dest", 0)])],
            links: vec![Link {
                id: 0,
                href: target_url.clone(),
                text: "Go Dest".to_string(),
            }],
            headings: Vec::new(),
            anchors: vec![Anchor {
                id: "top".to_string(),
                block_index: 0,
            }],
            forms: Vec::new(),
            form_fields: Vec::new(),
            source_html: None,
        };

        let cmd = update(&mut state, Message::Navigate(orig_url.to_string())).unwrap();
        let Command::Fetch {
            tab_id, request_id, ..
        } = cmd
        else {
            panic!("expected fetch");
        };
        update(
            &mut state,
            Message::PageLoaded {
                tab_id,
                request_id,
                document: Box::new(doc),
                from_cache: false,
                revalidated: false,
                challenge: None,
            },
        );

        update(
            &mut state,
            Message::EnterLinkHints {
                open_in_new_tab: true,
            },
        );
        let label = state.link_hints.hints[0].label.clone();
        let mut spawned = None;
        for ch in label.chars() {
            spawned = update(&mut state, Message::HintChar(ch));
        }

        assert_eq!(state.tabs.len(), 2);
        assert_eq!(state.tabs.active_index(), 1);
        assert!(matches!(
            spawned,
            Some(Command::Fetch { url, .. }) if url == target_url
        ));
    }

    #[test]
    fn focuses_edits_and_submits_start_page_search_form() {
        let mut state = AppState::new(100, 24);
        // Focus first form control (Quick Search box) via 'i'
        let msg = map_key(&state, key(KeyCode::Char('i')));
        update(&mut state, msg);
        assert_eq!(state.tabs.active().focused_field, Some(0));

        // Press Enter to enter FormInput mode
        let enter = map_key(&state, key(KeyCode::Enter));
        update(&mut state, enter);
        assert_eq!(state.mode, Mode::FormInput { field_id: 0 });

        // Type "rust" (note: typing 'q' must not quit in FormInput mode!)
        for ch in "rust q".chars() {
            let m = map_key(&state, key(KeyCode::Char(ch)));
            update(&mut state, m);
        }
        assert!(!state.should_quit);
        assert_eq!(
            state.tabs.active().active_document().form_fields[0].text_value(),
            Some("rust q")
        );

        // Press Enter to submit the GET form
        let submit = map_key(&state, key(KeyCode::Enter));
        let cmd = update(&mut state, submit).expect("expected GET fetch command");
        assert_eq!(state.mode, Mode::Normal);
        assert!(matches!(
            cmd,
            Command::Fetch { url, .. }
            if url.as_str() == "https://lite.duckduckgo.com/lite/?q=rust+q"
        ));
    }

    #[test]
    fn history_uses_prefer_cache_reload_revalidates_and_gc_clears_cache_and_cookies() {
        let mut state = AppState::new(80, 24);
        let cmd1 = update(&mut state, Message::Navigate("https://a.example/".into())).unwrap();
        assert!(matches!(
            cmd1,
            Command::Fetch {
                cache_policy: CachePolicy::Default,
                ..
            }
        ));
        let Command::Fetch {
            tab_id, request_id, ..
        } = cmd1
        else {
            panic!("expected fetch");
        };
        let mut doc_a = Document::welcome();
        doc_a.url = Some(Url::parse("https://a.example/").unwrap());
        doc_a.title = "Page A".to_string();
        update(
            &mut state,
            Message::PageLoaded {
                tab_id,
                request_id,
                document: Box::new(doc_a),
                from_cache: true,
                revalidated: false,
                challenge: None,
            },
        );
        assert!(state.status_message.contains("[cached]"));

        // Reload uses CachePolicy::Reload
        let reload_cmd = update(&mut state, Message::Reload).unwrap();
        assert!(matches!(
            reload_cmd,
            Command::Fetch {
                cache_policy: CachePolicy::Reload,
                ..
            }
        ));

        // Navigate to Page B then go Back -> must use CachePolicy::PreferCache
        let _ = update(&mut state, Message::Navigate("https://b.example/".into()));
        let back_cmd = update(&mut state, Message::HistoryBack).unwrap();
        assert!(matches!(
            back_cmd,
            Command::Fetch {
                cache_policy: CachePolicy::PreferCache,
                ..
            }
        ));

        // `gc` and `gC` emit ClearCache and ClearCookies
        let g = map_key(&state, key(KeyCode::Char('g')));
        update(&mut state, g);
        let gc = map_key(&state, key(KeyCode::Char('c')));
        assert_eq!(update(&mut state, gc), Some(Command::ClearCache));

        let g2 = map_key(&state, key(KeyCode::Char('g')));
        update(&mut state, g2);
        let gcap = map_key(&state, key(KeyCode::Char('C')));
        assert_eq!(update(&mut state, gcap), Some(Command::ClearCookies));
    }

    #[test]
    fn bookmarks_and_global_history_picker_filter_open_and_delete() {
        let mut state = AppState::new(100, 24);

        // Load an HTTP page -> automatically records visit into global_history & requests persist
        let cmd = update(&mut state, Message::Navigate("https://ratatui.rs/".into())).unwrap();
        let Command::Fetch {
            tab_id, request_id, ..
        } = cmd
        else {
            panic!("expected fetch");
        };
        let mut doc = Document::welcome();
        doc.url = Some(Url::parse("https://ratatui.rs/").unwrap());
        doc.title = "Ratatui TUI".to_string();

        let persist_hist = update(
            &mut state,
            Message::PageLoaded {
                tab_id,
                request_id,
                document: Box::new(doc),
                from_cache: false,
                revalidated: false,
                challenge: None,
            },
        );
        assert!(matches!(persist_hist, Some(Command::PersistHistory(_))));
        assert_eq!(state.global_history.len(), 1);

        // Press `m` to bookmark current page
        let bm_msg = map_key(&state, key(KeyCode::Char('m')));
        let persist_bm = update(&mut state, bm_msg);
        assert!(matches!(persist_bm, Some(Command::PersistBookmarks(_))));
        assert!(state.bookmarks.contains("https://ratatui.rs/"));

        // Open Bookmarks picker (`B`), type fuzzy query "rtui", open in new tab (`Ctrl+t`)
        let open_bm = map_key(&state, key(KeyCode::Char('B')));
        update(&mut state, open_bm);
        assert_eq!(
            state.mode,
            Mode::Picker {
                kind: PickerKind::Bookmarks
            }
        );
        for ch in "rtui".chars() {
            let m = map_key(&state, key(KeyCode::Char(ch)));
            update(&mut state, m);
        }
        assert_eq!(state.picker_match_count(PickerKind::Bookmarks), 1);

        let open_new = map_key(
            &state,
            KeyEvent::new(KeyCode::Char('t'), KeyModifiers::CONTROL),
        );
        let nav_cmd = update(&mut state, open_new).expect("expected fetch in new tab");
        assert_eq!(state.tabs.len(), 2);
        assert!(matches!(
            nav_cmd,
            Command::Fetch { url, .. } if url.as_str() == "https://ratatui.rs/"
        ));

        // Re-open Bookmarks modal, switch to History via Tab, delete entry via Delete
        update(&mut state, Message::OpenPicker(PickerKind::Bookmarks));
        let switch_msg = map_key(&state, key(KeyCode::Tab));
        update(&mut state, switch_msg);
        assert_eq!(
            state.mode,
            Mode::Picker {
                kind: PickerKind::History
            }
        );
        let del_msg = map_key(&state, key(KeyCode::Delete));
        let del_cmd = update(&mut state, del_msg);
        assert!(matches!(del_cmd, Some(Command::PersistHistory(_))));
        assert!(state.global_history.is_empty());
    }

    #[test]
    fn help_modal_theme_cycling_toast_ttl_and_keybinding_overrides_work() {
        let mut overrides = std::collections::HashMap::new();
        overrides.insert('Z', BindableAction::CycleTheme);
        let keybindings = ResolvedKeybindings {
            overrides,
            help_entries: vec![("Z".to_string(), BindableAction::CycleTheme.description())],
        };

        let mut state = AppState::with_runtime(
            100,
            24,
            DEFAULT_SEARCH_ENGINE_TEMPLATE.to_string(),
            BookmarkStore::new(),
            GlobalHistoryStore::default(),
            true,
            ThemePreset::Default,
            Theme::default(),
            keybindings,
        );

        // Custom keybinding 'Z' cycles theme and creates a toast notification
        let z_msg = map_key(&state, key(KeyCode::Char('Z')));
        update(&mut state, z_msg);
        assert_eq!(state.theme_preset, ThemePreset::Dark);
        assert!(state.toast.is_some());

        // Tick down toast until it expires cleanly
        let ttl = state.toast.as_ref().unwrap().ttl_ticks;
        for _ in 0..ttl {
            update(&mut state, Message::Tick);
        }
        assert!(state.toast.is_none());

        // Open Help modal via '?', scroll down, and close with Esc
        let open_help = map_key(&state, key(KeyCode::Char('?')));
        update(&mut state, open_help);
        assert_eq!(state.mode, Mode::Help { scroll: 0 });

        let down = map_key(&state, key(KeyCode::Char('j')));
        update(&mut state, down);
        assert_eq!(state.mode, Mode::Help { scroll: 1 });

        let close = map_key(&state, key(KeyCode::Esc));
        update(&mut state, close);
        assert_eq!(state.mode, Mode::Normal);
    }

    #[test]
    fn mouse_clicks_switch_tabs_navigate_address_bar_jump_outline_and_close_tabs() {
        let mut state = AppState::new(100, 24);
        update(&mut state, Message::NewTab);
        assert_eq!(state.tabs.len(), 2);
        assert_eq!(state.tabs.active_index(), 1);

        // Click first tab on TabBar (row 0, col 2) -> switches back to tab 0
        update(&mut state, Message::MouseClick { col: 2, row: 0 });
        assert_eq!(state.tabs.active_index(), 0);

        // Click URL area on AddressBar (row 2, col 20) -> enters AddressInput mode
        update(&mut state, Message::MouseClick { col: 20, row: 2 });
        assert_eq!(state.mode, Mode::AddressInput);

        // Click document body -> exits AddressInput
        update(&mut state, Message::MouseClick { col: 50, row: 10 });
        assert_eq!(state.mode, Mode::Normal);

        // Open OutlinePane and click 2nd heading row (body starts at y=4, inner at y=5 -> 2nd heading at y=6)
        update(&mut state, Message::ToggleOutline);
        assert!(state.outline_visible());
        update(&mut state, Message::MouseClick { col: 4, row: 6 });
        assert_eq!(state.tabs.active().outline_selected, 1);
        assert_eq!(state.focus, FocusTarget::Document);

        // Mouse wheel down scrolls document smoothly
        let before = state.tabs.active().scroll_y;
        update(&mut state, Message::MouseScrollDown { col: 50, row: 10 });
        assert!(state.tabs.active().scroll_y >= before);

        // Middle-click second tab closes it cleanly
        let abort_cmd = update(&mut state, Message::MouseMiddleClick { col: 20, row: 0 });
        assert!(matches!(abort_cmd, Some(Command::AbortTabFetch { .. })));
        assert_eq!(state.tabs.len(), 1);
    }

    #[test]
    fn export_download_and_session_restore_commands_work() {
        let mut state = AppState::new(100, 24);

        let s_msg = map_key(&state, key(KeyCode::Char('S')));
        let md_cmd = update(&mut state, s_msg);
        assert!(matches!(
            md_cmd,
            Some(Command::ExportDocument {
                format: ExportFormat::Markdown,
                ..
            })
        ));

        let g_msg = map_key(&state, key(KeyCode::Char('g')));
        update(&mut state, g_msg);
        let gs_msg = map_key(&state, key(KeyCode::Char('s')));
        let txt_cmd = update(&mut state, gs_msg);
        assert!(matches!(
            txt_cmd,
            Some(Command::ExportDocument {
                format: ExportFormat::PlainText,
                ..
            })
        ));

        update(&mut state, Message::FocusNextLink);
        let d_msg = map_key(&state, key(KeyCode::Char('D')));
        let dl_cmd = update(&mut state, d_msg);
        assert!(matches!(
            dl_cmd,
            Some(Command::DownloadUrl { url }) if url.as_str() == "https://example.com/"
        ));

        let snap = SessionSnapshot {
            tabs: vec![
                browser_core::SavedTab {
                    url: "https://one.example/".to_string(),
                    title: "One".to_string(),
                    scroll_y: 5,
                    scroll_x: 0,
                    reader_mode: true,
                },
                browser_core::SavedTab {
                    url: "https://two.example/".to_string(),
                    title: "Two".to_string(),
                    scroll_y: 10,
                    scroll_x: 0,
                    reader_mode: false,
                },
            ],
            active_tab: 1,
            outline_open: true,
        };
        let mut fresh = AppState::new(100, 24);
        let cmds = fresh.restore_session(snap);
        assert_eq!(fresh.tabs.len(), 2);
        assert_eq!(fresh.tabs.active_index(), 1);
        assert!(fresh.outline_visible());
        assert_eq!(cmds.len(), 2);
    }

    #[test]
    fn view_source_about_pages_and_theme_persistence_on_scroll_work() {
        let mut state = AppState::new(100, 24);

        // Switch to Dark theme and scroll down: theme_version must remain active (no reversion to Default)
        update(&mut state, Message::CycleTheme);
        assert_eq!(state.theme_preset, ThemePreset::Dark);
        let dark_h1 = state.theme.heading_1;
        update(&mut state, Message::ScrollDown(2));
        let h1_fg = state.tabs.active().current_layout().lines[0].spans[0]
            .style
            .fg;
        assert_eq!(h1_fg, Some(dark_h1));

        // Load an HTML document and toggle View Source (`v`) on and off cleanly
        let html = "<!DOCTYPE html><html><head><title>Src</title></head><body><p>Rendered</p></body></html>";
        let url = Url::parse("https://src.example/").unwrap();
        let doc = parse_html(html, Some(&url));
        let cmd = update(&mut state, Message::Navigate(url.to_string())).unwrap();
        let Command::Fetch {
            tab_id, request_id, ..
        } = cmd
        else {
            panic!("expected fetch");
        };
        update(
            &mut state,
            Message::PageLoaded {
                tab_id,
                request_id,
                document: Box::new(doc),
                from_cache: false,
                revalidated: false,
                challenge: None,
            },
        );
        let v_key = map_key(&state, key(KeyCode::Char('v')));
        update(&mut state, v_key);
        assert!(state.tabs.active().source_mode);
        assert!(
            state
                .tabs
                .active()
                .current_layout()
                .dump_text()
                .contains("<p>Rendered</p>")
        );
        update(&mut state, Message::ToggleViewSource);
        assert!(!state.tabs.active().source_mode);

        // Built-in about:bookmarks and about:about navigate offline without spawning fetches
        state
            .bookmarks
            .add_or_update("https://rust-lang.org/", "Rust");
        assert!(update(&mut state, Message::Navigate("about:bookmarks".into())).is_none());
        assert_eq!(state.tabs.active().title(), "Bookmarks");
        assert_eq!(state.tabs.active().active_document().links.len(), 1);

        assert!(update(&mut state, Message::Navigate("about:about".into())).is_none());
        assert_eq!(state.tabs.active().title(), "About tui-browser");
    }

    #[test]
    fn cloudflare_challenge_triggers_toast_and_verify_modal_reloads_after_apply() {
        let mut state = AppState::new(100, 24);
        let url = Url::parse("https://codeforces.com/problemset").unwrap();
        let cmd = update(&mut state, Message::Navigate(url.to_string())).unwrap();
        let Command::Fetch {
            tab_id, request_id, ..
        } = cmd
        else {
            panic!("expected fetch");
        };

        let info = ChallengeInfo {
            provider: browser_core::ChallengeProvider::Cloudflare,
            status: 403,
            url: url.clone(),
            ray_id: Some("abc-LHR".to_string()),
            detail: "Cloudflare challenge".to_string(),
        };
        let doc = Document::challenge_page(&info);
        update(
            &mut state,
            Message::PageLoaded {
                tab_id,
                request_id,
                document: Box::new(doc),
                from_cache: false,
                revalidated: false,
                challenge: Some(info),
            },
        );
        assert!(state.toast.is_some());
        assert!(state.status_message.contains("Cloudflare"));

        // Press `V` to open Verify modal, paste clipboard, submit -> ApplyVerification
        let v_key = map_key(&state, key(KeyCode::Char('V')));
        update(&mut state, v_key);
        assert_eq!(state.mode, Mode::Verify);

        let paste_msg = map_key(
            &state,
            KeyEvent::new(KeyCode::Char('v'), KeyModifiers::CONTROL),
        );
        let paste_cmd = update(&mut state, paste_msg);
        assert_eq!(paste_cmd, Some(Command::PasteClipboard));

        update(
            &mut state,
            Message::VerifyClipboardLoaded("cf_clearance=tok123".to_string()),
        );
        let enter_msg = map_key(&state, key(KeyCode::Enter));
        let apply_cmd = update(&mut state, enter_msg);
        assert_eq!(state.mode, Mode::Normal);
        assert!(matches!(
            apply_cmd,
            Some(Command::ApplyVerification { raw_input, .. }) if raw_input == "cf_clearance=tok123"
        ));

        // After worker confirms VerificationApplied -> automatically reloads tab with CachePolicy::Reload
        let reload_cmd = update(
            &mut state,
            Message::VerificationApplied {
                tab_id,
                summary: "Verified codeforces.com".to_string(),
            },
        );
        assert!(matches!(
            reload_cmd,
            Some(Command::Fetch {
                cache_policy: CachePolicy::Reload,
                ..
            })
        ));
    }

    #[test]
    fn gv_and_verify_modal_ctrl_a_ctrl_i_trigger_cdp_verification() {
        let mut state = AppState::new(100, 24);
        let url = Url::parse("https://codeforces.com/problemset").unwrap();
        let _ = update(&mut state, Message::Navigate(url.to_string()));

        // Press `g` then `V` -> headless Chromium CDP solve command
        let g = map_key(&state, key(KeyCode::Char('g')));
        update(&mut state, g);
        let gv = map_key(&state, key(KeyCode::Char('V')));
        let cmd = update(&mut state, gv);
        assert!(matches!(
            cmd,
            Some(Command::SolveWithCdp { visible: false, .. })
        ));

        // Open Verify modal (`V`) and press `Ctrl+i` -> visible interactive Chromium CDP window
        update(&mut state, Message::OpenVerifyModal);
        assert_eq!(state.mode, Mode::Verify);
        let ci = map_key(
            &state,
            KeyEvent::new(KeyCode::Char('i'), KeyModifiers::CONTROL),
        );
        let cmd2 = update(&mut state, ci);
        assert_eq!(state.mode, Mode::Normal);
        assert!(matches!(
            cmd2,
            Some(Command::SolveWithCdp { visible: true, .. })
        ));
    }

    #[test]
    fn command_palette_bangs_code_yank_and_visual_select_work_end_to_end() {
        let mut state = AppState::new(100, 24);

        let colon = map_key(&state, key(KeyCode::Char(':')));
        update(&mut state, colon);
        assert_eq!(state.mode, Mode::CommandInput);
        for ch in "open !cf 1900A".chars() {
            let m = map_key(&state, key(KeyCode::Char(ch)));
            update(&mut state, m);
        }
        let submit = map_key(&state, key(KeyCode::Enter));
        let cmd = update(&mut state, submit);
        assert_eq!(state.mode, Mode::Normal);
        assert!(matches!(
            cmd,
            Some(Command::Fetch { ref url, .. })
            if url.as_str() == "https://codeforces.com/problemset/problem/1900/A"
        ));

        update(&mut state, Message::OpenCommandPalette);
        let up = map_key(&state, key(KeyCode::Up));
        update(&mut state, up);
        assert_eq!(state.command_palette.buffer, "open !cf 1900A");
        update(&mut state, Message::CommandClear);
        for ch in "th".chars() {
            update(&mut state, Message::CommandChar(ch));
        }
        update(&mut state, Message::CommandComplete);
        assert_eq!(state.command_palette.buffer, "theme");
        for ch in " dark".chars() {
            update(&mut state, Message::CommandChar(ch));
        }
        update(&mut state, Message::CommandSubmit);
        assert_eq!(state.theme_preset, ThemePreset::Dark);

        let c_msg = map_key(&state, key(KeyCode::Char('c')));
        let yank_cmd = update(&mut state, c_msg);
        let Some(Command::CopyToClipboard { text, .. }) = yank_cmd else {
            panic!("expected CopyToClipboard");
        };
        assert!(text.contains("browser-core"));

        let g = map_key(&state, key(KeyCode::Char('g')));
        update(&mut state, g);
        let gv = map_key(&state, key(KeyCode::Char('v')));
        update(&mut state, gv);
        assert!(matches!(
            state.mode,
            Mode::VisualSelect {
                anchor: 0,
                cursor: 0
            }
        ));
        let down = map_key(&state, key(KeyCode::Char('j')));
        update(&mut state, down);
        assert!(matches!(
            state.mode,
            Mode::VisualSelect {
                anchor: 0,
                cursor: 1
            }
        ));
        let yank = map_key(&state, key(KeyCode::Char('y')));
        let vis_cmd = update(&mut state, yank);
        assert_eq!(state.mode, Mode::Normal);
        let Some(Command::CopyToClipboard { text, .. }) = vis_cmd else {
            panic!("expected CopyToClipboard");
        };
        assert!(text.contains("Lightweight TUI Browser"));
    }
}
