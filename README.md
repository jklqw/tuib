# tui-browser (v0.1.0)

A lightweight, fast, keyboard-first terminal web browser in Rust inspired by Basalt's clean three-crate architecture.

## Architecture

| Crate | Responsibility |
|---|---|
| `crates/browser-core` | Pure domain logic with **zero UI/terminal dependencies**: pure-Rust TLS HTTP/file fetcher (`reqwest`), session `CookieStore`, bounded LRU `HttpCache` (`Cache-Control` / `ETag` / `304`), HTML5-to-IR parser (`scraper`), forms (`GET`/`POST`), reversible heuristic Reader Mode, persistent JSONL bookmarks & history (`0600` permissions), fuzzy search, and ANSI/BiDi sanitizer. |
| `crates/browser-widgets` | Reusable `ratatui` widgets: `unicode-width` `DocumentLayout` & `LayoutCache`, `DocumentView`, `TabBar`, collapsible `OutlinePane`, `AddressBar`, `StatusBar`, `PickerModal`, `HelpModal`, `Toast`, Vimium link hints, and role-based `Theme` presets. |
| `crates/browser-tui` | Binary shell: async Elm-style (TEA) event loop, panic-safe terminal lifecycle guard, `TabManager`, layered TOML config + CLI overrides, custom keybinding validation, and shell-free OS handoff. |

## Requirements

- Rust 1.88+ (Edition 2024)

## Build, Test & Install

```bash
# Verify git integrity and full incremental commit history
git fsck --full
git log --oneline

# Run all unit, security, layout, and HTML fixture tests
cargo test --workspace

# Confirm zero UI crates exist in browser-core
cargo tree -p browser-core

# Install optimized stripped release binary locally
cargo install --path crates/browser-tui

# Or run directly
cargo run -p browser-tui
cargo run -p browser-tui -- https://example.com
```

## Configuration & Themes

Generate a starter configuration file at `$XDG_CONFIG_HOME/tui-browser/config.toml` (or copy `config.example.toml`):

```bash
mkdir -p ~/.config/tui-browser
tui-browser --print-default-config > ~/.config/tui-browser/config.toml
```

- Launching with **no config file** works out of the box with zero-config defaults.
- Invalid TOML or conflicting keybindings **never crash** — the browser falls back cleanly to defaults and displays a warning toast.
- Three built-in theme presets (`default`, `dark`, `light`) can be selected via `--theme <PRESET>`, `config.toml`, or cycled live with `T`.

## Keybindings Quick Reference (press `?` in-app)

| Category | Keys | Action |
|---|---|---|
| **Scroll** | `j`/`k`, `Ctrl+d`/`u`, `Space`, `gg`/`G`, `h`/`l`/`0` | Line, half-page, page, top/bottom, horizontal pan |
| **Links** | `Tab`/`Shift+Tab`, `Enter`, `gf`, `f`/`F` | Focus links, follow, Vimium hints (current / new tab) |
| **Address & History** | `o`/`Ctrl+l`, `H`/`L`, `r` | Edit URL/search, cached back/forward, revalidate reload |
| **Tabs** | `t`, `x`/`Ctrl+w`, `u`, `gt`/`gT`/`[`/`]`/`Alt+1..9` | New, close, reopen closed tab, switch tabs |
| **Workspace** | `b`/`Ctrl+o`, `/` + `n`/`N`, `R` | Heading Outline Pane, live search, reversible Reader Mode |
| **Forms** | `i`/`Ctrl+n`/`p`, `Enter`, `Left`/`Right` | Focus controls, edit/mask passwords, toggle, submit `GET`/`POST` |
| **Bookmarks & History** | `m`, `B`, `gh`/`Ctrl+h` | Toggle bookmark (`★`), fuzzy Bookmarks & History modals |
| **System** | `?`, `T`, `gc`/`gC`, `y`/`Y`/`O`, `q`/`Ctrl+c` | Help overlay, cycle theme, clear cache/cookies, copy/open, quit |

## Security & Hardening

- **Terminal Escape Injection Protection:** `browser-core::sanitize` strips ANSI CSI, OSC, DCS, APC, PM, SOS, C0/C1 control codes, and Unicode BiDi spoofing characters before untrusted text ever reaches `ratatui`.
- **Resource Caps:** 5 MiB default streaming response cap, DOM depth cap (128), and block count cap (`DEFAULT_MAX_BLOCKS = 5_000`) keep memory and rendering responsive on huge pages.
- **Privacy & File Permissions:** Cookies stay ephemeral in memory unless `--cookie-file` or `cookie_file` is explicitly enabled; persistent cookies, bookmarks, and history are written with `0600` Unix permissions (`0700` parent directory). Custom `external_opener` executes directly via argv tokens without invoking a shell.
