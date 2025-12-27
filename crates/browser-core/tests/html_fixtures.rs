use std::path::PathBuf;

use browser_core::{
    Block, ContentType, CoreError, FetchResponse, HttpClient, HttpConfig, ParseOptions,
    document::flatten_spans, parse_html, parse_html_with_options,
};
use url::Url;

fn fixture(name: &str) -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join(name);
    std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("failed to read fixture {}: {e}", path.display()))
}

#[test]
fn parses_wikipedia_fixture() {
    let url = Url::parse("https://en.wikipedia.org/wiki/Rust").unwrap();
    let doc = parse_html(&fixture("wikipedia.html"), Some(&url));

    assert_eq!(doc.title, "Rust (programming language) - Wikipedia");
    assert_eq!(doc.headings.len(), 2);
    assert_eq!(doc.headings[0].fragment.as_deref(), Some("firstHeading"));
    assert_eq!(doc.headings[1].fragment.as_deref(), Some("Design"));

    assert_eq!(doc.links.len(), 2);
    assert_eq!(
        doc.links[0].href.as_str(),
        "https://en.wikipedia.org/wiki/Programming_language"
    );
    assert_eq!(
        doc.links[1].href.as_str(),
        "https://en.wikipedia.org/wiki/Graydon_Hoare"
    );

    let summary = doc.debug_summary();
    assert!(!summary.contains("should never appear"));
    assert!(!summary.contains("Hidden screen-only banner"));
    assert!(!summary.contains("JavaScript is disabled"));
    assert!(doc.blocks.iter().any(|b| matches!(b, Block::Table { .. })));
    assert!(doc.blocks.iter().any(|b| matches!(b, Block::Quote(_))));
}

#[test]
fn parses_hacker_news_fixture() {
    let url = Url::parse("https://news.ycombinator.com/news").unwrap();
    let doc = parse_html(&fixture("hacker_news.html"), Some(&url));

    assert_eq!(doc.title, "Hacker News");
    assert_eq!(doc.links.len(), 4);
    assert_eq!(
        doc.links[1].href.as_str(),
        "https://news.ycombinator.com/item?id=42001"
    );
}

#[test]
fn parses_mdn_fixture_with_base_and_code_lang() {
    let url = Url::parse("https://developer.mozilla.org/ignored").unwrap();
    let doc = parse_html(&fixture("mdn.html"), Some(&url));

    assert_eq!(doc.title, "HTTP caching - MDN");
    // aria-hidden nav link must be skipped
    assert_eq!(doc.links.len(), 1);
    assert_eq!(
        doc.links[0].href.as_str(),
        "https://developer.mozilla.org/en-US/docs/Web/HTTP/Headers/Cache-Control"
    );

    let code = doc.blocks.iter().find_map(|b| match b {
        Block::CodeBlock { lang, content } => Some((lang.as_deref(), content.as_str())),
        _ => None,
    });
    let (lang, content) = code.expect("expected code block");
    assert_eq!(lang, Some("http"));
    assert!(content.contains("Cache-Control: max-age=3600"));
    assert!(doc.blocks.iter().any(|b| matches!(b, Block::Rule)));
}

#[test]
fn parses_rust_docs_fixture() {
    let url = Url::parse("https://doc.rust-lang.org/std/vec/struct.Vec.html").unwrap();
    let doc = parse_html(&fixture("rust_docs.html"), Some(&url));

    assert_eq!(doc.title, "std::vec::Vec - Rust");
    assert_eq!(doc.headings.len(), 3);
    assert_eq!(doc.links.len(), 2);
    assert_eq!(
        doc.links[0].href.as_str(),
        "https://doc.rust-lang.org/std/vec/struct.Vec.html#method.push"
    );
    assert!(
        doc.blocks
            .iter()
            .any(|b| matches!(b, Block::List { ordered: true, items } if items.len() == 2))
    );
}

#[test]
fn parses_broken_legacy_html_gracefully() {
    let url = Url::parse("http://old.example.org/dir/index.html").unwrap();
    let doc = parse_html(&fixture("broken_legacy.html"), Some(&url));

    assert_eq!(doc.title, "Legacy 1998 Page");
    assert_eq!(doc.links.len(), 1);
    assert_eq!(
        doc.links[0].href.as_str(),
        "http://old.example.org/dir/about.html"
    );
    let summary = doc.debug_summary();
    assert!(summary.contains("[img: Retro Banner]"));
}

#[test]
fn collapses_whitespace_across_inline_boundaries() {
    let url = Url::parse("https://example.com/").unwrap();
    let doc = parse_html(&fixture("whitespace_inline.html"), Some(&url));

    assert_eq!(doc.title, "Whitespace Test");
    let para = doc
        .blocks
        .iter()
        .find_map(|b| match b {
            Block::Paragraph(spans) => Some(spans),
            _ => None,
        })
        .expect("expected paragraph");

    assert_eq!(
        flatten_spans(para),
        "Hello world and friends! Check inline_code() now."
    );
    // Separating space between links/text must not carry a link_id
    assert!(
        para.iter()
            .filter(|s| s.text == " ")
            .all(|s| s.link_id.is_none())
    );
}

#[test]
fn resolves_base_relative_protocol_relative_and_filters_javascript_links() {
    let url = Url::parse("https://example.com/original").unwrap();
    let doc = parse_html(&fixture("base_and_links.html"), Some(&url));

    let hrefs: Vec<&str> = doc.links.iter().map(|l| l.href.as_str()).collect();
    assert_eq!(
        hrefs,
        vec![
            "https://docs.example.com/v2/guide/getting-started.html",
            "https://docs.example.com/root-path",
            "https://cdn.example.net/asset.txt",
            "https://docs.example.com/v2/guide/#section-1",
        ]
    );
    // Text inside javascript: link is still rendered, just not registered as a link
    let summary = doc.debug_summary();
    assert!(summary.contains("Unsafe JS"));
}

#[test]
fn strips_ansi_escape_sequences_at_parse_time() {
    let url = Url::parse("https://evil.example/").unwrap();
    let doc = parse_html(&fixture("malicious_ansi.html"), Some(&url));

    assert_eq!(doc.title, "Safe Title");
    let summary = doc.debug_summary();
    assert!(!summary.contains('\x1b'));
    assert!(!summary.contains('\x07'));
    assert!(summary.contains("Heading Red"));
    assert!(summary.contains("Click here safely."));
}

#[test]
fn handles_tables_and_hides_inline_display_none() {
    let doc = parse_html(&fixture("tables_and_lists.html"), None);
    let summary = doc.debug_summary();
    assert!(!summary.contains("Hidden via inline CSS"));

    let table = doc.blocks.iter().find_map(|b| match b {
        Block::Table { headers, rows } => Some((headers, rows)),
        _ => None,
    });
    let (headers, rows) = table.expect("expected table");
    assert_eq!(headers.len(), 3);
    assert_eq!(rows.len(), 2);
}

#[test]
fn splits_paragraphs_on_br_without_embedding_newlines_in_spans() {
    let doc = parse_html(&fixture("minimal_text.html"), None);
    let paragraphs: Vec<String> = doc
        .blocks
        .iter()
        .filter_map(|b| match b {
            Block::Paragraph(spans) => {
                assert!(spans.iter().all(|s| !s.text.contains('\n')));
                Some(flatten_spans(spans))
            }
            _ => None,
        })
        .collect();
    assert_eq!(paragraphs, vec!["Line one", "Line two"]);
}

#[test]
fn survives_deeply_nested_dom_without_stack_overflow() {
    let depth = 500;
    let mut html = String::with_capacity(depth * 11 + 64);
    html.push_str("<!DOCTYPE html><html><body>");
    for _ in 0..depth {
        html.push_str("<div>");
    }
    html.push_str("<p>Deep leaf</p>");
    for _ in 0..depth {
        html.push_str("</div>");
    }
    html.push_str("</body></html>");

    let doc = parse_html_with_options(
        &html,
        None,
        ParseOptions {
            max_depth: 64,
            max_blocks: 500,
            reader_pruning: false,
            blocked_selectors: Vec::new(),
        },
    );
    assert_eq!(doc.title, "Untitled");
}

#[tokio::test]
async fn loads_local_file_url_and_enforces_size_limit() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("wikipedia.html");
    let url = Url::from_file_path(&path).unwrap();

    let client = HttpClient::with_defaults().unwrap();
    let doc = client.load_document(&url).await.unwrap();
    assert_eq!(doc.title, "Rust (programming language) - Wikipedia");

    let tiny_client = HttpClient::new(HttpConfig {
        max_response_bytes: 32,
        ..Default::default()
    })
    .unwrap();
    let err = tiny_client.load_document(&url).await.unwrap_err();
    assert!(matches!(
        err,
        CoreError::ResponseTooLarge { limit_bytes: 32 }
    ));
}

#[test]
fn dispatches_plain_text_and_json_responses_cleanly() {
    let plain = FetchResponse {
        final_url: Url::parse("https://example.com/robots.txt").unwrap(),
        status: 200,
        content_type: ContentType::PlainText("text/plain".to_string()),
        charset: Some("utf-8".to_string()),
        bytes: b"User-agent: *\nDisallow: /private".to_vec(),
    };
    let doc = plain.into_document().unwrap();
    assert_eq!(doc.title, "example.com/robots.txt");
    assert!(matches!(&doc.blocks[0], Block::CodeBlock { lang: Some(l), .. } if l == "text"));

    let json = FetchResponse {
        final_url: Url::parse("https://api.example.com/status").unwrap(),
        status: 200,
        content_type: ContentType::Json,
        charset: None,
        bytes: br#"{"ok":true}"#.to_vec(),
    };
    let doc = json.into_document().unwrap();
    assert!(matches!(&doc.blocks[0], Block::CodeBlock { lang: Some(l), .. } if l == "json"));
}

#[test]
fn reader_mode_strips_nav_sidebar_footer_and_preserves_article_reversibly() {
    let url = Url::parse("https://blog.example.org/posts/fast-tui").unwrap();
    let full = parse_html(&fixture("noisy_blog.html"), Some(&url));

    let full_summary = full.debug_summary();
    assert!(full_summary.contains("Buy MegaCloud Enterprise Today!"));
    assert!(full_summary.contains("Copyright 2026 Systems Blog."));
    assert!(full_summary.contains("We use zero cookies"));

    let reader = full
        .to_reader_mode()
        .expect("HTML document supports reader mode");
    assert_eq!(reader.title, "Designing Fast Terminal UIs - Systems Blog");

    let reader_summary = reader.debug_summary();
    assert!(reader_summary.contains("Designing Fast Terminal UIs"));
    assert!(reader_summary.contains("Layout Caching"));
    assert!(reader_summary.contains("responsive terminal browser"));
    assert!(reader_summary.contains("Ratatui docs"));
    assert!(!reader_summary.contains("Buy MegaCloud Enterprise Today!"));
    assert!(!reader_summary.contains("Copyright 2026 Systems Blog."));
    assert!(!reader_summary.contains("We use zero cookies"));
    assert!(!reader_summary.contains("Share on X"));
    assert_eq!(reader.links.len(), 1);
    assert_eq!(reader.links[0].href.as_str(), "https://ratatui.rs/");

    // Original full document remains untouched (reversible toggle).
    assert!(
        full.debug_summary()
            .contains("Buy MegaCloud Enterprise Today!")
    );
}

#[test]
fn parses_and_serializes_get_and_post_html_forms() {
    use browser_core::{
        FormControlKind, FormMethod, build_submission, select_radio, toggle_checkbox,
    };

    let url = Url::parse("https://lite.example.org/index.html").unwrap();
    let mut doc = parse_html(&fixture("forms.html"), Some(&url));

    assert_eq!(doc.forms.len(), 2);
    assert_eq!(doc.forms[0].method, FormMethod::Get);
    assert_eq!(
        doc.forms[0].action.as_str(),
        "https://lite.example.org/lite/"
    );
    assert_eq!(doc.forms[1].method, FormMethod::Post);
    assert_eq!(
        doc.forms[1].action.as_str(),
        "https://lite.example.org/session/login"
    );

    // Edit search box (field 0) and submit GET form
    *doc.form_fields[0].text_value_mut().unwrap() = "rust tui browser".to_string();
    let get_sub = build_submission(&doc.forms[0], &doc.form_fields, Some(1)).unwrap();
    assert_eq!(
        get_sub.url.as_str(),
        "https://lite.example.org/lite/?q=rust+tui+browser"
    );
    assert!(get_sub.body.is_none());

    // Hidden CSRF field is present in form_fields but not rendered as a Block::FormControl
    assert!(
        matches!(doc.form_fields[2].kind, FormControlKind::Hidden { ref value } if value == "abc987")
    );
    assert!(
        !doc.blocks
            .iter()
            .any(|b| matches!(b, Block::FormControl { field_id: 2 }))
    );

    // Fill password, check remember, switch radio to "light", cycle select to "eu", and submit POST
    let pw_id = doc
        .form_fields
        .iter()
        .find(|f| f.name == "password")
        .unwrap()
        .id;
    *doc.form_fields[pw_id].text_value_mut().unwrap() = "hunter2".to_string();

    let cb_id = doc
        .form_fields
        .iter()
        .find(|f| f.name == "remember")
        .unwrap()
        .id;
    assert!(toggle_checkbox(&mut doc.form_fields, cb_id));

    let light_id = doc
        .form_fields
        .iter()
        .find(|f| matches!(&f.kind, FormControlKind::Radio { value, .. } if value == "light"))
        .unwrap()
        .id;
    assert!(select_radio(&mut doc.form_fields, light_id));

    let sel_id = doc
        .form_fields
        .iter()
        .find(|f| f.name == "region")
        .unwrap()
        .id;
    assert!(doc.form_fields[sel_id].cycle_select(true));

    let submit_id = doc.form_fields.iter().find(|f| f.name == "go").unwrap().id;
    let post_sub = build_submission(&doc.forms[1], &doc.form_fields, Some(submit_id)).unwrap();
    assert_eq!(post_sub.method, FormMethod::Post);
    assert_eq!(
        post_sub.body.as_deref(),
        Some(
            "csrf=abc987&username=sorena&password=hunter2&remember=1&theme=light&region=eu&go=signin"
        )
    );
}

#[test]
fn caps_enormous_documents_and_strips_advanced_terminal_injections() {
    let mut huge =
        String::from("<!DOCTYPE html><html><head><title>Spec\x1bP123\x1b\\</title></head><body>");
    for i in 0..300 {
        huge.push_str(&format!(
            "<p>Paragraph {i} \u{202e}spoof \u{009b}31mred</p>"
        ));
    }
    huge.push_str("</body></html>");

    let doc = parse_html_with_options(
        &huge,
        None,
        ParseOptions {
            max_depth: 64,
            max_blocks: 50,
            reader_pruning: false,
            blocked_selectors: Vec::new(),
        },
    );
    assert_eq!(doc.title, "Spec");
    // 50 blocks + 1 truncation notice quote block
    assert_eq!(doc.blocks.len(), 51);
    let summary = doc.debug_summary();
    assert!(summary.contains("Document truncated at block limit"));
    assert!(!summary.contains('\x1b'));
    assert!(!summary.contains('\u{009b}'));
    assert!(!summary.contains('\u{202e}'));
}

#[test]
fn codeforces_menus_render_horizontally_and_table_cells_keep_spacing() {
    let url = Url::parse("https://codeforces.com/problemset").unwrap();
    let doc = parse_html(&fixture("codeforces_problemset.html"), Some(&url));

    // Top menu & language chooser become horizontal NavBars instead of vertical bullet lists.
    let nav_count = doc
        .blocks
        .iter()
        .filter(|b| matches!(b, Block::NavBar(_)))
        .count();
    assert!(nav_count >= 2, "expected horizontal NavBars for Codeforces");

    // Every span.link_id must point to a valid Link with matching id.
    for (idx, link) in doc.links.iter().enumerate() {
        assert_eq!(link.id, idx);
    }

    // Problem title + tags in nested <td><div>s must be cleanly separated by whitespace.
    let summary = doc.debug_summary();
    assert!(summary.contains("In English"));
    assert!(summary.contains("Watermelon"));
    let table = doc
        .blocks
        .iter()
        .find_map(|b| match b {
            Block::Table { rows, .. } => Some(rows),
            _ => None,
        })
        .expect("expected problems table");
    let cell_text = flatten_spans(&table[0][1]);
    assert!(
        cell_text.contains("Watermelon brute force"),
        "expected space between title and tags, got: {cell_text}"
    );

    // Codeforces problem math & sup/sub formatting
    let p_url = Url::parse("https://codeforces.com/problemset/problem/4/A").unwrap();
    let p_doc = parse_html(&fixture("codeforces_problem.html"), Some(&p_url));
    let p_sum = p_doc.debug_summary();
    assert!(p_sum.contains("1 ≤ w ≤ 100"));
    assert!(p_sum.contains("w ≠ 2"));
    assert!(p_sum.contains("2³⁰"));
    assert!(p_sum.contains("aᵢ"));
}

#[test]
fn github_repo_blob_and_issue_pages_extract_cleanly() {
    let repo_url = Url::parse("https://github.com/erikjuhani/basalt").unwrap();
    let repo_doc = parse_html(&fixture("github_repo.html"), Some(&repo_url));
    assert_eq!(repo_doc.title, "erikjuhani/basalt");
    let summary = repo_doc.debug_summary();
    assert!(!summary.contains("Skip to content"));
    assert!(summary.contains("basalt-core/"));
    assert!(summary.contains("[NOTE]"));
    assert!(summary.contains("[x] Three-crate architecture"));
    assert!(
        repo_doc
            .blocks
            .iter()
            .any(|b| matches!(b, Block::CodeBlock { lang: Some(l), .. } if l == "rust"))
    );

    let blob_url = Url::parse("https://github.com/erikjuhani/basalt/blob/main/Cargo.toml").unwrap();
    let blob_doc = parse_html(&fixture("github_blob.html"), Some(&blob_url));
    let code = blob_doc
        .blocks
        .iter()
        .find_map(|b| match b {
            Block::CodeBlock { lang, content } => Some((lang.as_deref(), content.as_str())),
            _ => None,
        })
        .expect("expected blob CodeBlock");
    assert_eq!(code.0, Some("toml"));
    assert!(code.1.contains("1 | [workspace]"));
    assert!(blob_doc.links.iter().any(|l| l.href.as_str()
        == "https://raw.githubusercontent.com/erikjuhani/basalt/main/Cargo.toml"));

    let issue_url = Url::parse("https://github.com/erikjuhani/basalt/issues/42").unwrap();
    let issue_doc = parse_html(&fixture("github_issue.html"), Some(&issue_url));
    let issue_sum = issue_doc.debug_summary();
    assert!(issue_sum.contains("Add outline pane"));
    assert!(issue_sum.contains("State: Open"));
    assert!(issue_sum.contains("collapsible heading outline sidebar"));
    assert!(issue_sum.contains("Implemented in basalt-widgets!"));
}

#[test]
fn renders_mathjax_v2_v3_katex_github_math_and_mathml_without_duplication() {
    let url = Url::parse("https://math.example.org/notes").unwrap();
    let doc = parse_html(&fixture("mathjax.html"), Some(&url));
    let summary = doc.debug_summary();

    // Inline \(...\), $...$, and currency preservation
    assert!(summary.contains("(-b ± √(b² - 4ac))/2a"));
    assert!(summary.contains("eⁱ^π + 1 = 0") || summary.contains("e^(iπ) + 1 = 0"));
    assert!(summary.contains("Tickets cost $5 and $10 (not math)."));

    // Display $$...$$
    assert!(summary.contains("∑ₖ₌₁ⁿ k = (n(n+1))/2"));

    // MathJax v2 <script type="math/tex"> inline & display
    assert!(summary.contains("C(n, k) ≡ 1 (mod p)"));
    assert!(summary.contains("⎧ 1, n = 0"));

    // KaTeX deduplicates .katex-html
    assert!(summary.contains("∀ x ∈ ℝ, x² ≥ 0"));
    assert!(!summary.contains("DUPLICATE_VISUAL_NOISE"));

    // MathJax v3 SSR <mjx-container> skips mjx-math noise and renders assistive MathML
    assert!(summary.contains("a² + b² = c²"));
    assert!(!summary.contains("RAW_SVG_NOISE"));

    // GitHub <math-renderer>
    assert!(summary.contains("³√27 = 3"));

    // Display blocks produce Block::MathBlock
    let math_blocks = doc
        .blocks
        .iter()
        .filter(|b| matches!(b, Block::MathBlock { .. }))
        .count();
    assert!(math_blocks >= 3, "expected at least 3 display MathBlocks");
}

#[test]
fn privacy_blocker_prunes_ad_and_cookie_banner_elements_before_layout() {
    let html = r#"
    <!DOCTYPE html>
    <html>
      <head><title>Clean Article</title></head>
      <body>
        <div id="cookie-banner"><p>Accept all tracking cookies!</p></div>
        <div class="adsbygoogle" data-ad-slot="999"><p>Buy Cheap Watches</p></div>
        <main><h1>Real Story</h1><p>Useful technical content stays intact.</p></main>
      </body>
    </html>
    "#;
    let privacy = browser_core::PrivacyConfig::default();
    let doc = parse_html_with_options(
        html,
        None,
        ParseOptions {
            blocked_selectors: privacy.active_blocked_selectors(),
            ..Default::default()
        },
    );
    let summary = doc.debug_summary();
    assert!(summary.contains("Real Story"));
    assert!(summary.contains("Useful technical content stays intact."));
    assert!(!summary.contains("Accept all tracking cookies!"));
    assert!(!summary.contains("Buy Cheap Watches"));
}

#[test]
fn parses_github_commit_diff_and_releases_with_downloadable_assets() {
    let commit_url =
        Url::parse("https://github.com/erikjuhani/basalt/commit/abcdef123456").unwrap();
    let diff_doc = parse_html(&fixture("github_diff.html"), Some(&commit_url));
    let diff_sum = diff_doc.debug_summary();
    assert!(diff_sum.contains("src/syntax.rs"));
    let diff_block = diff_doc
        .blocks
        .iter()
        .find_map(|b| match b {
            Block::CodeBlock {
                lang: Some(l),
                content,
            } if l == "diff" => Some(content.as_str()),
            _ => None,
        })
        .expect("expected diff CodeBlock");
    assert!(diff_block.contains("@@ -1,2 +1,3 @@"));
    assert!(diff_block.contains("-    old_call();"));
    assert!(diff_block.contains("+    highlight_line();"));

    let rel_url = Url::parse("https://github.com/erikjuhani/basalt/releases").unwrap();
    let rel_doc = parse_html(&fixture("github_releases.html"), Some(&rel_url));
    let rel_sum = rel_doc.debug_summary();
    assert!(rel_sum.contains("v1.6.0 — Syntax & BiDi"));
    assert!(rel_sum.contains("Arabic/Persian BiDi shaping"));
    assert!(rel_doc.links.iter().any(|l| l.href.as_str()
        == "https://github.com/erikjuhani/basalt/releases/download/v1.6.0/tui-browser-linux-x86_64.tar.gz"));
}
