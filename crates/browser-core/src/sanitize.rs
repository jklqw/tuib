/// Strips ANSI escape sequences (CSI, OSC, DCS, APC, PM, SOS), C0/C1 control
/// characters, and Unicode BiDi spoofing overrides from untrusted web text so
/// remote content can never manipulate terminal state or spoof URLs.
/// Preserves `\n` (for preformatted blocks) and normalizes `\t` to spaces.
pub fn sanitize_terminal_text(input: &str) -> String {
    sanitize_impl(input, true)
}

/// Same as [`sanitize_terminal_text`], but also converts newlines into spaces
/// so inline spans can never contain raw line breaks.
pub fn sanitize_inline_text(input: &str) -> String {
    sanitize_impl(input, false)
}

fn is_bidi_spoof_char(ch: char) -> bool {
    matches!(
        ch,
        '\u{202a}'..='\u{202e}' // LRE, RLE, PDF, LRO, RLO
            | '\u{2066}'..='\u{2069}' // LRI, RLI, FSI, PDI
            | '\u{200e}'
            | '\u{200f}'
            | '\u{061c}'
    )
}

fn consume_st_terminated(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) {
    while let Some(c) = chars.next() {
        if c == '\x07' || c == '\u{009c}' {
            break;
        }
        if c == '\x1b' && chars.peek() == Some(&'\\') {
            chars.next();
            break;
        }
    }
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
                // OSC, DCS, SOS, PM, APC sequences: terminated by BEL or ST (ESC \)
                Some(']') | Some('P') | Some('X') | Some('^') | Some('_') => {
                    chars.next();
                    consume_st_terminated(&mut chars);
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

        // Handle 8-bit C1 DCS (0x90), SOS (0x98), OSC (0x9D), PM (0x9E), APC (0x9F)
        if matches!(
            ch,
            '\u{0090}' | '\u{0098}' | '\u{009d}' | '\u{009e}' | '\u{009f}'
        ) {
            consume_st_terminated(&mut chars);
            continue;
        }

        if is_bidi_spoof_char(ch) {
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
    fn strips_c1_csi_dcs_apc_and_st_terminated_osc() {
        let dirty =
            "safe \u{009b}2Jtext \x1b]52;c;ZGF0YQ==\x1b\\ok \x1bP+q544e\x1b\\end \x1b_G=1\x1b\\!";
        assert_eq!(sanitize_terminal_text(dirty), "safe text ok end !");
    }

    #[test]
    fn strips_bidi_spoofing_overrides() {
        let spoofed = "https://safe.example/\u{202e}gnp.exe";
        assert_eq!(
            sanitize_inline_text(spoofed),
            "https://safe.example/gnp.exe"
        );
    }

    #[test]
    fn preserves_newlines_in_terminal_mode_and_normalizes_inline() {
        assert_eq!(sanitize_terminal_text("a\tb\r\nc"), "a b\nc");
        assert_eq!(sanitize_inline_text("a\tb\r\nc"), "a b c");
    }
}
