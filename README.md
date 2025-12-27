# tui-browser

A lightweight, minimal, terminal-based (TUI) web browser in Rust inspired by Basalt's three-crate architecture.

## Current Milestone: Phase 5A — Interactive HTML Forms (GET & POST)

Phase 5 is split into three focused increments:
- **Phase 5A (current):** HTML form parsing, layout (with masked password inputs), inline editing, and `GET`/`POST` (`application/x-www-form-urlencoded`) submission.
- **Phase 5B (next):** Session cookies & bounded LRU HTTP cache (`Cache-Control` / `ETag` revalidation).
- **Phase 5C:** Persistent bookmarks & global history (`0600` XDG storage) with a fuzzy-filter TUI modal.

## Architecture
- `crates/browser-core`: Pure domain logic (HTTP/file fetcher + form submission, HTML5-to-IR parser with `<form>`/`<input>`/`<textarea>`/`<select>`/`<button>`/`<label>` support, Reader Mode, history, ANSI sanitizer). **Zero UI dependencies.**
- `crates/browser-widgets`: Width-aware `DocumentLayout` (with masked password bullets `•`, checkboxes `[x]`, radios `(•)`, selects `< ... >`, and submit buttons), `TabBar`, `OutlinePane`, `DocumentView`, `AddressBar`, and `StatusBar`.
- `crates/browser-tui`: Multi-tab TEA state machine with `Mode::FormInput` inline editing, `i` / `Ctrl+n` / `Ctrl+p` control cycling, and non-blocking `GET`/`POST` form submission.

## Verify & Run

```bash
# 1. Verify git integrity and incremental commit history
git fsck --full
git log --oneline

# 2. Run all unit, layout, form, reader mode, and HTML fixture tests
cargo test --workspace

# 3. Inspect parsed forms headlessly
cargo run -p browser-tui -- --dump crates/browser-core/tests/fixtures/forms.html

# 4. Try interactive forms on the Start Page or the local forms fixture
cargo run -p browser-tui
cargo run -p browser-tui -- crates/browser-core/tests/fixtures/forms.html
```

## Form Controls (Phase 5A)

| Key | Action |
|---|---|
| `i` / `Ctrl+n` / `Ctrl+p` | Focus / cycle interactive form controls |
| `Enter` (on Text / Password) | Enter `FORM EDIT` mode (passwords render as `•`) |
| `Enter` (in `FORM EDIT`) | Submit the parent form immediately (`GET` or `POST`) |
| `Ctrl+u` / `Esc` (in `FORM EDIT`) | Clear text / exit editing back to Normal mode |
| `Enter` (on Checkbox / Radio) | Toggle checkbox or switch radio group selection |
| `Enter` / `Left` / `Right` (on Select) | Cycle dropdown options |
| `Enter` (on Submit button) | Submit the form (`GET` query or `POST` form-urlencoded) |
