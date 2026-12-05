//! Encodings in a diff (DIFF_VIEW.md, Encodings): a UTF-8 byte order mark
//! added or removed, and UTF-16 files, which git takes for binary (they are
//! full of NUL bytes) and which are diffed as text once decoded.
//!
//! Only files that start with a byte order mark are taken for UTF-16: a
//! file without one is never guessed at.

use std::path::Path;

use super::{FileDiff, LineKind};

/// The UTF-8 byte order mark.
pub const UTF8_BOM: &[u8] = b"\xEF\xBB\xBF";

/// How one side of a diff is encoded, as far as its first bytes say.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Encoding {
    Utf8,
    /// UTF-8 starting with a byte order mark.
    Utf8Bom,
    Utf16Le,
    Utf16Be,
}

impl Encoding {
    /// The encoding `bytes` start with: UTF-16 when they start with its
    /// byte order mark (but not UTF-32's), else UTF-8 with or without one.
    pub fn of(bytes: &[u8]) -> Self {
        if bytes.starts_with(b"\xFF\xFE") && !bytes.starts_with(b"\xFF\xFE\x00\x00") {
            Self::Utf16Le
        } else if bytes.starts_with(b"\xFE\xFF") {
            Self::Utf16Be
        } else if bytes.starts_with(UTF8_BOM) {
            Self::Utf8Bom
        } else {
            Self::Utf8
        }
    }

    pub fn is_utf16(self) -> bool {
        matches!(self, Self::Utf16Le | Self::Utf16Be)
    }

    /// The name shown in the diff ("UTF-16 LE").
    pub fn label(self) -> &'static str {
        match self {
            Self::Utf8 => "UTF-8",
            Self::Utf8Bom => "UTF-8 BOM",
            Self::Utf16Le => "UTF-16 LE",
            Self::Utf16Be => "UTF-16 BE",
        }
    }
}

/// `bytes` (UTF-16 with its byte order mark) as UTF-8 without one; `None`
/// when they are not UTF-16 or do not decode (an odd length, a lone
/// surrogate).
pub fn decode_utf16(bytes: &[u8]) -> Option<Vec<u8>> {
    let big = match Encoding::of(bytes) {
        Encoding::Utf16Le => false,
        Encoding::Utf16Be => true,
        _ => return None,
    };
    let body = bytes.get(2..)?;
    if body.len() % 2 != 0 {
        return None;
    }
    let units = body.as_chunks::<2>().0.iter().map(|&pair| {
        if big {
            u16::from_be_bytes(pair)
        } else {
            u16::from_le_bytes(pair)
        }
    });
    let mut out = String::with_capacity(body.len() / 2);
    for c in char::decode_utf16(units) {
        out.push(c.ok()?);
    }
    Some(out.into_bytes())
}

/// The text of one side of a diff for showing it: a UTF-16 side decoded to
/// UTF-8, without its byte order mark; any other side as it is.
pub fn text_for_diff(bytes: Vec<u8>) -> Vec<u8> {
    decode_utf16(&bytes).unwrap_or(bytes)
}

/// A side's text for a decoded diff: UTF-16 decoded, a UTF-8 byte order
/// mark dropped (the encoding row says it), other UTF-8 as it is. `None`
/// when a UTF-16 side does not decode.
fn decoded_side(bytes: &[u8]) -> Option<Vec<u8>> {
    match Encoding::of(bytes) {
        Encoding::Utf16Le | Encoding::Utf16Be => decode_utf16(bytes),
        Encoding::Utf8Bom => Some(bytes[UTF8_BOM.len()..].to_vec()),
        Encoding::Utf8 => Some(bytes.to_vec()),
    }
}

/// The encodings of a diff that was decoded to be shown as text: one side
/// at least is UTF-16. `None` for a side that does not exist (an added or
/// deleted file).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Decoded {
    pub old: Option<Encoding>,
    pub new: Option<Encoding>,
}

impl Decoded {
    /// From one encoding to another, when both sides exist and differ.
    pub fn change(&self) -> Option<(Encoding, Encoding)> {
        self.old.zip(self.new).filter(|(old, new)| old != new)
    }
}

/// The two sides of a diff git found binary, decoded when one is UTF-16:
/// `(old text, new text, encodings)`. `None` when neither side is UTF-16,
/// or one does not decode, or the other side is not text.
pub fn decode_sides(old: Option<&[u8]>, new: Option<&[u8]>) -> Option<(Vec<u8>, Vec<u8>, Decoded)> {
    let decoded = Decoded {
        old: old.map(Encoding::of),
        new: new.map(Encoding::of),
    };
    if !decoded.old.is_some_and(Encoding::is_utf16) && !decoded.new.is_some_and(Encoding::is_utf16)
    {
        return None;
    }
    let side = |bytes: Option<&[u8]>| -> Option<Vec<u8>> {
        match bytes {
            None => Some(Vec::new()),
            Some(bytes) => decoded_side(bytes).filter(|text| !super::looks_binary(text)),
        }
    };
    Some((side(old)?, side(new)?, decoded))
}

/// Whether a blob id from a diff's `index` line names no blob: the side
/// of an added or deleted file.
pub fn is_null_oid(oid: &str) -> bool {
    oid.is_empty() || oid.bytes().all(|b| b == b'0')
}

/// A UTF-8 byte order mark that the diff added or removed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BomChange {
    Added,
    Removed,
}

impl BomChange {
    pub fn id(self) -> &'static str {
        match self {
            Self::Added => "added",
            Self::Removed => "removed",
        }
    }
}

/// What a diff says about the UTF-8 byte order mark.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct BomSummary {
    pub change: Option<BomChange>,
    /// Nothing else changed but endings and the final newline: every
    /// changed line pairs with one of the same text once the mark and a
    /// `\r` are left out.
    pub only: bool,
}

/// What `diff` does to the UTF-8 byte order mark: it shows line 1 of both
/// sides (line 1 changed) and one starts with the mark.
pub fn bom_summary(diff: &FileDiff) -> BomSummary {
    if diff.header.new_file || diff.header.deleted_file {
        return BomSummary::default();
    }
    let lines = || diff.lines(0, diff.line_count());
    let first = |old: bool| {
        lines().find(|l| {
            let n = if old { l.old_line } else { l.new_line };
            n == Some(1) && l.kind != LineKind::Hunk
        })
    };
    let (Some(old), Some(new)) = (first(true), first(false)) else {
        return BomSummary::default();
    };
    let change = match (
        old.text.starts_with(UTF8_BOM),
        new.text.starts_with(UTF8_BOM),
    ) {
        (false, true) => Some(BomChange::Added),
        (true, false) => Some(BomChange::Removed),
        _ => None,
    };
    let only = change.is_some() && same_text_but_marks(diff);
    BomSummary { change, only }
}

/// Every removed line pairs with an added line, and every added line with
/// a removed one, of the same text once a `\r` and a byte order mark are
/// left out.
fn same_text_but_marks(diff: &FileDiff) -> bool {
    let plain = |text: &[u8]| -> Vec<u8> {
        let text = text.strip_prefix(UTF8_BOM).unwrap_or(text);
        text.strip_suffix(b"\r").unwrap_or(text).to_vec()
    };
    (0..diff.line_count()).all(|i| {
        let Some(line) = diff.line(i) else {
            return false;
        };
        if !matches!(line.kind, LineKind::Added | LineKind::Removed) {
            return true;
        }
        diff.partner(i)
            .and_then(|p| diff.line(p))
            .is_some_and(|p| plain(p.text) == plain(line.text))
    })
}

/// The working file with the UTF-8 byte order mark `change` made undone
/// (removed when it was added, put back when it was removed); `None` when
/// the file does not show that change (it changed since, or is UTF-16).
pub fn restore_bom(change: BomChange, working: &[u8]) -> Option<Vec<u8>> {
    match (change, Encoding::of(working)) {
        (BomChange::Added, Encoding::Utf8Bom) => Some(working[UTF8_BOM.len()..].to_vec()),
        (BomChange::Removed, Encoding::Utf8) => {
            let mut out = Vec::with_capacity(working.len() + UTF8_BOM.len());
            out.extend_from_slice(UTF8_BOM);
            out.extend_from_slice(working);
            Some(out)
        }
        _ => None,
    }
}

/// A name for the temporary copy of one side of a decoded diff: the file's
/// own name, so `git diff` reads it as it would read the file.
pub fn side_file_name(path: &Path) -> String {
    path.file_name()
        .map_or_else(|| "file".to_owned(), |n| n.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diff::parse_diff;

    fn utf16le(text: &str) -> Vec<u8> {
        let mut out = vec![0xFF, 0xFE];
        for unit in text.encode_utf16() {
            out.extend_from_slice(&unit.to_le_bytes());
        }
        out
    }

    fn utf16be(text: &str) -> Vec<u8> {
        let mut out = vec![0xFE, 0xFF];
        for unit in text.encode_utf16() {
            out.extend_from_slice(&unit.to_be_bytes());
        }
        out
    }

    #[test]
    fn encodings_by_their_first_bytes() {
        assert_eq!(Encoding::of(b"plain"), Encoding::Utf8);
        assert_eq!(Encoding::of(b"\xEF\xBB\xBFx"), Encoding::Utf8Bom);
        assert_eq!(Encoding::of(&utf16le("x")), Encoding::Utf16Le);
        assert_eq!(Encoding::of(&utf16be("x")), Encoding::Utf16Be);
        // UTF-32 LE starts like UTF-16 LE: not taken for it.
        assert_eq!(
            Encoding::of(b"\xFF\xFE\x00\x00x\x00\x00\x00"),
            Encoding::Utf8
        );
        assert_eq!(Encoding::of(b""), Encoding::Utf8);
    }

    #[test]
    fn utf16_decodes_to_utf8_without_its_mark() {
        let text = "BEGIN\r\n  CAPTION \"Ünïcode 😀\"\r\nEND\r\n";
        assert_eq!(decode_utf16(&utf16le(text)).unwrap(), text.as_bytes());
        assert_eq!(decode_utf16(&utf16be(text)).unwrap(), text.as_bytes());
        assert_eq!(decode_utf16(b"plain"), None);
        // An odd length or a lone surrogate does not decode.
        assert_eq!(decode_utf16(b"\xFF\xFEa\x00b"), None);
        assert_eq!(decode_utf16(b"\xFF\xFE\x00\xD8a\x00"), None);
    }

    #[test]
    fn sides_decode_when_one_is_utf16() {
        let (old, new, decoded) =
            decode_sides(Some(b"\xEF\xBB\xBFa\n"), Some(&utf16le("a\nb\n"))).unwrap();
        assert_eq!(
            (old.as_slice(), new.as_slice()),
            (&b"a\n"[..], &b"a\nb\n"[..])
        );
        assert_eq!(
            decoded.change(),
            Some((Encoding::Utf8Bom, Encoding::Utf16Le))
        );
        // An added file: the old side is empty and has no encoding.
        let (old, _, decoded) = decode_sides(None, Some(&utf16le("x\n"))).unwrap();
        assert!(old.is_empty());
        assert_eq!((decoded.old, decoded.change()), (None, None));
        // Neither side UTF-16, or a real binary on the other side.
        assert!(decode_sides(Some(b"a"), Some(b"b\0")).is_none());
        assert!(decode_sides(Some(b"\x89PNG\0\0"), Some(&utf16le("x"))).is_none());
    }

    #[test]
    fn a_bom_added_alone() {
        let diff = parse_diff(
            b"diff --git a/f b/f\nindex 1..2 100644\n--- a/f\n+++ b/f\n@@ -1,2 +1,2 @@\n-using x;\n+\xEF\xBB\xBFusing x;\n ok\n",
        )
        .unwrap();
        let summary = bom_summary(&diff);
        assert_eq!(summary.change, Some(BomChange::Added));
        assert!(summary.only);
    }

    #[test]
    fn a_bom_removed_with_endings_and_other_edits() {
        let with_endings = parse_diff(
            b"diff --git a/f b/f\nindex 1..2 100644\n--- a/f\n+++ b/f\n@@ -1,2 +1,2 @@\n-\xEF\xBB\xBFa\r\n-b\r\n+a\n+b\n",
        )
        .unwrap();
        let summary = bom_summary(&with_endings);
        assert_eq!(summary.change, Some(BomChange::Removed));
        assert!(summary.only, "endings changed too, nothing else");
        let edited = parse_diff(
            b"diff --git a/f b/f\nindex 1..2 100644\n--- a/f\n+++ b/f\n@@ -1,2 +1,2 @@\n-\xEF\xBB\xBFa\n-b\n+a\n+c\n",
        )
        .unwrap();
        let summary = bom_summary(&edited);
        assert_eq!(summary.change, Some(BomChange::Removed));
        assert!(!summary.only);
    }

    #[test]
    fn no_bom_change_when_line_one_is_untouched_or_new() {
        let later = parse_diff(
            b"diff --git a/f b/f\nindex 1..2 100644\n--- a/f\n+++ b/f\n@@ -4,1 +4,1 @@\n-a\n+b\n",
        )
        .unwrap();
        assert_eq!(bom_summary(&later), BomSummary::default());
        let kept = parse_diff(
            b"diff --git a/f b/f\nindex 1..2 100644\n--- a/f\n+++ b/f\n@@ -1,2 +1,2 @@\n \xEF\xBB\xBFa\n-b\n+c\n",
        )
        .unwrap();
        assert_eq!(bom_summary(&kept), BomSummary::default());
        let added = parse_diff(
            b"diff --git a/f b/f\nnew file mode 100644\nindex 0..2\n--- /dev/null\n+++ b/f\n@@ -0,0 +1 @@\n+\xEF\xBB\xBFa\n",
        )
        .unwrap();
        assert_eq!(bom_summary(&added), BomSummary::default());
    }

    #[test]
    fn restoring_the_bom_undoes_its_change() {
        assert_eq!(
            restore_bom(BomChange::Added, b"\xEF\xBB\xBFa\n").unwrap(),
            b"a\n"
        );
        assert_eq!(
            restore_bom(BomChange::Removed, b"a\n").unwrap(),
            b"\xEF\xBB\xBFa\n"
        );
        // The file no longer shows the change, or is UTF-16.
        assert_eq!(restore_bom(BomChange::Added, b"a\n"), None);
        assert_eq!(restore_bom(BomChange::Removed, &utf16le("a")), None);
    }
}
