/// Strips ANSI CSI/OSC escape sequences and C0/C1 control characters from
/// untrusted web text so remote content can never manipulate terminal state.
pub fn sanitize_terminal_text(input: &str) -> String {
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
                _ => {}
            }
            continue;
        }

        match ch {
            '\n' => out.push('\n'),
            '\t' => out.push(' '),
            c if !c.is_control() => out.push(c),
            _ => {}
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::sanitize_terminal_text;

    #[test]
    fn strips_csi_and_osc_sequences() {
        let dirty = "hello \x1b[31mred\x1b[0m \x1b]0;pwned title\x07world\x07!";
        assert_eq!(sanitize_terminal_text(dirty), "hello red world!");
    }

    #[test]
    fn preserves_newlines_and_normalizes_tabs() {
        assert_eq!(sanitize_terminal_text("a\tb\nc"), "a b\nc");
    }
}
