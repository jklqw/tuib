use ratatui::style::Style;
use unicode_width::UnicodeWidthStr;

use crate::layout::{LinkSpan, VirtualLine, VirtualSpan};

/// Returns `true` if `ch` is a strong right-to-left character (Arabic, Persian, Hebrew, Syriac, Thaana).
pub fn is_rtl_char(ch: char) -> bool {
    let cp = ch as u32;
    matches!(
        cp,
        0x0590..=0x05FF
            | 0x0600..=0x06FF
            | 0x0750..=0x077F
            | 0x08A0..=0x08FF
            | 0xFB50..=0xFDFF
            | 0xFE70..=0xFEFF
    )
}

/// Returns `true` if `text` contains any right-to-left character.
pub fn contains_rtl(text: &str) -> bool {
    text.chars().any(is_rtl_char)
}

/// Determines whether a line is RTL-dominant based on its first strong directional character.
pub fn is_rtl_dominant(text: &str) -> bool {
    for ch in text.chars() {
        if is_rtl_char(ch) {
            return true;
        }
        if ch.is_ascii_alphabetic() || matches!(ch as u32, 0x00C0..=0x024F | 0x0370..=0x052F) {
            return false;
        }
    }
    false
}

/// Shapes Arabic & Persian characters into their contextual Unicode Presentation Forms-B
/// (isolated, initial, medial, final) plus standard Lam-Alef ligatures (`لا`, `لأ`, `لإ`, `لآ`).
/// Preserves non-Arabic text, ZWNJ (`\u{200C}`) breaks, and diacritics cleanly.
pub fn shape_arabic_persian(input: &str) -> String {
    if !contains_rtl(input) {
        return input.to_string();
    }

    let chars: Vec<char> = input.chars().collect();
    let len = chars.len();
    let mut out = String::with_capacity(input.len() + 8);
    let mut i = 0usize;

    while i < len {
        let ch = chars[i];
        // ZWNJ acts as a join-breaker and is stripped after shaping so terminals don't render tofu.
        if ch == '\u{200C}' || ch == '\u{200D}' {
            i += 1;
            continue;
        }

        if let Some(forms) = arabic_forms(ch) {
            let prev_connects = prev_base_connects_left(&chars, i);

            // Check Lam-Alef ligature (`ل` + optional diacritics + `ا`/`أ`/`إ`/`آ`)
            if ch == '\u{0644}'
                && let Some((alef_idx, lig_isolated, lig_final)) = find_lam_alef_ligature(&chars, i)
            {
                let lig = if prev_connects {
                    lig_final
                } else {
                    lig_isolated
                };
                out.push(lig);
                // Preserve any diacritics between Lam and Alef
                for &d in &chars[(i + 1)..alef_idx] {
                    out.push(d);
                }
                i = alef_idx + 1;
                continue;
            }

            let next_connects = forms.connects_left && next_base_connects_right(&chars, i);
            let shaped = match (prev_connects, next_connects) {
                (false, false) => forms.isolated,
                (false, true) => forms.initial.unwrap_or(forms.isolated),
                (true, false) => forms.r#final,
                (true, true) => forms.medial.unwrap_or(forms.r#final),
            };
            out.push(shaped);
        } else {
            out.push(ch);
        }

        i += 1;
    }

    out
}

fn find_lam_alef_ligature(chars: &[char], lam_idx: usize) -> Option<(usize, char, char)> {
    let mut j = lam_idx + 1;
    while j < chars.len() && is_arabic_diacritic(chars[j]) {
        j += 1;
    }
    if j >= chars.len() {
        return None;
    }
    let (iso, fin) = match chars[j] {
        '\u{0622}' => ('\u{FEF5}', '\u{FEF6}'), // لآ
        '\u{0623}' => ('\u{FEF7}', '\u{FEF8}'), // لأ
        '\u{0625}' => ('\u{FEF9}', '\u{FEFA}'), // لإ
        '\u{0627}' => ('\u{FEFB}', '\u{FEFC}'), // لا
        _ => return None,
    };
    Some((j, iso, fin))
}

fn prev_base_connects_left(chars: &[char], idx: usize) -> bool {
    let mut j = idx;
    while j > 0 {
        j -= 1;
        let c = chars[j];
        if is_arabic_diacritic(c) {
            continue;
        }
        if c == '\u{200D}' {
            return true;
        }
        if c == '\u{200C}' {
            return false;
        }
        return arabic_forms(c).is_some_and(|f| f.connects_left);
    }
    false
}

fn next_base_connects_right(chars: &[char], idx: usize) -> bool {
    let mut j = idx + 1;
    while j < chars.len() {
        let c = chars[j];
        if is_arabic_diacritic(c) {
            j += 1;
            continue;
        }
        if c == '\u{200D}' {
            return true;
        }
        if c == '\u{200C}' {
            return false;
        }
        return arabic_forms(c).is_some();
    }
    false
}

fn is_arabic_diacritic(ch: char) -> bool {
    matches!(
        ch as u32,
        0x0610..=0x061A | 0x064B..=0x065F | 0x0670 | 0x06D6..=0x06ED
    )
}

#[derive(Clone, Copy)]
struct ArabicForms {
    isolated: char,
    r#final: char,
    initial: Option<char>,
    medial: Option<char>,
    connects_left: bool,
}

fn dual(iso: char, fin: char, init: char, med: char) -> ArabicForms {
    ArabicForms {
        isolated: iso,
        r#final: fin,
        initial: Some(init),
        medial: Some(med),
        connects_left: true,
    }
}

fn right_only(iso: char, fin: char) -> ArabicForms {
    ArabicForms {
        isolated: iso,
        r#final: fin,
        initial: None,
        medial: None,
        connects_left: false,
    }
}

fn arabic_forms(ch: char) -> Option<ArabicForms> {
    Some(match ch {
        // Hamza & Alef family (right-joining)
        '\u{0622}' => right_only('\u{FE81}', '\u{FE82}'), // آ
        '\u{0623}' => right_only('\u{FE83}', '\u{FE84}'), // أ
        '\u{0624}' => right_only('\u{FE85}', '\u{FE86}'), // ؤ
        '\u{0625}' => right_only('\u{FE87}', '\u{FE88}'), // إ
        '\u{0626}' => dual('\u{FE89}', '\u{FE8A}', '\u{FE8B}', '\u{FE8C}'), // ئ
        '\u{0627}' => right_only('\u{FE8D}', '\u{FE8E}'), // ا
        // Core Arabic letters
        '\u{0628}' => dual('\u{FE8F}', '\u{FE90}', '\u{FE91}', '\u{FE92}'), // ب
        '\u{0629}' => right_only('\u{FE93}', '\u{FE94}'),                   // ة
        '\u{062A}' => dual('\u{FE95}', '\u{FE96}', '\u{FE97}', '\u{FE98}'), // ت
        '\u{062B}' => dual('\u{FE99}', '\u{FE9A}', '\u{FE9B}', '\u{FE9C}'), // ث
        '\u{062C}' => dual('\u{FE9D}', '\u{FE9E}', '\u{FE9F}', '\u{FEA0}'), // ج
        '\u{062D}' => dual('\u{FEA1}', '\u{FEA2}', '\u{FEA3}', '\u{FEA4}'), // ح
        '\u{062E}' => dual('\u{FEA5}', '\u{FEA6}', '\u{FEA7}', '\u{FEA8}'), // خ
        '\u{062F}' => right_only('\u{FEA9}', '\u{FEAA}'),                   // د
        '\u{0630}' => right_only('\u{FEAB}', '\u{FEAC}'),                   // ذ
        '\u{0631}' => right_only('\u{FEAD}', '\u{FEAE}'),                   // ر
        '\u{0632}' => right_only('\u{FEAF}', '\u{FEB0}'),                   // ز
        '\u{0633}' => dual('\u{FEB1}', '\u{FEB2}', '\u{FEB3}', '\u{FEB4}'), // س
        '\u{0634}' => dual('\u{FEB5}', '\u{FEB6}', '\u{FEB7}', '\u{FEB8}'), // ش
        '\u{0635}' => dual('\u{FEB9}', '\u{FEBA}', '\u{FEBB}', '\u{FEBC}'), // ص
        '\u{0636}' => dual('\u{FEBD}', '\u{FEBE}', '\u{FEBF}', '\u{FEC0}'), // ض
        '\u{0637}' => dual('\u{FEC1}', '\u{FEC2}', '\u{FEC3}', '\u{FEC4}'), // ط
        '\u{0638}' => dual('\u{FEC5}', '\u{FEC6}', '\u{FEC7}', '\u{FEC8}'), // ظ
        '\u{0639}' => dual('\u{FEC9}', '\u{FECA}', '\u{FECB}', '\u{FECC}'), // ع
        '\u{063A}' => dual('\u{FECD}', '\u{FECE}', '\u{FECF}', '\u{FED0}'), // غ
        '\u{0640}' => dual('\u{0640}', '\u{0640}', '\u{0640}', '\u{0640}'), // tatweel ـ
        '\u{0641}' => dual('\u{FED1}', '\u{FED2}', '\u{FED3}', '\u{FED4}'), // ف
        '\u{0642}' => dual('\u{FED5}', '\u{FED6}', '\u{FED7}', '\u{FED8}'), // ق
        '\u{0643}' => dual('\u{FED9}', '\u{FEDA}', '\u{FEDB}', '\u{FEDC}'), // ك
        '\u{0644}' => dual('\u{FEDD}', '\u{FEDE}', '\u{FEDF}', '\u{FEE0}'), // ل
        '\u{0645}' => dual('\u{FEE1}', '\u{FEE2}', '\u{FEE3}', '\u{FEE4}'), // م
        '\u{0646}' => dual('\u{FEE5}', '\u{FEE6}', '\u{FEE7}', '\u{FEE8}'), // ن
        '\u{0647}' => dual('\u{FEE9}', '\u{FEEA}', '\u{FEEB}', '\u{FEEC}'), // ه
        '\u{0648}' => right_only('\u{FEED}', '\u{FEEE}'),                   // و
        '\u{0649}' => right_only('\u{FEEF}', '\u{FEF0}'),                   // ى
        '\u{064A}' => dual('\u{FEF1}', '\u{FEF2}', '\u{FEF3}', '\u{FEF4}'), // ي
        // Persian / extended letters
        '\u{067E}' => dual('\u{FB56}', '\u{FB57}', '\u{FB58}', '\u{FB59}'), // پ
        '\u{0686}' => dual('\u{FB7A}', '\u{FB7B}', '\u{FB7C}', '\u{FB7D}'), // چ
        '\u{0698}' => right_only('\u{FB8A}', '\u{FB8B}'),                   // ژ
        '\u{06A9}' => dual('\u{FB8E}', '\u{FB8F}', '\u{FB90}', '\u{FB91}'), // ک
        '\u{06AF}' => dual('\u{FB92}', '\u{FB93}', '\u{FB94}', '\u{FB95}'), // گ
        '\u{06CC}' => dual('\u{FBFC}', '\u{FBFD}', '\u{FBFE}', '\u{FBFF}'), // ی
        '\u{06C0}' => right_only('\u{FBA4}', '\u{FBA5}'),                   // ۀ
        _ => return None,
    })
}

fn mirror_bracket(ch: char) -> char {
    match ch {
        '(' => ')',
        ')' => '(',
        '[' => ']',
        ']' => '[',
        '{' => '}',
        '}' => '{',
        '<' => '>',
        '>' => '<',
        '«' => '»',
        '»' => '«',
        '‹' => '›',
        '›' => '‹',
        _ => ch,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RunDir {
    Rtl,
    Ltr,
}

fn char_dir(ch: char) -> Option<RunDir> {
    if is_rtl_char(ch) {
        Some(RunDir::Rtl)
    } else if ch.is_ascii_alphanumeric()
        || matches!(
            ch as u32,
            0x00C0..=0x024F | 0x0370..=0x052F | 0x0660..=0x0669 | 0x06F0..=0x06F9
        )
    {
        Some(RunDir::Ltr)
    } else {
        None
    }
}

struct VisualChunk {
    text: String,
    style: Style,
    link_id: Option<usize>,
    dir: RunDir,
}

/// Applies Arabic/Persian contextual shaping and visual BiDi reordering to `lines`,
/// updating `links` column coordinates so clicking and hint badges align with reordered RTL text.
/// Zero-cost no-op for lines without RTL characters.
pub fn apply_bidi_to_layout(lines: &mut [VirtualLine], links: &mut Vec<LinkSpan>, width: usize) {
    let mut touched_rows: Vec<usize> = Vec::new();
    let mut rebuilt_links: Vec<LinkSpan> = Vec::new();

    for (row_idx, vline) in lines.iter_mut().enumerate() {
        if vline.scrollable_x {
            continue;
        }
        let plain = vline.plain_text();
        if !contains_rtl(&plain) {
            continue;
        }
        touched_rows.push(row_idx);

        let rtl_line = is_rtl_dominant(&plain);
        let default_dir = if rtl_line { RunDir::Rtl } else { RunDir::Ltr };
        let mut chunks: Vec<VisualChunk> = Vec::new();

        for span in &vline.spans {
            let shaped = shape_arabic_persian(&span.text);
            split_directional_chunks(&shaped, span.style, span.link_id, default_dir, &mut chunks);
        }

        // Visually reorder chunks for RTL-dominant lines; within any RTL chunk reverse character order.
        if rtl_line {
            chunks.reverse();
        }
        for chunk in &mut chunks {
            if chunk.dir == RunDir::Rtl {
                chunk.text = chunk.text.chars().rev().map(mirror_bracket).collect();
            }
        }

        let content_width: usize = chunks
            .iter()
            .map(|c| UnicodeWidthStr::width(c.text.as_str()))
            .sum();

        let mut new_line = VirtualLine::empty();
        if rtl_line && width > content_width {
            let pad = " ".repeat(width - content_width);
            new_line.push_span(VirtualSpan::new(pad, Style::default(), None));
        }

        for chunk in chunks {
            let col_start = new_line.width;
            let link_id = chunk.link_id;
            new_line.push_span(VirtualSpan::new(chunk.text, chunk.style, link_id));
            let col_end = new_line.width;
            if let Some(lid) = link_id
                && col_start < col_end
            {
                rebuilt_links.push(LinkSpan {
                    link_id: lid,
                    row: row_idx,
                    col_start,
                    col_end,
                });
            }
        }

        *vline = new_line;
    }

    if !touched_rows.is_empty() {
        links.retain(|l| !touched_rows.contains(&l.row));
        links.extend(rebuilt_links);
        links.sort_by_key(|l| (l.row, l.col_start));
    }
}

fn split_directional_chunks(
    text: &str,
    style: Style,
    link_id: Option<usize>,
    default_dir: RunDir,
    out: &mut Vec<VisualChunk>,
) {
    let mut current = String::new();
    let mut current_dir = default_dir;
    let mut has_strong = false;

    for ch in text.chars() {
        match char_dir(ch) {
            Some(dir) if has_strong && dir != current_dir => {
                // Keep trailing whitespace attached to the outer line direction on transitions.
                let trailing_ws_len = current
                    .chars()
                    .rev()
                    .take_while(|c| c.is_whitespace())
                    .map(char::len_utf8)
                    .sum::<usize>();
                let split_at = current.len().saturating_sub(trailing_ws_len);
                let ws_tail = current[split_at..].to_string();
                current.truncate(split_at);
                if !current.is_empty() {
                    out.push(VisualChunk {
                        text: std::mem::take(&mut current),
                        style,
                        link_id,
                        dir: current_dir,
                    });
                }
                if !ws_tail.is_empty() {
                    out.push(VisualChunk {
                        text: ws_tail,
                        style,
                        link_id,
                        dir: default_dir,
                    });
                }
                current_dir = dir;
                current.push(ch);
            }
            Some(dir) => {
                current_dir = dir;
                has_strong = true;
                current.push(ch);
            }
            None => {
                current.push(ch);
            }
        }
    }

    if !current.is_empty() {
        out.push(VisualChunk {
            text: current,
            style,
            link_id,
            dir: if has_strong { current_dir } else { default_dir },
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shapes_persian_and_arabic_contextual_forms_and_lam_alef() {
        let shaped = shape_arabic_persian("سلام");
        // س (init) + ل+ا (ligature final) + م (isolated)
        assert_eq!(shaped, "\u{FEB3}\u{FEFC}\u{FEE1}");

        // Persian letters پ چ ژ گ ک ی
        let persian = shape_arabic_persian("پژوهشگر");
        assert!(!persian.contains('\u{067E}')); // shaped into presentation form
        assert!(!persian.contains('\u{06AF}'));

        // ZWNJ breaks joining between می and شود
        let zwnj = shape_arabic_persian("می\u{200C}شود");
        assert!(!zwnj.contains('\u{200C}'));
        assert!(zwnj.contains('\u{FBFD}')); // final ی (disconnected from ش)
    }

    #[test]
    fn reorders_rtl_line_preserving_embedded_ltr_numbers_and_updates_link_spans() {
        let mut vline = VirtualLine::empty();
        vline.push_span(VirtualSpan::new("مسئله ", Style::default(), None));
        vline.push_span(VirtualSpan::new("1900A", Style::default(), Some(0)));
        let mut lines = vec![vline];
        let mut links = vec![LinkSpan {
            link_id: 0,
            row: 0,
            col_start: 6,
            col_end: 11,
        }];

        apply_bidi_to_layout(&mut lines, &mut links, 30);
        let text = lines[0].plain_text();
        // Embedded LTR `1900A` stays left-to-right (not `A0091`) and line is right-aligned.
        assert!(text.contains("1900A"));
        assert!(!text.contains("A0091"));
        assert!(text.starts_with(' '));
        // LinkSpan column matches exact visual position of `1900A`.
        assert_eq!(links.len(), 1);
        let link_col = links[0].col_start;
        assert!(text.chars().skip(link_col).take(5).collect::<String>() == "1900A");
    }
}
