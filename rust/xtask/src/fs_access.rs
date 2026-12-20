//! `cargo xtask fs-access`: gitbello-core reads and writes repository files
//! through `gitbello_core::files` (local disk or an SSH host, docs/SSH.md),
//! never `std::fs` or `Path`'s own disk calls. Files that only touch this
//! computer are listed in `fs_access_allow.txt` with a reason; a single line
//! is allowed by a `// fs: local <reason>` comment on it or on the line above.
//! Test code (`#[cfg(test)]` items) is not checked.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};

/// The calls that touch the disk without the files layer.
const FORBIDDEN: &[&str] = &[
    "std::fs",
    "fs::",
    "File::open",
    "File::create",
    "OpenOptions",
    ".exists()",
    ".try_exists()",
    ".is_file()",
    ".is_dir()",
    ".is_symlink()",
    ".metadata()",
    ".symlink_metadata()",
    ".read_dir()",
    ".canonicalize()",
    ".read_link()",
];

/// The comment that allows one line.
const LOCAL_MARK: &str = "// fs: local";

/// The layer itself.
const LAYER: &str = "files.rs";

/// One forbidden call: the line (from 1) and the pattern it matched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub line: usize,
    pub pattern: &'static str,
}

/// Checks gitbello-core's sources under `rust_dir`; fails listing each
/// forbidden call.
pub fn run(rust_dir: &Path) -> Result<()> {
    let src = rust_dir.join("crates/gitbello-core/src");
    let allow = parse_allowlist(include_str!("fs_access_allow.txt"))?;
    let mut sources = Vec::new();
    collect_sources(&src, &mut sources)?;
    sources.sort();
    let mut problems = Vec::new();
    let mut used = vec![false; allow.len()];
    for file in &sources {
        let rel = file
            .strip_prefix(&src)
            .unwrap_or(file)
            .to_string_lossy()
            .replace('\\', "/");
        if rel == LAYER {
            continue;
        }
        if let Some(i) = allow.iter().position(|entry| allowed(entry, &rel)) {
            used[i] = true;
            continue;
        }
        let text = fs::read_to_string(file).with_context(|| format!("read {}", file.display()))?;
        for finding in findings(&text) {
            problems.push(format!(
                "src/{rel}:{}: `{}` outside gitbello_core::files",
                finding.line, finding.pattern
            ));
        }
    }
    for (entry, used) in allow.iter().zip(used) {
        if !used {
            problems.push(format!(
                "fs_access_allow.txt: `{entry}` matches no source file"
            ));
        }
    }
    if problems.is_empty() {
        println!(
            "fs-access: {} sources, no direct file access",
            sources.len()
        );
        return Ok(());
    }
    for problem in &problems {
        eprintln!("{problem}");
    }
    bail!(
        "fs-access: {} problem(s): read and write repository files through \
         gitbello_core::files, or mark a line that only touches this computer \
         with `{LOCAL_MARK} <reason>` (docs/SSH.md)",
        problems.len()
    )
}

fn collect_sources(dir: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
    for entry in fs::read_dir(dir).with_context(|| format!("list {}", dir.display()))? {
        let path = entry?.path();
        if path.is_dir() {
            collect_sources(&path, out)?;
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
    Ok(())
}

/// The allowlist's entries: a path under `gitbello-core/src` (a folder ends
/// with `/`), then `#` and the reason. A line without a reason is refused.
pub fn parse_allowlist(text: &str) -> Result<Vec<String>> {
    let mut out = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((path, reason)) = line.split_once('#') else {
            bail!("fs_access_allow.txt:{}: give a reason after `#`", n + 1);
        };
        if reason.trim().is_empty() {
            bail!("fs_access_allow.txt:{}: give a reason after `#`", n + 1);
        }
        out.push(path.trim().to_owned());
    }
    Ok(out)
}

fn allowed(entry: &str, rel: &str) -> bool {
    if entry.ends_with('/') {
        rel.starts_with(entry)
    } else {
        rel == entry
    }
}

/// The forbidden calls in `source`, outside `#[cfg(test)]` items, comments
/// and strings, and not on a line marked [`LOCAL_MARK`] (or under one).
pub fn findings(source: &str) -> Vec<Finding> {
    let code = strip_comments_and_strings(source);
    let lines: Vec<&str> = source.lines().collect();
    let code_lines: Vec<&str> = code.lines().collect();
    let skipped = test_lines(&code_lines);
    let mut out = Vec::new();
    for (i, line) in code_lines.iter().enumerate() {
        if skipped[i] {
            continue;
        }
        let marked = |n: usize| lines.get(n).is_some_and(|l| l.contains(LOCAL_MARK));
        if marked(i) || (i > 0 && marked(i - 1) && is_comment_only(lines[i - 1])) {
            continue;
        }
        for &pattern in FORBIDDEN {
            if matches_pattern(line, pattern) {
                out.push(Finding {
                    line: i + 1,
                    pattern,
                });
                break;
            }
        }
    }
    out
}

fn is_comment_only(line: &str) -> bool {
    line.trim_start().starts_with("//")
}

/// `pattern` in `line`; `fs::` only as a path of its own (`fs::read`, not
/// `files::` or `std::os::unix::fs::`'s tail, which `std::fs` misses but
/// `PermissionsExt` needs `std::fs` anyway).
fn matches_pattern(line: &str, pattern: &str) -> bool {
    if pattern != "fs::" {
        return line.contains(pattern);
    }
    let bytes = line.as_bytes();
    let mut from = 0;
    while let Some(at) = line[from..].find("fs::") {
        let at = from + at;
        let before = at.checked_sub(1).map(|i| bytes[i]);
        let own = !before.is_some_and(|b| b.is_ascii_alphanumeric() || b == b'_');
        // `unix::fs::PermissionsExt` is permissions, not file access.
        let unix = line[..at].ends_with("unix::");
        if own && !unix {
            return true;
        }
        from = at + 4;
    }
    false
}

/// Which lines belong to `#[cfg(test)]` items (the attribute, and the item
/// to its closing brace or semicolon). `lines` are stripped of comments and
/// strings, so braces count true.
fn test_lines(lines: &[&str]) -> Vec<bool> {
    let mut out = vec![false; lines.len()];
    let mut i = 0;
    while i < lines.len() {
        if !lines[i].trim_start().starts_with("#[cfg(test)]") {
            i += 1;
            continue;
        }
        let start = i;
        let mut depth = 0i64;
        let mut opened = false;
        let mut end = lines.len() - 1;
        // The item starts after the attribute (on its line or the next ones).
        let first = lines[i].trim_start()["#[cfg(test)]".len()..].to_owned();
        let mut j = i;
        let mut text = first;
        'scan: loop {
            for c in text.chars() {
                match c {
                    '{' => {
                        depth += 1;
                        opened = true;
                    }
                    '}' => {
                        depth -= 1;
                        if opened && depth == 0 {
                            end = j;
                            break 'scan;
                        }
                    }
                    ';' if !opened && depth == 0 => {
                        end = j;
                        break 'scan;
                    }
                    _ => {}
                }
            }
            j += 1;
            if j >= lines.len() {
                break;
            }
            text = lines[j].to_owned();
        }
        for flag in &mut out[start..=end] {
            *flag = true;
        }
        i = end + 1;
    }
    out
}

/// `source` with comments, string and char literals blanked (newlines
/// kept), so patterns and braces in them don't count.
pub fn strip_comments_and_strings(source: &str) -> String {
    let chars: Vec<char> = source.chars().collect();
    let mut out = String::with_capacity(source.len());
    let mut i = 0;
    let blank = |out: &mut String, c: char| out.push(if c == '\n' { '\n' } else { ' ' });
    while i < chars.len() {
        let c = chars[i];
        let next = chars.get(i + 1).copied();
        if c == '/' && next == Some('/') {
            while i < chars.len() && chars[i] != '\n' {
                blank(&mut out, chars[i]);
                i += 1;
            }
            continue;
        }
        if c == '/' && next == Some('*') {
            let mut depth = 0;
            while i < chars.len() {
                if chars[i] == '/' && chars.get(i + 1) == Some(&'*') {
                    depth += 1;
                    blank(&mut out, chars[i]);
                    blank(&mut out, '*');
                    i += 2;
                    continue;
                }
                if chars[i] == '*' && chars.get(i + 1) == Some(&'/') {
                    depth -= 1;
                    out.push_str("  ");
                    i += 2;
                    if depth == 0 {
                        break;
                    }
                    continue;
                }
                blank(&mut out, chars[i]);
                i += 1;
            }
            continue;
        }
        // Raw strings: r"…", r#"…"#, br#"…"#.
        let ident_before = i > 0 && (chars[i - 1].is_alphanumeric() || chars[i - 1] == '_');
        if (c == 'r' || (c == 'b' && next == Some('r'))) && !ident_before {
            let mut j = i + if c == 'b' { 2 } else { 1 };
            let mut hashes = 0;
            while chars.get(j) == Some(&'#') {
                hashes += 1;
                j += 1;
            }
            if chars.get(j) == Some(&'"') {
                for &ch in &chars[i..=j] {
                    blank(&mut out, ch);
                }
                j += 1;
                loop {
                    if j >= chars.len() {
                        break;
                    }
                    if chars[j] == '"' && (0..hashes).all(|h| chars.get(j + 1 + h) == Some(&'#')) {
                        for _ in 0..=hashes {
                            out.push(' ');
                        }
                        j += 1 + hashes;
                        break;
                    }
                    blank(&mut out, chars[j]);
                    j += 1;
                }
                i = j;
                continue;
            }
        }
        if c == '"' {
            blank(&mut out, c);
            i += 1;
            while i < chars.len() {
                let ch = chars[i];
                if ch == '\\' {
                    blank(&mut out, ch);
                    if let Some(&escaped) = chars.get(i + 1) {
                        blank(&mut out, escaped);
                    }
                    i += 2;
                    continue;
                }
                blank(&mut out, ch);
                i += 1;
                if ch == '"' {
                    break;
                }
            }
            continue;
        }
        // A char literal ('{', '\''), not a lifetime ('a).
        if c == '\'' {
            let close = if next == Some('\\') {
                chars[i + 2..]
                    .iter()
                    .position(|&ch| ch == '\'')
                    .map(|p| i + 2 + p)
            } else if chars.get(i + 2) == Some(&'\'') {
                Some(i + 2)
            } else {
                None
            };
            if let Some(close) = close.filter(|&close| close - i <= 10) {
                for &ch in &chars[i..=close] {
                    blank(&mut out, ch);
                }
                i = close + 1;
                continue;
            }
        }
        out.push(c);
        i += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(source: &str) -> Vec<(usize, &'static str)> {
        findings(source)
            .into_iter()
            .map(|f| (f.line, f.pattern))
            .collect()
    }

    #[test]
    fn finds_every_kind_of_direct_access() {
        let source = r#"use std::fs;
use std::fs as disk;
use std::fs::{self, File};
fn a(p: &Path) {
    let _ = fs::read(p);
    let _ = File::open(p);
    let _ = std::fs::File::create(p);
    let _ = OpenOptions::new();
    let _ = p.join("x").exists();
    let _ = p.is_file();
    let _ = p.is_dir();
    let _ = p.metadata();
    let _ = p.read_dir();
    let _ = p.canonicalize();
}
"#;
        let found: Vec<usize> = lines(source).into_iter().map(|(l, _)| l).collect();
        assert_eq!(found, vec![1, 2, 3, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14]);
    }

    #[test]
    fn leaves_the_layer_comments_strings_and_marked_lines() {
        let source = r##"use crate::files;
fn a(p: &Path) {
    let _ = files::read(p);
    let _ = files::metadata(p).map(|m| m.is_folder());
    // std::fs::read in a comment
    let _ = "fs::read(p) in a string";
    let _ = r#"p.exists() in a raw string"#;
    let _ = '{';
    let _ = fs::read(p); // fs: local temp folder
    // fs: local (the next line)
    let _ = p.exists();
    use std::os::unix::fs::PermissionsExt;
}
"##;
        assert_eq!(lines(source), vec![]);
    }

    #[test]
    fn skips_cfg_test_items_beside_code() {
        let source = r#"fn a() {}

#[cfg(test)]
fn helper(p: &Path) -> bool {
    let s = "}";
    p.exists()
}

fn b(p: &Path) -> bool {
    p.exists()
}

#[cfg(test)]
use std::fs;

#[cfg(test)]
mod tests {
    use super::*;
    fn c(p: &Path) {
        if p.is_dir() {
            let _ = std::fs::read(p);
        }
    }
}

fn d(p: &Path) {
    let _ = fs::write(p, "");
}
"#;
        assert_eq!(lines(source), vec![(10, ".exists()"), (27, "fs::")]);
    }

    #[test]
    fn an_allowlist_line_needs_a_reason() {
        assert_eq!(
            parse_allowlist("# header\nconfig.rs # settings on this computer\nopen_with/ # apps\n")
                .unwrap(),
            vec!["config.rs".to_owned(), "open_with/".to_owned()]
        );
        assert!(parse_allowlist("config.rs\n").is_err());
        assert!(parse_allowlist("config.rs #  \n").is_err());
        assert!(allowed("open_with/", "open_with/xdg.rs"));
        assert!(!allowed("open_with/", "open_with.rs"));
    }
}
