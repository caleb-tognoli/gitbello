//! A line as a view shows it: its text with tabs as spaces, and the part of
//! a very long one that is on screen (docs/DIFF_VIEW.md, Long lines).

use std::borrow::Cow;
use std::ops::Range;

use super::{strip_bom, TAB_WIDTH};

/// Lines up to this many columns wide go to the UI whole, whatever columns
/// it asked for.
pub const WHOLE_COLUMNS: usize = 2000;

/// Characters [`cut_text`] keeps.
pub const CUT_CHARS: usize = 2000;

/// The columns of a line that a view asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShownPart {
    pub text: String,
    /// The columns `text` is, clamped to the line.
    pub columns: Range<usize>,
    /// The whole line's width in columns.
    pub width: usize,
}

impl ShownPart {
    pub fn is_whole(&self) -> bool {
        self.columns.start == 0 && self.columns.end == self.width
    }
}

/// Line text prepared for display: lossy UTF-8, one trailing `\r` and a
/// leading byte order mark ([`strip_bom`]) dropped, tabs expanded to
/// [`TAB_WIDTH`] stops. A character is a column.
pub fn shown(bytes: &[u8]) -> Cow<'_, str> {
    let text = String::from_utf8_lossy(strip_bom(bytes.strip_suffix(b"\r").unwrap_or(bytes)));
    if !text.contains('\t') {
        return text;
    }
    let mut out = String::with_capacity(text.len() + 16);
    let mut column = 0;
    for (i, piece) in text.split('\t').enumerate() {
        if i > 0 {
            let spaces = TAB_WIDTH - column % TAB_WIDTH;
            out.extend(std::iter::repeat_n(' ', spaces));
            column += spaces;
        }
        out.push_str(piece);
        column += piece.chars().count();
    }
    Cow::Owned(out)
}

/// [`shown`], owned.
pub fn display_text(bytes: &[u8]) -> String {
    shown(bytes).into_owned()
}

/// [`display_text`] for a place that doesn't scroll sideways: at most
/// [`CUT_CHARS`] characters, then `…`.
pub fn cut_text(bytes: &[u8]) -> String {
    let text = shown(bytes);
    match text.char_indices().nth(CUT_CHARS) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.into_owned(),
    }
}

/// Columns `columns` of a shown line ([`shown`]); one up to
/// [`WHOLE_COLUMNS`] wide goes whole.
pub fn part_of(shown: &str, columns: &Range<usize>) -> ShownPart {
    let width = chars_in(shown);
    if width <= WHOLE_COLUMNS {
        return ShownPart {
            text: shown.to_owned(),
            columns: 0..width,
            width,
        };
    }
    let start = columns.start.min(width);
    let end = columns.end.clamp(start, width);
    let text = if width == shown.len() {
        &shown[start..end]
    } else {
        let mut at = shown.char_indices().map(|(i, _)| i).skip(start);
        let from = at.next().unwrap_or(shown.len());
        let to = match end - start {
            0 => from,
            n => at.nth(n - 1).unwrap_or(shown.len()),
        };
        &shown[from..to]
    };
    ShownPart {
        text: text.to_owned(),
        columns: start..end,
        width,
    }
}

/// How many characters `text` has: its bytes when it is ASCII.
pub(crate) fn chars_in(text: &str) -> usize {
    if text.is_ascii() {
        text.len()
    } else {
        text.chars().count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_text_expands_tabs_and_keeps_long_lines() {
        assert_eq!(display_text(b"a\tb\t\tc"), "a   b       c");
        assert_eq!(display_text("è\tb".as_bytes()), "è   b");
        assert_eq!(display_text(b"\t"), "    ");
        assert_eq!(display_text(&[0xff, b'x']), "\u{fffd}x");
        assert_eq!(display_text(b"\xEF\xBB\xBFa\tb\r"), "a   b");
        let long = vec![b'x'; CUT_CHARS + 10];
        assert_eq!(display_text(&long).len(), CUT_CHARS + 10);
        let cut = cut_text(&long);
        assert_eq!(cut.chars().count(), CUT_CHARS + 1);
        assert!(cut.ends_with('…'));
        assert_eq!(cut_text(&long[..CUT_CHARS]).len(), CUT_CHARS);
    }

    #[test]
    fn a_line_up_to_the_limit_goes_whole() {
        let line = "x".repeat(WHOLE_COLUMNS);
        let part = part_of(&line, &(50..60));
        assert!(part.is_whole());
        assert_eq!(part.width, WHOLE_COLUMNS);
        assert_eq!(part.text, line);
        assert_eq!(part_of("", &(0..10)).columns, 0..0);
    }

    #[test]
    fn a_longer_line_gives_the_columns_asked_for() {
        // Every character tells its column, a tab before and after the cut.
        let raw = format!(
            "\u{feff}a\t{}\tè{}\r",
            "0123456789".repeat(300),
            "é".repeat(20)
        );
        let text = shown(raw.as_bytes());
        // `a` and its tab to column 4, 3,000 digits, a tab of 4, è and 20 é.
        assert_eq!(chars_in(&text), 4 + 3000 + 4 + 21);
        let part = part_of(&text, &(2500..2510));
        assert_eq!(
            (part.text.as_str(), part.columns.clone()),
            ("6789012345", 2500..2510)
        );
        assert!(!part.is_whole());
        // From inside the tab's columns: the spaces left of it.
        let part = part_of(&text, &(3006..3010));
        assert_eq!(part.text, "  èé");
        // Past the end: what is left, then nothing.
        let part = part_of(&text, &(3020..9000));
        assert_eq!(
            (part.text.as_str(), part.columns),
            ("éééééééé\u{e9}", 3020..3029)
        );
        let part = part_of(&text, &(9000..9100));
        assert_eq!((part.text.as_str(), part.columns), ("", 3029..3029));
        // ASCII alone is cut by bytes: the same columns.
        let ascii = "0123456789".repeat(300);
        assert_eq!(part_of(&ascii, &(2995..5000)).text, "56789");
        assert_eq!(part_of(&ascii, &(10..10)).text, "");
    }
}
