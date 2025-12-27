# tui-browser (v0.2.0)

A lightweight, fast, keyboard-first (with optional mouse support) terminal web browser in Rust inspired by Basalt's clean three-crate architecture.

## Architecture

| Crate | Responsibility |
|---|---|
| `crates/browser-core` | Pure domain logic with **zero UI/terminal dependencies**: pure-Rust TLS HTTP/file fetcher + streaming downloads (`reqwest`), session `CookieStore`, bounded LRU `HttpCache` (`Cache-Control` / `ETag` / `304`), HTML5-to-IR parser (`scraper`), forms (`GET`/`POST`), reversible heuristic Reader Mode, Markdown/Plain-Text exporter (`export.rs`), open-tabs `SessionSnapshot` (`session.rs`), persistent JSONL bookmarks & history (`0600` permissions), fuzzy search, and ANSI/BiDi sanitizer. |
| `crates/browser-widgets` | Reusable `ratatui` widgets with unified role-based `Theme` styling and mouse hit-testing: `unicode-width` `DocumentLayout` & `LayoutCache`, `DocumentView`, `TabBar`, collapsible `OutlinePane`, `AddressBar`, `StatusBar`, `PickerModal`, `HelpModal`, `Toast`, and Vimium link hints. |
| `crates/browser-tui` | Binary shell: async Elm-style (TEA) event loop, panic-safe terminal & mouse lifecycle guard, `TabManager` with session restore, layered TOML config + CLI overrides, custom keybinding validation, and shell-free OS handoff. |

## What's New in Phase 7 (`v0.2.0`)

- **Mouse Support (opt-out via `--no-mouse` / `mouse_enabled = false`):** Click tabs to switch, middle-click tabs to close, click `[<]` / `[>]` / URL bar, click headings in the Outline Pane, click links or form controls in the document, and scroll with the mouse wheel across documents, outlines, and modals.
- **Session Persistence (`session.json`, `0600` perms):** Automatically saves open tabs, active tab index, scroll offsets, Reader Mode flags, and Outline Pane state on clean exit, and restores them on the next launch (disable with `--no-session` or `restore_session = false`).
- **Markdown & Plain-Text Page Export:** Press `S` (Markdown) or `gs` (Plain Text) to save the current page (including Reader Mode!) with collision-free sanitized filenames, or pipe headlessly via `--export-md` / `--export-txt` (combinable with `--reader`).
- **Streaming File Downloads:** Press `D` to download the focused link (or current page) directly to `--download-dir` / `download_dir` with a 50 MiB cap and path-traversal-safe filenames.
- **Unified Full-Widget Theming:** Removed all remaining hardcoded `Color::*` values across `layout.rs`, `document_view.rs`, `status_bar.rs`, `address_bar.rs`, `tab_bar.rs`, `outline_pane.rs`, and `picker_modal.rs` so `default`, `dark`, and `light` themes apply consistently everywhere.

## Build, Test & Run

```bash
# 1. Verify git integrity, 10 incremental commits, and v0.1.0 / v0.2.0 tags
git fsck --full
git log --oneline --decorate

# 2. Run formatting, lints, full workspace tests, and UI-isolation check
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo tree -p browser-core

# 3. Headless Markdown export (combines cleanly with --reader)
cargo run -p browser-tui -- --export-md --reader crates/browser-core/tests/fixtures/noisy_blog.html

# 4. Launch interactive browser or install stripped release binary
cargo run -p browser-tui
cargo install --path crates/browser-tui
```

## Keybindings Quick Reference (press `?` in-app)

| Category | Keys | Action |
|---|---|---|
| **Scroll & Mouse** | `j`/`k`, `Ctrl+d`/`u`, `Space`, `gg`/`G`, `h`/`l`/`0`, Mouse | Line/page scroll, horizontal pan, click tabs/links/outline/forms |
| **Links** | `Tab`/`Shift+Tab`, `Enter`, `gf`, `f`/`F` | Focus links, follow, Vimium hints (current / new tab) |
| **Address & History** | `o`/`Ctrl+l`, `H`/`L`, `r` | Edit URL/search, cached back/forward, revalidate reload |
| **Tabs** | `t`, `x`/`Ctrl+w`, `u`, `gt`/`gT`/`[`/`]`/`Alt+1..9` | New, close, reopen closed tab, switch tabs |
| **Workspace** | `b`/`Ctrl+o`, `/` + `n`/`N`, `R` | Heading Outline Pane, live search, reversible Reader Mode |
| **Forms** | `i`/`Ctrl+n`/`p`, `Enter`, `Left`/`Right` | Focus controls, edit/mask passwords, toggle, submit `GET`/`POST` |
| **Export & Download** | `S`, `gs`, `D` | Save Markdown, save Plain Text, download focused link / page |
| **Bookmarks & History** | `m`, `B`, `gh`/`Ctrl+h` | Toggle bookmark (`★`), fuzzy Bookmarks & History modals |
| **System** | `?`, `T`, `gc`/`gC`, `y`/`Y`/`O`, `q`/`Ctrl+c` | Help overlay, cycle theme, clear cache/cookies, copy/open, quit |
