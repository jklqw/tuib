# tui-browser (v2.0.0)

A lightweight, fast, keyboard-first (with optional mouse support) terminal web browser in Rust inspired by Basalt's clean three-crate architecture.

## Architecture

| Crate | Responsibility |
|---|---|
| `crates/browser-core` | Pure domain logic with **zero UI/terminal dependencies**: pure-Rust TLS HTTP/file fetcher + streaming downloads (`reqwest`), session `CookieStore`, bounded LRU `HttpCache` (`Cache-Control` / `ETag` / `304`), HTML5-to-IR parser (`scraper`), native RSS 2.0 & Atom feed parser (`feed.rs`), forms (`GET`/`POST`), reversible heuristic Reader Mode & View Source, Markdown/Plain-Text exporter (`export.rs`), open-tabs `SessionSnapshot` (`session.rs`), persistent JSONL bookmarks & history (`0600` perms), fuzzy search, and ANSI/DCS/BiDi sanitizer. |
| `crates/browser-widgets` | Reusable `ratatui` widgets with unified role-based `Theme` styling and mouse hit-testing: `unicode-width` `DocumentLayout` & `LayoutCache`, `DocumentView`, `TabBar`, collapsible `OutlinePane`, `AddressBar`, `StatusBar`, `PickerModal`, `HelpModal`, `Toast`, and Vimium link hints. |
| `crates/browser-tui` | Binary shell: async Elm-style (TEA) event loop, panic-safe terminal & mouse lifecycle guard, `TabManager` with session restore, layered TOML config + CLI overrides, custom keybinding validation, built-in `about:*` pages, and shell-free OS handoff. |

## What's New in `v2.0.0`

- **Pipe Active Page to External CLI (`|` / `:pipe` / `:pipe-md`):** Press `|` to pipe the active page's plain text (or `:pipe-md` for Markdown) into any local CLI tool (translators, summarizers, `grep`, scripts) and open stdout in a new tab—executed via shell-free argv tokenization.
- **Offline Reading Archive (`A` / `:save-offline` / `about:saved`):** Save self-contained local HTML snapshots of any page and browse them anytime offline via `about:saved`.
- **Passphrase-Encrypted Local Storage (`browser-core::crypto`):** Set `TUI_BROWSER_PASSPHRASE` (or `--passphrase-env <VAR>`) to transparently encrypt `bookmarks.jsonl`, `history.jsonl`, `session.json`, `cookies`, and `saved/index.json` with pure-Rust PBKDF2-HMAC-SHA256 + ChaCha20 authenticated encryption.

## What's New in `v1.7.0`

- **Terminal Inline Images (`--images` / `I` / `:images`):** Opt-in pure-Rust PNG/JPEG/GIF/WebP decoding with Kitty/Sixel protocol detection & encoders plus Ratatui-native truecolor Unicode half-block (`▀`) rendering inside the scrollable viewport (`:image-proto auto|halfblock|kitty|sixel`).
- **Site-Specific Native Views (`browser-core::sites`):**
  - **Codeforces JSON API:** Instant structured tables for `/contests`, `/problemset` (`?tags=...`), `/profile/<handle>`, and `/submissions/<handle>` directly from `codeforces.com/api/*`.
  - **arXiv (`arxiv.org/abs/<id>`):** Dedicated paper card with metadata table, MathJax-rendered abstract, and direct `⬇ Download PDF` (`D`), `HTML Version`, and `TeX Source` links.
  - **Wikipedia Polish:** Strips `[edit]` links, Vector chrome, navboxes, and footer clutter while keeping lead summaries, infoboxes, and equations crisp.

## What's New in `v1.6.0`

- **Zero-Dependency Syntax Highlighting (`browser-widgets::syntax`):** Colorizes keywords, types, strings, numbers, comments, attributes/macros, and unified diff hunks (`+`/`-`/`@@`) inside `Block::CodeBlock` and GitHub blobs across Rust, C/C++, Python, JS/TS, Bash, TOML, JSON, SQL, and Verilog/SystemVerilog.
- **GitHub Diffs & Releases (`browser-core::github`):** Native rendering for `/commit/<sha>`, `/pull/<num>/files` (with automatic `.diff` fallback), and `/releases` asset downloads wired straight to `D`.
- **BiDi & RTL Text Shaping (`browser-widgets::bidi`):** Full Arabic/Persian contextual glyph joining (`پ چ ژ گ ک ی`, Lam-Alef ligatures, ZWNJ) and visual RTL line reordering preserving embedded LTR numbers/URLs and accurate link hitboxes (toggle live with `:bidi` or disable via `--no-bidi`).

## What's New in `v1.5.0`

- **Persistent Keep-Alive Chromium CDP (`PersistentCdpManager`):** Keeps one headless Chromium process warm across CDP solves (opening/closing isolated tabs per page) for instant repeat verification, with clean shutdown on exit or `:cdp-stop` (`--no-cdp-keep-alive` to disable).
- **Proxy, HTTPS-Only & Referer Stripping:** Route HTTP and CDP traffic through `--proxy socks5h://127.0.0.1:9050` (or `proxy` in `config.toml`), enable `--https-only` / `:https-only` (loopback-exempt), and strip automatic `Referer` headers by default.
- **Domain, Query & CSS Tracker/Ad Blocker (`browser-core::blocker`):** Blocks ad/analytics domains, strips `utm_*`/`fbclid`/`gclid` query params, and prunes ad/cookie-banner elements before layout (live toggle via `:blocker`, inspect via `:privacy`, disable via `--no-blocker`).

## What's New in `v1.4.0`

- **Vim-Style Command Palette (`:`):** Press `:` to run `:open`, `:tabopen`, `:cdp`, `:cdp-visible`, `:theme dark|light|default`, `:export md|txt`, `:yc`, `:visual`, `:clear-cache`, `:<line>`, and more—complete with Tab completion and `Up`/`Down` history.
- **Address Bar Bangs & Aliases (`[bangs]`):** Type `!gh ratatui-org/ratatui`, `!cf 1900A`, `!cf 1900`, `!w fourier`, `!crates tokio`, `!docs serde`, `!mdn fetch`, or `!arxiv 2401.12345` directly in the address bar or `:open`, or add custom `[bangs]` in `config.toml`.
- **Code/Math Block Yank & Visual Line Selection (`c` / `gy` / `gv`):** Press `c` (or `gy`) to copy the nearest visible code block or math equation straight to your clipboard, or `gv` to select any line range visually (`j`/`k` move, `y`/`Enter` yank).

## What's New in `v1.3.0`

- **Built-In Headless Chromium CDP Verification (`browser-core::cdp`):** Zero-dependency pure-Rust RFC 6455 WebSocket + Chrome DevTools Protocol client that drives a locally installed Chromium/Chrome/Brave/Edge directly (no Playwright, no Puppeteer, no external service required). Launches with `--headless=new --disable-blink-features=AutomationControlled`, keeps a persistent `0700` profile, avoids `Runtime.enable`, polls `DOM.getOuterHTML` + `Network.getAllCookies`, and renders the cleared page immediately while importing `cf_clearance` and the matching `Chrome/` User-Agent.
  - Press **`gV`** (or **`V`** → **`Ctrl+a`**) on any challenged page to verify automatically in headless mode, or **`V`** → **`Ctrl+i`** for a visible Chromium window when a strict Turnstile checkbox requires a click.
  - Enable automatic fallback via `--auto-cdp` or `cdp_auto = true` in `config.toml`, or point `--solver-url` / `challenge_solver_url` at a local FlareSolverr proxy.

## What's New in `v1.2.0`

- **MathJax, KaTeX, LaTeX & MathML Rendering (`browser-core::math`):** Zero-JS, zero-extra-dependency TeX & MathML renderer supporting MathJax v2 (`<script type="math/tex">`), MathJax v3 SSR (`<mjx-container>`), KaTeX (`.katex` / `.katex-display` deduplication), GitHub `<math-renderer>`, Wikipedia `<math>` / MathML, Codeforces `$$$...$$$` / `$$$$$$...$$$$$$`, and standard `\(...\)` / `\[...\]` / `$$...$$` / currency-safe `$...$`. Renders Unicode superscripts/subscripts (`2¹⁰`, `aᵢ`), Greek, blackboard bold (`ℝ`, `ℤ`), fractions, roots, binomials, and multi-line `cases`/matrices in styled `║` display blocks.

## What's New in `v1.1.0`

- **Better Real-World Website Compatibility (Codeforces, Classic & Modern Sites):** Horizontal `Block::NavBar` menus/breadcrumbs/language-choosers prevent vertical link stacking, multi-column tables (like Codeforces problemsets & standings) remain aligned horizontal grids with `h`/`l` panning, nested `<td><div>` cells keep clean spacing, icon links fall back to `title`/`aria-label`, same-row link hints avoid overlap, and `<sup>`/`<sub>`/`$$$...$$$` math renders cleanly.
- **Cloudflare & Anti-Bot Verification (`V`):** Detects Cloudflare Turnstile / `cf-mitigated: challenge` / DDoS-Guard interstitials automatically. Press `O` to complete verification in your desktop browser, copy the request via DevTools **Copy as cURL** (or `Cookie:` / `cookies.txt`), press `V` -> `Ctrl+v` -> `Enter` to import clearance cookies **plus** the exact matching `User-Agent`, and reload automatically (`--import-cookies cookies.txt` also supported on CLI).
- **First-Class GitHub Support:** Native rendering for `github.com` repositories & directory trees (`react-app.embeddedData` file table + GFM README with task lists, alerts, and syntax-tagged code), source file blobs (`rawLines` with line numbers + automatic `raw.githubusercontent.com` fallback), issues/PR discussions, and `gist.github.com`.

## Features (`v1.1.0`)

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
