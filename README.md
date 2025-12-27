# tui-browser

A lightweight, minimal, terminal-based (TUI) web browser in Rust inspired by Basalt's three-crate architecture.

## Current Milestone: Phase 1 — Core HTTP Client & HTML-to-IR Pipeline

- **Three-crate workspace** with strict dependency boundaries:
  - `crates/browser-core`: Async HTTP/file fetcher (`reqwest` + pure-Rust TLS, streaming size caps, timeouts, redirect limits, charset decoding via `encoding_rs`), `Content-Type` dispatch, HTML5-to-IR parser (`scraper`), `<base>` URL resolution, anchor/heading/link extraction, and terminal escape-sequence sanitization. **Zero UI/terminal dependencies.**
  - `crates/browser-widgets`: Reusable `ratatui` widgets (`AddressBar`, `Viewport` with table support, `StatusBar`).
  - `crates/browser-tui`: Async TEA (Elm-style) event loop with non-blocking background fetches, headless `--dump` IR inspection mode, panic-safe terminal guard, and file-backed `tracing` logs.

## Requirements

- Rust 1.88+ (Edition 2024, required by `ratatui 0.30`)

## Verify & Run

```bash
# 1. Run unit tests + all real-world HTML fixture integration tests
cargo test --workspace

# 2. Confirm zero UI crates exist in browser-core
cargo tree -p browser-core

# 3. Inspect parsed Document IR headlessly on a local fixture or live URL
cargo run -p browser-tui -- --dump crates/browser-core/tests/fixtures/wikipedia.html
cargo run -p browser-tui -- --dump https://example.com

# 4. Launch the interactive TUI browser on a local file or live URL
cargo run -p browser-tui -- crates/browser-core/tests/fixtures/mdn.html
cargo run -p browser-tui -- https://example.com
```

## Controls (Phase 1)

| Key | Action |
|---|---|
| `j` / `k` or `Down` / `Up` | Scroll line by line |
| `Ctrl+d` / `Ctrl+u` | Scroll half-page |
| `PageDown` / `PageUp` | Scroll full page |
| `gg` / `G` | Jump to top / bottom |
| `r` | Reload current page |
| `q` / `Ctrl+c` | Quit cleanly |
