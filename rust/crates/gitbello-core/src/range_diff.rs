//! Two versions of a branch, commit by commit (`git range-diff`): which
//! commits were kept as they were, edited, dropped or added, and what an
//! edited commit's change became (its *interdiff*, a diff of the two
//! patches). Compare's Versions mode shows them; the git reads are in
//! `backend/range_diff.rs`.

use std::path::PathBuf;

use crate::diff::{parse_diff, FileDiff};
use crate::repo::{Change, ParseError};

/// Commits a side may hold for Versions mode: range-diff matches every
/// commit of one side against every commit of the other.
pub const VERSIONS_LIMIT: u32 = 200;

/// `range-diff` flags that keep its output stable: no colour, no notes, full
/// hashes in the pair lines.
pub const RANGE_DIFF_ARGS: &[&str] = &["range-diff", "--no-color", "--no-notes", "--abbrev=40"];

/// Pairs one old commit with one new commit whatever their changes, so an
/// edited pair always has an interdiff (git's default, 60, may call two very
/// different versions a drop and an add).
pub const FORCE_PAIR: &str = "--creation-factor=999";

/// Whole patches as context, so every section header is in the output and
/// each interdiff line can be filed under its file.
pub const WHOLE_CONTEXT: &str = "-U1000000";

/// The path an interdiff's message section is filed under: git never
/// tracks a path inside `.git`, so no file can have it.
pub const MESSAGE_PATH: &str = ".git/message";

/// Whether `path` is [`MESSAGE_PATH`].
pub fn is_message(path: &std::path::Path) -> bool {
    path == std::path::Path::new(MESSAGE_PATH)
}

/// What happened to a commit between the two versions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PairKind {
    /// Same patch and message (`=`).
    Same,
    /// The patch or message changed (`!`).
    Edited,
    /// Only the old version has it (`<`).
    Dropped,
    /// Only the new version has it (`>`).
    Added,
}

impl PairKind {
    pub fn id(self) -> &'static str {
        match self {
            Self::Same => "same",
            Self::Edited => "edited",
            Self::Dropped => "dropped",
            Self::Added => "added",
        }
    }
}

/// One line of range-diff's list: a commit of the old version, of the new
/// one, or both.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VersionPair {
    pub kind: PairKind,
    pub old: Option<String>,
    pub new: Option<String>,
}

impl VersionPair {
    /// The commit the pair is shown as: the new one, or the old one when it
    /// was dropped.
    pub fn shown(&self) -> &str {
        self.new
            .as_deref()
            .or(self.old.as_deref())
            .unwrap_or_default()
    }
}

/// The pair lines of `range-diff` output (`1:  <oid> = 1:  <oid> subject`),
/// in git's order (the new version's, oldest first, with dropped commits
/// where they were); indented interdiff lines are skipped.
pub fn parse_pairs(output: &str) -> Vec<VersionPair> {
    output.lines().filter_map(parse_pair_line).collect()
}

fn parse_pair_line(line: &str) -> Option<VersionPair> {
    if line.starts_with(' ') {
        return None;
    }
    let (_, rest) = line.split_once(':')?;
    let mut words = rest.split_whitespace();
    let old = words.next()?;
    let mark = words.next()?;
    let _number = words.next()?.strip_suffix(':')?;
    let new = words.next()?;
    let kind = match mark {
        "=" => PairKind::Same,
        "!" => PairKind::Edited,
        "<" => PairKind::Dropped,
        ">" => PairKind::Added,
        _ => return None,
    };
    let oid = |word: &str| {
        (!word.is_empty() && word.chars().all(|c| c.is_ascii_hexdigit())).then(|| word.to_owned())
    };
    Some(VersionPair {
        kind,
        old: oid(old),
        new: oid(new),
    })
}

/// One line of an interdiff: how it changed between the patches (`' '`,
/// `'-'` only in the old patch, `'+'` only in the new one) and the patch line
/// itself (with its own `+`, `-` or space first).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InterdiffLine {
    pub outer: char,
    pub text: String,
}

/// The part of an edited commit's interdiff about one file, or about its
/// message and author (`path` [`MESSAGE_PATH`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InterdiffSection {
    pub path: PathBuf,
    pub original_path: Option<PathBuf>,
    pub change: Change,
    pub lines: Vec<InterdiffLine>,
}

impl InterdiffSection {
    /// Whether the patches differ here.
    pub fn changed(&self) -> bool {
        self.lines.iter().any(|l| l.outer != ' ')
    }

    /// Lines only in the new patch and only in the old one.
    pub fn counts(&self) -> (u32, u32) {
        self.lines.iter().fold((0, 0), |(a, r), l| match l.outer {
            '+' => (a + 1, r),
            '-' => (a, r + 1),
            _ => (a, r),
        })
    }

    /// The interdiff as a [`FileDiff`]: hunks with three lines of context,
    /// numbered by the lines of the old and new patch.
    pub fn file_diff(&self) -> Result<FileDiff, ParseError> {
        parse_diff(&self.unified())
    }

    fn unified(&self) -> Vec<u8> {
        let name = if is_message(&self.path) {
            "message".to_owned()
        } else {
            self.path.to_string_lossy().replace('\\', "/")
        };
        let mut out = format!("diff --git a/{name} b/{name}\n--- a/{name}\n+++ b/{name}\n");
        let lines = &self.lines;
        let changed: Vec<usize> = (0..lines.len())
            .filter(|&i| lines[i].outer != ' ')
            .collect();
        // Spans of lines to show: each change with three lines around it,
        // joined when they touch.
        let context = crate::diff::CONTEXT_LINES;
        let mut spans: Vec<(usize, usize)> = Vec::new();
        for &i in &changed {
            let (start, end) = (
                i.saturating_sub(context),
                (i + context + 1).min(lines.len()),
            );
            match spans.last_mut() {
                Some(last) if start <= last.1 => last.1 = last.1.max(end),
                _ => spans.push((start, end)),
            }
        }
        // Line numbers of each patch up to each line.
        let (mut old_no, mut new_no) = (Vec::with_capacity(lines.len()), Vec::new());
        let (mut old, mut new) = (1u32, 1u32);
        for line in lines {
            old_no.push(old);
            new_no.push(new);
            match line.outer {
                '-' => old += 1,
                '+' => new += 1,
                _ => {
                    old += 1;
                    new += 1;
                }
            }
        }
        for (start, end) in spans {
            let span = &lines[start..end];
            let old_count = span.iter().filter(|l| l.outer != '+').count();
            let new_count = span.iter().filter(|l| l.outer != '-').count();
            out.push_str(&format!(
                "@@ -{},{old_count} +{},{new_count} @@\n",
                old_no[start], new_no[start]
            ));
            for line in span {
                out.push(line.outer);
                out.push_str(&line.text);
                out.push('\n');
            }
        }
        out.into_bytes()
    }
}

/// The sections of one pair's interdiff (range-diff of two single commits
/// with [`WHOLE_CONTEXT`]): the message first (`## Metadata ##` and
/// `## Commit message ##` together, path [`MESSAGE_PATH`]), then each file, in the
/// patches' order. Sections whose patches are the same are kept: callers
/// filter with [`InterdiffSection::changed`].
pub fn parse_interdiff(output: &str) -> Vec<InterdiffSection> {
    let mut sections: Vec<InterdiffSection> = vec![message_section()];
    let mut current = 0;
    let mut started = false;
    for line in output.lines() {
        let Some(inner) = line.strip_prefix("    ") else {
            // A pair line: the interdiff of the next pair starts (only one
            // is expected).
            if started && !line.trim().is_empty() {
                break;
            }
            continue;
        };
        started = true;
        let mut chars = inner.chars();
        let outer = chars.next().unwrap_or(' ');
        let text = chars.as_str();
        if outer == '@' {
            // The interdiff's own hunk header (`@@` or `@@ <section>`).
            continue;
        }
        let outer = if matches!(outer, '+' | '-') {
            outer
        } else {
            ' '
        };
        if let Some(name) = text
            .strip_prefix(" ## ")
            .and_then(|t| t.strip_suffix(" ##"))
        {
            if matches!(name, "Metadata" | "Commit message") {
                current = 0;
                continue;
            }
            let section = file_section(name);
            current = match sections
                .iter()
                .position(|s| s.path == section.path && s.original_path == section.original_path)
            {
                Some(index) => index,
                None => {
                    sections.push(section);
                    sections.len() - 1
                }
            };
            // A header only one version has marks a file only it touches.
            if outer != ' ' {
                sections[current].lines.push(InterdiffLine {
                    outer,
                    text: text.to_owned(),
                });
            }
            continue;
        }
        // Patch lines always start with their own marker: an empty one is
        // the blank line between two files' patches.
        if text.is_empty() && current != 0 {
            continue;
        }
        // range-diff indents the message by four spaces: show it as written.
        let text = if current == 0 {
            text.strip_prefix("    ").unwrap_or(text)
        } else {
            text
        };
        sections[current].lines.push(InterdiffLine {
            outer,
            text: text.to_owned(),
        });
    }
    // The message's blank lines around it.
    let message = &mut sections[0].lines;
    while message.last().is_some_and(|l| l.text.is_empty()) {
        message.pop();
    }
    if !started {
        return Vec::new();
    }
    sections
}

fn message_section() -> InterdiffSection {
    InterdiffSection {
        path: PathBuf::from(MESSAGE_PATH),
        original_path: None,
        change: Change::Modified,
        lines: Vec::new(),
    }
}

/// A file section's header (`path`, `path (new)`, `path (deleted)`,
/// `old => new`, `path (mode change 100644 => 100755)`).
fn file_section(name: &str) -> InterdiffSection {
    let (name, change) = if let Some(path) = name.strip_suffix(" (new)") {
        (path, Change::Added)
    } else if let Some(path) = name.strip_suffix(" (deleted)") {
        (path, Change::Deleted)
    } else if let Some(i) = name.rfind(" (mode change ").filter(|_| name.ends_with(')')) {
        (&name[..i], Change::Modified)
    } else if let Some(path) = name.strip_suffix(" (new mode)") {
        (path, Change::Modified)
    } else {
        (name, Change::Modified)
    };
    match name.split_once(" => ") {
        Some((from, to)) => InterdiffSection {
            path: PathBuf::from(to),
            original_path: Some(PathBuf::from(from)),
            change: Change::Renamed,
            lines: Vec::new(),
        },
        None => InterdiffSection {
            path: PathBuf::from(name),
            original_path: None,
            change,
            lines: Vec::new(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diff::LineKind;

    const A: &str = "4a5774bbe73f9449edd1011fca641fa26f2f4f4a";
    const B: &str = "17a038775754107ddd549c535dca92280dbe00a7";
    const C: &str = "f0a0f976027e4671d752752930f846499156c51d";
    const D: &str = "b7639f88cd3beefc0b33a7392e0c63eef2518ddc";

    #[test]
    fn pair_lines() {
        let dashes = "-".repeat(40);
        let out = format!(
            "1:  {A} = 1:  {B} add e\n\
             2:  {C} < -:  {dashes} add g\n\
             -:  {dashes} > 2:  {D} add h: reworded\n\
             10: {C} ! 3:  {D} edit\n    @@ Metadata\n     Author: t <t@t>\n"
        );
        let pairs = parse_pairs(&out);
        let kinds: Vec<PairKind> = pairs.iter().map(|p| p.kind).collect();
        use PairKind::*;
        assert_eq!(kinds, vec![Same, Dropped, Added, Edited]);
        assert_eq!(pairs[0].old.as_deref(), Some(A));
        assert_eq!(pairs[0].new.as_deref(), Some(B));
        assert_eq!(
            (pairs[1].old.as_deref(), pairs[1].new.as_deref()),
            (Some(C), None)
        );
        assert_eq!(
            (pairs[2].old.as_deref(), pairs[2].new.as_deref()),
            (None, Some(D))
        );
        assert_eq!(pairs[1].shown(), C);
        assert_eq!(pairs[2].shown(), D);
    }

    /// `git range-diff -U1000000 old^! new^!` of a commit whose message,
    /// one file's patch and the set of files changed.
    const EDITED: &str = "1:  0e17924 ! 1:  b7639f8 add h
    @@
      ## Metadata ##
     Author: t <t@t>

      ## Commit message ##
    -    add h
    +    add h, reworded

    -    body one
    +    body two

      ## h (new) ##
     @@
     +h
    -+h1
    ++h2
    ++h3

      ## long.txt ##
     @@
      2
      3
     -5
     +five
      6
    -
    - ## n.txt (new) ##
    -@@
    -+new
    +
    + ## a => b ##
";

    #[test]
    fn interdiff_sections() {
        let sections = parse_interdiff(EDITED);
        let names: Vec<(&str, Change, bool)> = sections
            .iter()
            .map(|s| (s.path.to_str().unwrap_or_default(), s.change, s.changed()))
            .collect();
        assert_eq!(
            names,
            vec![
                (MESSAGE_PATH, Change::Modified, true),
                ("h", Change::Added, true),
                ("long.txt", Change::Modified, false),
                ("n.txt", Change::Added, true),
                ("b", Change::Renamed, true),
            ]
        );
        assert_eq!(sections[4].original_path, Some(PathBuf::from("a")));
        let message: Vec<String> = sections[0]
            .lines
            .iter()
            .map(|l| format!("{}{}", l.outer, l.text))
            .collect();
        assert_eq!(message[0], " Author: t <t@t>");
        assert!(message.contains(&"-add h".to_owned()));
        assert!(message.contains(&"+body two".to_owned()));
        // A section header only one version has is part of that file.
        assert_eq!(sections[3].lines[0].text, " ## n.txt (new) ##");
        assert_eq!(sections[3].lines[0].outer, '-');
        assert_eq!(sections[1].counts(), (2, 1));
    }

    #[test]
    fn interdiff_as_a_file_diff() {
        let sections = parse_interdiff(EDITED);
        let diff = sections[1].file_diff().expect("parses");
        let lines: Vec<(LineKind, String)> = diff
            .lines(0, diff.line_count())
            .map(|l| (l.kind, String::from_utf8_lossy(l.text).into_owned()))
            .collect();
        assert_eq!(lines[0].0, LineKind::Hunk);
        let body: Vec<(LineKind, &str)> =
            lines[1..].iter().map(|(k, t)| (*k, t.as_str())).collect();
        assert_eq!(
            body,
            vec![
                (LineKind::Context, "@@"),
                (LineKind::Context, "+h"),
                (LineKind::Removed, "+h1"),
                (LineKind::Added, "+h2"),
                (LineKind::Added, "+h3"),
            ]
        );
        assert_eq!((diff.additions, diff.deletions), (2, 1));
    }

    #[test]
    fn far_apart_changes_get_their_own_hunks() {
        let mut lines = vec![InterdiffLine {
            outer: '-',
            text: " a".to_owned(),
        }];
        for n in 0..20 {
            lines.push(InterdiffLine {
                outer: ' ',
                text: format!(" {n}"),
            });
        }
        lines.push(InterdiffLine {
            outer: '+',
            text: "+z".to_owned(),
        });
        let section = InterdiffSection {
            path: PathBuf::from("f"),
            original_path: None,
            change: Change::Modified,
            lines,
        };
        let diff = section.file_diff().expect("parses");
        assert_eq!(diff.hunks.len(), 2);
        assert_eq!((diff.hunks[0].old_start, diff.hunks[0].old_count), (1, 4));
        assert_eq!((diff.hunks[1].new_start, diff.hunks[1].new_count), (18, 4));
    }

    #[test]
    fn empty_output_has_no_sections() {
        assert!(parse_interdiff("").is_empty());
        assert!(parse_pairs("").is_empty());
    }
}
