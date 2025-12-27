use browser_core::{Document, History, SavedTab, SessionSnapshot};
use browser_widgets::{
    DocumentLayout, LayoutCache, SearchMatch, TabItem, Theme, find_matches, first_match_from_row,
};
use url::Url;

const MAX_CLOSED_TABS: usize = 20;
const INACTIVE_CACHE_THRESHOLD: usize = 8;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingRestore {
    pub scroll_y: usize,
    pub scroll_x: usize,
    pub focused_link: Option<usize>,
    pub fragment: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ClosedTab {
    pub url: Option<Url>,
    pub title: String,
    pub scroll_y: usize,
    pub scroll_x: usize,
    pub reader_mode: bool,
}

/// Per-tab independent browsing state (history, full + optional Reader Mode / View Source
/// documents, theme-aware cached layout, scroll offsets, outline cursor, and search state).
#[derive(Debug)]
pub struct Tab {
    pub id: u64,
    pub address: String,
    pub current_url: Option<Url>,
    pub history: History,
    pub full_document: Document,
    pub reader_document: Option<Document>,
    pub source_document: Option<Document>,
    pub reader_mode: bool,
    pub source_mode: bool,
    pub doc_version: u64,
    pub layout_cache: LayoutCache,
    pub scroll_y: usize,
    pub scroll_x: usize,
    pub focused_link: Option<usize>,
    pub focused_field: Option<usize>,
    pub outline_selected: usize,
    pub search_query: String,
    pub search_matches: Vec<SearchMatch>,
    pub active_search_match: Option<usize>,
    pub loading: bool,
    pub active_request_id: u64,
    pub pending_restore: Option<PendingRestore>,
}

impl Tab {
    pub fn welcome(id: u64, viewport_width: u16, theme_version: u64, theme: &Theme) -> Self {
        let document = Document::welcome();
        let start_url = document.url.clone();
        let mut history = History::new();
        if let Some(ref url) = start_url {
            history.push(url.clone(), &document.title);
        }
        let layout_cache =
            LayoutCache::new_with_theme(1, viewport_width, theme_version, &document, theme);

        Self {
            id,
            address: start_url
                .as_ref()
                .map(Url::to_string)
                .unwrap_or_else(|| "about:start".to_string()),
            current_url: start_url,
            history,
            full_document: document,
            reader_document: None,
            source_document: None,
            reader_mode: false,
            source_mode: false,
            doc_version: 1,
            layout_cache,
            scroll_y: 0,
            scroll_x: 0,
            focused_link: None,
            focused_field: None,
            outline_selected: 0,
            search_query: String::new(),
            search_matches: Vec::new(),
            active_search_match: None,
            loading: false,
            active_request_id: 0,
            pending_restore: None,
        }
    }

    /// Returns whichever [`Document`] view is currently active (View Source, Reader Mode, or Full DOM).
    pub fn active_document(&self) -> &Document {
        if self.source_mode
            && let Some(ref src_doc) = self.source_document
        {
            return src_doc;
        }
        if self.reader_mode
            && let Some(ref reader_doc) = self.reader_document
        {
            return reader_doc;
        }
        &self.full_document
    }

    pub fn active_document_mut(&mut self) -> &mut Document {
        match (
            self.source_mode,
            self.source_document.as_mut(),
            self.reader_mode,
            self.reader_document.as_mut(),
        ) {
            (true, Some(src_doc), _, _) => src_doc,
            (_, _, true, Some(reader_doc)) => reader_doc,
            _ => &mut self.full_document,
        }
    }

    pub fn invalidate_layout(&mut self, viewport_width: u16, theme_version: u64, theme: &Theme) {
        self.doc_version = self.doc_version.wrapping_add(1);
        let _ = self.ensure_layout_with_theme(viewport_width, theme_version, theme);
    }

    pub fn title(&self) -> &str {
        &self.active_document().title
    }

    pub fn ensure_layout_with_theme(
        &mut self,
        viewport_width: u16,
        theme_version: u64,
        theme: &Theme,
    ) -> &DocumentLayout {
        let doc = if self.source_mode
            && let Some(ref src_doc) = self.source_document
        {
            src_doc
        } else if self.reader_mode
            && let Some(ref reader_doc) = self.reader_document
        {
            reader_doc
        } else {
            &self.full_document
        };
        self.layout_cache.get_or_update_with_theme(
            self.doc_version,
            viewport_width,
            theme_version,
            doc,
            theme,
        )
    }

    pub fn current_layout(&self) -> &DocumentLayout {
        self.layout_cache.current()
    }

    pub fn set_full_document(
        &mut self,
        document: Document,
        viewport_width: u16,
        theme_version: u64,
        theme: &Theme,
    ) {
        self.full_document = document;
        self.source_mode = false;
        self.source_document = None;
        self.reader_document = if self.reader_mode {
            self.full_document.to_reader_mode()
        } else {
            None
        };
        if self.reader_mode && self.reader_document.is_none() {
            self.reader_mode = false;
        }
        self.doc_version = self.doc_version.wrapping_add(1);
        self.scroll_y = 0;
        self.scroll_x = 0;
        self.focused_link = None;
        self.focused_field = None;
        self.outline_selected = 0;
        let _ = self.ensure_layout_with_theme(viewport_width, theme_version, theme);
        self.recompute_search(false);
    }

    /// Reversibly toggles Reader Mode on this tab without discarding the full DOM.
    pub fn toggle_reader_mode(
        &mut self,
        viewport_width: u16,
        viewport_height: u16,
        theme_version: u64,
        theme: &Theme,
    ) -> Result<bool, &'static str> {
        self.source_mode = false;
        if self.reader_mode {
            self.reader_mode = false;
            self.doc_version = self.doc_version.wrapping_add(1);
            self.focused_link = None;
            self.focused_field = None;
            self.outline_selected = 0;
            let max_y = self
                .ensure_layout_with_theme(viewport_width, theme_version, theme)
                .max_scroll_y(viewport_height);
            self.scroll_y = self.scroll_y.min(max_y);
            self.scroll_x = 0;
            self.recompute_search(false);
            return Ok(false);
        }

        if self.reader_document.is_none() {
            let Some(reader_doc) = self.full_document.to_reader_mode() else {
                return Err("Reader Mode is only available for HTML pages");
            };
            self.reader_document = Some(reader_doc);
        }

        self.reader_mode = true;
        self.doc_version = self.doc_version.wrapping_add(1);
        self.focused_link = None;
        self.focused_field = None;
        self.outline_selected = 0;
        let max_y = self
            .ensure_layout_with_theme(viewport_width, theme_version, theme)
            .max_scroll_y(viewport_height);
        self.scroll_y = self.scroll_y.min(max_y);
        self.scroll_x = 0;
        self.recompute_search(false);
        Ok(true)
    }

    /// Reversibly toggles sanitized HTML/XML View Source without re-fetching.
    pub fn toggle_source_view(
        &mut self,
        viewport_width: u16,
        viewport_height: u16,
        theme_version: u64,
        theme: &Theme,
    ) -> Result<bool, &'static str> {
        if self.source_mode {
            self.source_mode = false;
            self.doc_version = self.doc_version.wrapping_add(1);
            self.focused_link = None;
            self.focused_field = None;
            self.outline_selected = 0;
            let max_y = self
                .ensure_layout_with_theme(viewport_width, theme_version, theme)
                .max_scroll_y(viewport_height);
            self.scroll_y = self.scroll_y.min(max_y);
            self.scroll_x = 0;
            self.recompute_search(false);
            return Ok(false);
        }

        if self.source_document.is_none() {
            let Some(src_doc) = self.full_document.to_source_document() else {
                return Err("View Source is only available for HTML/XML pages");
            };
            self.source_document = Some(src_doc);
        }

        self.source_mode = true;
        self.doc_version = self.doc_version.wrapping_add(1);
        self.focused_link = None;
        self.focused_field = None;
        self.outline_selected = 0;
        let _ = self.ensure_layout_with_theme(viewport_width, theme_version, theme);
        self.scroll_y = 0;
        self.scroll_x = 0;
        self.recompute_search(false);
        Ok(true)
    }

    pub fn focused_link_href(&self) -> Option<&str> {
        let id = self.focused_link?;
        self.active_document()
            .links
            .get(id)
            .map(|l| l.href.as_str())
    }

    pub fn save_current_history_view(&mut self) {
        let title = self.full_document.title.clone();
        self.history.save_current_view(
            Some(&title),
            self.scroll_y,
            self.scroll_x,
            self.focused_link,
        );
    }

    pub fn recompute_search(&mut self, jump_to_match: bool) {
        if self.search_query.trim().is_empty() {
            self.search_matches.clear();
            self.active_search_match = None;
            return;
        }
        self.search_matches = find_matches(self.layout_cache.current(), &self.search_query);
        self.active_search_match = first_match_from_row(&self.search_matches, self.scroll_y);
        if jump_to_match
            && let Some(idx) = self.active_search_match
            && let Some(hit) = self.search_matches.get(idx)
        {
            self.scroll_y = hit.row;
        }
    }

    pub fn clear_search(&mut self) {
        self.search_query.clear();
        self.search_matches.clear();
        self.active_search_match = None;
    }

    /// Releases recomputable caches on background tabs to keep memory bounded across 10+ tabs.
    pub fn compact_background_caches(&mut self) {
        if !self.reader_mode {
            self.reader_document = None;
        }
        if !self.source_mode {
            self.source_document = None;
        }
    }
}

/// Manages open browser tabs, active tab selection, and a bounded closed-tab undo stack.
#[derive(Debug)]
pub struct TabManager {
    tabs: Vec<Tab>,
    active: usize,
    closed: Vec<ClosedTab>,
    next_id: u64,
}

impl TabManager {
    pub fn new(viewport_width: u16, theme_version: u64, theme: &Theme) -> Self {
        Self {
            tabs: vec![Tab::welcome(1, viewport_width, theme_version, theme)],
            active: 0,
            closed: Vec::new(),
            next_id: 2,
        }
    }

    pub fn len(&self) -> usize {
        self.tabs.len()
    }

    #[allow(dead_code)]
    pub fn is_empty(&self) -> bool {
        self.tabs.is_empty()
    }

    pub fn active_index(&self) -> usize {
        self.active
    }

    pub fn active(&self) -> &Tab {
        &self.tabs[self.active]
    }

    pub fn active_mut(&mut self) -> &mut Tab {
        &mut self.tabs[self.active]
    }

    pub fn find_by_id_mut(&mut self, tab_id: u64) -> Option<&mut Tab> {
        self.tabs.iter_mut().find(|t| t.id == tab_id)
    }

    pub fn any_loading(&self) -> bool {
        self.tabs.iter().any(|t| t.loading)
    }

    pub fn tab_items(&self) -> Vec<TabItem<'_>> {
        self.tabs
            .iter()
            .map(|t| TabItem {
                title: t.title(),
                loading: t.loading,
                reader_mode: t.reader_mode && !t.source_mode,
            })
            .collect()
    }

    pub fn open_new_tab(
        &mut self,
        viewport_width: u16,
        theme_version: u64,
        theme: &Theme,
        switch_to: bool,
    ) -> u64 {
        if self.tabs.len() >= INACTIVE_CACHE_THRESHOLD {
            self.tabs[self.active].compact_background_caches();
        }
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1);
        self.tabs
            .push(Tab::welcome(id, viewport_width, theme_version, theme));
        if switch_to {
            self.active = self.tabs.len() - 1;
        }
        id
    }

    pub fn switch_to(
        &mut self,
        index: usize,
        viewport_width: u16,
        theme_version: u64,
        theme: &Theme,
    ) -> bool {
        if index >= self.tabs.len() || index == self.active {
            return false;
        }
        if self.tabs.len() >= INACTIVE_CACHE_THRESHOLD {
            self.tabs[self.active].compact_background_caches();
        }
        self.active = index;
        let _ =
            self.tabs[self.active].ensure_layout_with_theme(viewport_width, theme_version, theme);
        true
    }

    pub fn switch_next(&mut self, viewport_width: u16, theme_version: u64, theme: &Theme) -> bool {
        if self.tabs.len() <= 1 {
            return false;
        }
        let next = (self.active + 1) % self.tabs.len();
        self.switch_to(next, viewport_width, theme_version, theme)
    }

    pub fn switch_prev(&mut self, viewport_width: u16, theme_version: u64, theme: &Theme) -> bool {
        if self.tabs.len() <= 1 {
            return false;
        }
        let prev = (self.active + self.tabs.len() - 1) % self.tabs.len();
        self.switch_to(prev, viewport_width, theme_version, theme)
    }

    pub fn close_active(
        &mut self,
        viewport_width: u16,
        theme_version: u64,
        theme: &Theme,
    ) -> (u64, bool) {
        let removed_id = self.tabs[self.active].id;
        let snapshot = ClosedTab {
            url: self.tabs[self.active].current_url.clone(),
            title: self.tabs[self.active].title().to_string(),
            scroll_y: self.tabs[self.active].scroll_y,
            scroll_x: self.tabs[self.active].scroll_x,
            reader_mode: self.tabs[self.active].reader_mode,
        };

        let is_non_start = snapshot
            .url
            .as_ref()
            .is_some_and(|u| u.as_str() != "about:start");
        if is_non_start {
            if self.closed.len() >= MAX_CLOSED_TABS {
                self.closed.remove(0);
            }
            self.closed.push(snapshot);
        }

        if self.tabs.len() == 1 {
            let new_id = self.next_id;
            self.next_id = self.next_id.wrapping_add(1);
            self.tabs[0] = Tab::welcome(new_id, viewport_width, theme_version, theme);
            return (removed_id, false);
        }

        self.tabs.remove(self.active);
        if self.active >= self.tabs.len() {
            self.active = self.tabs.len() - 1;
        }
        let _ =
            self.tabs[self.active].ensure_layout_with_theme(viewport_width, theme_version, theme);
        (removed_id, true)
    }

    pub fn close_tab_at(
        &mut self,
        index: usize,
        viewport_width: u16,
        theme_version: u64,
        theme: &Theme,
    ) -> Option<(u64, bool)> {
        if index >= self.tabs.len() {
            return None;
        }
        if index == self.active {
            return Some(self.close_active(viewport_width, theme_version, theme));
        }

        let removed = self.tabs.remove(index);
        let removed_id = removed.id;
        let is_non_start = removed
            .current_url
            .as_ref()
            .is_some_and(|u| u.as_str() != "about:start");
        if is_non_start {
            if self.closed.len() >= MAX_CLOSED_TABS {
                self.closed.remove(0);
            }
            self.closed.push(ClosedTab {
                url: removed.current_url.clone(),
                title: removed.title().to_string(),
                scroll_y: removed.scroll_y,
                scroll_x: removed.scroll_x,
                reader_mode: removed.reader_mode,
            });
        }
        if index < self.active {
            self.active = self.active.saturating_sub(1);
        }
        Some((removed_id, true))
    }

    pub fn to_session_snapshot(&self, outline_open: bool) -> SessionSnapshot {
        let tabs = self
            .tabs
            .iter()
            .map(|t| SavedTab {
                url: t.address.clone(),
                title: t.title().to_string(),
                scroll_y: t.scroll_y,
                scroll_x: t.scroll_x,
                reader_mode: t.reader_mode,
            })
            .collect();
        SessionSnapshot {
            tabs,
            active_tab: self.active,
            outline_open,
        }
    }

    pub fn pop_closed(&mut self) -> Option<ClosedTab> {
        self.closed.pop()
    }
}
