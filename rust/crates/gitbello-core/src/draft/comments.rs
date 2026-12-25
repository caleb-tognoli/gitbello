//! Toggle comment: a language's comment markers put around lines, or taken
//! off again.

use crate::highlight::Comments;

/// A line after the toggle, and where its start changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Toggled {
    pub text: String,
    /// The byte the marker was put in or taken from.
    at: usize,
    /// Bytes put in there (negative: taken).
    delta: isize,
}

impl Toggled {
    fn same(text: &str) -> Self {
        Self::new(text.to_owned(), 0, 0)
    }

    fn new(text: String, at: usize, delta: isize) -> Self {
        Self { text, at, delta }
    }

    /// Where byte `byte` of the line went: it stays on its text.
    pub fn carry(&self, byte: usize) -> usize {
        let moved = match byte.checked_sub(self.at) {
            Some(past) => self.at + past.saturating_add_signed(self.delta),
            None => byte,
        };
        moved.min(self.text.len())
    }
}

/// `lines` commented, or uncommented when every one that isn't blank is a
/// comment. `None` when nothing changes: no comments in this language, only
/// blank lines (one alone gets a line comment), or a block that already
/// holds a comment.
pub(super) fn toggle(lines: &[&str], comments: Comments) -> Option<Vec<Toggled>> {
    match comments {
        Comments::None => None,
        Comments::Line(marker) => toggle_lines(lines, marker),
        Comments::Block(open, close) => toggle_block(lines, open, close),
    }
}

fn is_blank(line: &str) -> bool {
    line.trim().is_empty()
}

fn indent(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

/// Bytes `marker` and the space after it take at the start of `text`; `None`
/// when it doesn't start with it. A word (`REM`) has to end there.
fn marked(text: &str, marker: &str) -> Option<usize> {
    let head = text.get(..marker.len())?;
    if !head.eq_ignore_ascii_case(marker) {
        return None;
    }
    let rest = &text[marker.len()..];
    let word = marker.ends_with(|c: char| c.is_ascii_alphanumeric());
    if word && rest.starts_with(|c: char| !c.is_whitespace()) {
        return None;
    }
    Some(marker.len() + usize::from(rest.starts_with(' ')))
}

fn toggle_lines(lines: &[&str], marker: &str) -> Option<Vec<Toggled>> {
    let written: Vec<&str> = lines.iter().copied().filter(|l| !is_blank(l)).collect();
    if written.is_empty() {
        let [line] = lines else {
            return None;
        };
        let added = marker.len() + 1;
        return Some(vec![Toggled::new(
            format!("{line}{marker} "),
            line.len(),
            added as isize,
        )]);
    }
    if written
        .iter()
        .all(|l| marked(l.trim_start(), marker).is_some())
    {
        let bare = |line: &&str| {
            let at = indent(line);
            let Some(taken) = marked(&line[at..], marker) else {
                return Toggled::same(line);
            };
            let text = format!("{}{}", &line[..at], &line[at + taken..]);
            Toggled::new(text, at, -(taken as isize))
        };
        return Some(lines.iter().map(bare).collect());
    }
    // The whitespace every written line starts with.
    let shared = written
        .iter()
        .map(|l| &l[..indent(l)])
        .reduce(|a, b| {
            let same = a.char_indices().zip(b.chars());
            let end = same.take_while(|((_, x), y)| x == y).last();
            &a[..end.map_or(0, |((at, c), _)| at + c.len_utf8())]
        })
        .map_or(0, str::len);
    let comment = |line: &&str| {
        if is_blank(line) {
            return Toggled::same(line);
        }
        let text = format!("{}{marker} {}", &line[..shared], &line[shared..]);
        Toggled::new(text, shared, marker.len() as isize + 1)
    };
    Some(lines.iter().map(comment).collect())
}

fn toggle_block(lines: &[&str], open: &str, close: &str) -> Option<Vec<Toggled>> {
    let first = lines.iter().position(|l| !is_blank(l))?;
    let last = lines.iter().rposition(|l| !is_blank(l))?;
    let mut out: Vec<Toggled> = lines.iter().map(|l| Toggled::same(l)).collect();
    let body = lines[first..=last].join("\n");
    let body = body.trim();
    let inside = body
        .strip_prefix(open)
        .and_then(|rest| rest.strip_suffix(close));
    if inside.unwrap_or(body).contains(open) || inside.unwrap_or(body).contains(close) {
        return None;
    }
    if inside.is_some() {
        // The end first: its bytes stay where they are.
        let line = &mut out[last].text;
        let end = line.trim_end().len();
        let from = end - close.len();
        let from = from - usize::from(line[..from].ends_with(' '));
        line.replace_range(from..end, "");
        let line = out[first].text.clone();
        let at = indent(&line);
        let mut to = at + open.len();
        to += usize::from(line[to..].starts_with(' '));
        out[first] = Toggled::new(
            format!("{}{}", &line[..at], &line[to..]),
            at,
            -((to - at) as isize),
        );
        return Some(out);
    }
    // XML allows no `--` in a comment.
    if open == "<!--" && body.contains("--") {
        return None;
    }
    let line = &mut out[last].text;
    let end = line.trim_end().len();
    line.insert_str(end, &format!(" {close}"));
    let line = out[first].text.clone();
    let at = indent(&line);
    out[first] = Toggled::new(
        format!("{}{open} {}", &line[..at], &line[at..]),
        at,
        open.len() as isize + 1,
    );
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HTML: Comments = Comments::Block("<!--", "-->");

    fn toggled(text: &str, comments: Comments) -> Option<String> {
        let lines: Vec<&str> = text.split('\n').collect();
        let out = toggle(&lines, comments)?;
        let texts: Vec<String> = out.into_iter().map(|t| t.text).collect();
        Some(texts.join("\n"))
    }

    /// Commenting `text` gives `commented`, and doing it again takes it off.
    fn round_trip(text: &str, commented: &str, comments: Comments) {
        assert_eq!(toggled(text, comments).as_deref(), Some(commented));
        assert_eq!(toggled(commented, comments).as_deref(), Some(text));
    }

    #[test]
    fn line_comments_go_at_the_shared_indent() {
        let slashes = Comments::Line("//");
        round_trip("\ta\n\n\t\tb", "\t// a\n\n\t// \tb", slashes);
        round_trip("  a\nb", "//   a\n// b", slashes);
        // Tabs beside spaces share nothing.
        round_trip("\ta\n    b", "// \ta\n//     b", slashes);
        // One line without a comment: all of them get one.
        round_trip("// a\nb", "// // a\n// b", slashes);
        assert_eq!(toggled("//a", slashes).as_deref(), Some("a"));
        // A blank line alone, and several.
        round_trip("  ", "  // ", slashes);
        assert_eq!(toggled("\n", slashes), None);
        // A marker that is a word.
        let rem = Comments::Line("REM");
        round_trip("echo a", "REM echo a", rem);
        assert_eq!(toggled("rem a", rem).as_deref(), Some("a"));
        assert_eq!(toggled("remote", rem).as_deref(), Some("REM remote"));
        assert_eq!(toggled("é", rem).as_deref(), Some("REM é"));
        assert_eq!(toggled("a", Comments::None), None);
    }

    #[test]
    fn a_block_comment_goes_around_all_the_lines() {
        round_trip(
            "  <a>\n    b\n  </a>",
            "  <!-- <a>\n    b\n  </a> -->",
            HTML,
        );
        round_trip("\n<a>  \n", "\n<!-- <a> -->  \n", HTML);
        assert_eq!(toggled("<!--a-->", HTML).as_deref(), Some("a"));
        // What holds a comment, or part of one, stays.
        for text in [
            "a\n<!-- b -->",
            "<!-- a",
            "<!-- a --> <!-- b -->",
            "",
            "a -- b",
        ] {
            assert_eq!(toggled(text, HTML), None, "{text}");
        }
        let css = Comments::Block("/*", "*/");
        round_trip("a: b;", "/* a: b; */", css);
        assert_eq!(toggled("/*/", css), None);
    }

    #[test]
    fn a_position_stays_on_its_text() {
        let line = |text: &str, comments| toggle(&[text], comments).expect("toggled").remove(0);
        let added = line("  ab", Comments::Line("#"));
        assert_eq!([0, 2, 3, 4].map(|b| added.carry(b)), [0, 4, 5, 6]);
        let taken = line("  # ab", Comments::Line("#"));
        assert_eq!([0, 2, 3, 5, 6].map(|b| taken.carry(b)), [0, 2, 2, 3, 4]);
        let block = line("<!-- ab -->", HTML);
        assert_eq!([0, 6, 11].map(|b| block.carry(b)), [0, 1, 2]);
    }
}
