use scraper::{ElementRef, Node, Selector};

use crate::sanitize::{sanitize_inline_text, sanitize_terminal_text};

/// A parsed segment from text that may contain inline or display TeX / MathJax equations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MathSegment {
    Text(String),
    Inline { raw: String, rendered: String },
    Display { raw: String, rendered: String },
}

/// Splits raw text containing MathJax / KaTeX / Codeforces / LaTeX delimiters into
/// interleaved [`MathSegment`]s while leaving currency strings (like `$5 and $10`) intact.
///
/// Supported delimiters:
/// - Display: `$$$$$$...$$$$$$`, `$$...$$`, `\[...\]`
/// - Inline: `$$$...$$$`, `\(...\)`, and heuristic-safe `$...$`
pub fn split_math_segments(input: &str) -> Vec<MathSegment> {
    if !input.contains('$') && !input.contains("\\(") && !input.contains("\\[") {
        return vec![MathSegment::Text(input.to_string())];
    }

    let bytes = input.as_bytes();
    let len = bytes.len();
    let mut segments = Vec::new();
    let mut text_buf = String::new();
    let mut i = 0usize;

    while i < len {
        // Escaped dollar `\$` stays literal text.
        if bytes[i] == b'\\' && i + 1 < len && bytes[i + 1] == b'$' {
            text_buf.push('$');
            i += 2;
            continue;
        }

        // Codeforces display math: $$$$$$...$$$$$$
        if input[i..].starts_with("$$$$$$")
            && let Some(end_rel) = find_unescaped(&input[i + 6..], "$$$$$$")
        {
            flush_text(&mut text_buf, &mut segments);
            let raw = input[i + 6..i + 6 + end_rel].trim().to_string();
            let rendered = render_tex_display(&raw);
            if !rendered.is_empty() {
                segments.push(MathSegment::Display { raw, rendered });
            }
            i += 6 + end_rel + 6;
            continue;
        }

        // Codeforces inline math: $$$...$$$
        if input[i..].starts_with("$$$")
            && let Some(end_rel) = find_unescaped(&input[i + 3..], "$$$")
        {
            flush_text(&mut text_buf, &mut segments);
            let raw = input[i + 3..i + 3 + end_rel].trim().to_string();
            let rendered = render_tex_inline(&raw);
            if !rendered.is_empty() {
                segments.push(MathSegment::Inline { raw, rendered });
            }
            i += 3 + end_rel + 3;
            continue;
        }

        // Standard display math: $$...$$
        if input[i..].starts_with("$$")
            && let Some(end_rel) = find_unescaped(&input[i + 2..], "$$")
        {
            flush_text(&mut text_buf, &mut segments);
            let raw = input[i + 2..i + 2 + end_rel].trim().to_string();
            let rendered = render_tex_display(&raw);
            if !rendered.is_empty() {
                segments.push(MathSegment::Display { raw, rendered });
            }
            i += 2 + end_rel + 2;
            continue;
        }

        // LaTeX display math: \[...\]
        if input[i..].starts_with("\\[")
            && let Some(end_rel) = find_unescaped(&input[i + 2..], "\\]")
        {
            flush_text(&mut text_buf, &mut segments);
            let raw = input[i + 2..i + 2 + end_rel].trim().to_string();
            let rendered = render_tex_display(&raw);
            if !rendered.is_empty() {
                segments.push(MathSegment::Display { raw, rendered });
            }
            i += 2 + end_rel + 2;
            continue;
        }

        // LaTeX inline math: \(...\)
        if input[i..].starts_with("\\(")
            && let Some(end_rel) = find_unescaped(&input[i + 2..], "\\)")
        {
            flush_text(&mut text_buf, &mut segments);
            let raw = input[i + 2..i + 2 + end_rel].trim().to_string();
            let rendered = render_tex_inline(&raw);
            if !rendered.is_empty() {
                segments.push(MathSegment::Inline { raw, rendered });
            }
            i += 2 + end_rel + 2;
            continue;
        }

        // Single-dollar inline math `$...$` with currency protection.
        if bytes[i] == b'$'
            && let Some((raw, next_i)) = try_parse_single_dollar(input, i)
        {
            flush_text(&mut text_buf, &mut segments);
            let rendered = render_tex_inline(&raw);
            if !rendered.is_empty() {
                segments.push(MathSegment::Inline { raw, rendered });
            }
            i = next_i;
            continue;
        }

        let ch = input[i..].chars().next().expect("valid utf-8 boundary");
        text_buf.push(ch);
        i += ch.len_utf8();
    }

    flush_text(&mut text_buf, &mut segments);
    segments
}

fn flush_text(buf: &mut String, out: &mut Vec<MathSegment>) {
    if !buf.is_empty() {
        out.push(MathSegment::Text(std::mem::take(buf)));
    }
}

fn find_unescaped(haystack: &str, needle: &str) -> Option<usize> {
    let mut offset = 0usize;
    while let Some(rel) = haystack[offset..].find(needle) {
        let pos = offset + rel;
        let backslashes = haystack[..pos]
            .bytes()
            .rev()
            .take_while(|&b| b == b'\\')
            .count();
        if backslashes.is_multiple_of(2) {
            return Some(pos);
        }
        offset = pos + 1;
    }
    None
}

fn try_parse_single_dollar(input: &str, start: usize) -> Option<(String, usize)> {
    let rest = &input[start + 1..];
    let first = rest.chars().next()?;
    // Opening `$` followed by space or another `$` is not single-dollar inline math.
    if first.is_whitespace() || first == '$' {
        return None;
    }

    let mut offset = 0usize;
    while let Some(rel) = rest[offset..].find('$') {
        let pos = offset + rel;
        let candidate = &rest[..pos];
        if candidate.contains('\n') || candidate.contains('\r') {
            return None;
        }
        let backslashes = candidate.bytes().rev().take_while(|&b| b == b'\\').count();
        if !backslashes.is_multiple_of(2) {
            offset = pos + 1;
            continue;
        }
        let prev_char = candidate.chars().last()?;
        let after_dollar = rest[pos + 1..].chars().next();
        if prev_char.is_whitespace() || after_dollar.is_some_and(|c| c.is_ascii_digit()) {
            return None;
        }
        if !looks_like_inline_math(candidate) {
            return None;
        }
        return Some((candidate.trim().to_string(), start + 1 + pos + 1));
    }
    None
}

fn looks_like_inline_math(content: &str) -> bool {
    let trimmed = content.trim();
    if trimmed.is_empty() || trimmed.len() > 240 {
        return false;
    }
    let has_math_syntax = trimmed.chars().any(|c| {
        matches!(
            c,
            '\\' | '^' | '_' | '=' | '<' | '>' | '+' | '*' | '/' | '{' | '}' | '|'
        )
    });
    if has_math_syntax {
        return true;
    }
    // Reject currency ranges like `$5 and $10` or `$12.50 to $20`.
    if trimmed.contains(char::is_whitespace) {
        let starts_digit = trimmed.chars().next().is_some_and(|c| c.is_ascii_digit());
        if starts_digit {
            return false;
        }
        let word_count = trimmed.split_whitespace().count();
        if word_count > 3 {
            return false;
        }
    }
    // Reject pure numbers/prices like `$5` or `$12.99` when unaccompanied by math syntax.
    !trimmed
        .chars()
        .all(|c| c.is_ascii_digit() || matches!(c, '.' | ','))
}

/// Renders a TeX / MathJax expression into a single-line Unicode string suitable for inline prose.
pub fn render_tex_inline(tex: &str) -> String {
    let rendered = render_tex_internal(tex, false);
    let collapsed = rendered.split_whitespace().collect::<Vec<_>>().join(" ");
    sanitize_inline_text(&collapsed)
}

/// Renders a display TeX / MathJax expression into clean (possibly multi-line) Unicode text.
pub fn render_tex_display(tex: &str) -> String {
    let rendered = render_tex_internal(tex, true);
    let lines: Vec<String> = rendered
        .lines()
        .map(|line| {
            let trimmed = line.trim();
            collapse_spaces_preserving_indent(trimmed)
        })
        .filter(|l| !l.is_empty())
        .collect();
    sanitize_terminal_text(&lines.join("\n"))
}

fn collapse_spaces_preserving_indent(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut prev_space = false;
    for ch in s.chars() {
        if ch == ' ' || ch == '\t' {
            if !prev_space {
                out.push(' ');
                prev_space = true;
            }
        } else {
            out.push(ch);
            prev_space = false;
        }
    }
    out
}

/// Renders a MathML `<math>` element (used by Wikipedia, KaTeX, and MathJax v3 assistive MathML).
/// Prioritizes embedded `<annotation encoding="application/x-tex">` when available, falling back
/// to direct MathML tree rendering.
pub fn render_mathml(math_el: ElementRef<'_>, display: bool) -> String {
    let ann_sel = Selector::parse("annotation").expect("static selector");
    for ann in math_el.select(&ann_sel) {
        let enc = ann
            .value()
            .attr("encoding")
            .map(str::to_ascii_lowercase)
            .unwrap_or_default();
        if enc.is_empty() || enc.contains("tex") || enc.contains("latex") {
            let raw: String = ann.text().collect();
            let trimmed = raw.trim();
            if !trimmed.is_empty() {
                return if display {
                    render_tex_display(trimmed)
                } else {
                    render_tex_inline(trimmed)
                };
            }
        }
    }

    let raw = walk_mathml_element(math_el);
    if display {
        sanitize_terminal_text(raw.trim())
    } else {
        sanitize_inline_text(&raw.split_whitespace().collect::<Vec<_>>().join(" "))
    }
}

/// Extracts raw TeX from a MathML `<annotation encoding="...tex...">` if present.
pub fn extract_mathml_tex(math_el: ElementRef<'_>) -> Option<String> {
    let ann_sel = Selector::parse("annotation").expect("static selector");
    for ann in math_el.select(&ann_sel) {
        let enc = ann
            .value()
            .attr("encoding")
            .map(str::to_ascii_lowercase)
            .unwrap_or_default();
        if enc.is_empty() || enc.contains("tex") || enc.contains("latex") {
            let raw: String = ann.text().collect();
            let trimmed = raw.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
    }
    None
}

fn walk_mathml_element(el: ElementRef<'_>) -> String {
    let tag = el.value().name().to_ascii_lowercase();
    let child_els: Vec<ElementRef<'_>> = el
        .children()
        .filter_map(ElementRef::wrap)
        .filter(|c| !c.value().name().eq_ignore_ascii_case("annotation"))
        .collect();

    match tag.as_str() {
        "annotation" | "annotation-xml" => String::new(),
        "mi" | "mn" | "mtext" | "ms" => {
            let t: String = el.text().collect();
            t.trim().to_string()
        }
        "mo" => {
            let t: String = el.text().collect();
            let sym = t.trim();
            if matches!(
                sym,
                "=" | "+" | "-" | "−" | "×" | "·" | "<" | ">" | "≤" | "≥" | "≠" | "→" | "∈"
            ) {
                format!(" {sym} ")
            } else {
                sym.to_string()
            }
        }
        "mspace" => " ".to_string(),
        "mfrac" if child_els.len() >= 2 => {
            let num = walk_mathml_element(child_els[0]);
            let den = walk_mathml_element(child_els[1]);
            format_fraction(&num, &den)
        }
        "msup" if child_els.len() >= 2 => {
            let base = walk_mathml_element(child_els[0]);
            let exp = walk_mathml_element(child_els[1]);
            format!("{base}{}", format_superscript(&exp))
        }
        "msub" if child_els.len() >= 2 => {
            let base = walk_mathml_element(child_els[0]);
            let sub = walk_mathml_element(child_els[1]);
            format!("{base}{}", format_subscript(&sub))
        }
        "msubsup" if child_els.len() >= 3 => {
            let base = walk_mathml_element(child_els[0]);
            let sub = walk_mathml_element(child_els[1]);
            let sup = walk_mathml_element(child_els[2]);
            format!(
                "{base}{}{}",
                format_subscript(&sub),
                format_superscript(&sup)
            )
        }
        "msqrt" => {
            let inner: String = child_els.into_iter().map(walk_mathml_element).collect();
            format_sqrt(None, &inner)
        }
        "mroot" if child_els.len() >= 2 => {
            let rad = walk_mathml_element(child_els[0]);
            let deg = walk_mathml_element(child_els[1]);
            format_sqrt(Some(&deg), &rad)
        }
        "munder" if child_els.len() >= 2 => {
            let base = walk_mathml_element(child_els[0]);
            let under = walk_mathml_element(child_els[1]);
            format!("{base}{}", format_subscript(&under))
        }
        "mover" if child_els.len() >= 2 => {
            let base = walk_mathml_element(child_els[0]);
            let over = walk_mathml_element(child_els[1]);
            format!("{base}{}", format_superscript(&over))
        }
        "munderover" if child_els.len() >= 3 => {
            let base = walk_mathml_element(child_els[0]);
            let under = walk_mathml_element(child_els[1]);
            let over = walk_mathml_element(child_els[2]);
            format!(
                "{base}{}{}",
                format_subscript(&under),
                format_superscript(&over)
            )
        }
        "mfenced" => {
            let open = el.value().attr("open").unwrap_or("(");
            let close = el.value().attr("close").unwrap_or(")");
            let sep = el.value().attr("separators").unwrap_or(", ");
            let parts: Vec<String> = child_els.into_iter().map(walk_mathml_element).collect();
            format!("{open}{}{close}", parts.join(sep))
        }
        "mtable" => {
            let rows: Vec<String> = child_els.into_iter().map(walk_mathml_element).collect();
            rows.join("\n")
        }
        "mtr" => {
            let cells: Vec<String> = child_els.into_iter().map(walk_mathml_element).collect();
            cells.join("  ")
        }
        _ => {
            let mut out = String::new();
            for child in el.children() {
                match child.value() {
                    Node::Text(t) => out.push_str(t),
                    Node::Element(_) => {
                        if let Some(c) = ElementRef::wrap(child) {
                            out.push_str(&walk_mathml_element(c));
                        }
                    }
                    _ => {}
                }
            }
            out
        }
    }
}

fn render_tex_internal(tex: &str, display: bool) -> String {
    let mut parser = TexParser::new(tex, display);
    parser.parse_until_end()
}

struct TexParser<'a> {
    src: &'a str,
    pos: usize,
    display: bool,
}

impl<'a> TexParser<'a> {
    fn new(src: &'a str, display: bool) -> Self {
        Self {
            src,
            pos: 0,
            display,
        }
    }

    fn peek(&self) -> Option<char> {
        self.src[self.pos..].chars().next()
    }

    fn next_char(&mut self) -> Option<char> {
        let ch = self.peek()?;
        self.pos += ch.len_utf8();
        Some(ch)
    }

    fn skip_ws(&mut self) {
        while let Some(ch) = self.peek() {
            if ch.is_whitespace() {
                self.pos += ch.len_utf8();
            } else {
                break;
            }
        }
    }

    fn parse_until_end(&mut self) -> String {
        let mut out = String::new();
        while let Some(ch) = self.peek() {
            match ch {
                '\\' => {
                    let piece = self.parse_command();
                    out.push_str(&piece);
                }
                '{' => {
                    let group = self.read_braced_raw();
                    out.push_str(&render_tex_internal(&group, self.display));
                }
                '}' => {
                    self.next_char();
                }
                '^' => {
                    self.next_char();
                    let arg = self.read_script_arg();
                    let rendered = render_tex_internal(&arg, false);
                    out.push_str(&format_superscript(&rendered));
                }
                '_' => {
                    self.next_char();
                    let arg = self.read_script_arg();
                    let rendered = render_tex_internal(&arg, false);
                    out.push_str(&format_subscript(&rendered));
                }
                '~' => {
                    self.next_char();
                    out.push(' ');
                }
                '&' => {
                    self.next_char();
                    out.push(' ');
                }
                '\n' | '\r' => {
                    self.next_char();
                    if !out.ends_with(' ') && !out.ends_with('\n') && !out.is_empty() {
                        out.push(' ');
                    }
                }
                _ => {
                    self.next_char();
                    out.push(ch);
                }
            }
        }
        out
    }

    fn parse_command(&mut self) -> String {
        // Consume leading `\`
        self.next_char();
        let Some(first) = self.peek() else {
            return String::new();
        };

        // Two-char / symbol control sequences: `\\`, `\,`, `\;`, `\!`, `\{`, `\}`, `\|`, `\ `, etc.
        if !first.is_ascii_alphabetic() {
            self.next_char();
            return match first {
                '\\' => {
                    // Optional spacing bracket like `\\[4pt]`
                    self.skip_opt_bracket();
                    if self.display {
                        "\n".to_string()
                    } else {
                        "; ".to_string()
                    }
                }
                ',' | ';' | ':' | ' ' => " ".to_string(),
                '!' => String::new(),
                '{' | '}' | '%' | '$' | '&' | '#' | '_' => first.to_string(),
                '|' => "‖".to_string(),
                _ => first.to_string(),
            };
        }

        let start = self.pos;
        while let Some(c) = self.peek() {
            if c.is_ascii_alphabetic() {
                self.pos += 1;
            } else {
                break;
            }
        }
        let cmd = &self.src[start..self.pos];
        // Consume optional trailing `*` (e.g., `\operatorname*`, `\DeclareMathOperator*`)
        if self.peek() == Some('*') {
            self.pos += 1;
        }

        match cmd {
            "begin" => self.parse_environment(),
            "end" => {
                let _ = self.read_braced_raw();
                String::new()
            }
            "frac" | "dfrac" | "tfrac" | "cfrac" => {
                let num = render_tex_internal(&self.read_arg(), false);
                let den = render_tex_internal(&self.read_arg(), false);
                format_fraction(&num, &den)
            }
            "binom" | "dbinom" | "tbinom" => {
                let n = render_tex_internal(&self.read_arg(), false);
                let k = render_tex_internal(&self.read_arg(), false);
                format!("C({}, {})", n.trim(), k.trim())
            }
            "sqrt" => {
                let deg = self
                    .read_opt_bracket()
                    .map(|d| render_tex_internal(&d, false));
                let rad = render_tex_internal(&self.read_arg(), false);
                format_sqrt(deg.as_deref(), &rad)
            }
            "mathbb" => {
                let inner = self.read_arg();
                map_blackboard_bold(&inner)
            }
            "text" | "textrm" | "textbf" | "textit" | "texttt" | "textsf" | "mathrm" | "mathbf"
            | "mathit" | "mathsf" | "mathtt" | "mathcal" | "mathfrak" | "operatorname"
            | "boldsymbol" | "bm" | "mbox" | "hbox" => {
                let inner = self.read_arg();
                if matches!(
                    cmd,
                    "text" | "textrm" | "textbf" | "textit" | "texttt" | "mbox"
                ) {
                    inner
                } else {
                    render_tex_internal(&inner, false)
                }
            }
            "pmod" => {
                let inner = render_tex_internal(&self.read_arg(), false);
                format!(" (mod {})", inner.trim())
            }
            "pod" => {
                let inner = render_tex_internal(&self.read_arg(), false);
                format!(" ({})", inner.trim())
            }
            "bmod" => " mod ".to_string(),
            "bar" | "overline" => apply_combining_accent(&self.read_arg(), '\u{0304}'),
            "hat" | "widehat" => apply_combining_accent(&self.read_arg(), '\u{0302}'),
            "tilde" | "widetilde" => apply_combining_accent(&self.read_arg(), '\u{0303}'),
            "vec" => apply_combining_accent(&self.read_arg(), '\u{20d7}'),
            "dot" => apply_combining_accent(&self.read_arg(), '\u{0307}'),
            "ddot" => apply_combining_accent(&self.read_arg(), '\u{0308}'),
            "overset" => {
                let top = render_tex_internal(&self.read_arg(), false);
                let base = render_tex_internal(&self.read_arg(), false);
                format!("{base}{}", format_superscript(&top))
            }
            "underset" => {
                let bot = render_tex_internal(&self.read_arg(), false);
                let base = render_tex_internal(&self.read_arg(), false);
                format!("{base}{}", format_subscript(&bot))
            }
            "color" | "textcolor" => {
                let _color_name = self.read_arg();
                if cmd == "textcolor" {
                    render_tex_internal(&self.read_arg(), false)
                } else {
                    String::new()
                }
            }
            "phantom" | "hphantom" | "vphantom" | "label" | "tag" => {
                let inner = self.read_arg();
                if cmd == "tag" {
                    format!("  ({})", inner.trim())
                } else {
                    String::new()
                }
            }
            // Sizing / layout commands that produce no visible glyph themselves
            "left" | "right" | "middle" | "big" | "Big" | "bigg" | "Bigg" | "bigl" | "bigr"
            | "Bigl" | "Bigr" | "biggl" | "biggr" | "Biggl" | "Biggr" | "displaystyle"
            | "textstyle" | "scriptstyle" | "scriptscriptstyle" | "limits" | "nolimits"
            | "nonumber" | "notag" => {
                // `\left.` and `\right.` use `.` as an invisible delimiter.
                self.skip_ws();
                if matches!(cmd, "left" | "right" | "middle") && self.peek() == Some('.') {
                    self.next_char();
                }
                String::new()
            }
            "quad" => "  ".to_string(),
            "qquad" => "    ".to_string(),
            "choose" => " C ".to_string(),
            _ => {
                if let Some(sym) = lookup_tex_symbol(cmd) {
                    sym.to_string()
                } else {
                    cmd.to_string()
                }
            }
        }
    }

    fn parse_environment(&mut self) -> String {
        let env_name = self.read_arg().trim().to_string();
        let end_marker = format!("\\end{{{env_name}}}");
        let body = if let Some(rel) = self.src[self.pos..].find(&end_marker) {
            let slice = &self.src[self.pos..self.pos + rel];
            self.pos += rel + end_marker.len();
            slice.to_string()
        } else {
            let slice = &self.src[self.pos..];
            self.pos = self.src.len();
            slice.to_string()
        };

        let raw_rows: Vec<&str> = body
            .split("\\\\")
            .map(str::trim)
            .filter(|r| !r.is_empty())
            .collect();

        match env_name.as_str() {
            "cases" | "dcases" => {
                let mut lines = Vec::new();
                let count = raw_rows.len();
                for (idx, row) in raw_rows.iter().enumerate() {
                    let cols: Vec<String> = row
                        .split('&')
                        .map(|c| render_tex_internal(c, false).trim().to_string())
                        .filter(|c| !c.is_empty())
                        .collect();
                    let brace = if count == 1 {
                        "{ "
                    } else if idx == 0 {
                        "⎧ "
                    } else if idx + 1 == count {
                        "⎩ "
                    } else {
                        "⎨ "
                    };
                    lines.push(format!("{brace}{}", cols.join(",  ")));
                }
                lines.join("\n")
            }
            "pmatrix" | "bmatrix" | "Bmatrix" | "vmatrix" | "Vmatrix" | "matrix"
            | "smallmatrix" => {
                let (l, r) = match env_name.as_str() {
                    "pmatrix" => ("( ", " )"),
                    "bmatrix" => ("[ ", " ]"),
                    "Bmatrix" => ("{ ", " }"),
                    "vmatrix" => ("| ", " |"),
                    "Vmatrix" => ("‖ ", " ‖"),
                    _ => ("  ", "  "),
                };
                let grid: Vec<Vec<String>> = raw_rows
                    .iter()
                    .map(|row| {
                        row.split('&')
                            .map(|c| render_tex_internal(c, false).trim().to_string())
                            .collect()
                    })
                    .collect();
                let col_count = grid.iter().map(Vec::len).max().unwrap_or(0);
                let mut widths = vec![0usize; col_count];
                for row in &grid {
                    for (j, cell) in row.iter().enumerate() {
                        widths[j] = widths[j].max(cell.chars().count());
                    }
                }
                let formatted: Vec<String> = grid
                    .iter()
                    .map(|row| {
                        let padded: Vec<String> = (0..col_count)
                            .map(|j| {
                                let cell = row.get(j).map(String::as_str).unwrap_or("");
                                format!("{cell:>w$}", w = widths[j])
                            })
                            .collect();
                        format!("{l}{}{r}", padded.join("  "))
                    })
                    .collect();
                if self.display {
                    formatted.join("\n")
                } else {
                    formatted.join("; ")
                }
            }
            _ => {
                // align, align*, aligned, equation, equation*, gather, array
                let lines: Vec<String> = raw_rows
                    .iter()
                    .map(|row| {
                        let cols: Vec<String> = row
                            .split('&')
                            .map(|c| render_tex_internal(c, false).trim().to_string())
                            .filter(|c| !c.is_empty())
                            .collect();
                        cols.join(" ")
                    })
                    .collect();
                if self.display {
                    lines.join("\n")
                } else {
                    lines.join("; ")
                }
            }
        }
    }

    fn read_arg(&mut self) -> String {
        self.skip_ws();
        match self.peek() {
            Some('{') => self.read_braced_raw(),
            Some('\\') => self.read_single_command_raw(),
            Some(c) => {
                self.next_char();
                c.to_string()
            }
            None => String::new(),
        }
    }

    fn read_script_arg(&mut self) -> String {
        self.read_arg()
    }

    fn read_single_command_raw(&mut self) -> String {
        let start = self.pos;
        self.next_char(); // `\`
        if let Some(first) = self.peek() {
            if first.is_ascii_alphabetic() {
                while let Some(c) = self.peek() {
                    if c.is_ascii_alphabetic() {
                        self.pos += 1;
                    } else {
                        break;
                    }
                }
            } else {
                self.next_char();
            }
        }
        self.src[start..self.pos].to_string()
    }

    fn read_braced_raw(&mut self) -> String {
        if self.peek() != Some('{') {
            return String::new();
        }
        self.next_char(); // opening `{`
        let start = self.pos;
        let mut depth = 1usize;
        while let Some(ch) = self.peek() {
            if ch == '\\' {
                self.next_char();
                let _ = self.next_char();
                continue;
            }
            if ch == '{' {
                depth += 1;
                self.next_char();
            } else if ch == '}' {
                depth -= 1;
                if depth == 0 {
                    let end = self.pos;
                    self.next_char();
                    return self.src[start..end].to_string();
                }
                self.next_char();
            } else {
                self.next_char();
            }
        }
        self.src[start..].to_string()
    }

    fn read_opt_bracket(&mut self) -> Option<String> {
        let saved = self.pos;
        self.skip_ws();
        if self.peek() != Some('[') {
            self.pos = saved;
            return None;
        }
        self.next_char();
        let start = self.pos;
        let mut depth = 1usize;
        while let Some(ch) = self.peek() {
            if ch == '[' {
                depth += 1;
                self.next_char();
            } else if ch == ']' {
                depth -= 1;
                if depth == 0 {
                    let end = self.pos;
                    self.next_char();
                    return Some(self.src[start..end].to_string());
                }
                self.next_char();
            } else {
                self.next_char();
            }
        }
        self.pos = saved;
        None
    }

    fn skip_opt_bracket(&mut self) {
        let _ = self.read_opt_bracket();
    }
}

fn is_simple_atom(s: &str) -> bool {
    let t = s.trim();
    !t.is_empty()
        && !t.contains(char::is_whitespace)
        && !t
            .chars()
            .any(|c| matches!(c, '+' | '-' | '−' | '=' | '/' | ',' | ';'))
}

fn format_fraction(num: &str, den: &str) -> String {
    let n = num.trim();
    let d = den.trim();
    let n_str = if is_simple_atom(n) {
        n.to_string()
    } else {
        format!("({n})")
    };
    let d_str = if is_simple_atom(d) {
        d.to_string()
    } else {
        format!("({d})")
    };
    format!("{n_str}/{d_str}")
}

fn format_sqrt(degree: Option<&str>, radicand: &str) -> String {
    let r = radicand.trim();
    let prefix = match degree.map(str::trim).filter(|d| !d.is_empty()) {
        Some(d) => format!("{}√", format_superscript(d)),
        None => "√".to_string(),
    };
    if is_simple_atom(r) && r.chars().count() <= 2 {
        format!("{prefix}{r}")
    } else {
        format!("{prefix}({r})")
    }
}

/// Formats `raw` as Unicode superscripts when every character has a Unicode superscript
/// glyph (e.g. `10` → `¹⁰`, `n+1` → `ⁿ⁺¹`), otherwise falls back cleanly to `^(...)`.
pub fn format_superscript(raw: &str) -> String {
    let t = raw.trim();
    if t.is_empty() {
        return String::new();
    }
    let mapped: Option<String> = t.chars().map(to_unicode_superscript).collect();
    if let Some(sup) = mapped {
        sup
    } else if t.chars().count() == 1 {
        format!("^{t}")
    } else {
        format!("^({t})")
    }
}

/// Formats `raw` as Unicode subscripts when every character has a Unicode subscript
/// glyph (e.g. `i+1` → `ᵢ₊₁`, `0` → `₀`), otherwise falls back cleanly to `_(...)`.
pub fn format_subscript(raw: &str) -> String {
    let t = raw.trim();
    if t.is_empty() {
        return String::new();
    }
    let mapped: Option<String> = t.chars().map(to_unicode_subscript).collect();
    if let Some(sub) = mapped {
        sub
    } else if t.chars().count() == 1 {
        format!("_{t}")
    } else {
        format!("_({t})")
    }
}

fn to_unicode_superscript(c: char) -> Option<char> {
    match c {
        '0' => Some('⁰'),
        '1' => Some('¹'),
        '2' => Some('²'),
        '3' => Some('³'),
        '4' => Some('⁴'),
        '5' => Some('⁵'),
        '6' => Some('⁶'),
        '7' => Some('⁷'),
        '8' => Some('⁸'),
        '9' => Some('⁹'),
        '+' => Some('⁺'),
        '-' | '−' => Some('⁻'),
        '=' => Some('⁼'),
        '(' => Some('⁽'),
        ')' => Some('⁾'),
        'n' => Some('ⁿ'),
        'i' => Some('ⁱ'),
        'k' => Some('ᵏ'),
        'm' => Some('ᵐ'),
        'x' => Some('ˣ'),
        'y' => Some('ʸ'),
        'z' => Some('ᶻ'),
        'a' => Some('ᵃ'),
        'b' => Some('ᵇ'),
        'c' => Some('ᶜ'),
        'd' => Some('ᵈ'),
        'e' => Some('ᵉ'),
        'f' => Some('ᶠ'),
        'g' => Some('ᵍ'),
        'h' => Some('ʰ'),
        'j' => Some('ʲ'),
        'l' => Some('ˡ'),
        'o' => Some('ᵒ'),
        'p' => Some('ᵖ'),
        'r' => Some('ʳ'),
        's' => Some('ˢ'),
        't' => Some('ᵗ'),
        'u' => Some('ᵘ'),
        'v' => Some('ᵛ'),
        'w' => Some('ʷ'),
        _ => None,
    }
}

fn to_unicode_subscript(c: char) -> Option<char> {
    match c {
        '0' => Some('₀'),
        '1' => Some('₁'),
        '2' => Some('₂'),
        '3' => Some('₃'),
        '4' => Some('₄'),
        '5' => Some('₅'),
        '6' => Some('₆'),
        '7' => Some('₇'),
        '8' => Some('₈'),
        '9' => Some('₉'),
        '+' => Some('₊'),
        '-' | '−' => Some('₋'),
        '=' => Some('₌'),
        '(' => Some('₍'),
        ')' => Some('₎'),
        'a' => Some('ₐ'),
        'e' => Some('ₑ'),
        'h' => Some('ₕ'),
        'i' => Some('ᵢ'),
        'j' => Some('ⱼ'),
        'k' => Some('ₖ'),
        'l' => Some('ₗ'),
        'm' => Some('ₘ'),
        'n' => Some('ₙ'),
        'o' => Some('ₒ'),
        'p' => Some('ₚ'),
        'r' => Some('ᵣ'),
        's' => Some('ₛ'),
        't' => Some('ₜ'),
        'u' => Some('ᵤ'),
        'v' => Some('ᵥ'),
        'x' => Some('ₓ'),
        _ => None,
    }
}

fn map_blackboard_bold(input: &str) -> String {
    input
        .chars()
        .map(|c| match c {
            'C' => 'ℂ',
            'E' => '𝔼',
            'F' => '𝔽',
            'H' => 'ℍ',
            'K' => '𝕂',
            'N' => 'ℕ',
            'P' => 'ℙ',
            'Q' => 'ℚ',
            'R' => 'ℝ',
            'Z' => 'ℤ',
            other => other,
        })
        .collect()
}

fn apply_combining_accent(raw: &str, combining: char) -> String {
    let rendered = render_tex_internal(raw, false);
    let trimmed = rendered.trim();
    if trimmed.chars().count() == 1 {
        format!("{trimmed}{combining}")
    } else {
        trimmed.to_string()
    }
}

fn lookup_tex_symbol(cmd: &str) -> Option<&'static str> {
    Some(match cmd {
        // Greek lowercase
        "alpha" => "α",
        "beta" => "β",
        "gamma" => "γ",
        "delta" => "δ",
        "epsilon" | "varepsilon" => "ε",
        "zeta" => "ζ",
        "eta" => "η",
        "theta" | "vartheta" => "θ",
        "iota" => "ι",
        "kappa" => "κ",
        "lambda" => "λ",
        "mu" => "μ",
        "nu" => "ν",
        "xi" => "ξ",
        "pi" | "varpi" => "π",
        "rho" | "varrho" => "ρ",
        "sigma" | "varsigma" => "σ",
        "tau" => "τ",
        "upsilon" => "υ",
        "phi" | "varphi" => "φ",
        "chi" => "χ",
        "psi" => "ψ",
        "omega" => "ω",
        // Greek uppercase
        "Gamma" => "Γ",
        "Delta" => "Δ",
        "Theta" => "Θ",
        "Lambda" => "Λ",
        "Xi" => "Ξ",
        "Pi" => "Π",
        "Sigma" => "Σ",
        "Upsilon" => "Υ",
        "Phi" => "Φ",
        "Psi" => "Ψ",
        "Omega" => "Ω",
        // Relations
        "le" | "leq" | "leqslant" => "≤",
        "ge" | "geq" | "geqslant" => "≥",
        "ne" | "neq" => "≠",
        "approx" => "≈",
        "equiv" => "≡",
        "sim" => "∼",
        "simeq" => "≃",
        "cong" => "≅",
        "propto" => "∝",
        "ll" => "≪",
        "gg" => "≫",
        "mid" => " | ",
        "nmid" => " ∤ ",
        "parallel" => "∥",
        "perp" => "⊥",
        // Binary operators
        "times" => "×",
        "cdot" => "·",
        "div" => "÷",
        "pm" => "±",
        "mp" => "∓",
        "oplus" => "⊕",
        "otimes" => "⊗",
        "circ" => "∘",
        "bullet" => "•",
        "star" => "⋆",
        "ast" => "∗",
        "land" | "wedge" => "∧",
        "lor" | "vee" => "∨",
        "neg" | "lnot" => "¬",
        // Arrows
        "to" | "rightarrow" => "→",
        "leftarrow" | "gets" => "←",
        "leftrightarrow" => "↔",
        "Rightarrow" | "implies" => "⇒",
        "Leftarrow" => "⇐",
        "Leftrightarrow" | "iff" => "⇔",
        "mapsto" => "↦",
        "uparrow" => "↑",
        "downarrow" => "↓",
        // Set theory & logic
        "in" => "∈",
        "notin" => "∉",
        "ni" => "∋",
        "subset" => "⊂",
        "subseteq" => "⊆",
        "supset" => "⊃",
        "supseteq" => "⊇",
        "cup" => "∪",
        "cap" => "∩",
        "setminus" => "∖",
        "emptyset" | "varnothing" => "∅",
        "forall" => "∀",
        "exists" => "∃",
        "nexists" => "∄",
        "therefore" => "∴",
        "because" => "∵",
        "vdash" => "⊢",
        "models" => "⊨",
        // Big operators & calculus
        "sum" => "∑",
        "prod" => "∏",
        "coprod" => "∐",
        "int" => "∫",
        "iint" => "∬",
        "iiint" => "∭",
        "oint" => "∮",
        "bigcup" => "⋃",
        "bigcap" => "⋂",
        "bigoplus" => "⨁",
        "bigotimes" => "⨂",
        "partial" => "∂",
        "nabla" => "∇",
        "infty" => "∞",
        "aleph" => "ℵ",
        "hbar" => "ℏ",
        "ell" => "ℓ",
        "Re" => "ℜ",
        "Im" => "ℑ",
        "wp" => "℘",
        "angle" => "∠",
        "degree" => "°",
        "prime" => "′",
        // Dots & delimiters
        "dots" | "ldots" => "…",
        "cdots" => "⋯",
        "vdots" => "⋮",
        "ddots" => "⋱",
        "lfloor" => "⌊",
        "rfloor" => "⌋",
        "lceil" => "⌈",
        "rceil" => "⌉",
        "langle" => "⟨",
        "rangle" => "⟩",
        "lvert" | "rvert" | "vert" => "|",
        "lVert" | "rVert" | "Vert" => "‖",
        // Standard named functions
        "sin" => "sin",
        "cos" => "cos",
        "tan" => "tan",
        "cot" => "cot",
        "sec" => "sec",
        "csc" => "csc",
        "arcsin" => "arcsin",
        "arccos" => "arccos",
        "arctan" => "arctan",
        "sinh" => "sinh",
        "cosh" => "cosh",
        "tanh" => "tanh",
        "log" => "log",
        "ln" => "ln",
        "exp" => "exp",
        "lim" => "lim",
        "limsup" => "lim sup",
        "liminf" => "lim inf",
        "max" => "max",
        "min" => "min",
        "sup" => "sup",
        "inf" => "inf",
        "gcd" => "gcd",
        "lcm" => "lcm",
        "det" => "det",
        "dim" => "dim",
        "ker" => "ker",
        "arg" => "arg",
        "deg" => "deg",
        "Pr" => "Pr",
        "mod" => "mod",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_fractions_roots_scripts_greek_blackboard_and_environments() {
        assert_eq!(render_tex_inline(r"\frac{a+b}{c}"), "(a+b)/c");
        assert_eq!(render_tex_inline(r"\frac{1}{2}"), "1/2");
        assert_eq!(render_tex_inline(r"\binom{n}{k}"), "C(n, k)");
        assert_eq!(render_tex_inline(r"\sqrt{x^2 + 1}"), "√(x² + 1)");
        assert_eq!(render_tex_inline(r"\sqrt[3]{8}"), "³√8");
        assert_eq!(render_tex_inline(r"2^{10} \le 10^9 + 7"), "2¹⁰ ≤ 10⁹ + 7");
        assert_eq!(
            render_tex_inline(r"a_i \equiv b_i \pmod{m}"),
            "aᵢ ≡ bᵢ (mod m)"
        );
        assert_eq!(
            render_tex_inline(r"\forall x \in \mathbb{R}, \alpha + \beta \ne \infty"),
            "∀ x ∈ ℝ, α + β ≠ ∞"
        );

        let cases =
            render_tex_display(r"\begin{cases} 1 & n = 0 \\ n \cdot (n-1)! & n > 0 \end{cases}");
        assert!(cases.contains("⎧ 1, n = 0"));
        assert!(cases.contains("⎩ n · (n-1)!, n > 0"));

        let mat = render_tex_display(r"\begin{pmatrix} 1 & 2 \\ 3 & 4 \end{pmatrix}");
        assert!(mat.contains("( 1 2 )"));
        assert!(mat.contains("( 3 4 )"));
    }

    #[test]
    fn splits_delimiters_and_protects_currency_strings() {
        let currency = split_math_segments("Ticket costs $5 and $10 today.");
        assert_eq!(
            currency,
            vec![MathSegment::Text(
                "Ticket costs $5 and $10 today.".to_string()
            )]
        );

        use MathSegment::{Display, Inline};
        let has_inline = |segs: &[MathSegment], want: &str| {
            segs.iter()
                .any(|s| matches!(s, Inline { rendered, .. } if rendered == want))
        };
        let has_display = |segs: &[MathSegment], want: &str| {
            segs.iter()
                .any(|s| matches!(s, Display { rendered, .. } if rendered == want))
        };

        let mixed = split_math_segments(
            r"Given $x^2 + y^2 = r^2$ and \(\alpha \le \beta\), we get $$E = mc^2$$.",
        );
        assert!(has_inline(&mixed, "x² + y² = r²"));
        assert!(has_inline(&mixed, "α ≤ β"));
        assert!(has_display(&mixed, "E = mc²"));

        let cf = split_math_segments(r"Compute $$$1 \le n \le 10^5$$$ now.");
        assert!(has_inline(&cf, "1 ≤ n ≤ 10⁵"));
    }

    #[test]
    fn renders_mathml_with_and_without_tex_annotation() {
        let with_ann = scraper::Html::parse_fragment(
            r#"<math><semantics><mfrac><mi>a</mi><mi>b</mi></mfrac><annotation encoding="application/x-tex">\frac{1}{n^2}</annotation></semantics></math>"#,
        );
        let sel = Selector::parse("math").unwrap();
        let el = with_ann.select(&sel).next().unwrap();
        assert_eq!(render_mathml(el, false), "1/n²");

        let pure_mml = scraper::Html::parse_fragment(
            r#"<math><msup><mi>x</mi><mn>2</mn></msup><mo>+</mo><msqrt><mi>y</mi></msqrt></math>"#,
        );
        let el2 = pure_mml.select(&sel).next().unwrap();
        assert_eq!(render_mathml(el2, false), "x² + √y");
    }
}
