//! Merging two versions of a text made from the same base, line by line:
//! undoing a discard over later edits keeps both when they touched different
//! lines.

use crate::draft::xdiff::{self, Change};

/// Whether two changes of the same base can't both be made: they share a
/// line, or one only adds lines right where the other starts or ends (which
/// comes first is anyone's guess).
fn clash(a: &Change, b: &Change) -> bool {
    let (a_end, b_end) = (a.old + a.old_count, b.old + b.old_count);
    if a.old_count == 0 || b.old_count == 0 {
        a.old <= b_end && b.old <= a_end
    } else {
        a.old < b_end && b.old < a_end
    }
}

/// `base` with the changes of both `ours` and `theirs`, or `None` when they
/// clash. A change both made counts once.
pub fn merge(base: &[u8], ours: &[u8], theirs: &[u8]) -> Option<Vec<u8>> {
    let (base, ours, theirs) = (
        xdiff::records(base),
        xdiff::records(ours),
        xdiff::records(theirs),
    );
    let options = xdiff::Options::default();
    let mine = xdiff::changes(&base, &ours, &options);
    let other = xdiff::changes(&base, &theirs, &options);
    let new_lines = |change: &Change, of: &[&[u8]]| -> Vec<u8> {
        of[change.new..change.new + change.new_count].concat()
    };
    let mut edits: Vec<(Change, Vec<u8>)> = Vec::with_capacity(mine.len() + other.len());
    let mut from = 0;
    for change in &other {
        let lines = new_lines(change, &theirs);
        // Both lists are in order: what ends before this one clashes with
        // none of the later ones either.
        while from < mine.len() && mine[from].old + mine[from].old_count < change.old {
            from += 1;
        }
        let mut same = false;
        for own in &mine[from..] {
            if own.old > change.old + change.old_count {
                break;
            }
            if own.old == change.old
                && own.old_count == change.old_count
                && new_lines(own, &ours) == lines
            {
                same = true;
            } else if clash(own, change) {
                return None;
            }
        }
        if !same {
            edits.push((*change, lines));
        }
    }
    edits.extend(mine.iter().map(|c| (*c, new_lines(c, &ours))));
    edits.sort_by_key(|(change, _)| change.old);
    let mut out = Vec::new();
    let mut at = 0;
    for (change, lines) in edits {
        out.extend(base[at..change.old].concat());
        out.extend(lines);
        at = change.old + change.old_count;
    }
    out.extend(base[at..].concat());
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::merge;

    fn merged(base: &str, ours: &str, theirs: &str) -> Option<String> {
        merge(base.as_bytes(), ours.as_bytes(), theirs.as_bytes())
            .map(|b| String::from_utf8(b).expect("text"))
    }

    #[test]
    fn keeps_both_sides_on_different_lines() {
        let base = "a\nb\nc\nd\ne\n";
        let cases = [
            // An edit and a line added elsewhere.
            ("a\nb\nc\nd\nE\n", "a\nB\nc\nd\ne\n", "a\nB\nc\nd\nE\n"),
            ("new\na\nb\nc\nd\ne\n", "a\nb\nc\ne\n", "new\na\nb\nc\ne\n"),
            // Edited lines next to each other.
            ("a\nb\nC\nd\ne\n", "a\nB\nc\nd\ne\n", "a\nB\nC\nd\ne\n"),
            // The same change on both sides, beside one of each.
            ("A\nb\nX\nd\ne\n", "a\nb\nX\nd\nE\n", "A\nb\nX\nd\nE\n"),
            // Only one side changed.
            (base, "a\ne\n", "a\ne\n"),
            ("a\ne\n", base, "a\ne\n"),
        ];
        for (ours, theirs, both) in cases {
            assert_eq!(merged(base, ours, theirs).as_deref(), Some(both), "{ours}");
            assert_eq!(merged(base, theirs, ours).as_deref(), Some(both), "{ours}");
        }
    }

    #[test]
    fn refuses_what_touches_the_same_lines() {
        let base = "a\nb\nc\n";
        for (ours, theirs) in [
            ("a\nX\nc\n", "a\nY\nc\n"),
            // An edit in lines the other side takes away.
            ("a\nX\nc\n", "a\n"),
            // Lines added in the same place, or right beside an edit.
            ("a\nX\nb\nc\n", "a\nY\nb\nc\n"),
            ("a\nX\nb\nc\n", "a\nB\nc\n"),
            // The last line's newline is part of it.
            ("a\nb\nc", "a\nb\nc\nd\n"),
        ] {
            assert_eq!(merged(base, ours, theirs), None, "{ours} / {theirs}");
            assert_eq!(merged(base, theirs, ours), None, "{theirs} / {ours}");
        }
    }

    #[test]
    fn merges_empty_texts() {
        assert_eq!(merged("", "", "a\n").as_deref(), Some("a\n"));
        assert_eq!(merged("", "b\n", "a\n"), None);
        assert_eq!(merged("a\n", "", "a\n").as_deref(), Some(""));
    }
}
