use ratatui::style::{Modifier, Style};

use crate::{layout::VirtualSpan, theme::Theme};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyntaxLang {
    Rust,
    Cpp,
    Python,
    JsTs,
    Bash,
    Toml,
    Json,
    Sql,
    Verilog,
    Diff,
    Plain,
}

impl SyntaxLang {
    pub fn from_label(lang: Option<&str>) -> Self {
        let Some(raw) = lang else {
            return Self::Plain;
        };
        let norm = raw
            .trim()
            .trim_start_matches("language-")
            .trim_start_matches("lang-")
            .to_ascii_lowercase();
        match norm.as_str() {
            "rs" | "rust" => Self::Rust,
            "c" | "h" | "cc" | "cpp" | "cxx" | "hpp" | "c++" => Self::Cpp,
            "py" | "python" | "python3" => Self::Python,
            "js" | "jsx" | "ts" | "tsx" | "javascript" | "typescript" | "mjs" => Self::JsTs,
            "sh" | "bash" | "zsh" | "shell" | "console" => Self::Bash,
            "toml" | "ini" => Self::Toml,
            "json" | "jsonc" => Self::Json,
            "sql" | "postgres" | "sqlite" => Self::Sql,
            "v" | "sv" | "svh" | "vh" | "verilog" | "systemverilog" => Self::Verilog,
            "diff" | "patch" => Self::Diff,
            _ => Self::Plain,
        }
    }
}

/// Highlights a single code line into [`VirtualSpan`]s using exclusively role-based [`Theme`] colors.
/// Automatically preserves muted line-number gutters (e.g. `" 12 | fn main()"`) emitted by GitHub blobs.
pub fn highlight_code_line(line: &str, lang: Option<&str>, theme: &Theme) -> Vec<VirtualSpan> {
    let syntax = SyntaxLang::from_label(lang);
    let mut out = Vec::new();

    if syntax == SyntaxLang::Diff {
        out.push(highlight_diff_line(line, theme));
        return out;
    }

    let code_slice = if let Some((gutter, rest)) = split_line_number_gutter(line) {
        out.push(VirtualSpan::new(
            gutter,
            Style::default().fg(theme.muted),
            None,
        ));
        rest
    } else {
        line
    };

    if syntax == SyntaxLang::Plain {
        out.push(VirtualSpan::new(
            code_slice,
            Style::default().fg(theme.code),
            None,
        ));
        return out;
    }

    tokenize_line(code_slice, syntax, theme, &mut out);
    if out.is_empty() {
        out.push(VirtualSpan::new("", Style::default().fg(theme.fg), None));
    }
    out
}

fn split_line_number_gutter(line: &str) -> Option<(&str, &str)> {
    let pipe = line.find(" | ")?;
    let left = &line[..pipe];
    let trimmed = left.trim();
    if !trimmed.is_empty() && trimmed.len() <= 6 && trimmed.chars().all(|c| c.is_ascii_digit()) {
        return Some((&line[..pipe + 3], &line[pipe + 3..]));
    }
    None
}

fn highlight_diff_line(line: &str, theme: &Theme) -> VirtualSpan {
    let style = if line.starts_with("diff --git")
        || line.starts_with("index ")
        || line.starts_with("--- ")
        || line.starts_with("+++ ")
    {
        Style::default()
            .fg(theme.warning)
            .add_modifier(Modifier::BOLD)
    } else if line.starts_with("@@") {
        Style::default()
            .fg(theme.accent)
            .add_modifier(Modifier::BOLD)
    } else if line.starts_with('+') {
        Style::default().fg(theme.success)
    } else if line.starts_with('-') {
        Style::default().fg(theme.error)
    } else {
        Style::default().fg(theme.fg)
    };
    VirtualSpan::new(line, style, None)
}

fn tokenize_line(line: &str, lang: SyntaxLang, theme: &Theme, out: &mut Vec<VirtualSpan>) {
    let kw_style = Style::default()
        .fg(theme.accent)
        .add_modifier(Modifier::BOLD);
    let type_style = Style::default().fg(theme.heading_2);
    let str_style = Style::default().fg(theme.success);
    let num_style = Style::default().fg(theme.warning);
    let comment_style = Style::default()
        .fg(theme.muted)
        .add_modifier(Modifier::ITALIC);
    let attr_style = Style::default().fg(theme.link);
    let plain_style = Style::default().fg(theme.fg);

    let bytes = line.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;

    // Leading TOML section header `[section]`
    if lang == SyntaxLang::Toml {
        let trimmed = line.trim_start();
        if trimmed.starts_with('[') && !trimmed.starts_with('#') {
            let lead = line.len() - trimmed.len();
            if lead > 0 {
                out.push(VirtualSpan::new(&line[..lead], plain_style, None));
            }
            if let Some(comment_pos) = trimmed.find('#') {
                out.push(VirtualSpan::new(&trimmed[..comment_pos], kw_style, None));
                out.push(VirtualSpan::new(
                    &trimmed[comment_pos..],
                    comment_style,
                    None,
                ));
            } else {
                out.push(VirtualSpan::new(trimmed, kw_style, None));
            }
            return;
        }
    }

    while i < len {
        let rest = &line[i..];

        // 1. Line comments (`//`, `#`, `--`)
        let is_slash_comment = matches!(
            lang,
            SyntaxLang::Rust
                | SyntaxLang::Cpp
                | SyntaxLang::JsTs
                | SyntaxLang::Verilog
                | SyntaxLang::Json
        ) && rest.starts_with("//");
        let is_hash_comment = matches!(
            lang,
            SyntaxLang::Python | SyntaxLang::Bash | SyntaxLang::Toml
        ) && bytes[i] == b'#';
        let is_sql_comment = lang == SyntaxLang::Sql && rest.starts_with("--");
        if is_slash_comment || is_hash_comment || is_sql_comment {
            out.push(VirtualSpan::new(rest, comment_style, None));
            break;
        }

        // 2. Inline block comment `/* ... */`
        if matches!(
            lang,
            SyntaxLang::Rust
                | SyntaxLang::Cpp
                | SyntaxLang::JsTs
                | SyntaxLang::Verilog
                | SyntaxLang::Sql
        ) && rest.starts_with("/*")
        {
            let end = rest.find("*/").map(|p| i + p + 2).unwrap_or(len);
            out.push(VirtualSpan::new(&line[i..end], comment_style, None));
            i = end;
            continue;
        }

        // 3. C/C++ preprocessor (`#include`, `#define`), Rust attributes (`#[...]`), Python decorators (`@...`)
        if lang == SyntaxLang::Cpp && bytes[i] == b'#' && line[..i].trim().is_empty() {
            let mut end = i + 1;
            while end < len && (bytes[end].is_ascii_alphanumeric() || bytes[end] == b'_') {
                end += 1;
            }
            out.push(VirtualSpan::new(&line[i..end], attr_style, None));
            i = end;
            continue;
        }
        if lang == SyntaxLang::Rust && (rest.starts_with("#[") || rest.starts_with("#![")) {
            let end = rest.find(']').map(|p| i + p + 1).unwrap_or(len);
            out.push(VirtualSpan::new(&line[i..end], attr_style, None));
            i = end;
            continue;
        }
        if (lang == SyntaxLang::Python || lang == SyntaxLang::JsTs)
            && bytes[i] == b'@'
            && i + 1 < len
            && bytes[i + 1].is_ascii_alphabetic()
        {
            let mut end = i + 1;
            while end < len
                && (bytes[end].is_ascii_alphanumeric() || matches!(bytes[end], b'_' | b'.'))
            {
                end += 1;
            }
            out.push(VirtualSpan::new(&line[i..end], attr_style, None));
            i = end;
            continue;
        }

        // 4. Quoted strings (`"`, `'`, `` ` ``) — skip Rust lifetimes like `'a`
        let quote = bytes[i];
        let is_string_start = quote == b'"'
            || (quote == b'`' && matches!(lang, SyntaxLang::JsTs | SyntaxLang::Bash))
            || (quote == b'\'' && !is_rust_lifetime(lang, bytes, i));
        if is_string_start {
            let mut end = i + 1;
            while end < len {
                if bytes[end] == b'\\' && end + 1 < len {
                    end += 2;
                    continue;
                }
                if bytes[end] == quote {
                    end += 1;
                    break;
                }
                end += 1;
            }
            // In JSON, keys before `:` use accent color; values use string color.
            let style = if lang == SyntaxLang::Json && line[end..].trim_start().starts_with(':') {
                attr_style
            } else {
                str_style
            };
            out.push(VirtualSpan::new(&line[i..end], style, None));
            i = end;
            continue;
        }

        // 5. Numeric literals (decimal, hex 0x.., binary 0b.., Verilog 16'hFF)
        if bytes[i].is_ascii_digit() && (i == 0 || !is_ident_continue(bytes[i - 1])) {
            let mut end = i + 1;
            while end < len
                && (bytes[end].is_ascii_alphanumeric()
                    || matches!(bytes[end], b'_' | b'.')
                    || (lang == SyntaxLang::Verilog && bytes[end] == b'\''))
            {
                end += 1;
            }
            out.push(VirtualSpan::new(&line[i..end], num_style, None));
            i = end;
            continue;
        }

        // 6. Identifiers, keywords, types, Rust macros (`foo!`), Verilog system tasks (`$display`)
        let is_dollar_ident = bytes[i] == b'$'
            && i + 1 < len
            && ((lang == SyntaxLang::Verilog && bytes[i + 1].is_ascii_alphabetic())
                || (lang == SyntaxLang::Bash && is_ident_start(bytes[i + 1])));
        if is_ident_start(bytes[i]) || is_dollar_ident {
            let mut end = i + 1;
            while end < len && is_ident_continue(bytes[end]) {
                end += 1;
            }
            let word = &line[i..end];
            if lang == SyntaxLang::Rust && end < len && bytes[end] == b'!' {
                out.push(VirtualSpan::new(&line[i..end + 1], attr_style, None));
                i = end + 1;
                continue;
            }
            let style = if word.starts_with('$') {
                attr_style
            } else if is_keyword(lang, word) {
                kw_style
            } else if is_type_name(lang, word) {
                type_style
            } else if lang == SyntaxLang::Toml && line[end..].trim_start().starts_with('=') {
                attr_style
            } else {
                plain_style
            };
            out.push(VirtualSpan::new(word, style, None));
            i = end;
            continue;
        }

        // 7. Plain punctuation / whitespace run
        let start = i;
        let ch = line[i..].chars().next().expect("valid utf-8");
        i += ch.len_utf8();
        out.push(VirtualSpan::new(&line[start..i], plain_style, None));
    }
}

fn is_rust_lifetime(lang: SyntaxLang, bytes: &[u8], i: usize) -> bool {
    if lang != SyntaxLang::Rust || i + 1 >= bytes.len() {
        return false;
    }
    // Char literal like `'a'` or `'\n'` has a closing quote within 2..4 bytes.
    if bytes[i + 1] == b'\\' {
        return false;
    }
    if i + 2 < bytes.len() && bytes[i + 2] == b'\'' {
        return false;
    }
    bytes[i + 1].is_ascii_alphabetic() || bytes[i + 1] == b'_'
}

fn is_ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_'
}

fn is_ident_continue(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn is_keyword(lang: SyntaxLang, word: &str) -> bool {
    match lang {
        SyntaxLang::Rust => matches!(
            word,
            "as" | "async"
                | "await"
                | "break"
                | "const"
                | "continue"
                | "crate"
                | "dyn"
                | "else"
                | "enum"
                | "extern"
                | "false"
                | "fn"
                | "for"
                | "if"
                | "impl"
                | "in"
                | "let"
                | "loop"
                | "match"
                | "mod"
                | "move"
                | "mut"
                | "pub"
                | "ref"
                | "return"
                | "self"
                | "Self"
                | "static"
                | "struct"
                | "super"
                | "trait"
                | "true"
                | "type"
                | "unsafe"
                | "use"
                | "where"
                | "while"
        ),
        SyntaxLang::Cpp => matches!(
            word,
            "auto"
                | "bool"
                | "break"
                | "case"
                | "catch"
                | "char"
                | "class"
                | "const"
                | "constexpr"
                | "continue"
                | "default"
                | "delete"
                | "do"
                | "double"
                | "else"
                | "enum"
                | "extern"
                | "false"
                | "float"
                | "for"
                | "if"
                | "inline"
                | "int"
                | "long"
                | "namespace"
                | "new"
                | "nullptr"
                | "operator"
                | "private"
                | "protected"
                | "public"
                | "return"
                | "short"
                | "signed"
                | "sizeof"
                | "static"
                | "struct"
                | "switch"
                | "template"
                | "this"
                | "throw"
                | "true"
                | "try"
                | "typedef"
                | "typename"
                | "unsigned"
                | "using"
                | "virtual"
                | "void"
                | "volatile"
                | "while"
        ),
        SyntaxLang::Python => matches!(
            word,
            "and"
                | "as"
                | "assert"
                | "async"
                | "await"
                | "break"
                | "class"
                | "continue"
                | "def"
                | "del"
                | "elif"
                | "else"
                | "except"
                | "False"
                | "finally"
                | "for"
                | "from"
                | "global"
                | "if"
                | "import"
                | "in"
                | "is"
                | "lambda"
                | "None"
                | "nonlocal"
                | "not"
                | "or"
                | "pass"
                | "raise"
                | "return"
                | "True"
                | "try"
                | "while"
                | "with"
                | "yield"
        ),
        SyntaxLang::JsTs => matches!(
            word,
            "as" | "async"
                | "await"
                | "break"
                | "case"
                | "catch"
                | "class"
                | "const"
                | "continue"
                | "default"
                | "delete"
                | "do"
                | "else"
                | "enum"
                | "export"
                | "extends"
                | "false"
                | "finally"
                | "for"
                | "from"
                | "function"
                | "if"
                | "implements"
                | "import"
                | "in"
                | "instanceof"
                | "interface"
                | "let"
                | "new"
                | "null"
                | "of"
                | "private"
                | "public"
                | "readonly"
                | "return"
                | "static"
                | "super"
                | "switch"
                | "this"
                | "throw"
                | "true"
                | "try"
                | "type"
                | "typeof"
                | "undefined"
                | "var"
                | "void"
                | "while"
        ),
        SyntaxLang::Bash => matches!(
            word,
            "case"
                | "do"
                | "done"
                | "elif"
                | "else"
                | "esac"
                | "export"
                | "fi"
                | "for"
                | "function"
                | "if"
                | "in"
                | "local"
                | "return"
                | "set"
                | "then"
                | "until"
                | "while"
        ),
        SyntaxLang::Toml | SyntaxLang::Json => matches!(word, "true" | "false" | "null"),
        SyntaxLang::Sql => {
            let upper = word.to_ascii_uppercase();
            matches!(
                upper.as_str(),
                "SELECT"
                    | "FROM"
                    | "WHERE"
                    | "JOIN"
                    | "LEFT"
                    | "RIGHT"
                    | "INNER"
                    | "ON"
                    | "GROUP"
                    | "BY"
                    | "ORDER"
                    | "LIMIT"
                    | "INSERT"
                    | "INTO"
                    | "VALUES"
                    | "UPDATE"
                    | "SET"
                    | "DELETE"
                    | "CREATE"
                    | "TABLE"
                    | "DROP"
                    | "ALTER"
                    | "AND"
                    | "OR"
                    | "NOT"
                    | "NULL"
                    | "AS"
                    | "DISTINCT"
                    | "HAVING"
            )
        }
        SyntaxLang::Verilog => matches!(
            word,
            "always"
                | "always_comb"
                | "always_ff"
                | "always_latch"
                | "assign"
                | "begin"
                | "case"
                | "casex"
                | "casez"
                | "default"
                | "else"
                | "end"
                | "endcase"
                | "endfunction"
                | "endmodule"
                | "enum"
                | "for"
                | "function"
                | "generate"
                | "endgenerate"
                | "if"
                | "initial"
                | "inout"
                | "input"
                | "integer"
                | "localparam"
                | "logic"
                | "module"
                | "negedge"
                | "output"
                | "parameter"
                | "posedge"
                | "reg"
                | "return"
                | "signed"
                | "struct"
                | "typedef"
                | "unsigned"
                | "wire"
        ),
        SyntaxLang::Diff | SyntaxLang::Plain => false,
    }
}

fn is_type_name(lang: SyntaxLang, word: &str) -> bool {
    match lang {
        SyntaxLang::Rust => matches!(
            word,
            "bool"
                | "char"
                | "str"
                | "u8"
                | "u16"
                | "u32"
                | "u64"
                | "u128"
                | "usize"
                | "i8"
                | "i16"
                | "i32"
                | "i64"
                | "i128"
                | "isize"
                | "f32"
                | "f64"
                | "String"
                | "Vec"
                | "Option"
                | "Result"
                | "Box"
                | "Arc"
                | "Rc"
                | "HashMap"
                | "HashSet"
                | "Path"
                | "PathBuf"
        ),
        SyntaxLang::Cpp => matches!(
            word,
            "size_t"
                | "int64_t"
                | "uint64_t"
                | "int32_t"
                | "uint32_t"
                | "string"
                | "vector"
                | "map"
                | "set"
                | "pair"
                | "queue"
                | "deque"
                | "stack"
                | "priority_queue"
        ),
        SyntaxLang::Python => matches!(
            word,
            "int" | "str" | "float" | "bool" | "list" | "dict" | "set" | "tuple" | "bytes"
        ),
        SyntaxLang::JsTs => matches!(
            word,
            "string" | "number" | "boolean" | "any" | "unknown" | "never" | "Promise" | "Array"
        ),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn highlights_rust_cpp_diff_and_github_line_gutters() {
        let theme = Theme::default();

        let rs = highlight_code_line(
            " 12 | pub fn add(a: i32) -> i32 { a + 1 } // ok",
            Some("rust"),
            &theme,
        );
        assert_eq!(rs[0].text, " 12 | ");
        assert_eq!(rs[0].style.fg, Some(theme.muted));
        assert!(
            rs.iter()
                .any(|s| s.text == "pub" && s.style.fg == Some(theme.accent))
        );
        assert!(
            rs.iter()
                .any(|s| s.text == "i32" && s.style.fg == Some(theme.heading_2))
        );
        assert!(
            rs.iter()
                .any(|s| s.text == "1" && s.style.fg == Some(theme.warning))
        );
        assert!(
            rs.iter()
                .any(|s| s.text == "// ok" && s.style.fg == Some(theme.muted))
        );

        let plus = highlight_code_line("+    let x = 42;", Some("diff"), &theme);
        assert_eq!(plus[0].style.fg, Some(theme.success));
        let minus = highlight_code_line("-    let x = 41;", Some("diff"), &theme);
        assert_eq!(minus[0].style.fg, Some(theme.error));
        let hunk = highlight_code_line("@@ -1,3 +1,4 @@", Some("diff"), &theme);
        assert_eq!(hunk[0].style.fg, Some(theme.accent));
    }

    #[test]
    fn highlights_verilog_and_python_without_panicking() {
        let theme = Theme::default();
        let sv = highlight_code_line("always_ff @(posedge clk) q <= 16'hFF;", Some("sv"), &theme);
        assert!(
            sv.iter()
                .any(|s| s.text == "always_ff" && s.style.fg == Some(theme.accent))
        );
        assert!(
            sv.iter()
                .any(|s| s.text == "16'hFF" && s.style.fg == Some(theme.warning))
        );

        let py = highlight_code_line("def fib(n: int): return \"ok\" # done", Some("py"), &theme);
        assert!(
            py.iter()
                .any(|s| s.text == "def" && s.style.fg == Some(theme.accent))
        );
        assert!(
            py.iter()
                .any(|s| s.text == "\"ok\"" && s.style.fg == Some(theme.success))
        );
    }
}
