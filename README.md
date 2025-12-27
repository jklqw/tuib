# tui-browser

A lightweight, minimal, terminal-based (TUI) web browser in Rust inspired by Basalt's three-crate architecture.

## Current Milestone: Phase 2 — Document Layout Engine & Read-Only Viewport

- **Three-crate workspace** with strict dependency boundaries:
  - `crates/browser-core`: Async HTTP/file fetcher (`reqwest` + pure-Rust TLS, streaming size caps, timeouts, redirect limits, charset decoding via `encoding_rs`), `Content-Type` dispatch, HTML5-to-IR parser (`scraper`), `<base>` URL resolution, anchor/heading/link extraction, and terminal escape-sequence sanitization. **Zero UI/terminal dependencies.**
  - `crates/browser-widgets`: Width-aware virtual-line layout engine (`unicode-width` cell-accurate span wrapping, `(doc_version, width)` `LayoutCache`, link bounding spans, heading/anchor row indices, boxed code blocks, automatic stacked-card fallback for wide tables), `DocumentView` widget with horizontal pan and right-edge scrollbar, `AddressBar`, and animated spinner `StatusBar`.
  - `crates/browser-tui`: Async TEA (Elm-style) event loop with non-blocking cancellable fetches, Vim-style vertical & horizontal navigation, headless `--dump` / `--dump-layout <width>` inspection modes, panic-safe terminal guard, and file-backed `tracing` logs.

## Requirements

- Rust 1.88+ (Edition 2024, required by `ratatui 0.30`)

## Verify & Run

```bash
# 1. Run all unit, layout, and real-world HTML fixture tests
cargo test --workspace

# 2. Confirm zero UI crates exist in browser-core
cargo tree -p browser-core

# 3. Inspect parsed Document IR or laid-out virtual lines at a fixed terminal width
cargo run -p browser-tui -- --dump crates/browser-core/tests/fixtures/wikipedia.html
cargo run -p browser-tui -- --dump-layout 60 crates/browser-core/tests/fixtures/tables_and_lists.html

# 4. Launch the interactive TUI browser (Start Page, local HTML, or live URL)
cargo run -p browser-tui
cargo run -p browser-tui -- crates/browser-core/tests/fixtures/mdn.html
cargo run -p browser-tui -- https://example.com
```

## Controls (Phase 2)

| Key | Action |
|---|---|
| `j` / `k` or `Down` / `Up` | Scroll vertically line by line |
| `Ctrl+d` / `Ctrl+u` | Scroll half-page down / up |
| `PageDown` / `Space` / `PageUp` | Scroll full page down / up |
| `gg` / `Home` / `G` / `End` | Jump to top / bottom |
| `h` / `l` or `Left` / `Right` | Pan wide code blocks / tables horizontally |
| `0` | Reset horizontal pan to column 0 |
| `r` | Reload current page |
| `q` / `Ctrl+c` | Quit cleanly |

## Git History

This repository ships with incremental commits for each completed milestone (`git log --stat`).
