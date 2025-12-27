/// Strips ANSI CSI/OSC escape sequences and C0/C1 control characters from
/// untrusted web text so remote content can never manipulate terminal state.
/// Preserves `\n` (for preformatted blocks) and normalizes `\t` to spaces.
pub fn sanitize_terminal_text(input: &str) -> String {
    sanitize_impl(input, true)
}

/// Same as [`sanitize_terminal_text`], but also converts newlines into spaces
/// so inline spans can never contain raw line breaks.
pub fn sanitize_inline_text(input: &str) -> String {
    sanitize_impl(input, false)
}

fn sanitize_impl(input: &str, preserve_newlines: bool) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();

    while let Some(ch) = chars.next() {
        if ch == '\x1b' {
            match chars.peek() {
                // CSI sequence: ESC [ ... <final byte 0x40..=0x7E>
                Some('[') => {
                    chars.next();
                    for c in chars.by_ref() {
                        if ('\x40'..='\x7e').contains(&c) {
                            break;
                        }
                    }
                }
                // OSC sequence: ESC ] ... (BEL | ST)
                Some(']') => {
                    chars.next();
                    while let Some(c) = chars.next() {
                        if c == '\x07' {
                            break;
                        }
                        if c == '\x1b' && chars.peek() == Some(&'\\') {
                            chars.next();
                            break;
                        }
                    }
                }
                // Single-char escape sequence (e.g., ESC c, ESC 7, ESC 8)
                Some(_) => {
                    chars.next();
                }
                None => {}
            }
            continue;
        }

        // Handle 8-bit C1 CSI (U+009B)
        if ch == '\u{009b}' {
            for c in chars.by_ref() {
                if ('\x40'..='\x7e').contains(&c) {
                    break;
                }
            }
            continue;
        }

        match ch {
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                if preserve_newlines {
                    out.push('\n');
                } else {
                    out.push(' ');
                }
            }
            '\n' => {
                if preserve_newlines {
                    out.push('\n');
                } else {
                    out.push(' ');
                }
            }
            '\t' => out.push(' '),
            c if !c.is_control() => out.push(c),
            _ => {}
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::{sanitize_inline_text, sanitize_terminal_text};

    #[test]
    fn strips_csi_and_osc_sequences() {
        let dirty = "hello \x1b[31mred\x1b[0m \x1b]0;pwned title\x07world\x07!";
        assert_eq!(sanitize_terminal_text(dirty), "hello red world!");
    }

    #[test]
    fn strips_c1_csi_and_st_terminated_osc() {
        let dirty = "safe \u{009b}2Jtext \x1b]52;c;ZGF0YQ==\x1b\\ok";
        assert_eq!(sanitize_terminal_text(dirty), "safe text ok");
    }

    #[test]
    fn preserves_newlines_in_terminal_mode_and_normalizes_inline() {
        assert_eq!(sanitize_terminal_text("a\tb\r\nc"), "a b\nc");
        assert_eq!(sanitize_inline_text("a\tb\r\nc"), "a b c");
    }
}
