use scraper::{Html, Selector};
use serde_json::Value;
use url::Url;

use crate::{
    document::{Anchor, Block, Document, Heading, InlineSpan, Link, SpanStyle},
    math::{MathSegment, split_math_segments},
    sanitize::sanitize_inline_text,
};

/// Recognised Codeforces pages backed by the official public JSON API (`codeforces.com/api/...`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CodeforcesApiRoute {
    Contests,
    Problemset { tags: Option<String> },
    Profile { handle: String },
    Submissions { handle: String },
}

/// Classifies a URL into a Codeforces JSON API route when supported.
pub fn classify_codeforces_api_route(url: &Url) -> Option<CodeforcesApiRoute> {
    let host = url.host_str()?.to_ascii_lowercase();
    if host != "codeforces.com" && host != "www.codeforces.com" {
        return None;
    }
    let segs: Vec<&str> = url
        .path_segments()
        .map(|it| it.filter(|s| !s.is_empty()).collect())
        .unwrap_or_default();

    match segs.as_slice() {
        ["contests"] => Some(CodeforcesApiRoute::Contests),
        ["problemset"] => {
            let tags = url
                .query_pairs()
                .find(|(k, _)| k == "tags")
                .map(|(_, v)| v.into_owned())
                .filter(|t| !t.trim().is_empty());
            Some(CodeforcesApiRoute::Problemset { tags })
        }
        ["profile", handle] if !handle.is_empty() => Some(CodeforcesApiRoute::Profile {
            handle: (*handle).to_string(),
        }),
        ["submissions", handle] if !handle.is_empty() => Some(CodeforcesApiRoute::Submissions {
            handle: (*handle).to_string(),
        }),
        _ => None,
    }
}

/// Returns the Codeforces public JSON API URL corresponding to `route`.
pub fn codeforces_api_endpoint(route: &CodeforcesApiRoute) -> Option<Url> {
    let raw = match route {
        CodeforcesApiRoute::Contests => {
            "https://codeforces.com/api/contest.list?gym=false".to_string()
        }
        CodeforcesApiRoute::Problemset { tags } => match tags {
            Some(t) => format!("https://codeforces.com/api/problemset.problems?tags={t}"),
            None => "https://codeforces.com/api/problemset.problems".to_string(),
        },
        CodeforcesApiRoute::Profile { handle } => {
            format!("https://codeforces.com/api/user.info?handles={handle}")
        }
        CodeforcesApiRoute::Submissions { handle } => {
            format!("https://codeforces.com/api/user.status?handle={handle}&from=1&count=25")
        }
    };
    Url::parse(&raw).ok()
}

/// Renders a Codeforces `contest.list` JSON payload into a clean [`Document`].
pub fn parse_codeforces_contests_json(page_url: &Url, json_text: &str) -> Option<Document> {
    let parsed: Value = serde_json::from_str(json_text).ok()?;
    if parsed.get("status").and_then(Value::as_str) != Some("OK") {
        return None;
    }
    let contests = parsed.get("result")?.as_array()?;

    let mut doc = build_scaffold(page_url, "Contests — Codeforces (API)");
    doc.blocks.push(Block::NavBar(build_cf_nav(&mut doc.links)));

    let mut upcoming = Vec::new();
    let mut finished = Vec::new();
    for c in contests {
        let phase = c.get("phase").and_then(Value::as_str).unwrap_or("");
        if phase == "BEFORE" || phase == "CODING" {
            upcoming.push(c);
        } else if finished.len() < 30 {
            finished.push(c);
        }
    }
    upcoming.reverse();

    if !upcoming.is_empty() {
        push_section_heading(&mut doc, "Upcoming & Active Contests", "upcoming");
        let rows = upcoming
            .iter()
            .map(|c| contest_table_row(&mut doc.links, c))
            .collect();
        doc.blocks.push(Block::Table {
            headers: vec![
                vec![InlineSpan::bold("ID")],
                vec![InlineSpan::bold("Contest")],
                vec![InlineSpan::bold("Phase")],
                vec![InlineSpan::bold("Duration")],
            ],
            rows,
        });
    }

    if !finished.is_empty() {
        push_section_heading(&mut doc, "Recent Contests", "recent");
        let rows = finished
            .iter()
            .map(|c| contest_table_row(&mut doc.links, c))
            .collect();
        doc.blocks.push(Block::Table {
            headers: vec![
                vec![InlineSpan::bold("ID")],
                vec![InlineSpan::bold("Contest")],
                vec![InlineSpan::bold("Phase")],
                vec![InlineSpan::bold("Duration")],
            ],
            rows,
        });
    }

    doc.source_html = Some(json_text.to_string());
    Some(doc)
}

fn contest_table_row(links: &mut Vec<Link>, c: &Value) -> Vec<Vec<InlineSpan>> {
    let id = c.get("id").and_then(Value::as_i64).unwrap_or(0);
    let name = sanitize_inline_text(c.get("name").and_then(Value::as_str).unwrap_or("Contest"));
    let phase = sanitize_inline_text(c.get("phase").and_then(Value::as_str).unwrap_or(""));
    let dur_secs = c
        .get("durationSeconds")
        .and_then(Value::as_i64)
        .unwrap_or(0);
    let dur = format!("{}h {:02}m", dur_secs / 3600, (dur_secs % 3600) / 60);

    let name_cell = match Url::parse(&format!("https://codeforces.com/contest/{id}")) {
        Ok(u) => vec![push_link(links, u, name)],
        Err(_) => vec![InlineSpan::plain(name)],
    };

    vec![
        vec![InlineSpan::code(id.to_string())],
        name_cell,
        vec![InlineSpan::italic(phase)],
        vec![InlineSpan::plain(dur)],
    ]
}

/// Renders a Codeforces `problemset.problems` JSON payload into a clean [`Document`].
pub fn parse_codeforces_problemset_json(
    page_url: &Url,
    json_text: &str,
    tag_filter: Option<&str>,
) -> Option<Document> {
    let parsed: Value = serde_json::from_str(json_text).ok()?;
    if parsed.get("status").and_then(Value::as_str) != Some("OK") {
        return None;
    }
    let problems = parsed.pointer("/result/problems")?.as_array()?;

    let title = match tag_filter {
        Some(t) => format!("Problemset [{t}] — Codeforces (API)"),
        None => "Problemset — Codeforces (API)".to_string(),
    };
    let mut doc = build_scaffold(page_url, &title);
    doc.blocks.push(Block::NavBar(build_cf_nav(&mut doc.links)));

    doc.blocks.push(Block::Paragraph(vec![
        InlineSpan::bold("Total matching problems: "),
        InlineSpan::code(problems.len().to_string()),
        InlineSpan::plain("  (showing first 60 — use "),
        InlineSpan::code("!cf 1900A"),
        InlineSpan::plain(" to jump directly to any problem)"),
    ]));

    let mut rows = Vec::new();
    for p in problems.iter().take(60) {
        let cid = p.get("contestId").and_then(Value::as_i64).unwrap_or(0);
        let idx = sanitize_inline_text(p.get("index").and_then(Value::as_str).unwrap_or(""));
        let name = sanitize_inline_text(p.get("name").and_then(Value::as_str).unwrap_or(""));
        let rating = p
            .get("rating")
            .and_then(Value::as_i64)
            .map(|r| r.to_string())
            .unwrap_or_else(|| "—".to_string());
        let tags: String = p
            .get("tags")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(Value::as_str)
                    .take(3)
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .unwrap_or_default();

        let code_id = format!("{cid}{idx}");
        let name_cell = match Url::parse(&format!(
            "https://codeforces.com/problemset/problem/{cid}/{idx}"
        )) {
            Ok(u) => vec![push_link(&mut doc.links, u, name)],
            Err(_) => vec![InlineSpan::plain(name)],
        };
        rows.push(vec![
            vec![InlineSpan::code(code_id)],
            name_cell,
            vec![InlineSpan::bold(rating)],
            vec![InlineSpan::italic(sanitize_inline_text(&tags))],
        ]);
    }

    doc.blocks.push(Block::Table {
        headers: vec![
            vec![InlineSpan::bold("#")],
            vec![InlineSpan::bold("Name")],
            vec![InlineSpan::bold("Rating")],
            vec![InlineSpan::bold("Tags")],
        ],
        rows,
    });
    doc.source_html = Some(json_text.to_string());
    Some(doc)
}

/// Renders a Codeforces `user.info` JSON payload (and optional `user.status` submissions JSON)
/// into a clean user profile [`Document`].
pub fn parse_codeforces_profile_json(
    page_url: &Url,
    user_info_json: &str,
    submissions_json: Option<&str>,
) -> Option<Document> {
    let parsed: Value = serde_json::from_str(user_info_json).ok()?;
    if parsed.get("status").and_then(Value::as_str) != Some("OK") {
        return None;
    }
    let user = parsed.get("result")?.as_array()?.first()?;
    let handle = sanitize_inline_text(user.get("handle").and_then(Value::as_str).unwrap_or("user"));
    let rank = sanitize_inline_text(
        user.get("rank")
            .and_then(Value::as_str)
            .unwrap_or("unrated"),
    );
    let max_rank = sanitize_inline_text(
        user.get("maxRank")
            .and_then(Value::as_str)
            .unwrap_or("unrated"),
    );
    let rating = user.get("rating").and_then(Value::as_i64).unwrap_or(0);
    let max_rating = user.get("maxRating").and_then(Value::as_i64).unwrap_or(0);
    let org = sanitize_inline_text(
        user.get("organization")
            .and_then(Value::as_str)
            .unwrap_or(""),
    );

    let mut doc = build_scaffold(page_url, &format!("{handle} — Codeforces Profile (API)"));
    doc.blocks.push(Block::NavBar(build_cf_nav(&mut doc.links)));

    let mut rows = vec![
        vec![
            vec![InlineSpan::bold("Handle")],
            vec![InlineSpan::code(handle.clone())],
        ],
        vec![
            vec![InlineSpan::bold("Rank")],
            vec![InlineSpan::plain(format!("{rank} (max: {max_rank})"))],
        ],
        vec![
            vec![InlineSpan::bold("Rating")],
            vec![InlineSpan::bold(format!("{rating} (max: {max_rating})"))],
        ],
    ];
    if !org.is_empty() {
        rows.push(vec![
            vec![InlineSpan::bold("Organization")],
            vec![InlineSpan::plain(org)],
        ]);
    }
    if let Ok(sub_url) = Url::parse(&format!("https://codeforces.com/submissions/{handle}")) {
        rows.push(vec![
            vec![InlineSpan::bold("Submissions")],
            vec![push_link(
                &mut doc.links,
                sub_url,
                format!("View {handle}'s submissions"),
            )],
        ]);
    }

    doc.blocks.push(Block::Table {
        headers: vec![
            vec![InlineSpan::bold("Field")],
            vec![InlineSpan::bold("Value")],
        ],
        rows,
    });

    if let Some(sub_json) = submissions_json {
        append_cf_submissions_section(&mut doc, sub_json);
    }

    doc.source_html = Some(user_info_json.to_string());
    Some(doc)
}

/// Renders a Codeforces `user.status` JSON payload into a submissions table [`Document`].
pub fn parse_codeforces_submissions_json(
    page_url: &Url,
    handle: &str,
    json_text: &str,
) -> Option<Document> {
    let mut doc = build_scaffold(
        page_url,
        &format!("Submissions: {handle} — Codeforces (API)"),
    );
    doc.blocks.push(Block::NavBar(build_cf_nav(&mut doc.links)));
    if !append_cf_submissions_section(&mut doc, json_text) {
        return None;
    }
    doc.source_html = Some(json_text.to_string());
    Some(doc)
}

fn append_cf_submissions_section(doc: &mut Document, json_text: &str) -> bool {
    let Ok(parsed) = serde_json::from_str::<Value>(json_text) else {
        return false;
    };
    if parsed.get("status").and_then(Value::as_str) != Some("OK") {
        return false;
    }
    let Some(subs) = parsed.get("result").and_then(Value::as_array) else {
        return false;
    };

    push_section_heading(doc, "Recent Submissions", "submissions");
    let mut rows = Vec::new();
    for s in subs.iter().take(25) {
        let cid = s
            .pointer("/problem/contestId")
            .and_then(Value::as_i64)
            .unwrap_or(0);
        let idx = sanitize_inline_text(
            s.pointer("/problem/index")
                .and_then(Value::as_str)
                .unwrap_or(""),
        );
        let pname = sanitize_inline_text(
            s.pointer("/problem/name")
                .and_then(Value::as_str)
                .unwrap_or("Problem"),
        );
        let verdict = sanitize_inline_text(s.get("verdict").and_then(Value::as_str).unwrap_or("?"));
        let lang = sanitize_inline_text(
            s.get("programmingLanguage")
                .and_then(Value::as_str)
                .unwrap_or(""),
        );
        let time_ms = s
            .get("timeConsumedMillis")
            .and_then(Value::as_i64)
            .unwrap_or(0);
        let mem_kb = s
            .get("memoryConsumedBytes")
            .and_then(Value::as_i64)
            .unwrap_or(0)
            / 1024;

        let problem_label = format!("{cid}{idx} — {pname}");
        let problem_cell = match Url::parse(&format!(
            "https://codeforces.com/problemset/problem/{cid}/{idx}"
        )) {
            Ok(u) => vec![push_link(&mut doc.links, u, problem_label)],
            Err(_) => vec![InlineSpan::plain(problem_label)],
        };

        rows.push(vec![
            problem_cell,
            vec![InlineSpan::bold(verdict)],
            vec![InlineSpan::italic(lang)],
            vec![InlineSpan::code(format!("{time_ms}ms / {mem_kb}KB"))],
        ]);
    }

    doc.blocks.push(Block::Table {
        headers: vec![
            vec![InlineSpan::bold("Problem")],
            vec![InlineSpan::bold("Verdict")],
            vec![InlineSpan::bold("Lang")],
            vec![InlineSpan::bold("Time / Mem")],
        ],
        rows,
    });
    true
}

fn build_cf_nav(links: &mut Vec<Link>) -> Vec<Vec<InlineSpan>> {
    let entries = [
        ("Contests", "https://codeforces.com/contests"),
        ("Problemset", "https://codeforces.com/problemset"),
        ("DP Problems", "https://codeforces.com/problemset?tags=dp"),
        ("Graphs", "https://codeforces.com/problemset?tags=graphs"),
    ];
    let mut items = Vec::new();
    for (label, raw) in entries {
        if let Ok(u) = Url::parse(raw) {
            items.push(vec![push_link(links, u, label.to_string())]);
        }
    }
    items
}

/// Attempts a dedicated site-specific HTML extraction for arXiv paper abstracts (`arxiv.org/abs/...`).
/// Returns `None` for other hosts so normal parsing proceeds untouched.
pub fn try_parse_site_specific_html(html: &str, page_url: &Url) -> Option<Document> {
    let host = page_url.host_str()?.to_ascii_lowercase();
    if host == "arxiv.org" || host == "www.arxiv.org" {
        return try_parse_arxiv_abs(html, page_url);
    }
    None
}

fn try_parse_arxiv_abs(html: &str, page_url: &Url) -> Option<Document> {
    let segs: Vec<&str> = page_url
        .path_segments()
        .map(|it| it.filter(|s| !s.is_empty()).collect())
        .unwrap_or_default();
    if segs.len() < 2 || segs[0] != "abs" {
        return None;
    }
    let paper_id = segs[1..].join("/");
    let dom = Html::parse_document(html);

    let title = extract_meta_first(&dom, "citation_title")
        .or_else(|| {
            extract_selector_text(&dom, "h1.title")
                .map(|s| s.trim_start_matches("Title:").trim().to_string())
        })
        .filter(|s| !s.is_empty())?;

    let authors = extract_meta_all(&dom, "citation_author");
    let date = extract_meta_first(&dom, "citation_date")
        .or_else(|| extract_selector_text(&dom, ".dateline"));
    let subjects = extract_selector_text(&dom, "td.tablecell.subjects");
    let abstract_raw = extract_selector_text(&dom, "blockquote.abstract")
        .map(|s| s.trim_start_matches("Abstract:").trim().to_string())
        .or_else(|| extract_meta_first(&dom, "description"))
        .unwrap_or_default();

    let mut doc = build_scaffold(page_url, &format!("[arXiv:{paper_id}] {title}"));

    let mut nav_items = Vec::new();
    let pdf_href = extract_meta_first(&dom, "citation_pdf_url")
        .unwrap_or_else(|| format!("https://arxiv.org/pdf/{paper_id}.pdf"));
    if let Ok(u) = Url::parse(&pdf_href) {
        nav_items.push(vec![push_link(
            &mut doc.links,
            u,
            "⬇ Download PDF".to_string(),
        )]);
    }
    if let Ok(u) = Url::parse(&format!("https://arxiv.org/html/{paper_id}")) {
        nav_items.push(vec![push_link(
            &mut doc.links,
            u,
            "HTML Version".to_string(),
        )]);
    }
    if let Ok(u) = Url::parse(&format!("https://arxiv.org/src/{paper_id}")) {
        nav_items.push(vec![push_link(&mut doc.links, u, "TeX Source".to_string())]);
    }
    if let Ok(u) = Url::parse("https://arxiv.org/") {
        nav_items.push(vec![push_link(&mut doc.links, u, "arXiv Home".to_string())]);
    }
    if !nav_items.is_empty() {
        doc.blocks.push(Block::NavBar(nav_items));
    }

    let mut meta_rows = vec![vec![
        vec![InlineSpan::bold("arXiv ID")],
        vec![InlineSpan::code(paper_id.clone())],
    ]];
    if !authors.is_empty() {
        meta_rows.push(vec![
            vec![InlineSpan::bold("Authors")],
            vec![InlineSpan::plain(authors.join(", "))],
        ]);
    }
    if let Some(d) = date.filter(|s| !s.is_empty()) {
        meta_rows.push(vec![
            vec![InlineSpan::bold("Date")],
            vec![InlineSpan::italic(d)],
        ]);
    }
    if let Some(subj) = subjects.filter(|s| !s.is_empty()) {
        meta_rows.push(vec![
            vec![InlineSpan::bold("Subjects")],
            vec![InlineSpan::plain(subj)],
        ]);
    }
    doc.blocks.push(Block::Table {
        headers: vec![
            vec![InlineSpan::bold("Field")],
            vec![InlineSpan::bold("Metadata")],
        ],
        rows: meta_rows,
    });

    if !abstract_raw.is_empty() {
        push_section_heading(&mut doc, "Abstract", "abstract");
        let mut para = Vec::new();
        for seg in split_math_segments(&abstract_raw) {
            match seg {
                MathSegment::Text(t) => para.push(InlineSpan::plain(sanitize_inline_text(&t))),
                MathSegment::Inline { rendered, .. } => para.push(InlineSpan::math(rendered)),
                MathSegment::Display { raw, rendered } => {
                    if !para.is_empty() {
                        doc.blocks.push(Block::Paragraph(std::mem::take(&mut para)));
                    }
                    doc.blocks.push(Block::MathBlock { raw, rendered });
                }
            }
        }
        if !para.is_empty() {
            doc.blocks.push(Block::Paragraph(para));
        }
    }

    doc.source_html = Some(html.to_string());
    Some(doc)
}

/// Returns `true` for Wikipedia UI chrome classes (`mw-editsection`, `mw-jump-link`, `navbox`,
/// `catlinks`, `mw-indicators`) so Wikipedia articles render cleanly without editing clutter.
pub fn is_wikipedia_chrome_class(class_lower: &str) -> bool {
    matches!(
        class_lower,
        "mw-editsection"
            | "mw-jump-link"
            | "mw-indicators"
            | "vector-header-container"
            | "vector-page-toolbar"
            | "vector-column-start"
            | "vector-column-end"
            | "printfooter"
            | "catlinks"
            | "navbox"
    )
}

fn build_scaffold(page_url: &Url, title: &str) -> Document {
    Document {
        url: Some(page_url.clone()),
        title: title.to_string(),
        blocks: vec![Block::Heading {
            level: 1,
            spans: vec![InlineSpan::plain(title)],
            fragment: Some("top".to_string()),
        }],
        links: Vec::new(),
        headings: vec![Heading {
            level: 1,
            text: title.to_string(),
            block_index: 0,
            fragment: Some("top".to_string()),
        }],
        anchors: vec![Anchor {
            id: "top".to_string(),
            block_index: 0,
        }],
        forms: Vec::new(),
        form_fields: Vec::new(),
        source_html: None,
    }
}

fn push_section_heading(doc: &mut Document, title: &str, fragment: &str) {
    let block_index = doc.blocks.len();
    doc.headings.push(Heading {
        level: 2,
        text: title.to_string(),
        block_index,
        fragment: Some(fragment.to_string()),
    });
    doc.anchors.push(Anchor {
        id: fragment.to_string(),
        block_index,
    });
    doc.blocks.push(Block::Heading {
        level: 2,
        spans: vec![InlineSpan::plain(title)],
        fragment: Some(fragment.to_string()),
    });
}

fn push_link(links: &mut Vec<Link>, href: Url, text: String) -> InlineSpan {
    let id = links.len();
    links.push(Link {
        id,
        href,
        text: text.clone(),
    });
    InlineSpan {
        text,
        style: SpanStyle::default(),
        link_id: Some(id),
    }
}

fn extract_meta_first(dom: &Html, name: &str) -> Option<String> {
    let sel = Selector::parse("meta[name][content]").expect("static selector");
    for el in dom.select(&sel) {
        if el
            .value()
            .attr("name")
            .is_some_and(|n| n.eq_ignore_ascii_case(name))
            && let Some(content) = el.value().attr("content")
        {
            let clean = sanitize_inline_text(content).trim().to_string();
            if !clean.is_empty() {
                return Some(clean);
            }
        }
    }
    None
}

fn extract_meta_all(dom: &Html, name: &str) -> Vec<String> {
    let sel = Selector::parse("meta[name][content]").expect("static selector");
    let mut out = Vec::new();
    for el in dom.select(&sel) {
        if el
            .value()
            .attr("name")
            .is_some_and(|n| n.eq_ignore_ascii_case(name))
            && let Some(content) = el.value().attr("content")
        {
            let clean = sanitize_inline_text(content).trim().to_string();
            if !clean.is_empty() {
                out.push(clean);
            }
        }
    }
    out
}

fn extract_selector_text(dom: &Html, css: &str) -> Option<String> {
    let sel = Selector::parse(css).ok()?;
    let el = dom.select(&sel).next()?;
    let raw: String = el.text().collect();
    let clean = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let clean = sanitize_inline_text(&clean);
    (!clean.is_empty()).then_some(clean)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_codeforces_contests_and_problemset_api_json() {
        let contests_url = Url::parse("https://codeforces.com/contests").unwrap();
        assert_eq!(
            classify_codeforces_api_route(&contests_url),
            Some(CodeforcesApiRoute::Contests)
        );
        let contests_json = r#"{
            "status": "OK",
            "result": [
                {"id": 2050, "name": "Codeforces Round 999 (Div. 2)", "phase": "BEFORE", "durationSeconds": 7200},
                {"id": 2049, "name": "Educational Round 175", "phase": "FINISHED", "durationSeconds": 7200}
            ]
        }"#;
        let doc = parse_codeforces_contests_json(&contests_url, contests_json).unwrap();
        let plain = crate::export::to_plain_text(&doc);
        assert!(plain.contains("Codeforces Round 999"));
        assert!(plain.contains("2h 00m"));
        assert!(
            doc.links
                .iter()
                .any(|l| l.href.as_str() == "https://codeforces.com/contest/2050")
        );

        let ps_url = Url::parse("https://codeforces.com/problemset?tags=dp").unwrap();
        let ps_json = r#"{
            "status": "OK",
            "result": {
                "problems": [
                    {"contestId": 1900, "index": "A", "name": "Cover in Water", "rating": 800, "tags": ["greedy", "dp"]}
                ]
            }
        }"#;
        let ps_doc = parse_codeforces_problemset_json(&ps_url, ps_json, Some("dp")).unwrap();
        assert!(ps_doc.debug_summary().contains("Cover in Water"));
        assert!(
            ps_doc
                .links
                .iter()
                .any(|l| l.href.as_str() == "https://codeforces.com/problemset/problem/1900/A")
        );
    }

    #[test]
    fn parses_arxiv_abstract_with_mathjax_and_pdf_link() {
        let url = Url::parse("https://arxiv.org/abs/2401.12345").unwrap();
        let html = r#"<!DOCTYPE html><html><head>
            <meta name="citation_title" content="Fast Algorithms for Sparse Graphs">
            <meta name="citation_author" content="Ada Lovelace">
            <meta name="citation_author" content="Alan Turing">
            <meta name="citation_date" content="2024/01/22">
            <meta name="citation_pdf_url" content="https://arxiv.org/pdf/2401.12345.pdf">
        </head><body>
            <blockquote class="abstract">Abstract: We prove an $O(n \log n)$ bound with $\alpha \le 1$.</blockquote>
        </body></html>"#;
        let doc = try_parse_site_specific_html(html, &url).unwrap();
        let plain = crate::export::to_plain_text(&doc);
        assert!(plain.contains("Fast Algorithms for Sparse Graphs"));
        assert!(plain.contains("Ada Lovelace, Alan Turing"));
        assert!(plain.contains("O(n log n)"));
        assert!(plain.contains("α ≤ 1"));
        assert!(
            doc.links
                .iter()
                .any(|l| l.href.as_str() == "https://arxiv.org/pdf/2401.12345.pdf")
        );
    }
}
