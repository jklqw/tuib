# tui-browser (v1.0.0)

A lightweight, fast, keyboard-first (with optional mouse support) terminal web browser in Rust inspired by Basalt's clean three-crate architecture.

## Architecture

| Crate | Responsibility |
|---|---|
| `crates/browser-core` | Pure domain logic with **zero UI/terminal dependencies**: pure-Rust TLS HTTP/file fetcher + streaming downloads (`reqwest`), session `CookieStore`, bounded LRU `HttpCache` (`Cache-Control` / `ETag` / `304`), HTML5-to-IR parser (`scraper`), native RSS 2.0 & Atom feed parser (`feed.rs`), forms (`GET`/`POST`), reversible heuristic Reader Mode & View Source, Markdown/Plain-Text exporter (`export.rs`), open-tabs `SessionSnapshot` (`session.rs`), persistent JSONL bookmarks & history (`0600` perms), fuzzy search, and ANSI/DCS/BiDi sanitizer. |
| `crates/browser-widgets` | Reusable `ratatui` widgets with unified role-based `Theme` styling and mouse hit-testing: `unicode-width` `DocumentLayout` & `LayoutCache`, `DocumentView`, `TabBar`, collapsible `OutlinePane`, `AddressBar`, `StatusBar`, `PickerModal`, `HelpModal`, `Toast`, and Vimium link hints. |
| `crates/browser-tui` | Binary shell: async Elm-style (TEA) event loop, panic-safe terminal & mouse lifecycle guard, `TabManager` with session restore, layered TOML config + CLI overrides, custom keybinding validation, built-in `about:*` pages, and shell-free OS handoff. |

## Features (`v1.0.0`)

- **Clean HTML5 + RSS/Atom Reading:** Parses real-world HTML5, RSS 2.0, and Atom feeds into a semantic Document IR with width-aware `unicode-width` wrapping, adaptive tables, horizontal code panning, reversible **Reader Mode (`R`)**, and instant offline **View Source (`v`)**.
- **Fast Keyboard & Mouse Navigation:** Vim-style scrolling, `Tab`/`Shift+Tab` link cycling, Vimium prefix-free link hints (`f` / `F`), interactive Address Bar (`o` / `Ctrl+l`) with search fallback, `#fragment` jumps, cached Back/Forward (`H`/`L`), and full mouse click/middle-click/wheel support (`--no-mouse` to disable).
- **Basalt-Inspired Multi-Tab Workspace:** `TabBar` (`t`, `x`, `u`, `gt`/`gT`, `Alt+1..9`), collapsible Heading `OutlinePane` (`b`, `Ctrl+o`), live in-page search (`/`, `n`/`N`), and automatic `session.json` save/restore (`--no-session` to disable).
- **Practical Daily Browsing:** Interactive HTML forms (`i`, masked passwords, `GET`/`POST`), ephemeral-by-default session cookies (opt-in `0600` persistence), bounded LRU HTTP cache (`ETag`/`304`), persistent fuzzy-filter Bookmarks (`m`/`B`) & Global History (`gh`/`Ctrl+h`), Markdown/Plain-Text export (`S`/`gs`/`--export-md`/`--export-txt`), streaming downloads (`D`), and built-in `about:start`, `about:about`, `about:bookmarks`, `about:history`.
- **Customizable & Hardened:** Zero-config TOML (`$XDG_CONFIG_HOME/tui-browser/config.toml`), live theme presets (`T` — `default`/`dark`/`light`), help overlay (`?`), toast notifications, ANSI/DCS/BiDi escape stripping, response/DOM/block caps, and `0600` private storage permissions.

## Build, Test & Install

```bash
# 1. Verify full git integrity, all 11 commits, and v0.1.0 / v0.2.0 / v1.0.0 tags
git fsck --full
git log --oneline --decorate

# 2. Run formatting, lints, unit + fixture + live HTTP integration tests, and UI-isolation check
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo tree -p browser-core

# 3. Install stripped release binary locally
cargo install --path crates/browser-tui

# 4. Run interactively or headlessly
tui-browser
tui-browser https://example.com
tui-browser --export-md --reader crates/browser-core/tests/fixtures/noisy_blog.html
tui-browser --dump crates/browser-core/tests/fixtures/rss_feed.xml
```

See `CHANGELOG.md` for the full phase-by-phase history and `config.example.toml` for all configuration options.
