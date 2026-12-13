//! `git for-each-ref refs/tags` with what Repository → Tags… shows of each
//! tag: its kind, the tagger, the date and the message (an annotated tag's,
//! else its commit's). Read when the window asks, not with every refs
//! refresh: messages make it far heavier than the refs.

use super::{text, ParseError};

/// Twelve NUL-separated fields, the record closed by a NUL before git's
/// newline (the body, last, may hold newlines but never a NUL).
const FORMAT: &str = "--format=%(refname:strip=2)%00%(objecttype)%00%(objectname)%00%(*objectname)\
%00%(taggerdate:unix)%00%(taggername)%00%(taggeremail:trim)%00%(committerdate:unix)\
%00%(*committerdate:unix)%00%(contents:subject)%00%(*contents:subject)%00%(contents:body)%00";

pub const TAGS_ARGS: &[&str] = &["for-each-ref", FORMAT, "refs/tags/"];

const FIELDS: usize = 12;
const WHAT: &str = "tags";
/// A message body longer than this is cut (a tooltip shows it).
pub const BODY_LIMIT: usize = 4000;

/// A local tag as Tags… lists it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TagInfo {
    /// Short name: `v1.0`.
    pub name: String,
    /// The commit it names (an annotated tag's target); for a tag of a tree
    /// or a blob, that object.
    pub commit: String,
    /// An annotated tag (a tag object), else lightweight.
    pub annotated: bool,
    /// The tagger's date for an annotated tag, else the commit's (Unix
    /// seconds); `None` for a tag of something other than a commit.
    pub date: Option<i64>,
    /// The first line of an annotated tag's message, else (and when the
    /// message is empty) its commit's subject.
    pub subject: String,
    /// The rest of that message (cut at [`BODY_LIMIT`]).
    pub body: String,
    /// An annotated tag's tagger; empty for a lightweight tag.
    pub tagger: String,
    pub tagger_email: String,
}

/// Parses [`TAGS_ARGS`] output.
pub fn parse_tags(output: &[u8]) -> Result<Vec<TagInfo>, ParseError> {
    let mut tags = Vec::new();
    let mut rest = output;
    while !rest.is_empty() {
        let end = find_record_end(rest).ok_or_else(|| {
            ParseError::new(WHAT, format!("unterminated record `{}`", text(rest)))
        })?;
        let record = &rest[..end];
        rest = &rest[end + 2..];
        // Records after the first start right after the last one's newline.
        let f: Vec<&[u8]> = record.split(|&b| b == 0).collect();
        if f.len() != FIELDS {
            return Err(ParseError::new(
                WHAT,
                format!(
                    "expected {FIELDS} fields, got {} in `{}`",
                    f.len(),
                    text(record)
                ),
            ));
        }
        let annotated = f[1] == b"tag";
        let number = |bytes: &[u8]| text(bytes).trim().parse::<i64>().ok();
        let (commit, date, subject) = if annotated {
            let own = text(f[9]);
            let subject = if own.trim().is_empty() {
                text(f[10])
            } else {
                own
            };
            (text(f[3]), number(f[4]).or(number(f[8])), subject)
        } else {
            (text(f[2]), number(f[7]), text(f[9]))
        };
        let mut body = text(f[11]).trim_end().to_owned();
        if body.len() > BODY_LIMIT {
            let mut cut = BODY_LIMIT;
            while !body.is_char_boundary(cut) {
                cut -= 1;
            }
            body.truncate(cut);
            body.push('…');
        }
        tags.push(TagInfo {
            name: text(f[0]),
            commit,
            annotated,
            date,
            subject: subject.trim().to_owned(),
            body,
            tagger: if annotated { text(f[5]) } else { String::new() },
            tagger_email: if annotated { text(f[6]) } else { String::new() },
        });
    }
    Ok(tags)
}

/// Where the first record ends: its closing NUL, followed by a newline.
fn find_record_end(bytes: &[u8]) -> Option<usize> {
    bytes.windows(2).position(|w| w == b"\0\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Captured from git 2.53: an annotated tag with a body, one with an
    /// empty message and a lightweight tag on a commit with a body.
    const CAPTURED: &[u8] = b"ann\0tag\0a989e33\0c6d8dab\x001797089454\0Tagger\0t@x\0\x001797089447\0Release one\0first commit\0line two\nline three\n\0\n\
empty\0tag\0c58282c\0c6d8dab\x001797089456\0T\0t@x\0\x001797089447\0\0first commit\0\0\n\
light\0commit\0c6d8dab\0\0\0\0\x001797089447\0\0first commit\0\0body of commit\n\0\n";

    #[test]
    fn tags_read_their_kind_date_and_message() {
        let tags = parse_tags(CAPTURED).expect("parse");
        assert_eq!(tags.len(), 3);
        let ann = &tags[0];
        assert_eq!(ann.name, "ann");
        assert!(ann.annotated);
        assert_eq!(ann.commit, "c6d8dab", "the commit, not the tag object");
        assert_eq!(ann.date, Some(1_797_089_454), "the tagger's date");
        assert_eq!(ann.subject, "Release one");
        assert_eq!(ann.body, "line two\nline three");
        assert_eq!(
            (ann.tagger.as_str(), ann.tagger_email.as_str()),
            ("Tagger", "t@x")
        );

        assert_eq!(
            tags[1].subject, "first commit",
            "an empty message: the commit's"
        );

        let light = &tags[2];
        assert!(!light.annotated);
        assert_eq!(light.commit, "c6d8dab");
        assert_eq!(light.date, Some(1_797_089_447), "the commit's date");
        assert_eq!(light.subject, "first commit");
        assert_eq!(light.body, "body of commit");
        assert!(light.tagger.is_empty());
    }

    #[test]
    fn no_tags_and_bad_output() {
        assert!(parse_tags(b"").expect("empty").is_empty());
        assert!(parse_tags(b"v1\0commit\0abc\0\n").is_err());
    }

    #[test]
    fn long_bodies_are_cut() {
        let body = "é".repeat(BODY_LIMIT);
        let record = format!("v1\0tag\0t\0c\x001\0T\0t@x\0\x002\0s\0s\0{body}\0\n");
        let tags = parse_tags(record.as_bytes()).expect("parse");
        assert!(tags[0].body.len() <= BODY_LIMIT + '…'.len_utf8());
        assert!(tags[0].body.ends_with('…'));
    }
}
