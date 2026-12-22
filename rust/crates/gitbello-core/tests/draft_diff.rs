//! The draft's diff (core's port of git's xdiff) against real `git diff`:
//! the syntax samples and generated files, each edited a few ways (seeded,
//! every kind of edit and size kept, the counts trimmed), committed
//! and then changed in the working tree, diffed in one git run.

use std::fs;
use std::path::Path;

use gitbello_core::draft::xdiff::{records, unified, Algorithm, Options};
use gitbello_core::git::GitVersion;

use crate::support::{self, TestRepo};

/// A small deterministic random source (64-bit LCG).
struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        self.0 >> 33
    }

    fn below(&mut self, n: usize) -> usize {
        if n == 0 {
            0
        } else {
            (self.next() % n as u64) as usize
        }
    }
}

/// The syntax samples, as bytes.
fn samples() -> Vec<Vec<u8>> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/highlight");
    let mut out = Vec::new();
    let mut dirs: Vec<_> = fs::read_dir(root)
        .expect("test fixture")
        .flatten()
        .collect();
    dirs.sort_by_key(|e| e.file_name());
    for dir in dirs {
        let mut files: Vec<_> = fs::read_dir(dir.path())
            .expect("test fixture")
            .flatten()
            .collect();
        files.sort_by_key(|e| e.file_name());
        for file in files {
            let name = file.file_name().to_string_lossy().into_owned();
            if name.starts_with("sample.") && !name.ends_with(".tokens") {
                out.push(fs::read(file.path()).expect("test fixture"));
            }
        }
    }
    out
}

/// Code-like text with repeated lines, blank lines and nesting, which is
/// where the heuristics and the compaction make choices.
fn generated(rng: &mut Lcg, lines: usize) -> Vec<u8> {
    let mut out = String::new();
    let mut depth = 0usize;
    for i in 0..lines {
        match rng.below(10) {
            0 | 1 => out.push('\n'),
            2 if depth < 4 => {
                out.push_str(&format!("{}fn item_{}() {{\n", "\t".repeat(depth), i % 7));
                depth += 1;
            }
            3 if depth > 0 => {
                depth -= 1;
                out.push_str(&format!("{}}}\n", "\t".repeat(depth)));
            }
            4 => out.push_str(&format!("{}return;\n", "    ".repeat(depth))),
            5 => out.push_str(&format!("{}}}\n", "\t".repeat(depth))),
            _ => out.push_str(&format!(
                "{}value_{} = {};\n",
                "\t".repeat(depth),
                rng.below(5),
                i
            )),
        }
    }
    out.into_bytes()
}

/// `text` with a few random line edits.
fn edit(rng: &mut Lcg, text: &[u8]) -> Vec<u8> {
    let mut lines: Vec<Vec<u8>> = records(text).into_iter().map(<[u8]>::to_vec).collect();
    for _ in 0..1 + rng.below(6) {
        let n = lines.len();
        let at = rng.below(n + 1);
        match rng.below(9) {
            0 if at < n => {
                let count = 1 + rng.below(4).min(n - at - 1);
                lines.drain(at..at + count);
            }
            1 => {
                let count = 1 + rng.below(4);
                for k in 0..count {
                    lines.insert(at, format!("inserted {k}\n").into_bytes());
                }
            }
            2 if n > 0 => {
                // Duplicate a block: a choice the compaction must make.
                let from = rng.below(n);
                let count = (1 + rng.below(5)).min(n - from);
                let block: Vec<_> = lines[from..from + count].to_vec();
                for (k, line) in block.into_iter().enumerate() {
                    lines.insert(at + k, line);
                }
            }
            3 if at < n => {
                let mut line = lines[at].clone();
                line.insert(0, b'x');
                lines[at] = line;
            }
            4 if at < n => lines[at] = b"\n".to_vec(),
            5 if at < n => {
                // CRLF on one line.
                let line = &mut lines[at];
                if line.ends_with(b"\n") && !line.ends_with(b"\r\n") {
                    line.insert(line.len() - 1, b'\r');
                }
            }
            6 => {
                // Toggle the final newline.
                if let Some(last) = lines.last_mut() {
                    if last.ends_with(b"\n") {
                        last.pop();
                    } else {
                        last.push(b'\n');
                    }
                }
            }
            7 if n > 1 => {
                let other = rng.below(n);
                if at < n {
                    lines.swap(at, other);
                }
            }
            _ => lines.insert(at, b"}\n".to_vec()),
        }
    }
    // A last line without a newline in the middle would join lines: keep
    // it last only.
    let len = lines.len();
    for line in lines.iter_mut().take(len.saturating_sub(1)) {
        if !line.ends_with(b"\n") {
            line.push(b'\n');
        }
    }
    lines.concat()
}

/// Splits `git diff` output into each file's hunks (from the first `@@`).
fn hunks_by_file(out: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut files = Vec::new();
    let text = out;
    let mut starts: Vec<usize> = Vec::new();
    if text.starts_with(b"diff --git ") {
        starts.push(0);
    }
    for (i, w) in text.windows(12).enumerate() {
        if w == b"\ndiff --git " {
            starts.push(i + 1);
        }
    }
    starts.push(text.len());
    for pair in starts.windows(2) {
        let chunk = &text[pair[0]..pair[1]];
        let first_line = chunk.split(|&b| b == b'\n').next().expect("test fixture");
        let name = String::from_utf8_lossy(first_line)
            .rsplit(" b/")
            .next()
            .expect("test fixture")
            .to_owned();
        let body = match chunk.windows(3).position(|w| w == b"\n@@") {
            Some(at) => chunk[at + 1..].to_vec(),
            None => Vec::new(),
        };
        files.push((name, body));
    }
    files
}

fn check(seed: u64, cases: Vec<(Vec<u8>, Vec<u8>)>) {
    check_with(seed, cases, Algorithm::Myers);
}

/// Diffs every case with the draft's port and with git, both running
/// `algorithm`, and fails on the first difference.
fn check_with(seed: u64, cases: Vec<(Vec<u8>, Vec<u8>)>, algorithm: Algorithm) {
    let name = match algorithm {
        Algorithm::Myers => "myers",
        Algorithm::Minimal => "minimal",
        Algorithm::Histogram => "histogram",
    };
    let config = format!("diff.algorithm={name}");
    let repo = TestRepo::init();
    // Hunk headers would take function lines from a language's driver.
    fs::write(repo.path().join(".gitattributes"), "* -text\n").expect("test fixture");
    for (i, (old, _)) in cases.iter().enumerate() {
        fs::write(repo.path().join(format!("f{i:04}")), old).expect("test fixture");
    }
    repo.git(&["add", "-A"]);
    repo.git(&["commit", "-q", "-m", "base"]);
    for (i, (_, new)) in cases.iter().enumerate() {
        fs::write(repo.path().join(format!("f{i:04}")), new).expect("test fixture");
    }
    let out = repo
        .command()
        .args([
            "-c",
            config.as_str(),
            "-c",
            "diff.indentHeuristic=true",
            "diff",
            "--no-ext-diff",
            "--no-textconv",
            "--no-color",
            "--no-renames",
            "--unified=3",
            "HEAD",
        ])
        .run()
        .expect("test fixture")
        .stdout;
    let by_file = hunks_by_file(&out);
    let mut checked = 0;
    let mut failures = Vec::new();
    for (i, (old, new)) in cases.iter().enumerate() {
        let name = format!("f{i:04}");
        let git = by_file
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, h)| h.clone())
            .unwrap_or_default();
        let options = Options {
            algorithm,
            rediff_shifted: rediff_shifted(),
            ..Options::default()
        };
        let ours = unified(&records(old), &records(new), &options);
        if ours != git {
            failures.push(format!(
                "{name} seed {seed} case {i}:\n--- git\n{}\n--- ours\n{}",
                String::from_utf8_lossy(&git),
                String::from_utf8_lossy(&ours)
            ));
        }
        checked += 1;
    }
    assert!(checked > 0);
    assert!(
        failures.is_empty(),
        "{} of {checked} diffs differ from git; first:\n{}",
        failures.len(),
        failures[0]
    );
}

#[test]
fn samples_with_edits_diff_like_git() {
    let mut rng = Lcg(7);
    let mut cases = Vec::new();
    for sample in samples() {
        for _ in 0..2 {
            let new = edit(&mut rng, &sample);
            cases.push((sample.clone(), new));
        }
    }
    check(7, cases);
}

#[test]
fn generated_files_diff_like_git() {
    let mut rng = Lcg(11);
    let mut cases = Vec::new();
    for i in 0..100 {
        let old = generated(&mut rng, 5 + (i * 7) % 120);
        let mut new = edit(&mut rng, &old);
        if i % 3 == 0 {
            new = edit(&mut rng, &new);
        }
        cases.push((old, new));
    }
    check(11, cases);
}

#[test]
fn large_rewrites_hit_the_cost_heuristics_like_git() {
    // Many changes over long files push the edit cost past xdiff's limits
    // (mxcost, the snake heuristic), where its choices are not minimal.
    let mut rng = Lcg(23);
    let mut cases = Vec::new();
    for i in 0..2 {
        let old = generated(&mut rng, 3000 + i * 2500);
        let mut new = old.clone();
        for _ in 0..60 {
            new = edit(&mut rng, &new);
        }
        cases.push((old, new));
        let a = generated(&mut rng, 2000);
        let b = generated(&mut rng, 2000);
        cases.push((a, b));
    }
    check(23, cases);
}

#[test]
fn samples_with_edits_diff_like_git_histogram() {
    let mut rng = Lcg(7);
    let mut cases = Vec::new();
    for sample in samples() {
        for _ in 0..2 {
            let new = edit(&mut rng, &sample);
            cases.push((sample.clone(), new));
        }
    }
    check_with(7, cases, Algorithm::Histogram);
}

#[test]
fn generated_files_diff_like_git_histogram_and_minimal() {
    for algorithm in [Algorithm::Histogram, Algorithm::Minimal] {
        let mut rng = Lcg(13);
        let mut cases = Vec::new();
        for i in 0..100 {
            let old = generated(&mut rng, 5 + (i * 7) % 120);
            let mut new = edit(&mut rng, &old);
            if i % 3 == 0 {
                new = edit(&mut rng, &new);
            }
            cases.push((old, new));
        }
        check_with(13, cases, algorithm);
    }
}

/// Whether the git on this machine re-diffs histogram's shifted groups
/// (2.54 and later).
fn rediff_shifted() -> bool {
    support::runner().version() >= GitVersion::new(2, 54, 0)
}

#[test]
fn large_rewrites_diff_like_git_histogram() {
    let mut rng = Lcg(29);
    let mut cases = Vec::new();
    for i in 0..2 {
        let old = generated(&mut rng, 3000 + i * 2500);
        let mut new = old.clone();
        for _ in 0..60 {
            new = edit(&mut rng, &new);
        }
        cases.push((old, new));
        let a = generated(&mut rng, 2000);
        let b = generated(&mut rng, 2000);
        cases.push((a, b));
    }
    check_with(29, cases, Algorithm::Histogram);
}

/// A function between two others, ending like them in `}` and a blank line.
fn functions(names: &[&str]) -> Vec<u8> {
    let mut out = String::new();
    for name in names {
        out.push_str(&format!(
            "fn {name}() {{\n    let x = {name}_value();\n    println!(\"{{x}}\");\n}}\n\n"
        ));
    }
    out.into_bytes()
}

#[test]
fn an_inserted_function_is_one_added_block_with_histogram() {
    let old = functions(&["first", "last"]);
    let new = functions(&["first", "middle", "last"]);
    let ours = unified(
        &records(&old),
        &records(&new),
        &Options {
            algorithm: Algorithm::Histogram,
            ..Options::default()
        },
    );
    let text = String::from_utf8(ours).expect("text");
    let added: Vec<&str> = text.lines().filter(|l| l.starts_with('+')).collect();
    assert_eq!(added.len(), 5, "{text}");
    assert!(!text.lines().any(|l| l.starts_with('-')), "{text}");
    check_with(1, vec![(old, new)], Algorithm::Histogram);
}

#[test]
fn repeated_lines_fall_back_to_myers_like_git() {
    // Every common line occurs more than 64 times in the old file, so git
    // diffs these parts with Myers; a few unique lines split others off.
    let mut rng = Lcg(31);
    let mut cases = Vec::new();
    for i in 0..15 {
        let mut old = String::new();
        for k in 0..(150 + i * 19) {
            match rng.below(5) {
                0 => old.push_str("}\n"),
                1 => old.push('\n'),
                2 => old.push_str("    return;\n"),
                3 if k % 37 == 0 => old.push_str(&format!("unique {k}\n")),
                _ => old.push_str("{\n"),
            }
        }
        let old = old.into_bytes();
        let mut new = edit(&mut rng, &old);
        new = edit(&mut rng, &new);
        cases.push((old, new));
    }
    check_with(31, cases, Algorithm::Histogram);
}

#[test]
fn crlf_and_missing_final_newline_diff_like_git_histogram() {
    let mut rng = Lcg(37);
    let mut cases = Vec::new();
    for i in 0..30 {
        let old = generated(&mut rng, 10 + i * 6);
        let crlf = |text: &[u8]| -> Vec<u8> {
            String::from_utf8_lossy(text)
                .replace('\n', "\r\n")
                .into_bytes()
        };
        let mut new = edit(&mut rng, &old);
        let mut old = old;
        if i % 2 == 0 {
            old = crlf(&old);
            new = crlf(&new);
        }
        if i % 3 == 0 {
            // No final newline on one side or both.
            while new.last().is_some_and(|b| *b == b'\n' || *b == b'\r') {
                new.pop();
            }
        }
        if i % 5 == 0 {
            while old.last().is_some_and(|b| *b == b'\n' || *b == b'\r') {
                old.pop();
            }
        }
        cases.push((old, new));
    }
    check_with(37, cases, Algorithm::Histogram);
}
