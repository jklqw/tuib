# tui-browser

A lightweight, minimal, terminal-based (TUI) web browser in Rust inspired by Basalt's three-crate architecture.

## Current Milestone: Phase 5C — Persistent Bookmarks, Global History & Fuzzy Picker Modal (Phase 5 Complete)

Phase 5 incremental breakdown:
- **Phase 5A (done):** HTML forms IR, DOM parser, masked password layout, inline editing, and `GET`/`POST` submission.
- **Phase 5B (done):** Session cookies (`CookieStore`, opt-in `0600` disk persistence) and bounded LRU HTTP cache (`Cache-Control`, `ETag`, `304 Not Modified`).
- **Phase 5C (current):** Persistent JSONL bookmarks & bounded global history (`$XDG_DATA_HOME/tui-browser`, `0600` file permissions) with a live fuzzy-filter TUI modal (`PickerModal`) and `★` bookmark badge in `AddressBar`.

## Verify & Run

```bash
# 1. Verify git integrity and all 8 incremental commits
git fsck --full
git log --oneline

# 2. Run all workspace tests (storage, fuzzy search, 0600 perms, cookies, cache, forms, layout, TEA)
cargo test --workspace

# 3. Confirm zero UI crates exist in browser-core
cargo tree -p browser-core

# 4. Launch the interactive TUI browser
cargo run -p browser-tui
cargo run -p browser-tui -- --data-dir /tmp/tui-browser-data --no-history
```

## Bookmarks & History Controls (Phase 5C)

| Key / Flag | Action |
|---|---|
| `m` | Toggle bookmark for the current page (`★` shown in `AddressBar`) |
| `B` | Open fuzzy-filter **Bookmarks** modal |
| `gh` / `Ctrl+h` | Open fuzzy-filter **Global History** modal |
| `Tab` (in modal) | Switch between Bookmarks and Global History views |
| `Enter` / `Ctrl+t` (in modal) | Open selected entry in current tab / new tab |
| `Delete` / `Ctrl+d` (in modal) | Delete selected bookmark or history entry immediately |
| `Up` / `Down` / `Ctrl+p` / `Ctrl+n` | Navigate filtered modal results (`Ctrl+u` clears filter, `Esc` closes) |
| `--data-dir <DIR>` | Override persistence directory (default: `$XDG_DATA_HOME/tui-browser`) |
| `--no-history` | Do not record page visits to persistent `history.jsonl` |
