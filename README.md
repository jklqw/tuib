# tui-browser

A lightweight, minimal, terminal-based (TUI) web browser in Rust inspired by Basalt's three-crate architecture.

## Current Milestone: Phase 4 — Tabs, Outline Pane, Search & Reader Mode

- **Three-crate workspace** with strict dependency boundaries:
  - `crates/browser-core`: Async HTTP/file fetcher (`reqwest` + pure-Rust TLS, streaming size caps, timeouts, redirect limits, charset decoding via `encoding_rs`), `Content-Type` dispatch, HTML5-to-IR parser (`scraper`), reversible heuristic **Reader Mode** (`reader.rs`), smart address resolution, same-document `#fragment` detection, per-tab `History`, and ANSI escape-sequence sanitization. **Zero UI/terminal dependencies.**
  - `crates/browser-widgets`: Width-aware virtual-line layout engine (`LayoutCache`), `TabBar` widget, Basalt-inspired collapsible `OutlinePane` widget (`H1`–`H6` section jumps), live in-page text `search.rs` with active/inactive match highlighting across wrapped rows, Vimium link hints (`f` / `F`), `DocumentView`, interactive `AddressBar`, and mode-aware `StatusBar`.
  - `crates/browser-tui`: Multi-tab `TabManager` with per-tab independent history, layout cache, Reader Mode toggle, search state, concurrent per-tab background fetches, bounded closed-tab undo stack (`u`), strict `FocusTarget` (`Document` / `Outline`), and isolated input modes (`Normal`, `AddressInput`, `LinkHints`, `SearchInput`).

## Requirements

- Rust 1.88+ (Edition 2024, required by `ratatui 0.30`)

## Verify & Run

```bash
# 1. Verify git history and integrity
git fsck --full
git log --oneline

# 2. Run all unit, layout, reader mode, search, tab manager, and HTML fixture tests
cargo test --workspace

# 3. Confirm zero UI crates exist in browser-core
cargo tree -p browser-core

# 4. Headlessly inspect full DOM vs. Reader Mode on the noisy blog fixture
cargo run -p browser-tui -- --dump crates/browser-core/tests/fixtures/noisy_blog.html
cargo run -p browser-tui -- --dump --reader crates/browser-core/tests/fixtures/noisy_blog.html

# 5. Launch the interactive multi-tab TUI browser
cargo run -p browser-tui
cargo run -p browser-tui -- crates/browser-core/tests/fixtures/noisy_blog.html
```

## Controls (Phase 4)

### Navigation, Tabs & Workspace (Normal Mode)
| Key | Action |
|---|---|
| `j` / `k` or `Down` / `Up` | Scroll vertically line by line (or move selection in Outline Pane) |
| `Ctrl+d` / `Ctrl+u` | Scroll half-page down / up |
| `PageDown` / `Space` / `PageUp` | Scroll full page down / up |
| `gg` / `Home` / `G` / `End` | Jump to top / bottom |
| `h` / `l` or `Left` / `Right` | Pan wide code blocks / tables horizontally (`0` resets) |
| `t` | Open a new tab |
| `x` / `Ctrl+w` | Close current tab (saved to reopen stack) |
| `u` | Reopen most recently closed tab |
| `gt` / `]` and `gT` / `[` | Switch to next / previous tab (`Alt+1..9` jumps directly) |
| `b` | Toggle collapsible Heading Outline Pane |
| `Ctrl+o` / `go` | Switch focus between Document and Outline Pane |
| `/` | Live in-page text search (`n` / `N` cycle matches) |
| `R` | Toggle Reader Mode (reversible clutter-free view for current tab) |
| `Tab` / `Shift+Tab` | Cycle focus through links (`Enter` follows, `gf` opens in new tab) |
| `f` / `F` | Vimium Link Hints: follow in current tab (`f`) or open in new tab (`F`) |
| `o` / `Ctrl+l` | Focus interactive Address Bar (URL, local file, or search query) |
| `H` / `L` (`Alt+Left` / `Right`) | History Back / Forward (restores scroll & link focus) |
| `r` | Reload current tab |
| `y` / `Y` / `O` | Copy page URL / copy focused link URL / open target externally |
| `Esc` | Return focus to Document / clear link focus / clear search highlights |
| `q` / `Ctrl+c` | Quit cleanly |

### Outline Pane Focused (`b` or `Ctrl+o`)
| Key | Action |
|---|---|
| `j` / `k` or `Down` / `Up` | Move heading selection |
| `gg` / `G` | Jump to first / last heading |
| `Enter` | Scroll Document to selected heading and return focus to Document |
| `Space` | Scroll Document to selected heading while staying in Outline Pane |
| `Esc` / `Ctrl+o` | Return focus to Document (`b` closes the Outline Pane) |

### In-Page Search Mode (`/`)
| Key | Action |
|---|---|
| Type text | Live incremental match highlighting & jump to nearest match |
| `Enter` | Commit search and return to Normal mode (`n`/`N` to cycle) |
| `Esc` | Cancel and clear search highlights |
