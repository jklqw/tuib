use scraper::{ElementRef, Html, Selector};
use serde_json::Value;
use url::Url;

use crate::{
    document::{Anchor, Block, Document, Heading, InlineSpan, Link, SpanStyle},
    html::{DEFAULT_MAX_BLOCKS, DEFAULT_MAX_DOM_DEPTH, ParseOptions, parse_subtree},
    sanitize::{sanitize_inline_text, sanitize_terminal_text},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GitHubRoute {
    RepoRoot {
        owner: String,
        repo: String,
    },
    Tree {
        owner: String,
        repo: String,
        git_ref: String,
        path: String,
    },
    Blob {
        owner: String,
        repo: String,
        git_ref: String,
        path: String,
    },
    IssueOrPrDetail {
        owner: String,
        repo: String,
        is_pr: bool,
        number: String,
    },
    Commit {
        owner: String,
        repo: String,
        sha: String,
    },
    PullFiles {
        owner: String,
        repo: String,
        number: String,
    },
    Releases {
        owner: String,
        repo: String,
        tag: Option<String>,
    },
    Gist {
        user: String,
        id: String,
    },
    Other,
}

pub fn is_github_host(url: &Url) -> bool {
    url.host_str().is_some_and(|h| {
        let lower = h.to_ascii_lowercase();
        lower == "github.com" || lower == "www.github.com" || lower == "gist.github.com"
    })
}

pub fn classify_github_url(url: &Url) -> GitHubRoute {
    let Some(host) = url.host_str().map(str::to_ascii_lowercase) else {
        return GitHubRoute::Other;
    };
    let segs: Vec<&str> = url
        .path_segments()
        .map(|it| it.filter(|s| !s.is_empty()).collect())
        .unwrap_or_default();

    if host == "gist.github.com" {
        if segs.len() >= 2 {
            return GitHubRoute::Gist {
                user: segs[0].to_string(),
                id: segs[1].to_string(),
            };
        }
        return GitHubRoute::Other;
    }

    if host != "github.com" && host != "www.github.com" {
        return GitHubRoute::Other;
    }
    if segs.len() < 2 {
        return GitHubRoute::Other;
    }

    let owner = segs[0];
    // Exclude non-repo top-level GitHub routes.
    if matches!(
        owner,
        "explore"
            | "topics"
            | "trending"
            | "collections"
            | "events"
            | "sponsors"
            | "settings"
            | "notifications"
            | "login"
            | "signup"
            | "search"
            | "marketplace"
            | "features"
            | "pricing"
            | "orgs"
            | "users"
    ) {
        return GitHubRoute::Other;
    }

    let repo = segs[1];
    match segs.get(2).copied() {
        None => GitHubRoute::RepoRoot {
            owner: owner.to_string(),
            repo: repo.to_string(),
        },
        Some("tree") if segs.len() >= 4 => GitHubRoute::Tree {
            owner: owner.to_string(),
            repo: repo.to_string(),
            git_ref: segs[3].to_string(),
            path: segs[4..].join("/"),
        },
        Some("blob") if segs.len() >= 5 => GitHubRoute::Blob {
            owner: owner.to_string(),
            repo: repo.to_string(),
            git_ref: segs[3].to_string(),
            path: segs[4..].join("/"),
        },
        Some("issues") if segs.len() >= 4 && segs[3].chars().all(|c| c.is_ascii_digit()) => {
            GitHubRoute::IssueOrPrDetail {
                owner: owner.to_string(),
                repo: repo.to_string(),
                is_pr: false,
                number: segs[3].to_string(),
            }
        }
        Some("pull")
            if segs.len() >= 5
                && segs[3].chars().all(|c| c.is_ascii_digit())
                && segs[4] == "files" =>
        {
            GitHubRoute::PullFiles {
                owner: owner.to_string(),
                repo: repo.to_string(),
                number: segs[3].to_string(),
            }
        }
        Some("pull") if segs.len() >= 4 && segs[3].chars().all(|c| c.is_ascii_digit()) => {
            GitHubRoute::IssueOrPrDetail {
                owner: owner.to_string(),
                repo: repo.to_string(),
                is_pr: true,
                number: segs[3].to_string(),
            }
        }
        Some("commit") if segs.len() >= 4 && !segs[3].is_empty() => GitHubRoute::Commit {
            owner: owner.to_string(),
            repo: repo.to_string(),
            sha: segs[3].to_string(),
        },
        Some("releases") => {
            let tag = if segs.len() >= 5 && segs[3] == "tag" {
                Some(segs[4].to_string())
            } else {
                None
            };
            GitHubRoute::Releases {
                owner: owner.to_string(),
                repo: repo.to_string(),
                tag,
            }
        }
        _ => GitHubRoute::Other,
    }
}

/// Converts a `github.com/{owner}/{repo}/blob/{ref}/{path}` URL to its direct
/// `raw.githubusercontent.com/{owner}/{repo}/{ref}/{path}` raw content URL.
pub fn raw_github_url(url: &Url) -> Option<Url> {
    match classify_github_url(url) {
        GitHubRoute::Blob {
            owner,
            repo,
            git_ref,
            path,
        } => Url::parse(&format!(
            "https://raw.githubusercontent.com/{owner}/{repo}/{git_ref}/{path}"
        ))
        .ok(),
        _ => None,
    }
}

/// Converts a GitHub `/commit/<sha>` or `/pull/<num>/files` URL into its raw `.diff` URL.
pub fn raw_github_diff_url(url: &Url) -> Option<Url> {
    match classify_github_url(url) {
        GitHubRoute::Commit { owner, repo, sha } => Url::parse(&format!(
            "https://github.com/{owner}/{repo}/commit/{sha}.diff"
        ))
        .ok(),
        GitHubRoute::PullFiles {
            owner,
            repo,
            number,
        } => Url::parse(&format!(
            "https://github.com/{owner}/{repo}/pull/{number}.diff"
        ))
        .ok(),
        _ => None,
    }
}

/// Builds a structured GitHub diff [`Document`] directly from raw unified `.diff` text.
pub fn build_diff_document_from_raw(page_url: &Url, raw_diff: &str) -> Option<Document> {
    let (owner, repo, heading_title) = match classify_github_url(page_url) {
        GitHubRoute::Commit { owner, repo, sha } => {
            let short = &sha[..sha.len().min(10)];
            (owner, repo, format!("Commit {short}"))
        }
        GitHubRoute::PullFiles {
            owner,
            repo,
            number,
        } => (owner, repo, format!("Pull Request #{number} Diff")),
        _ => return None,
    };

    let mut doc = build_repo_scaffold(
        page_url,
        &owner,
        &repo,
        &format!("{heading_title} · {owner}/{repo}"),
    );
    let nav = build_repo_nav(&mut doc.links, &owner, &repo);
    doc.blocks.push(Block::NavBar(nav));

    let sections = split_unified_diff_by_file(raw_diff);
    if sections.is_empty() {
        return None;
    }

    doc.blocks.push(Block::Paragraph(vec![
        InlineSpan::bold("Changed files: "),
        InlineSpan::code(sections.len().to_string()),
    ]));

    for (idx, (filename, hunk_text)) in sections.into_iter().enumerate() {
        let block_index = doc.blocks.len();
        let frag = format!("diff-file-{idx}");
        doc.headings.push(Heading {
            level: 2,
            text: filename.clone(),
            block_index,
            fragment: Some(frag.clone()),
        });
        doc.anchors.push(Anchor {
            id: frag.clone(),
            block_index,
        });
        doc.blocks.push(Block::Heading {
            level: 2,
            spans: vec![InlineSpan::plain(filename)],
            fragment: Some(frag),
        });
        doc.blocks.push(Block::CodeBlock {
            lang: Some("diff".to_string()),
            content: sanitize_terminal_text(&hunk_text),
        });
    }

    doc.source_html = Some(raw_diff.to_string());
    Some(doc)
}

/// Builds a rich, clutter-free [`Document`] for GitHub repository, tree, blob, commit/PR diff,
/// releases, issue/PR, and gist pages. Returns `None` for unrecognized routes so the standard HTML5 parser runs.
pub fn try_parse_github_html(html: &str, page_url: &Url) -> Option<Document> {
    if !is_github_host(page_url) {
        return None;
    }
    let route = classify_github_url(page_url);
    let dom = Html::parse_document(html);
    let embedded = extract_embedded_json(&dom);

    match route {
        GitHubRoute::Blob {
            owner,
            repo,
            git_ref,
            path,
        } => parse_github_blob(
            &dom,
            &embedded,
            page_url,
            &BlobTarget {
                owner: &owner,
                repo: &repo,
                git_ref: &git_ref,
                path: &path,
            },
            html,
        ),
        GitHubRoute::RepoRoot { owner, repo } => {
            parse_github_repo_or_tree(&dom, &embedded, page_url, &owner, &repo, None, "", html)
        }
        GitHubRoute::Tree {
            owner,
            repo,
            git_ref,
            path,
        } => parse_github_repo_or_tree(
            &dom,
            &embedded,
            page_url,
            &owner,
            &repo,
            Some(&git_ref),
            &path,
            html,
        ),
        GitHubRoute::IssueOrPrDetail {
            owner,
            repo,
            is_pr,
            number,
        } => parse_github_issue_or_pr(&dom, page_url, &owner, &repo, is_pr, &number, html),
        GitHubRoute::Commit { owner, repo, sha } => parse_github_diff_html(
            &dom,
            page_url,
            &owner,
            &repo,
            &format!("Commit {}", &sha[..sha.len().min(10)]),
            html,
        ),
        GitHubRoute::PullFiles {
            owner,
            repo,
            number,
        } => parse_github_diff_html(
            &dom,
            page_url,
            &owner,
            &repo,
            &format!("PR #{number} Files"),
            html,
        ),
        GitHubRoute::Releases { owner, repo, tag } => {
            parse_github_releases(&dom, page_url, &owner, &repo, tag.as_deref(), html)
        }
        GitHubRoute::Gist { user, id } => parse_github_gist(&dom, page_url, &user, &id, html),
        GitHubRoute::Other => None,
    }
}

/// Builds a clean GitHub source-file [`Document`] directly from raw text fetched via
/// `raw.githubusercontent.com` when a blob HTML page lacked inline source lines.
pub fn build_blob_document_from_raw(page_url: &Url, raw_text: &str) -> Option<Document> {
    let GitHubRoute::Blob {
        owner,
        repo,
        git_ref,
        path,
    } = classify_github_url(page_url)
    else {
        return None;
    };

    let lines: Vec<String> = raw_text.lines().map(str::to_string).collect();
    let target = BlobTarget {
        owner: &owner,
        repo: &repo,
        git_ref: &git_ref,
        path: &path,
    };
    Some(assemble_blob_document(
        page_url,
        &target,
        &lines,
        Some(raw_text.to_string()),
    ))
}

struct BlobTarget<'a> {
    owner: &'a str,
    repo: &'a str,
    git_ref: &'a str,
    path: &'a str,
}

fn parse_github_blob(
    dom: &Html,
    embedded: &[Value],
    page_url: &Url,
    target: &BlobTarget<'_>,
    raw_html: &str,
) -> Option<Document> {
    // 1. Try modern React embedded JSON (`payload.blob.rawLines` or `payload.codeViewBlobRoute.blob.rawLines`).
    let mut raw_lines = extract_blob_raw_lines(embedded);

    // 2. Fallback: classic GitHub `<td class="blob-code-inner">` rows.
    if raw_lines.is_none() {
        let sel = Selector::parse("td.blob-code-inner, .react-file-line").expect("static selector");
        let dom_lines: Vec<String> = dom
            .select(&sel)
            .map(|el| {
                let text: String = el.text().collect();
                sanitize_terminal_text(&text)
                    .trim_end_matches('\n')
                    .to_string()
            })
            .collect();
        if !dom_lines.is_empty() {
            raw_lines = Some(dom_lines);
        }
    }

    // 3. Fallback: Markdown blob rendered inside `<article class="markdown-body">`.
    if raw_lines.is_none()
        && let Some(article) = select_first(dom, "article.markdown-body")
    {
        let mut doc = build_repo_scaffold(
            page_url,
            target.owner,
            target.repo,
            &format!("{}/{}/{}", target.owner, target.repo, target.path),
        );
        let nav = build_blob_nav(&mut doc.links, target);
        doc.blocks.push(Block::NavBar(nav));
        append_parsed_subtree(&mut doc, dom, article, page_url);
        doc.source_html = Some(raw_html.to_string());
        return Some(doc);
    }

    let lines = raw_lines?;
    Some(assemble_blob_document(
        page_url,
        target,
        &lines,
        Some(raw_html.to_string()),
    ))
}

fn assemble_blob_document(
    page_url: &Url,
    target: &BlobTarget<'_>,
    lines: &[String],
    source_html: Option<String>,
) -> Document {
    let title = format!(
        "{} · {}/{} @ {}",
        target.path, target.owner, target.repo, target.git_ref
    );
    let mut doc = build_repo_scaffold(page_url, target.owner, target.repo, &title);
    let nav = build_blob_nav(&mut doc.links, target);
    doc.blocks.push(Block::NavBar(nav));

    let lang = detect_lang_from_path(target.path);
    let width = lines.len().max(1).to_string().len().max(2);
    let numbered = lines
        .iter()
        .enumerate()
        .map(|(idx, line)| {
            let clean = sanitize_terminal_text(line).replace('\n', "");
            format!("{:>width$} | {clean}", idx + 1)
        })
        .collect::<Vec<_>>()
        .join("\n");

    doc.blocks.push(Block::Paragraph(vec![
        InlineSpan::bold("File: "),
        InlineSpan::code(format!("{} ({} lines)", target.path, lines.len())),
    ]));
    doc.blocks.push(Block::CodeBlock {
        lang: lang.map(str::to_string),
        content: numbered,
    });
    doc.source_html = source_html;
    doc
}

fn build_blob_nav(links: &mut Vec<Link>, target: &BlobTarget<'_>) -> Vec<Vec<InlineSpan>> {
    let owner = target.owner;
    let repo = target.repo;
    let git_ref = target.git_ref;
    let path = target.path;
    let mut items = Vec::new();

    if let Ok(repo_url) = Url::parse(&format!("https://github.com/{owner}/{repo}")) {
        items.push(vec![push_link_span(
            links,
            repo_url,
            format!("{owner}/{repo}"),
        )]);
    }

    let parent_url = match path.rsplit_once('/') {
        Some((dir, _)) if !dir.is_empty() => Url::parse(&format!(
            "https://github.com/{owner}/{repo}/tree/{git_ref}/{dir}"
        ))
        .ok(),
        _ => Url::parse(&format!("https://github.com/{owner}/{repo}/tree/{git_ref}")).ok(),
    };
    if let Some(u) = parent_url {
        items.push(vec![push_link_span(links, u, "Parent Dir".to_string())]);
    }

    if let Ok(raw_url) = Url::parse(&format!(
        "https://raw.githubusercontent.com/{owner}/{repo}/{git_ref}/{path}"
    )) {
        items.push(vec![push_link_span(links, raw_url, "Raw File".to_string())]);
    }

    if let Ok(hist_url) = Url::parse(&format!(
        "https://github.com/{owner}/{repo}/commits/{git_ref}/{path}"
    )) {
        items.push(vec![push_link_span(links, hist_url, "History".to_string())]);
    }

    items
}

#[allow(clippy::too_many_arguments)]
fn parse_github_repo_or_tree(
    dom: &Html,
    embedded: &[Value],
    page_url: &Url,
    owner: &str,
    repo: &str,
    git_ref: Option<&str>,
    path: &str,
    raw_html: &str,
) -> Option<Document> {
    let default_branch = git_ref
        .map(str::to_string)
        .or_else(|| extract_default_branch(embedded))
        .unwrap_or_else(|| "main".to_string());

    let heading_title = if path.is_empty() {
        format!("{owner}/{repo}")
    } else {
        format!("{owner}/{repo}/{path}")
    };

    let mut doc = build_repo_scaffold(page_url, owner, repo, &heading_title);

    // Description (meta tag or sidebar paragraph).
    if let Some(desc) = extract_repo_description(dom, owner, repo) {
        doc.blocks
            .push(Block::Paragraph(vec![InlineSpan::italic(desc)]));
    }

    // Horizontal GitHub repo navigation bar.
    let nav = build_repo_nav(&mut doc.links, owner, repo);
    doc.blocks.push(Block::NavBar(nav));

    // Parent directory link when browsing a subdirectory tree.
    if !path.is_empty() {
        let parent_url = match path.rsplit_once('/') {
            Some((dir, _)) if !dir.is_empty() => Url::parse(&format!(
                "https://github.com/{owner}/{repo}/tree/{default_branch}/{dir}"
            ))
            .ok(),
            _ => Url::parse(&format!("https://github.com/{owner}/{repo}")).ok(),
        };
        if let Some(u) = parent_url {
            doc.blocks.push(Block::Paragraph(vec![
                InlineSpan::bold("Path: "),
                InlineSpan::code(format!("{path} @ {default_branch}")),
                InlineSpan::plain(" · "),
                push_link_span(&mut doc.links, u, ".. (Parent Directory)".to_string()),
            ]));
        }
    }

    // Extract file tree items from React embedded JSON first, then DOM fallback.
    let mut tree_items = extract_tree_items_from_json(embedded);
    if tree_items.is_empty() {
        tree_items = extract_tree_items_from_dom(dom, owner, repo, &default_branch);
    }

    if !tree_items.is_empty() {
        let block_idx = doc.blocks.len();
        doc.headings.push(Heading {
            level: 2,
            text: "Files".to_string(),
            block_index: block_idx,
            fragment: Some("files".to_string()),
        });
        doc.anchors.push(Anchor {
            id: "files".to_string(),
            block_index: block_idx,
        });
        doc.blocks.push(Block::Heading {
            level: 2,
            spans: vec![InlineSpan::plain(format!("Files ({})", tree_items.len()))],
            fragment: Some("files".to_string()),
        });

        let headers = vec![
            vec![InlineSpan::plain("Type")],
            vec![InlineSpan::plain("Name")],
            vec![InlineSpan::plain("Path")],
        ];
        let mut rows = Vec::with_capacity(tree_items.len());
        for item in tree_items {
            let is_dir = item.content_type == "directory";
            let kind_str = if is_dir { "dir" } else { "file" };
            let route_seg = if is_dir { "tree" } else { "blob" };
            let target_url = Url::parse(&format!(
                "https://github.com/{owner}/{repo}/{route_seg}/{default_branch}/{}",
                item.path.trim_start_matches('/')
            ))
            .ok();

            let name_label = if is_dir {
                format!("{}/", item.name)
            } else {
                item.name.clone()
            };
            let name_span = match target_url {
                Some(u) => push_link_span(&mut doc.links, u, name_label),
                None => InlineSpan::plain(name_label),
            };
            rows.push(vec![
                vec![InlineSpan::code(kind_str)],
                vec![name_span],
                vec![InlineSpan::plain(item.path)],
            ]);
        }
        doc.blocks.push(Block::Table { headers, rows });
    }

    // Extract README (`<article class="markdown-body">`).
    if let Some(readme) = select_first(dom, "article.markdown-body") {
        let block_idx = doc.blocks.len();
        doc.headings.push(Heading {
            level: 2,
            text: "README".to_string(),
            block_index: block_idx,
            fragment: Some("readme".to_string()),
        });
        doc.anchors.push(Anchor {
            id: "readme".to_string(),
            block_index: block_idx,
        });
        doc.blocks.push(Block::Rule);
        doc.blocks.push(Block::Heading {
            level: 2,
            spans: vec![InlineSpan::plain("README")],
            fragment: Some("readme".to_string()),
        });
        append_parsed_subtree(&mut doc, dom, readme, page_url);
    }

    // If neither file tree nor README was found, fall back to the general HTML5 parser.
    if doc.blocks.len() <= 3 {
        return None;
    }

    doc.source_html = Some(raw_html.to_string());
    Some(doc)
}

fn parse_github_issue_or_pr(
    dom: &Html,
    page_url: &Url,
    owner: &str,
    repo: &str,
    is_pr: bool,
    number: &str,
    raw_html: &str,
) -> Option<Document> {
    let kind_label = if is_pr { "Pull Request" } else { "Issue" };
    let issue_title = select_first(dom, "h1 .js-issue-title, h1 bdi.markdown-title, h1")
        .map(|el| collapse_ws(&sanitize_inline_text(&el.text().collect::<String>())))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| format!("{kind_label} #{number}"));

    let full_title = format!("{issue_title} · #{number} · {owner}/{repo}");
    let mut doc = build_repo_scaffold(page_url, owner, repo, &full_title);
    let nav = build_repo_nav(&mut doc.links, owner, repo);
    doc.blocks.push(Block::NavBar(nav));

    if let Some(state_el) = select_first(dom, "span.State, [data-testid='header-state']") {
        let state_text = collapse_ws(&sanitize_inline_text(&state_el.text().collect::<String>()));
        if !state_text.is_empty() {
            doc.blocks.push(Block::Paragraph(vec![
                InlineSpan::bold("State: "),
                InlineSpan::code(state_text),
            ]));
        }
    }

    let comment_sel = Selector::parse(
        ".comment-body.markdown-body, td.comment-body, [data-testid='markdown-body'] .markdown-body, .markdown-body",
    )
    .expect("static selector");
    let mut comment_count = 0usize;
    let mut seen_snippets = Vec::new();

    for comment_el in dom.select(&comment_sel) {
        let raw_txt: String = comment_el.text().collect();
        let trimmed = collapse_ws(&sanitize_inline_text(&raw_txt));
        if trimmed.is_empty() || seen_snippets.contains(&trimmed) {
            continue;
        }
        seen_snippets.push(trimmed);
        comment_count += 1;

        let frag = format!("comment-{comment_count}");
        let label = if comment_count == 1 {
            "Description".to_string()
        } else {
            format!("Comment #{}", comment_count - 1)
        };
        let block_idx = doc.blocks.len();
        doc.headings.push(Heading {
            level: 2,
            text: label.clone(),
            block_index: block_idx,
            fragment: Some(frag.clone()),
        });
        doc.anchors.push(Anchor {
            id: frag.clone(),
            block_index: block_idx,
        });
        doc.blocks.push(Block::Rule);
        doc.blocks.push(Block::Heading {
            level: 2,
            spans: vec![InlineSpan::plain(label)],
            fragment: Some(frag),
        });
        append_parsed_subtree(&mut doc, dom, comment_el, page_url);
    }

    if comment_count == 0 {
        return None;
    }

    doc.source_html = Some(raw_html.to_string());
    Some(doc)
}

fn parse_github_gist(
    dom: &Html,
    page_url: &Url,
    user: &str,
    id: &str,
    raw_html: &str,
) -> Option<Document> {
    let file_sel = Selector::parse(".file").expect("static selector");
    let name_sel = Selector::parse(".gist-blob-name, .file-info a").expect("static selector");
    let line_sel = Selector::parse("td.blob-code-inner").expect("static selector");

    let mut doc = build_repo_scaffold(page_url, user, id, &format!("Gist {user}/{id}"));
    let mut found = 0usize;

    for file_el in dom.select(&file_sel) {
        let filename = file_el
            .select(&name_sel)
            .next()
            .map(|el| collapse_ws(&sanitize_inline_text(&el.text().collect::<String>())))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| format!("file-{}", found + 1));
        let lines: Vec<String> = file_el
            .select(&line_sel)
            .map(|td| sanitize_terminal_text(&td.text().collect::<String>()).replace('\n', ""))
            .collect();
        if lines.is_empty() {
            continue;
        }
        found += 1;
        let block_idx = doc.blocks.len();
        doc.headings.push(Heading {
            level: 2,
            text: filename.clone(),
            block_index: block_idx,
            fragment: None,
        });
        doc.blocks.push(Block::Heading {
            level: 2,
            spans: vec![InlineSpan::plain(filename.clone())],
            fragment: None,
        });
        doc.blocks.push(Block::CodeBlock {
            lang: detect_lang_from_path(&filename).map(str::to_string),
            content: lines.join("\n"),
        });
    }

    if found == 0 {
        return None;
    }
    doc.source_html = Some(raw_html.to_string());
    Some(doc)
}

fn build_repo_scaffold(page_url: &Url, _owner: &str, _repo: &str, title: &str) -> Document {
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

fn build_repo_nav(links: &mut Vec<Link>, owner: &str, repo: &str) -> Vec<Vec<InlineSpan>> {
    let tabs = [
        ("Code", format!("https://github.com/{owner}/{repo}")),
        (
            "Issues",
            format!("https://github.com/{owner}/{repo}/issues"),
        ),
        (
            "Pull Requests",
            format!("https://github.com/{owner}/{repo}/pulls"),
        ),
        (
            "Releases",
            format!("https://github.com/{owner}/{repo}/releases"),
        ),
        (
            "Commits",
            format!("https://github.com/{owner}/{repo}/commits"),
        ),
    ];
    let mut items = Vec::new();
    for (label, raw) in tabs {
        if let Ok(u) = Url::parse(&raw) {
            items.push(vec![push_link_span(links, u, label.to_string())]);
        }
    }
    items
}

fn push_link_span(links: &mut Vec<Link>, href: Url, text: String) -> InlineSpan {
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

fn append_parsed_subtree(dest: &mut Document, dom: &Html, root: ElementRef<'_>, page_url: &Url) {
    let sub = parse_subtree(
        dom,
        root,
        Some(page_url),
        ParseOptions {
            max_depth: DEFAULT_MAX_DOM_DEPTH,
            max_blocks: DEFAULT_MAX_BLOCKS,
            reader_pruning: false,
            blocked_selectors: Vec::new(),
        },
    );

    let block_offset = dest.blocks.len();
    let link_offset = dest.links.len();
    let form_offset = dest.forms.len();
    let field_offset = dest.form_fields.len();

    for mut link in sub.links {
        link.id += link_offset;
        dest.links.push(link);
    }
    for mut form in sub.forms {
        form.id += form_offset;
        dest.forms.push(form);
    }
    for mut field in sub.form_fields {
        field.id += field_offset;
        field.form_id += form_offset;
        dest.form_fields.push(field);
    }
    for mut h in sub.headings {
        h.block_index += block_offset;
        dest.headings.push(h);
    }
    for mut a in sub.anchors {
        a.block_index += block_offset;
        if !dest.anchors.iter().any(|existing| existing.id == a.id) {
            dest.anchors.push(a);
        }
    }
    for mut block in sub.blocks {
        remap_block_ids(&mut block, link_offset, field_offset);
        dest.blocks.push(block);
    }
}

fn remap_block_ids(block: &mut Block, link_offset: usize, field_offset: usize) {
    let remap_spans = |spans: &mut [InlineSpan]| {
        for s in spans {
            if let Some(ref mut id) = s.link_id {
                *id += link_offset;
            }
        }
    };
    match block {
        Block::Heading { spans, .. } | Block::Paragraph(spans) | Block::Quote(spans) => {
            remap_spans(spans);
        }
        Block::List { items, .. } | Block::NavBar(items) => {
            for item in items {
                remap_spans(item);
            }
        }
        Block::Table { headers, rows } => {
            for cell in headers {
                remap_spans(cell);
            }
            for row in rows {
                for cell in row {
                    remap_spans(cell);
                }
            }
        }
        Block::FormControl { field_id } => {
            *field_id += field_offset;
        }
        Block::CodeBlock { .. } | Block::MathBlock { .. } | Block::Image { .. } | Block::Rule => {}
    }
}

fn extract_embedded_json(dom: &Html) -> Vec<Value> {
    let sel = Selector::parse(
        "script[type='application/json'][data-target='react-app.embeddedData'], script[type='application/json'][data-target='react-partial.embeddedData']",
    )
    .expect("static selector");
    let mut values = Vec::new();
    for script in dom.select(&sel) {
        let raw: String = script.text().collect();
        if let Ok(val) = serde_json::from_str::<Value>(raw.trim()) {
            values.push(val);
        }
    }
    values
}

fn extract_blob_raw_lines(values: &[Value]) -> Option<Vec<String>> {
    for val in values {
        let candidates = [
            val.pointer("/payload/blob/rawLines"),
            val.pointer("/payload/codeViewBlobRoute/blob/rawLines"),
            val.pointer("/props/initialPayload/blob/rawLines"),
        ];
        for cand in candidates.into_iter().flatten() {
            if let Some(arr) = cand.as_array() {
                let lines: Vec<String> = arr
                    .iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect();
                if !lines.is_empty() {
                    return Some(lines);
                }
            }
        }
    }
    None
}

fn extract_default_branch(values: &[Value]) -> Option<String> {
    for val in values {
        for ptr in [
            "/payload/refInfo/name",
            "/payload/repo/defaultBranch",
            "/props/initialPayload/refInfo/name",
        ] {
            if let Some(s) = val.pointer(ptr).and_then(Value::as_str)
                && !s.is_empty()
            {
                return Some(s.to_string());
            }
        }
    }
    None
}

#[derive(Debug, Clone)]
struct TreeItem {
    name: String,
    path: String,
    content_type: String,
}

fn extract_tree_items_from_json(values: &[Value]) -> Vec<TreeItem> {
    for val in values {
        for ptr in [
            "/payload/tree/items",
            "/payload/codeViewTreeRoute/tree/items",
            "/props/initialPayload/tree/items",
        ] {
            if let Some(arr) = val.pointer(ptr).and_then(Value::as_array) {
                let mut items: Vec<TreeItem> = arr
                    .iter()
                    .filter_map(|item| {
                        let name = item.get("name")?.as_str()?.trim();
                        let path = item.get("path")?.as_str()?.trim();
                        let ct = item
                            .get("contentType")
                            .and_then(Value::as_str)
                            .unwrap_or("file");
                        if name.is_empty() || path.is_empty() {
                            return None;
                        }
                        Some(TreeItem {
                            name: sanitize_inline_text(name),
                            path: sanitize_inline_text(path),
                            content_type: ct.to_string(),
                        })
                    })
                    .collect();
                if !items.is_empty() {
                    items.sort_by(|a, b| {
                        let a_dir = a.content_type != "directory";
                        let b_dir = b.content_type != "directory";
                        a_dir.cmp(&b_dir).then_with(|| a.name.cmp(&b.name))
                    });
                    return items;
                }
            }
        }
    }
    Vec::new()
}

fn extract_tree_items_from_dom(
    dom: &Html,
    owner: &str,
    repo: &str,
    _branch: &str,
) -> Vec<TreeItem> {
    let sel = Selector::parse("a.js-navigation-open, .react-directory-truncate a")
        .expect("static selector");
    let tree_prefix = format!("/{owner}/{repo}/tree/");
    let blob_prefix = format!("/{owner}/{repo}/blob/");
    let mut items = Vec::new();
    let mut seen = Vec::new();

    for a in dom.select(&sel) {
        let Some(href) = a.value().attr("href") else {
            continue;
        };
        let (ct, rest) = if let Some(r) = href.strip_prefix(&tree_prefix) {
            ("directory", r)
        } else if let Some(r) = href.strip_prefix(&blob_prefix) {
            ("file", r)
        } else {
            continue;
        };
        // Strip `<branch>/` prefix from rest
        let Some((_, path)) = rest.split_once('/') else {
            continue;
        };
        let clean_path = sanitize_inline_text(path).trim().to_string();
        if clean_path.is_empty() || seen.contains(&clean_path) {
            continue;
        }
        let name = clean_path
            .rsplit('/')
            .next()
            .unwrap_or(&clean_path)
            .to_string();
        seen.push(clean_path.clone());
        items.push(TreeItem {
            name,
            path: clean_path,
            content_type: ct.to_string(),
        });
    }

    items
}

fn extract_repo_description(dom: &Html, owner: &str, repo: &str) -> Option<String> {
    let meta_sel = Selector::parse("meta[name='description']").expect("static selector");
    let raw = dom
        .select(&meta_sel)
        .next()
        .and_then(|m| m.value().attr("content"))?;
    let cleaned = collapse_ws(&sanitize_inline_text(raw));
    // Strip GitHub's boilerplate suffix "Contribute to owner/repo development by creating an account on GitHub."
    let suffix = format!(" - {owner}/{repo}");
    let stripped = cleaned
        .strip_suffix(&suffix)
        .unwrap_or(&cleaned)
        .trim()
        .to_string();
    if stripped.is_empty() || stripped.starts_with("Contribute to ") {
        None
    } else {
        Some(stripped)
    }
}

fn select_first<'a>(dom: &'a Html, selector: &str) -> Option<ElementRef<'a>> {
    let sel = Selector::parse(selector).ok()?;
    dom.select(&sel).next()
}

fn collapse_ws(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn detect_lang_from_path(path: &str) -> Option<&'static str> {
    let ext = path.rsplit('.').next()?.to_ascii_lowercase();
    match ext.as_str() {
        "rs" => Some("rust"),
        "py" => Some("python"),
        "cpp" | "cc" | "cxx" | "hpp" | "h" => Some("cpp"),
        "c" => Some("c"),
        "js" | "mjs" | "cjs" => Some("javascript"),
        "ts" | "tsx" => Some("typescript"),
        "go" => Some("go"),
        "java" => Some("java"),
        "kt" | "kts" => Some("kotlin"),
        "sv" | "v" => Some("verilog"),
        "sh" | "bash" | "zsh" => Some("bash"),
        "toml" => Some("toml"),
        "yaml" | "yml" => Some("yaml"),
        "json" => Some("json"),
        "md" => Some("markdown"),
        "html" | "htm" => Some("html"),
        "css" => Some("css"),
        "sql" => Some("sql"),
        _ => None,
    }
}

fn split_unified_diff_by_file(raw_diff: &str) -> Vec<(String, String)> {
    let mut sections: Vec<(String, Vec<&str>)> = Vec::new();
    for line in raw_diff.lines() {
        if let Some(rest) = line.strip_prefix("diff --git ") {
            let filename = rest
                .split_whitespace()
                .next_back()
                .map(|p| p.strip_prefix("b/").unwrap_or(p))
                .unwrap_or("file")
                .to_string();
            sections.push((filename, vec![line]));
        } else if let Some((_, lines)) = sections.last_mut() {
            lines.push(line);
        } else if !line.trim().is_empty() {
            sections.push(("patch".to_string(), vec![line]));
        }
    }
    sections
        .into_iter()
        .map(|(name, lines)| (name, lines.join("\n")))
        .collect()
}

fn parse_github_diff_html(
    dom: &Html,
    page_url: &Url,
    owner: &str,
    repo: &str,
    label: &str,
    raw_html: &str,
) -> Option<Document> {
    let file_sel = Selector::parse("div.file, div.js-file").expect("static selector");
    let files: Vec<ElementRef<'_>> = dom.select(&file_sel).collect();
    if files.is_empty() {
        return None;
    }

    let commit_title = select_first(dom, ".commit-title, h1.gh-header-title, bdi")
        .map(|el| {
            let raw: String = el.text().collect();
            collapse_ws(&sanitize_inline_text(&raw))
        })
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| label.to_string());
    let mut doc = build_repo_scaffold(
        page_url,
        owner,
        repo,
        &format!("{commit_title} · {owner}/{repo}"),
    );
    let nav = build_repo_nav(&mut doc.links, owner, repo);
    doc.blocks.push(Block::NavBar(nav));

    if let Some(diff_url) = raw_github_diff_url(page_url) {
        doc.blocks.push(Block::Paragraph(vec![
            InlineSpan::bold("Files changed: "),
            InlineSpan::code(files.len().to_string()),
            InlineSpan::plain("  ·  "),
            push_link_span(&mut doc.links, diff_url, "Raw .diff".to_string()),
        ]));
    }

    let header_sel = Selector::parse(".file-info a, .file-header a[title], [data-path]")
        .expect("static selector");
    let line_sel = Selector::parse("td.blob-code-inner, .blob-code-hunk").expect("static selector");

    let mut extracted_any = false;
    for (idx, file_el) in files.iter().enumerate() {
        let filename = file_el
            .value()
            .attr("data-tagsearch-path")
            .or_else(|| file_el.value().attr("data-path"))
            .map(str::to_string)
            .or_else(|| {
                file_el.select(&header_sel).next().and_then(|el| {
                    el.value()
                        .attr("data-path")
                        .or_else(|| el.value().attr("title"))
                        .map(str::to_string)
                        .or_else(|| {
                            let t: String = el.text().collect();
                            let clean = sanitize_inline_text(&t).trim().to_string();
                            (!clean.is_empty()).then_some(clean)
                        })
                })
            })
            .unwrap_or_else(|| format!("file-{}", idx + 1));

        let mut diff_lines = Vec::new();
        for cell in file_el.select(&line_sel) {
            let classes: Vec<&str> = cell.value().classes().collect();
            let raw_text: String = cell.text().collect();
            let cleaned = sanitize_terminal_text(&raw_text)
                .trim_end_matches('\n')
                .to_string();
            let marker = cell.value().attr("data-code-marker").unwrap_or("");
            let line = if classes.contains(&"blob-code-hunk") {
                cleaned
            } else if marker == "+" || classes.iter().any(|c| c.contains("addition")) {
                if cleaned.starts_with('+') {
                    cleaned
                } else {
                    format!("+{cleaned}")
                }
            } else if marker == "-" || classes.iter().any(|c| c.contains("deletion")) {
                if cleaned.starts_with('-') {
                    cleaned
                } else {
                    format!("-{cleaned}")
                }
            } else if cleaned.starts_with([' ', '+', '-', '@']) {
                cleaned
            } else {
                format!(" {cleaned}")
            };
            diff_lines.push(line);
        }

        if diff_lines.is_empty() {
            continue;
        }
        extracted_any = true;
        let block_index = doc.blocks.len();
        let frag = format!("diff-file-{idx}");
        doc.headings.push(Heading {
            level: 2,
            text: filename.clone(),
            block_index,
            fragment: Some(frag.clone()),
        });
        doc.anchors.push(Anchor {
            id: frag.clone(),
            block_index,
        });
        doc.blocks.push(Block::Heading {
            level: 2,
            spans: vec![InlineSpan::plain(filename)],
            fragment: Some(frag),
        });
        doc.blocks.push(Block::CodeBlock {
            lang: Some("diff".to_string()),
            content: diff_lines.join("\n"),
        });
    }

    if !extracted_any {
        return None;
    }
    doc.source_html = Some(raw_html.to_string());
    Some(doc)
}

fn parse_github_releases(
    dom: &Html,
    page_url: &Url,
    owner: &str,
    repo: &str,
    tag: Option<&str>,
    raw_html: &str,
) -> Option<Document> {
    let sec_sel = Selector::parse("section[aria-labelledby], div.release, div[data-hpc] section")
        .expect("static selector");
    let sections: Vec<ElementRef<'_>> = dom.select(&sec_sel).collect();
    if sections.is_empty() {
        return None;
    }

    let heading_title = match tag {
        Some(t) => format!("Release {t} · {owner}/{repo}"),
        None => format!("Releases · {owner}/{repo}"),
    };
    let mut doc = build_repo_scaffold(page_url, owner, repo, &heading_title);
    let nav = build_repo_nav(&mut doc.links, owner, repo);
    doc.blocks.push(Block::NavBar(nav));

    let title_sel = Selector::parse("h1, h2 a, a.Link--primary, span.f1").expect("static selector");
    let time_sel = Selector::parse("relative-time, time").expect("static selector");
    let body_sel = Selector::parse("div.markdown-body").expect("static selector");
    let asset_sel = Selector::parse("a[href]").expect("static selector");

    let mut found_release = false;
    for (idx, sec) in sections.iter().enumerate() {
        let Some(title_el) = sec.select(&title_sel).next() else {
            continue;
        };
        let raw_title: String = title_el.text().collect();
        let rel_title = sanitize_inline_text(&raw_title).trim().to_string();
        if rel_title.is_empty() {
            continue;
        }
        found_release = true;

        let block_index = doc.blocks.len();
        let frag = format!("release-{idx}");
        doc.headings.push(Heading {
            level: 2,
            text: rel_title.clone(),
            block_index,
            fragment: Some(frag.clone()),
        });
        doc.anchors.push(Anchor {
            id: frag.clone(),
            block_index,
        });
        doc.blocks.push(Block::Heading {
            level: 2,
            spans: vec![InlineSpan::plain(rel_title)],
            fragment: Some(frag),
        });

        if let Some(time_el) = sec.select(&time_sel).next() {
            let dt = time_el
                .value()
                .attr("datetime")
                .map(str::to_string)
                .unwrap_or_else(|| {
                    let t: String = time_el.text().collect();
                    sanitize_inline_text(&t).trim().to_string()
                });
            if !dt.is_empty() {
                doc.blocks.push(Block::Paragraph(vec![
                    InlineSpan::bold("Published: "),
                    InlineSpan::italic(dt),
                ]));
            }
        }

        if let Some(body) = sec.select(&body_sel).next() {
            append_parsed_subtree(&mut doc, dom, body, page_url);
        }

        // Collect downloadable release assets (`/releases/download/` or `/archive/`).
        let mut asset_items = Vec::new();
        for a in sec.select(&asset_sel) {
            let Some(href) = a.value().attr("href") else {
                continue;
            };
            if !href.contains("/releases/download/") && !href.contains("/archive/") {
                continue;
            }
            let Ok(abs_url) = page_url.join(href) else {
                continue;
            };
            let label_raw: String = a.text().collect();
            let label = sanitize_inline_text(&label_raw).trim().to_string();
            let name = if label.is_empty() {
                abs_url
                    .path_segments()
                    .and_then(|mut s| s.next_back())
                    .unwrap_or("asset")
                    .to_string()
            } else {
                label
            };
            asset_items.push(vec![
                InlineSpan::plain("⬇ "),
                push_link_span(&mut doc.links, abs_url, name),
                InlineSpan::italic("  (focus & press D to download)"),
            ]);
        }

        if !asset_items.is_empty() {
            doc.blocks
                .push(Block::Paragraph(vec![InlineSpan::bold("Assets:")]));
            doc.blocks.push(Block::List {
                ordered: false,
                items: asset_items,
            });
        }

        doc.blocks.push(Block::Rule);
    }

    if !found_release {
        return None;
    }
    doc.source_html = Some(raw_html.to_string());
    Some(doc)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_github_routes_and_maps_blob_to_raw_url() {
        let repo = Url::parse("https://github.com/erikjuhani/basalt").unwrap();
        assert_eq!(
            classify_github_url(&repo),
            GitHubRoute::RepoRoot {
                owner: "erikjuhani".into(),
                repo: "basalt".into()
            }
        );

        let blob = Url::parse("https://github.com/erikjuhani/basalt/blob/main/Cargo.toml").unwrap();
        assert_eq!(
            raw_github_url(&blob).unwrap().as_str(),
            "https://raw.githubusercontent.com/erikjuhani/basalt/main/Cargo.toml"
        );

        let issue = Url::parse("https://github.com/erikjuhani/basalt/issues/42").unwrap();
        assert_eq!(
            classify_github_url(&issue),
            GitHubRoute::IssueOrPrDetail {
                owner: "erikjuhani".into(),
                repo: "basalt".into(),
                is_pr: false,
                number: "42".into()
            }
        );
    }
}
