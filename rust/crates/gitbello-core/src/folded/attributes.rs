//! The built-in Generated group (docs/FOLDED_FILES.md): the files a
//! repository marks `linguist-generated` in its `.gitattributes`, turned
//! into fold patterns. Git weighs attribute lines last match wins, deeper
//! files over shallower ones and `info/attributes` over them all, so the
//! patterns keep that order and a mark taken back becomes a `!` pattern.

use std::path::PathBuf;

/// The group's name in the lists and in Folded files.
pub const GENERATED_GROUP: &str = "Generated";

/// The attribute that marks a file generated.
const ATTRIBUTE: &str = "linguist-generated";

/// A file the Generated group read its patterns from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GeneratedSource {
    /// As shown: `.gitattributes`, `src/.gitattributes`, `info/attributes`.
    pub name: String,
    /// The file on disk.
    pub file: PathBuf,
}

/// The files a repository marks generated: patterns in fold syntax (see
/// [`super::FoldGroup::patterns`]) matched as attributes match, the file
/// itself and never through a folder.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Generated {
    pub patterns: Vec<String>,
    /// The files with at least one pattern, in the order they are weighed.
    pub sources: Vec<GeneratedSource>,
}

impl Generated {
    /// Builds the group from attribute files in the order git weighs them
    /// (root `.gitattributes`, nested ones shallower first, `info/attributes`
    /// last): each with the folder its patterns are relative to (`""` for
    /// the root and `info/attributes`) and its text. Marks taken back before
    /// anything is marked are dropped, so no group is only `!` patterns.
    pub fn build(files: impl IntoIterator<Item = (GeneratedSource, String, String)>) -> Self {
        let mut generated = Self::default();
        for (source, dir, text) in files {
            let patterns = patterns(&dir, &text);
            let mut used = false;
            for pattern in patterns {
                if generated.patterns.is_empty() && pattern.starts_with('!') {
                    continue;
                }
                generated.patterns.push(pattern);
                used = true;
            }
            if used {
                generated.sources.push(source);
            }
        }
        generated
    }

    pub fn is_empty(&self) -> bool {
        self.patterns.is_empty()
    }
}

/// The fold patterns of one attributes file in folder `dir` (`/`-separated,
/// `""` at the root): a line that sets `linguist-generated` (or sets it to
/// `true`) gives its pattern; one that unsets it, sets it to another value
/// or leaves it unspecified gives `!pattern`. Lines that don't mention it,
/// comments, macro definitions, negative patterns (git ignores them) and
/// folder patterns (attributes never match files through a folder) give
/// nothing.
pub fn patterns(dir: &str, text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|line| line_pattern(dir, line))
        .collect()
}

fn line_pattern(dir: &str, line: &str) -> Option<String> {
    let line = line.trim_start_matches([' ', '\t']);
    if line.is_empty() || line.starts_with('#') || line.starts_with("[attr]") {
        return None;
    }
    let (pattern, rest) = split_pattern(line)?;
    let mut marked = None;
    for attr in rest.split([' ', '\t', '\r']).filter(|a| !a.is_empty()) {
        if let Some(state) = attribute_state(attr) {
            marked = Some(state);
        }
    }
    let marked = marked?;
    if pattern.is_empty() || pattern.starts_with('!') || pattern.ends_with('/') {
        return None;
    }
    let converted = convert(dir, &pattern);
    Some(if marked {
        converted
    } else {
        format!("!{converted}")
    })
}

/// Whether `attr` marks the file generated (`Some(true)`), takes the mark
/// back (`Some(false)`), or is another attribute (`None`).
fn attribute_state(attr: &str) -> Option<bool> {
    if attr == ATTRIBUTE {
        return Some(true);
    }
    if let Some(name) = attr.strip_prefix(['-', '!']) {
        return (name == ATTRIBUTE).then_some(false);
    }
    let (name, value) = attr.split_once('=')?;
    (name == ATTRIBUTE).then(|| value.eq_ignore_ascii_case("true"))
}

/// The line's pattern (unquoted when it is in C-style quotes) and the rest
/// of the line; `None` for an unclosed quote.
fn split_pattern(line: &str) -> Option<(String, &str)> {
    if let Some(quoted) = line.strip_prefix('"') {
        let (pattern, used) = unquote(quoted)?;
        return Some((pattern, &quoted[used..]));
    }
    let end = line.find([' ', '\t', '\r']).unwrap_or(line.len());
    Some((line[..end].to_owned(), &line[end..]))
}

/// Reads a C-style quoted string after its opening `"`: the text and how
/// many bytes it used, the closing `"` included.
fn unquote(text: &str) -> Option<(String, usize)> {
    let bytes = text.as_bytes();
    let mut out: Vec<u8> = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => return Some((String::from_utf8_lossy(&out).into_owned(), i + 1)),
            b'\\' if i + 1 < bytes.len() => {
                let c = bytes[i + 1];
                i += 2;
                match c {
                    b'a' => out.push(0x07),
                    b'b' => out.push(0x08),
                    b'f' => out.push(0x0c),
                    b'n' => out.push(b'\n'),
                    b'r' => out.push(b'\r'),
                    b't' => out.push(b'\t'),
                    b'v' => out.push(0x0b),
                    b'0'..=b'7' => {
                        let mut value = u32::from(c - b'0');
                        for _ in 0..2 {
                            match bytes.get(i) {
                                Some(&d @ b'0'..=b'7') => {
                                    value = value * 8 + u32::from(d - b'0');
                                    i += 1;
                                }
                                _ => break,
                            }
                        }
                        out.push((value & 0xff) as u8);
                    }
                    other => out.push(other),
                }
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    None
}

/// An attributes pattern of the file in `dir` as a fold pattern relative to
/// the repository: one with a slash is anchored at that folder, one without
/// matches a name anywhere under it. A root file's patterns stay as written
/// (the fold matcher anchors a slash the same way). Spaces and a leading `#`
/// or `!` are escaped, so the fold matcher reads them as plain characters.
fn convert(dir: &str, pattern: &str) -> String {
    let escaped = pattern.replace(' ', "\\ ");
    if dir.is_empty() {
        return if escaped.starts_with(['#', '!']) {
            format!("\\{escaped}")
        } else {
            escaped
        };
    }
    let anchored = escaped.contains('/');
    let escaped = escaped.strip_prefix('/').unwrap_or(&escaped);
    if anchored {
        format!("{dir}/{escaped}")
    } else {
        format!("{dir}/**/{escaped}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::folded::{FoldGroup, FoldRules};
    use std::path::Path;

    fn source(name: &str) -> GeneratedSource {
        GeneratedSource {
            name: name.to_owned(),
            file: PathBuf::from(name),
        }
    }

    fn folds(generated: &Generated, path: &str) -> bool {
        FoldRules::with_generated(&[], Some(generated), &[], &[])
            .group_of(Path::new(path))
            .is_some()
    }

    #[test]
    fn set_unset_false_and_unspecified() {
        let text = "\
*.pb.go linguist-generated
gen/** linguist-generated=true
gen/keep.cs -linguist-generated
api/*.ts linguist-generated=false
docs/** !linguist-generated
*.svg linguist-generated=1
";
        assert_eq!(
            patterns("", text),
            [
                "*.pb.go",
                "gen/**",
                "!gen/keep.cs",
                "!api/*.ts",
                "!docs/**",
                "!*.svg"
            ]
        );
    }

    #[test]
    fn lines_without_the_mark_comments_macros_and_folders_give_nothing() {
        let text = "\
# generated
   # indented comment

*.png binary
[attr]gen linguist-generated
!*.md linguist-generated
build/ linguist-generated
*.lock -diff linguist-generated merge=ours
";
        assert_eq!(patterns("", text), ["*.lock"]);
    }

    #[test]
    fn the_last_mention_on_a_line_wins() {
        assert_eq!(
            patterns("", "a.cs linguist-generated -linguist-generated\n"),
            ["!a.cs"]
        );
        assert_eq!(
            patterns("", "a.cs\t-linguist-generated\tlinguist-generated\r\n"),
            ["a.cs"]
        );
        assert!(patterns("", "a.cs linguist-vendored linguist-generated-x\n").is_empty());
    }

    #[test]
    fn nested_files_anchor_under_their_folder() {
        assert_eq!(
            patterns("proto/v1", "*.pb.go linguist-generated\n/out/*.js linguist-generated\nsub/x linguist-generated\n"),
            ["proto/v1/**/*.pb.go", "proto/v1/out/*.js", "proto/v1/sub/x"]
        );
    }

    #[test]
    fn quoted_patterns_and_odd_characters() {
        assert_eq!(
            patterns("", "\"my file.cs\" linguist-generated\n"),
            ["my\\ file.cs"]
        );
        assert_eq!(
            patterns("", "\"caf\\303\\251.g.cs\" linguist-generated\n"),
            ["café.g.cs"]
        );
        assert_eq!(
            patterns("", "\"open linguist-generated\n"),
            Vec::<String>::new()
        );
        assert_eq!(patterns("", "\\#x linguist-generated\n"), ["\\#x"]);
        assert_eq!(
            patterns("", "/out/*.js linguist-generated\n"),
            ["/out/*.js"],
            "a root pattern stays as written"
        );
    }

    #[test]
    fn patterns_match_as_attributes_do() {
        let generated = Generated::build([(
            source(".gitattributes"),
            String::new(),
            "*.pb.go linguist-generated\ngen linguist-generated\nout/** linguist-generated\nout/keep.js -linguist-generated\n".to_owned(),
        )]);
        assert!(folds(&generated, "api/x.pb.go"));
        assert!(folds(&generated, "gen"), "a file named gen");
        assert!(
            !folds(&generated, "gen/a.cs"),
            "attributes never match through a folder"
        );
        assert!(folds(&generated, "out/a/b.js"));
        assert!(!folds(&generated, "out/keep.js"));
        assert!(!folds(&generated, "main.go"));
    }

    #[test]
    fn deeper_files_and_info_attributes_win() {
        let generated = Generated::build([
            (
                source(".gitattributes"),
                String::new(),
                "*.g.cs linguist-generated\n".to_owned(),
            ),
            (
                source("src/.gitattributes"),
                "src".to_owned(),
                "*.g.cs -linguist-generated\n".to_owned(),
            ),
            (
                source("info/attributes"),
                String::new(),
                "src/keep/*.g.cs linguist-generated\n".to_owned(),
            ),
        ]);
        assert!(folds(&generated, "lib/a.g.cs"));
        assert!(!folds(&generated, "src/a.g.cs"));
        assert!(folds(&generated, "src/keep/a.g.cs"));
        let names: Vec<&str> = generated.sources.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(
            names,
            [".gitattributes", "src/.gitattributes", "info/attributes"]
        );
    }

    #[test]
    fn marks_taken_back_first_and_files_without_marks_are_left_out() {
        let generated = Generated::build([
            (
                source(".gitattributes"),
                String::new(),
                "*.md -linguist-generated\n*.png binary\n".to_owned(),
            ),
            (
                source("web/.gitattributes"),
                "web".to_owned(),
                "dist/** linguist-generated\n".to_owned(),
            ),
        ]);
        assert_eq!(generated.patterns, ["web/dist/**"]);
        assert_eq!(generated.sources, [source("web/.gitattributes")]);
        assert!(Generated::build([(
            source(".gitattributes"),
            String::new(),
            "*.md -linguist-generated\n".to_owned()
        )])
        .is_empty());
    }

    #[test]
    fn the_group_comes_after_the_repository_groups_and_before_the_global_ones() {
        let generated = Generated::build([(
            source(".gitattributes"),
            String::new(),
            "*.g.cs linguist-generated\n".to_owned(),
        )]);
        let rules = FoldRules::with_generated(
            &[FoldGroup::new("Mine", &["mine.g.cs"])],
            Some(&generated),
            &[FoldGroup::new("All C#", &["*.cs"])],
            &[],
        );
        let names: Vec<&str> = rules.names().collect();
        assert_eq!(names, ["Mine", GENERATED_GROUP, "All C#"]);
        assert_eq!(rules.group_of(Path::new("mine.g.cs")), Some(0));
        assert_eq!(rules.group_of(Path::new("a/b.g.cs")), Some(1));
        assert_eq!(rules.group_of(Path::new("b.cs")), Some(2));
        let shadowed = FoldRules::with_generated(
            &[FoldGroup::new(GENERATED_GROUP, &["*.x"])],
            Some(&generated),
            &[],
            &[],
        );
        assert_eq!(
            shadowed.group_of(Path::new("a.g.cs")),
            None,
            "the repository's own Generated wins"
        );
    }
}
