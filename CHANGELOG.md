# Changelog

All notable milestones of `tui-browser`, organized by incremental development phase.

## [2.0.7] — Upgrade Dependencies, Restore Document Keybindings & Fix Cross-Platform CI
- Upgraded workspace `Cargo.toml` to `resolver = "3"`, `reqwest 0.13` (`rustls`), `scraper 0.29`, `dirs 7`, and `toml 1`.
- Restored custom keybinding override dispatch and document-mode bindings (`?`, `T`, `S`, `D`, `B`, `m`, `gs`, `Ctrl+n`/`p`/`h`) in `crates/browser-tui/src/app.rs`.
- Lowercased the mock `User-Agent` assertion in `crates/browser-core/tests/http_integration.rs`.
- Scoped `std::io::Read` inside `#[cfg(unix)]` in `crates/browser-core/src/crypto.rs` for warning-free Windows builds.

## [2.0.6] — Fix 4 `browser-core` Unit Tests (`http`, `feed`, `sites`)
- Fixed `sniff_html_meta_charset` in `crates/browser-core/src/http.rs` to scan the first 2 KiB lossily so non-UTF-8 bytes (e.g. Windows-1252 `\xe9`) no longer abort `<meta charset=...>` detection.
- Fixed `strip_html_tags` in `crates/browser-core/src/feed.rs` so inline tags (`<b>`, `</b>`, `<em>`, etc.) do not insert spurious spaces before punctuation.
- Updated `sites.rs` unit tests to inspect rendered table cells via `crate::export::to_plain_text(&doc)` (since `debug_summary()` summarizes table dimensions rather than cell text).

## [2.0.5] — Resolve Final `browser-tui` Clippy Lints (`question_mark` & `unnecessary_unwrap`)
- Rewrote 6 `let Some(...) = ... else { return None; };` bindings in `crates/browser-tui/src/app.rs` with `?` (`clippy::question_mark`).
- Replaced `is_some()` + `.expect("checked")` in `Tab::active_document_mut` (`crates/browser-tui/src/tabs.rs`) with a disjoint-field `match` (`clippy::unnecessary_unwrap`).

## [2.0.4] — Fix `Command::CopyToClipboard` `label` Field in `browser-tui`
- Passed `label` in `Message::YankNearestCodeBlock` and `Message::VisualYank` (`E0063`) and updated matching test patterns (`E0027`) in `crates/browser-tui/src/app.rs`.

## [2.0.3] — Final `browser-tui` Compile & Clippy Polish
- Fixed `tab.document` -> `tab.full_document` in `Message::ToggleImages` (`crates/browser-tui/src/app.rs`).
- Removed redundant `.clone()` in `archive.rs` test, `.peekable()` in `external.rs`, and closure wrapper in `blocker.rs`.
- Restored `DocumentLayout::dump_text()` doc comment placement in `crates/browser-widgets/src/layout.rs`.

## [2.0.2] — Fix `Command`/`Message` Duplicate Variants, Clippy & Final `rustfmt` Diffs
- Moved `ToggleImages`, `SetImageProtocol`, `OpenPipePrompt`, `PipeActivePage`, `SavePageOffline`, and `OpenSavedArchive` from `Command` into `Message` in `crates/browser-tui/src/app.rs` (resolving `E0428`).
- Fixed `clippy::chunks_exact_to_as_chunks` in `crypto.rs` and `clippy::manual_contains` in `github.rs`.
- Resolved all remaining `cargo fmt --all -- --check` diffs in `browser-core`.

## [2.0.1] — Fix `browser-core` Compile Errors & `rustfmt` Formatting
- Fixed unescaped `\t` / `\n` literals in `cookies.rs` and `layout.rs`.
- Fixed `sanitize_filename(&doc.title, 60)` in `archive.rs`, `GlobalHistoryStore::new(DEFAULT_MAX_HISTORY_ENTRIES)` in `storage.rs`, and `select_first(...)` in `github.rs`.
- Applied all `cargo fmt --all -- --check` diffs across `http_integration.rs`, `app.rs`, `main.rs`, `bidi.rs`, `help_modal.rs`, `layout.rs`, and `syntax.rs`.

## [2.0.0] — Phase 15: Pipe to CLI (`|`), Offline Reading Archive (`about:saved`) & Encrypted Local Storage
- **Pipe Active Page to External CLI (`|` / `:pipe` / `:pipe-md`):** Sends the active page's clean plain text or Markdown into any local command's stdin via shell-free argv tokenization (capped at 2 MiB stdout) and opens the result in a new browser tab.
- **Offline Reading Archive (`browser-core::archive`, `A` / `:save-offline` / `about:saved`):** Saves self-contained local HTML snapshots and metadata under `$XDG_DATA_HOME/tui-browser/saved/` and renders `about:saved` with clickable `file://` links for instant offline browsing.
- **Passphrase-Encrypted Local Storage (`browser-core::crypto`):** Zero-extra-dependency pure-Rust PBKDF2-HMAC-SHA256 + ChaCha20 authenticated encryption (`TUIBENC1` envelope) for `bookmarks.jsonl`, `history.jsonl`, `session.json`, `cookies`, and `saved/index.json` via `TUI_BROWSER_PASSPHRASE` or `--passphrase-env <VAR>` / `passphrase_env`. Transparently reads existing plaintext files when no passphrase is set.

## [1.7.0] — Phase 14: Terminal Inline Images & Native Site Views (Codeforces API, arXiv, Wikipedia)
- **Terminal Inline Images (`browser-core::media` + `browser-widgets::image_render`):** Opt-in PNG/JPEG/GIF/WebP decoding (via pure-Rust `image` crate), automatic terminal protocol detection (`auto`, `halfblock`, `kitty`, `sixel`), Kitty APC & Sixel DCS encoders, and Ratatui-native truecolor Unicode half-block (`▀`) rendering inside `DocumentLayout` so images scroll and clip cleanly beneath borders and modals. Toggle live with `I` or `:images`, switch protocols with `:image-proto <auto|halfblock|kitty|sixel>`, or start with `--images`.
- **Site-Specific Native Views (`browser-core::sites`):**
  - **Codeforces JSON API:** Native fast-path for `codeforces.com/contests`, `/problemset` (with `?tags=...`), `/profile/<handle>`, and `/submissions/<handle>` via `codeforces.com/api/*` (bypassing frontend bloat and interstitials, disable via `--no-native-apis`).
  - **arXiv Paper View:** Clean abstract layout for `arxiv.org/abs/<id>` with rendered MathJax/LaTeX equations, author/subject metadata table, and one-click `⬇ Download PDF`, `HTML Version`, and `TeX Source` action links.
  - **Wikipedia Polish:** Automatically strips `.mw-editsection`, `.mw-jump-link`, `.navbox`, `.catlinks`, and Vector toolbar chrome while preserving articles, infoboxes, and MathML equations.

## [1.6.0] — Phase 13: Syntax Highlighting, GitHub Diffs/Releases & BiDi/RTL Text Shaping
- **Zero-Dependency Syntax Highlighting (`browser-widgets::syntax`):** Tokenizes and highlights `Block::CodeBlock` and GitHub blob views using role-based `Theme` colors across Rust, C/C++, Python, JS/TS, Bash, TOML, JSON, SQL, Verilog/SystemVerilog, and unified Diffs (`+` green, `-` red, `@@` cyan), while preserving muted line-number gutters (`12 | ...`).
- **GitHub Diffs & Releases View (`browser-core::github` + `http.rs`):** Added native routes for `/commit/<sha>`, `/pull/<num>/files` (with automatic `.diff` fallback when JS omits inline rows), and `/releases` / `/releases/tag/<tag>` listing release notes and downloadable assets ready for streaming download (`D`).
- **BiDi & RTL Text Shaping (`browser-widgets::bidi`):** Added zero-dependency Arabic/Persian contextual glyph joining (Presentation Forms-B + Persian `پ چ ژ گ ک ی` + Lam-Alef ligatures + ZWNJ handling), visual RTL reordering preserving embedded LTR words/numbers/links, bracket mirroring, right-alignment, and live toggling via `:bidi`, `--no-bidi`, or `bidi_shaping = true` in `config.toml`.

## [1.5.0] — Phase 12: Persistent Keep-Alive CDP, Proxy Support, HTTPS-Only & Tracker Blocker
- **Persistent Keep-Alive Chromium CDP (`browser-core::cdp::PersistentCdpManager`):** Reuses one warm background headless Chromium process across consecutive CDP verifications (opening/closing isolated tabs per request via `/json/new` and `/json/close`), automatically restarts if exited, and terminates cleanly on app exit or via `:cdp-stop` (`--no-cdp-keep-alive` to disable).
- **Proxy Support (`reqwest` `socks` feature + `--proxy` / `proxy`):** Supports `http://`, `https://`, `socks5://`, and `socks5h://` proxies for both `HttpClient` and Chromium CDP (`--proxy-server`).
- **HTTPS-Only Upgrade & Referer Stripping (`browser-core::blocker`):** `--https-only` / `https_only = true` / `:https-only` upgrades remote `http://` URLs to `https://` while exempting `localhost`/`127.0.0.1`/`[::1]`; automatic `Referer` headers are stripped by default (`strip_referer = true`).
- **Domain, Query & CSS Tracker/Ad Blocker (`browser-core::blocker`):** Blocks 27+ built-in ad/analytics/telemetry domains + custom `blocked_domains`, strips `utm_*`/`fbclid`/`gclid` tracking parameters, and prunes ad/cookie-banner DOM elements (`[data-ad-slot]`, `.adsbygoogle`, `#cookie-banner`, plus custom `blocked_selectors`) before layout (`--no-blocker`, `:blocker`, `:privacy`).

## [1.4.0] — Phase 11: Command Palette, Address Bar Bangs & Code/Visual Yank
- **Vim-Style Command Palette (`:` Mode, `browser-tui::palette`):** Interactive `:` command prompt in the status bar with Tab completion, command history (`Up`/`Down`), and commands including `:open`, `:tabopen`, `:cdp`, `:cdp-visible`, `:verify`, `:export md|txt`, `:download`, `:theme <default|dark|light>`, `:reader`, `:source`, `:outline`, `:yc`, `:visual`, `:clear-cache`, `:clear-cookies`, `:<line>`, and `:q`.
- **Address Bar Bangs & Aliases (`browser-core::navigation` + `[bangs]`):** Built-in smart bangs (`!gh owner/repo`, `!cf 1900A`, `!cf 1900`, `!w`, `!crates`, `!docs`, `!mdn`, `!arxiv 2401.12345`, `!ddg`) plus custom `[bangs]` templates in `config.toml`.
- **Code/Math Block Yank & Visual Line Selection (`c` / `gy` and `gv`):** Tracks code and display-math block row spans (`YankBlockRow`) for one-key clipboard yanking of the nearest visible `<pre>`/math block, plus `gv` Visual line-selection mode with `▌` gutter highlights (`j`/`k` select, `y`/`Enter` yank, `Esc` cancel).

## [1.3.1] — Fix `browser-tui` Build & Test Borrow Errors
- Moved `data_dir` resolution above `cdp_config` and fixed `in_flight` -> `inflight` in `crates/browser-tui/src/main.rs`.
- Resolved two `E0502` borrow-checker conflicts in `crates/browser-tui/src/app.rs` verification unit tests.

## [1.3.0] — Pure-Rust Headless Chromium CDP Verification & Solver Proxy Support
- **Zero-Dependency Chrome DevTools Protocol Engine (`browser-core::cdp`):** Implemented an RFC 6455 loopback WebSocket client and CDP session manager directly on `tokio::net::TcpStream` (zero new external crates).
- **Stealth, Zero-`Runtime.enable` Verification:** Launches local Chromium/Chrome/Brave/Edge with `--headless=new` (or visible mode via `--cdp-visible` / `Ctrl+i`) and `--disable-blink-features=AutomationControlled`, keeps a persistent `0700` profile under `$XDG_DATA_HOME/tui-browser/cdp-profile`, scrubs `HeadlessChrome/` UA headers, polls `DOM.getDocument`/`DOM.getOuterHTML` and `Network.getAllCookies` without ever calling `Runtime.enable`, and terminates Chromium cleanly via RAII `ChildGuard`.
- **Ergonomic Terminal Controls & Config:** Added `gV` (instant headless CDP solve), `V` -> `Ctrl+a` (headless CDP) / `Ctrl+i` (interactive Chromium window for Turnstile checkboxes), `--auto-cdp`, `--cdp-binary`, `--cdp-visible`, `--solver-url` (optional FlareSolverr `POST /v1` proxy), and matching `config.toml` keys (`cdp_auto`, `cdp_binary`, `cdp_visible`, `cdp_timeout_secs`, `challenge_solver_url`).
- **End-to-End Mock CDP & Solver Proxy Tests:** Added live loopback WebSocket CDP and FlareSolverr proxy tests verifying zero `Runtime.enable` calls, challenge clearance polling, cookie import, and UA scrubbing.

## [1.2.5] — Clippy Clean Across `browser-widgets` & `browser-tui`
- Replaced `.is_some_and(...).then_some(...).unwrap_or(0)` with `if ... else` in `document_view.rs` and `app.rs` (resolving `clippy::obfuscated_if_else`).
- Replaced `if total_demand > 0 { ... / total_demand }` with `checked_div` in `layout.rs` and `if count > 0 { ... % count }` with `checked_rem`/`checked_sub` in `app.rs` (resolving `clippy::manual_checked_ops`).

## [1.2.4] — Final Rustfmt Diff in `math.rs`
- Wrapped the two `segs.iter().any(...)` closures in `crates/browser-core/src/math.rs` to match `rustfmt` cleanly.

## [1.2.3] — Complete Rustfmt CI Compliance
- Resolved all remaining `cargo fmt --all -- --check` diffs in `challenge.rs`, `document.rs`, `github.rs`, `html.rs`, `http.rs`, and `math.rs`.

## [1.2.2] — Rustfmt CI Formatting Fix
- Fixed all `cargo fmt --all -- --check` formatting diffs reported by GitHub Actions CI across `browser-core`, `browser-widgets`, and `browser-tui`.

## [1.2.1] — Clippy Polish (`-D warnings`)
- Refactored `browser-core::github::parse_github_blob` / `assemble_blob_document` / `build_blob_nav` to take a `BlobTarget` struct (fixing `clippy::too_many_arguments`).
- Simplified boolean return in `browser-core::math::looks_like_inline_math` (fixing `clippy::needless_bool`) and used `is_multiple_of(2)` for escape parity checks.
- Simplified `DomWalker::should_skip` in `browser-core::html`.

## [1.2.0] — MathJax, KaTeX, LaTeX & MathML Equation Rendering
- **Zero-Dependency TeX-to-Unicode Math Engine (`browser-core::math`):** Renders fractions (`\frac`), binomials (`\binom`), roots (`\sqrt[n]{x}`), Unicode superscripts & subscripts (`2¹⁰`, `aᵢ`, `xᵢ₊₁`), Greek letters, blackboard bold (`ℝ`, `ℤ`, `ℕ`), relations/operators/arrows/sets/calculus symbols, `\pmod`, accents, and multi-line `cases` / `pmatrix` / `bmatrix` / `align` environments.
- **Full MathJax, KaTeX, GitHub Math & MathML Support (`html.rs`):**
  - Inline & display delimiters: `$$$$$$...$$$$$$`, `$$$...$$$`, `$$...$$`, `\[...\]`, `\(...\)`, and currency-safe `$...$` (`$5 and $10` untouched).
  - MathJax v2 `<script type="math/tex">` and `<script type="math/tex; mode=display">` extraction.
  - MathJax v3 SSR `<mjx-container>` (using `<mjx-assistive-mml>` while skipping raw `<mjx-math>` SVG glyphs).
  - KaTeX `.katex` / `.katex-display` (extracting `<annotation encoding="application/x-tex">` and skipping duplicate `.katex-html`).
  - GitHub `<math-renderer>` and pure MathML (`<math>`, `<mfrac>`, `<msup>`, `<msub>`, `<msqrt>`, `<mroot>`).
- **Styled Display Math (`Block::MathBlock` & `SpanStyle.math`):** Display equations render in dedicated horizontally-pannable `║` math blocks and export back to clean `$$...$$` Markdown.

## [1.1.0] — Website Compatibility (Codeforces), Cloudflare Verification & Native GitHub Support
- **Horizontal NavBars & Improved Multi-Column Tables:** Added `Block::NavBar` for menus, breadcrumbs, language choosers, and pagination strips (fixing vertical link stacking on sites like Codeforces.com), improved 4–10 column grid tables with horizontal panning instead of premature vertical card collapse, fixed anchor link-ID reservation & `aria-label`/`title` icon-link fallbacks, added `<td>` nested `<div>` whitespace separation, same-row Vimium hint collision avoidance, and `<sup>`/`<sub>`/`$$$...$$$` math readability.
- **Cloudflare & Anti-Bot Verification (`V` modal & `--import-cookies`):** Added automatic challenge detection (`cf-mitigated: challenge`, Turnstile/JS interstitials, DDoS-Guard, generic WAF) showing an actionable verification page + interactive `VerifyModal` (`V`) supporting DevTools **"Copy as cURL"** (importing both `cf_clearance` cookies AND matching per-host `User-Agent`/headers), raw `Cookie:` headers, bare tokens, `@cookies.txt` Netscape imports, and `Ctrl+v` clipboard paste.
- **Native GitHub Support (`browser-core::github`):** Dedicated parsing for GitHub repositories & subtrees (extracting `react-app.embeddedData` file trees + `<article class="markdown-body">` READMEs with GFM task lists, alerts `[!NOTE]`/`[!WARNING]`, and `highlight-source-<lang>` code blocks), blob source files (`rawLines` + automatic `raw.githubusercontent.com` fallback), issues/PR comment threads, and gists.

## [1.0.1] — Build, Clippy & Formatting Polish
- Derived `PartialEq, Eq` on `BookmarkStore` and `GlobalHistoryStore` so `Command` compiles cleanly.
- Fixed `E0503` borrow-checker conflicts in `AppState::cycle_link` and `Message::OutlineJump`.
- Added `url` under `[dev-dependencies]` in `browser-widgets` and fixed `Buffer` capture in `HelpModal`/`PickerModal` tests.
- Resolved all `cargo clippy --workspace --all-targets -- -D warnings` lints (`unnecessary_sort_by`, `collapsible_if`, `unused_assignments`, `too_many_arguments`, `dead_code`, and `0.min(max_y)`).
- Applied full `cargo fmt --all` formatting across all three workspace crates.

## [1.0.0] — Phase 8 (Final Release)
- **RSS 2.0 & Atom Feed Reader (`browser-core::feed`):** Automatic detection and native rendering of RSS/Atom XML feeds with clickable entry links, timestamps, CDATA/entity decoding, and summaries (zero new dependencies).
- **Offline View Source (`v`):** Instant reversible toggle between rendered HTML/XML and sanitized raw source (`Block::CodeBlock`).
- **Built-in `about:` Pages:** Offline `about:start`, `about:about`, `about:bookmarks`, and `about:history` pages with clickable links.
- **End-to-End Live HTTP Integration Test Suite:** In-process `tokio::net::TcpListener` HTTP/1.1 test server verifying redirects, cookies, `Cache-Control`/`ETag`/`304`, `POST` forms, Atom feeds, streaming downloads, `ResponseTooLarge`, and `404` handling.
- **Bug Fixes:** Fixed `focused_field` placement on `Tab` vs. `PendingRestore` and ensured every layout recomputation preserves the active `(theme_version, &Theme)` across scrolls, reloads, form edits, and tab switches.
- **Release Automation:** Added `.github/workflows/release.yml` for cross-platform tagged releases.

## [0.2.0] — Phase 7
- Optional mouse support (click tabs/links/forms/outline/address bar, middle-click close tab, wheel scroll; `--no-mouse`).
- Open-tabs session persistence (`session.json`, `0600` Unix permissions; `--no-session`).
- Markdown (`S`, `--export-md`) and Plain Text (`gs`, `--export-txt`) page export with traversal-safe filenames.
- Streaming file downloads (`D`, `--download-dir`, 50 MiB cap).
- Unified role-based theming across 100% of `browser-widgets`.

## [0.1.0] — Phases 0–6
- **Phase 0:** Three-crate Basalt-inspired workspace (`browser-core`, `browser-widgets`, `browser-tui`), panic-safe terminal guard, async TEA event loop, day-one ANSI sanitizer.
- **Phase 1:** Pure-Rust TLS `reqwest` fetcher, streaming size caps, charset decoding (`encoding_rs`), `scraper` HTML5-to-IR parser, and 10 real-world HTML fixtures.
- **Phase 2:** `unicode-width` virtual-line layout engine, `LayoutCache`, adaptive narrow tables, horizontal code panning, and animated loading spinner.
- **Phase 3:** Sequential link focus (`Tab`), Vimium prefix-free link hints (`f`), interactive `AddressBar` (`o`/`Ctrl+l`) with search fallback, `#fragment` jumps, back/forward history (`H`/`L`), and clipboard/external handoff.
- **Phase 4:** Multi-tab `TabManager`/`TabBar`, collapsible `OutlinePane` (`b`), live in-page search (`/`), and reversible Reader Mode (`R`).
- **Phase 5 (5A–5C):** HTML forms (`GET`/`POST`, masked passwords), session `CookieStore` (opt-in `0600` save), bounded LRU `HttpCache` (`Cache-Control`/`ETag`/`304`), and persistent JSONL bookmarks & global history with fuzzy `PickerModal`.
- **Phase 6:** Layered TOML configuration, role-based theme presets (`default`/`dark`/`light`), `HelpModal` (`?`), auto-expiring `Toast` notifications, DCS/APC/BiDi sanitization, block-limit caps, CI workflow, and stripped release profile.
