# tui-browser

A lightweight, minimal, terminal-based (TUI) web browser in Rust inspired by Basalt's three-crate architecture.

## Current Milestone: Phase 5B — Session Cookies & Bounded LRU HTTP Cache

Phase 5 incremental breakdown:
- **Phase 5A (done):** HTML forms IR, DOM parser, masked password layout, inline editing, and `GET`/`POST` submission.
- **Phase 5B (current):** Privacy-first session cookie jar (`reqwest::cookie::CookieStore`, ephemeral by default, opt-in `0600` disk persistence) and bounded LRU HTTP cache honoring `Cache-Control`, `ETag`, `Last-Modified`, and `304 Not Modified` conditional revalidation for instant Back/Forward navigation.
- **Phase 5C (next):** Persistent bookmarks & global history (`$XDG_DATA_HOME`, `0600` permissions) with a fuzzy-filter TUI modal.

## Verify & Run

```bash
# 1. Verify git integrity and all 7 incremental commits
git fsck --full
git log --oneline

# 2. Run all unit, cookie, cache, form, layout, and HTML fixture tests
cargo test --workspace

# 3. Confirm zero UI crates exist in browser-core
cargo tree -p browser-core

# 4. Run with ephemeral in-memory cookies (default) or opt-in persistent cookie file
cargo run -p browser-tui
cargo run -p browser-tui -- --cookie-file ~/.local/share/tui-browser/cookies.tsv --cache-max-mb 32
```

## New Controls & Flags (Phase 5B)

| Key / Flag | Action |
|---|---|
| `H` / `L` (`Alt+Left` / `Right`) | Instant cached Back / Forward navigation (`CachePolicy::PreferCache`) |
| `r` | Reload current tab with conditional `ETag` / `Last-Modified` revalidation |
| `gc` | Clear in-memory LRU HTTP cache (prints session hit & `304` stats) |
| `gC` | Clear all session cookies from memory |
| `--cookie-file <PATH>` | Opt-in persistent cookie storage (saved with Unix `0600` permissions; session cookies never written to disk) |
| `--no-cache` / `--cache-max-mb <MB>` | Disable HTTP cache or adjust bounded memory budget (default: 16 MiB, 64 entries) |
