# tui-browser

A lightweight, minimal, terminal-based (TUI) web browser in Rust inspired by Basalt's three-crate architecture.

## Current Milestone: Phase 3 — Hyperlink Navigation, Address Bar & History

- **Three-crate workspace** with strict dependency boundaries:
  - `crates/browser-core`: Async HTTP/file fetcher (`reqwest` + pure-Rust TLS, streaming size caps, timeouts, redirect limits, charset decoding via `encoding_rs`), `Content-Type` dispatch, HTML5-to-IR parser (`scraper`), smart address resolution (URL / local file / bare domain / search query fallback), same-document `#fragment` detection, per-tab `History` with scroll & link-focus state preservation, and ANSI escape-sequence sanitization. **Zero UI/terminal dependencies.**
  - `crates/browser-widgets`: Width-aware virtual-line layout engine (`LayoutCache`), Vimium-style prefix-free link hint generator (`hints.rs`), `DocumentView` with focused-link highlighting & hint badge overlays, interactive `AddressBar` with history indicators & cursor positioning, and mode-aware `StatusBar` with target URL preview.
  - `crates/browser-tui`: Async TEA (Elm-style) event loop with explicit input modes (`Normal`, `AddressInput`, `LinkHints`), sequential link focus cycling (`Tab` / `Shift+Tab`), instant `f` hint jumping, `#anchor` scrolling without refetching, `H` / `L` back/forward history with scroll restoration, clipboard copy (`y` / `Y`), and OS external handoff (`O`).

## Requirements

- Rust 1.88+ (Edition 2024, required by `ratatui 0.30`)

## Verify & Run

```bash
# 1. Verify git history and integrity
git fsck --full
git log --oneline

# 2. Run all unit, layout, navigation, and real-world HTML fixture tests
cargo test --workspace

# 3. Confirm zero UI crates exist in browser-core
cargo tree -p browser-core

# 4. Launch the interactive TUI browser (Start Page includes clickable demo & #anchor links)
cargo run -p browser-tui
cargo run -p browser-tui -- crates/browser-core/tests/fixtures/mdn.html
cargo run -p browser-tui -- https://example.com
```

## Controls (Phase 3)

### Normal Mode
| Key | Action |
|---|---|
| `j` / `k` or `Down` / `Up` | Scroll vertically line by line |
| `Ctrl+d` / `Ctrl+u` | Scroll half-page down / up |
| `PageDown` / `Space` / `PageUp` | Scroll full page down / up |
| `gg` / `Home` / `G` / `End` | Jump to top / bottom |
| `h` / `l` or `Left` / `Right` | Pan wide code blocks / tables horizontally (`0` resets) |
| `Tab` / `Shift+Tab` | Cycle focus through links (previews target URL in status bar) |
| `Enter` | Follow currently focused link |
| `f` | Enter Vimium-style Link Hints mode for visible links |
| `o` / `Ctrl+l` | Focus interactive Address Bar (URL, local file, or search query) |
| `H` / `Alt+Left` | Navigate back in history (restores scroll & link focus) |
| `L` / `Alt+Right` | Navigate forward in history (restores scroll & link focus) |
| `r` | Reload current page |
| `y` / `Y` | Copy current page URL / focused link URL to clipboard |
| `O` | Open focused link (or current page) in external OS browser/viewer |
| `Esc` | Clear link focus / pending key sequence |
| `q` / `Ctrl+c` | Quit cleanly |

### Address Bar Mode (`o` / `Ctrl+l`)
| Key | Action |
|---|---|
| `Left` / `Right` / `Home` / `Ctrl+a` / `End` / `Ctrl+e` | Move cursor |
| `Backspace` / `Delete` / `Ctrl+w` / `Ctrl+u` | Edit / delete word / clear line |
| `Enter` | Navigate (URL, bare domain, local file, or search engine fallback) |
| `Esc` | Cancel editing and return to Normal mode |

### Link Hints Mode (`f`)
| Key | Action |
|---|---|
| Hint letters (`a`..`z`) | Filter visible hint badges; follows immediately on exact match |
| `Backspace` | Delete last typed hint character |
| `Esc` | Cancel hints and return to Normal mode |
