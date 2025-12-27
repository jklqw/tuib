# tui-browser

A lightweight, minimal, terminal-based (TUI) web browser in Rust inspired by Basalt's three-crate architecture.

## Current Milestone: Phase 0 — Workspace & TUI Shell Foundation

- **Three-crate workspace** with strict dependency boundaries:
  - `crates/browser-core`: Pure domain types, URL normalization, and ANSI/control-sequence sanitization (zero UI dependencies).
  - `crates/browser-widgets`: Reusable `ratatui` widgets (`AddressBar`, `Viewport`, `StatusBar`).
  - `crates/browser-tui`: Async TEA (Elm-style) event loop, panic-safe terminal guard, CLI parsing, and file-backed `tracing` logs.

## Requirements

- Rust 1.88+ (Edition 2024, required by `ratatui 0.30`)

## Verify & Run

```bash
# Run all unit tests across the workspace
cargo test --workspace

# Confirm zero UI crates exist in browser-core
cargo tree -p browser-core

# Launch the TUI shell (optional URL or local path)
cargo run -p browser-tui -- example.com
```

## Controls (Phase 0)

| Key | Action |
|---|---|
| `j` / `k` or `Down` / `Up` | Scroll line by line |
| `Ctrl+d` / `Ctrl+u` | Scroll half-page |
| `PageDown` / `PageUp` | Scroll full page |
| `gg` / `G` | Jump to top / bottom |
| `q` / `Ctrl+c` | Quit cleanly |
