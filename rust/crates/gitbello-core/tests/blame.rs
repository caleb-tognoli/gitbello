//! Blame on real repositories: the blocks git reports, the
//! loader's table, and the runtime's blame of a file history's versions.

use crate::support;

use std::path::{Path, PathBuf};

use gitbello_core::backend::{CliBackend, GitBackend};
use gitbello_core::blame::{
    BlameFollow, BlameLoad, BlameLoader, BlameMinimap, BlameOptions, BlameRequest, BlameSource,
};
use gitbello_core::blame_skips;
use gitbello_core::diff::minimap::{Mark, MinimapSource};
use gitbello_core::git::{CancelToken, GitErrorKind};
use gitbello_core::highlight::LineState;
use gitbello_core::runtime::{FileHistoryRequest, FileSelection, Runtime, RuntimeEvent};
use support::rt::{open, poll_until, settle};
use support::TestRepo;

const OLD: &str = "docs/old name.txt";
const NEW: &str = "docs/nuovo è.txt";

fn backend(repo: &TestRepo) -> CliBackend {
    CliBackend::new(repo.app_runner())
}

fn request(rev: Option<&str>, path: &str, options: BlameOptions) -> BlameRequest {
    BlameRequest {
        rev: rev.map(str::to_owned),
        path: PathBuf::from(path),
        options,
        skips_from: None,
        skip: Vec::new(),
    }
}

fn blame(repo: &TestRepo, rev: Option<&str>, path: &str) -> BlameLoader {
    blame_with(repo, rev, path, BlameOptions::default())
}

fn blame_with(
    repo: &TestRepo,
    rev: Option<&str>,
    path: &str,
    options: BlameOptions,
) -> BlameLoader {
    let loader = BlameLoader::load(&backend(repo), repo.path(), &request(rev, path, options));
    assert_eq!(loader.state(), BlameLoad::Done, "blame of {path}");
    loader
}

/// The subject each line is blamed on.
fn subjects(loader: &BlameLoader) -> Vec<String> {
    let table = loader.table();
    (0..table.line_count())
        .map(|line| {
            table
                .commit_of(line)
                .map(|c| {
                    if c.is_working() {
                        "(uncommitted)".to_owned()
                    } else {
                        c.summary.clone()
                    }
                })
                .unwrap_or_default()
        })
        .collect()
}

/// A file written by three commits and renamed by the last.
fn renamed() -> TestRepo {
    let repo = TestRepo::init();
    let mut b = repo.build();
    b.commit(OLD, "a\nb\nc\n", "Add file");
    b.commit("other.txt", "x\n", "Unrelated");
    b.commit(OLD, "a\nb\nc\nd\n", "Add d");
    b.mv(OLD, NEW);
    b.commit(NEW, "a\nB\nc\nd\n", "Rename and edit");
    b.finish();
    repo
}

/// The backend's blame of a renamed file: each line's commit, an older
/// version, cancelling, the last change and the minimap, then the working
/// copy (which writes the file: last).
#[test]
fn a_renamed_file_is_blamed_line_by_line_and_across_its_versions() {
    let repo = renamed();

    // Each line is blamed on the commit that last changed it.
    let loader = blame(&repo, Some("HEAD"), NEW);
    assert_eq!(
        subjects(&loader),
        ["Add file", "Rename and edit", "Add file", "Add d"]
    );
    let table = loader.table();
    assert_eq!(table.line_count(), 4);
    assert_eq!(table.blamed_count(), 4);
    assert_eq!(table.line_text(1), b"B");
    // The lines written before the rename carry the old name.
    let first = table.block_of(0).expect("blamed");
    assert_eq!(first.path, PathBuf::from(OLD));
    assert_eq!(first.previous, None);
    // The edited line names the version before it.
    let edited = table.block_of(1).expect("blamed");
    assert_eq!(edited.path, PathBuf::from(NEW));
    let (previous, path) = edited.previous.clone().expect("the line existed before");
    assert_eq!(previous, repo.git(&["rev-parse", "HEAD~1"]).trim());
    assert_eq!(path, PathBuf::from(OLD));
    assert_eq!(table.orig_line(3), Some(4));
    let progress = loader.progress();
    assert_eq!(
        (progress.lines, progress.blamed, progress.commits),
        (4, 4, 3)
    );
    assert!(progress.text.is_some() && progress.first_block.is_some());

    // The minimap marks the focused commit.
    let focus = table.commit_of(1).expect("blamed").oid.clone();
    let source = BlameMinimap::new(&table, Some(&focus));
    assert_eq!(source.row_count(), 4);
    let marks: Vec<Mark> = (0..4)
        .map(|row| source.row(row).left.expect("a line").mark)
        .collect();
    assert_eq!(
        marks,
        [Mark::Context, Mark::Resolved, Mark::Context, Mark::Context]
    );
    let plain = BlameMinimap::new(&table, None);
    assert!((0..4).all(|row| plain.row(row).left.is_some_and(|l| l.mark == Mark::Context)));
    drop(table);

    // An older version is blamed under the name it had.
    let loader = blame(&repo, Some("HEAD~1"), OLD);
    assert_eq!(
        subjects(&loader),
        ["Add file", "Add file", "Add file", "Add d"]
    );

    // A cancelled blame stops.
    let cancel = CancelToken::new();
    cancel.cancel();
    let result = backend(&repo).blame(
        repo.path(),
        Some("HEAD"),
        Path::new(NEW),
        BlameOptions::default(),
        &[],
        &cancel,
        &mut |_| {},
    );
    assert!(result.is_err_and(|e| e.kind == GitErrorKind::Cancelled));

    // The last change finds the version a commit holds.
    let be = backend(&repo);
    let names = [PathBuf::from(NEW), PathBuf::from(OLD)];
    let find = |rev: &str| {
        be.last_change(repo.path(), rev, &names, &CancelToken::new())
            .expect("log")
    };
    let rev = |rev: &str| repo.git(&["rev-parse", rev]).trim().to_owned();
    assert_eq!(find("HEAD"), Some(rev("HEAD")));
    assert_eq!(find("HEAD~1"), Some(rev("HEAD~1")));
    // "Unrelated" did not change the file: its version is "Add file"'s.
    assert_eq!(find("HEAD~2"), Some(rev("HEAD~3")));
    let none = be
        .last_change(
            repo.path(),
            "HEAD",
            &[PathBuf::from("nowhere")],
            &CancelToken::new(),
        )
        .expect("log");
    assert_eq!(none, None);

    // The working copy has uncommitted lines.
    repo.write(NEW, "a\nB\nc\nd\nnew\n");
    let loader = blame(&repo, None, NEW);
    assert_eq!(
        subjects(&loader),
        [
            "Add file",
            "Rename and edit",
            "Add file",
            "Add d",
            "(uncommitted)"
        ]
    );
    let table = loader.table();
    let working = table.commit_of(4).expect("blamed");
    assert!(working.is_working());
    assert_eq!(table.age(working), 1.0);
}

/// One repository of files each blamed for one thing: whitespace and moved
/// lines, binary, missing and empty files, line states, lines copied from
/// another file, and a version's own lines (which write the file: last).
#[test]
fn blame_options_states_line_states_and_own_lines() {
    let repo = TestRepo::init();
    let moved: String = (1..=30)
        .map(|n| format!("moved line number {n}\n"))
        .collect();
    let fixed: String = (1..=10).map(|n| format!("fixed line {n}\n")).collect();
    let mut b = repo.build();
    b.commit("ws.txt", "one\ntwo\n", "Add");
    b.commit("ws.txt", "one\n    two\n", "Indent");
    b.commit("moved.txt", &format!("{moved}{fixed}"), "Add moved");
    b.commit("moved.txt", &format!("{fixed}{moved}"), "Move");
    b.commit("bin.dat", "a\0b\0c", "Add binary");
    b.commit("empty.txt", "", "Add empty");
    b.commit(
        "bin/tool",
        "#!/usr/bin/env python3\n'''opens\nstill a string'''\nx = 1\n",
        "Add tool",
    );
    b.commit(
        "src/lib.rs",
        "/* a comment\nover two lines */\nfn f() {}\n",
        "Add lib",
    );
    let first = b.commit("f.txt", "a\nb\nc\n", "Add f");
    let second = b.commit("f.txt", "a\nB\nc\nd\n", "Change b, add d");
    let built = b.finish();
    let first = built.oid(first);
    let second = built.oid(second);
    // Helpers written into big.txt, then moved out to a new file.
    let block: String = (1..=20)
        .map(|n| format!("helper code line number {n}\n"))
        .collect();
    let rest: String = (1..=20)
        .map(|n| format!("main program line number {n}\n"))
        .collect();
    repo.commit("big.txt", &format!("{rest}{block}"), "Write helpers");
    repo.write("big.txt", &rest);
    repo.write("small.txt", &format!("header\n{block}"));
    repo.git(&["add", "big.txt", "small.txt"]);
    repo.git(&["commit", "-q", "-m", "Split out"]);
    let with = |path: &str, ignore_whitespace: bool, follow: BlameFollow| {
        blame_with(
            &repo,
            Some("HEAD"),
            path,
            BlameOptions {
                ignore_whitespace,
                follow,
            },
        )
    };

    // Whitespace changes can be ignored.
    assert_eq!(
        subjects(&blame(&repo, Some("HEAD"), "ws.txt")),
        ["Add", "Indent"]
    );
    assert_eq!(
        subjects(&with("ws.txt", true, BlameFollow::Off)),
        ["Add", "Add"]
    );

    // Moved lines can be followed.
    let plain = blame(&repo, Some("HEAD"), "moved.txt");
    assert!(subjects(&plain).iter().any(|s| s == "Move"));
    let following = with("moved.txt", false, BlameFollow::InFile);
    assert!(subjects(&following).iter().all(|s| s == "Add moved"));

    // Lines copied from other files can be followed.
    let from_files = |follow: BlameFollow| {
        let loader = with("small.txt", false, follow);
        let table = loader.table();
        let from: Vec<PathBuf> = (0..table.line_count())
            .filter_map(|line| table.block_of(line).map(|b| b.path.clone()))
            .collect();
        (subjects(&loader), from)
    };
    let (in_file, _) = from_files(BlameFollow::InFile);
    assert!(in_file.iter().all(|s| s == "Split out"), "{in_file:?}");
    let (across, from) = from_files(BlameFollow::AcrossFiles);
    assert_eq!(across[0], "Split out");
    assert!(
        across[1..].iter().all(|s| s == "Write helpers"),
        "{across:?}"
    );
    assert_eq!(
        from[1],
        PathBuf::from("big.txt"),
        "the line says where it came from"
    );

    // A binary file, a missing one and an empty one are states.
    let be = backend(&repo);
    let load = |rev: Option<&str>, path: &str| {
        BlameLoader::load(
            &be,
            repo.path(),
            &request(rev, path, BlameOptions::default()),
        )
        .state()
    };
    assert_eq!(load(Some("HEAD"), "bin.dat"), BlameLoad::Binary);
    assert_eq!(load(None, "nowhere.txt"), BlameLoad::Missing);
    assert_eq!(load(Some("HEAD"), "empty.txt"), BlameLoad::Done);
    assert!(matches!(
        load(Some("HEAD"), "nowhere.txt"),
        BlameLoad::Failed(_)
    ));
    // A revision never reaches git as a flag.
    let refused = be.blame_source(
        repo.path(),
        Some("--help"),
        Path::new("bin.dat"),
        1024,
        &CancelToken::new(),
    );
    assert!(refused.is_err_and(|e| e.kind == GitErrorKind::UnknownRevision));
    let large = be
        .blame_source(
            repo.path(),
            Some("HEAD"),
            Path::new("bin.dat"),
            2,
            &CancelToken::new(),
        )
        .expect("read");
    assert!(matches!(large, BlameSource::TooLarge(_)));

    // The blamed text is coloured with its line states.
    let rust = blame(&repo, Some("HEAD"), "src/lib.rs");
    let table = rust.table();
    assert_eq!(table.syntax().language.map(|l| l.id()), Some("rust"));
    assert_eq!(table.line_state(0), LineState::default());
    assert_ne!(
        table.line_state(1),
        LineState::default(),
        "inside the comment"
    );
    assert_eq!(table.line_state(2), LineState::default());
    let source = BlameMinimap::new(&table, None);
    assert_eq!(source.syntax().language.map(|l| l.id()), Some("rust"));
    assert_eq!(
        source.row(1).left.expect("a line").state,
        table.line_state(1)
    );
    drop(table);
    // No extension: the shebang names the language.
    let python = blame(&repo, Some("HEAD"), "bin/tool");
    let table = python.table();
    assert_eq!(table.syntax().language.map(|l| l.id()), Some("python"));
    assert_ne!(
        table.line_state(2),
        LineState::default(),
        "inside the string"
    );
    drop(table);

    // A version's own lines are what its diff added.
    let own = |loader: &BlameLoader| -> Vec<bool> {
        let table = loader.table();
        (0..table.line_count())
            .map(|line| table.is_own(line))
            .collect()
    };
    // The second commit's blame: its changed and added lines.
    let loader = blame(&repo, Some(&second), "f.txt");
    assert_eq!(own(&loader), [false, true, false, true]);
    {
        let table = loader.table();
        assert_eq!(table.own_oid(), Some(second.as_str()));
        assert_eq!(table.next_own_run(0, true), Some(1));
        assert_eq!(table.next_own_run(1, true), Some(3));
        assert_eq!(table.next_own_run(3, true), Some(1), "wraps");
        // The minimap marks them as added, the focus over them.
        let marks = |source: &BlameMinimap<'_>| -> Vec<Mark> {
            (0..4)
                .map(|row| source.row(row).left.expect("a line").mark)
                .collect()
        };
        let plain = BlameMinimap::new(&table, None);
        assert_eq!(
            marks(&plain),
            [Mark::Context, Mark::Added, Mark::Context, Mark::Added]
        );
        let focused = BlameMinimap::new(&table, Some(&first));
        assert_eq!(
            marks(&focused),
            [Mark::Resolved, Mark::Added, Mark::Resolved, Mark::Added]
        );
        let both = BlameMinimap::new(&table, Some(&second));
        assert_eq!(
            marks(&both),
            [Mark::Context, Mark::Resolved, Mark::Context, Mark::Resolved]
        );
    }
    // The first commit's: every line it had.
    assert_eq!(
        own(&blame(&repo, Some(&first), "f.txt")),
        [true, true, true]
    );
    // The working copy's: the lines not committed yet, none when clean.
    assert_eq!(
        own(&blame(&repo, None, "f.txt")),
        [false, false, false, false]
    );
    repo.write("f.txt", "a\nB\nC\nd\ne\n");
    let working = blame(&repo, None, "f.txt");
    assert_eq!(own(&working), [false, false, true, false, true]);
    assert!(working
        .table()
        .own_oid()
        .is_some_and(|oid| oid.bytes().all(|b| b == b'0')));
}

/// A file written by "Write", then reformatted by "Reformat", which also
/// added a line of its own.
fn reformatted() -> TestRepo {
    let repo = TestRepo::init();
    let mut b = repo.build();
    b.commit("a.txt", "one\ntwo\nthree\n", "Write");
    b.commit("a.txt", "ONE\ntwo\nTHREE\nfour\n", "Reformat");
    b.finish();
    repo
}

/// A blame of HEAD's `a.txt` that reads the repository's skips.
fn blame_skipping(repo: &TestRepo, skip: &[String]) -> BlameLoader {
    let mut request = request(Some("HEAD"), "a.txt", BlameOptions::default());
    request.skips_from = Some(repo.path().join(".git"));
    request.skip = skip.to_vec();
    let loader = BlameLoader::load(&backend(repo), repo.path(), &request);
    assert_eq!(loader.state(), BlameLoad::Done);
    loader
}

// --- Runtime ------------------------------------------------------------------

fn open_history(rt: &mut Runtime, key: &Path, path: &str) {
    rt.open_file_history(
        key,
        FileHistoryRequest {
            path: PathBuf::from(path),
            start: None,
            start_name: String::new(),
        },
    );
    poll_until(rt, |rt, _| {
        rt.repo(key)
            .and_then(|s| s.file_history())
            .is_some_and(|h| !h.is_loading())
    });
}

fn oid_of(rt: &Runtime, key: &Path, subject: &str) -> String {
    let history = rt.repo(key).and_then(|s| s.file_history()).expect("open");
    history
        .rows(0, usize::MAX)
        .into_iter()
        .find(|v| v.subject == subject)
        .unwrap_or_else(|| panic!("no version `{subject}`"))
        .oid
}

fn blame_version(rt: &mut Runtime, key: &Path, selection: FileSelection) {
    rt.blame_file_version(key, &selection, BlameOptions::default());
    wait_blamed(rt, key);
}

fn wait_blamed(rt: &mut Runtime, key: &Path) {
    poll_until(rt, |rt, _| {
        rt.repo(key)
            .and_then(|s| s.blame())
            .is_some_and(|b| b.load() != BlameLoad::Loading)
    });
}

fn blamed(rt: &Runtime, key: &Path) -> Vec<String> {
    let blame = rt.repo(key).and_then(|s| s.blame()).expect("a blame");
    assert_eq!(blame.load(), BlameLoad::Done);
    let table = blame.table();
    (0..table.line_count())
        .map(|line| {
            table
                .commit_of(line)
                .map(|c| {
                    if c.is_working() {
                        "(uncommitted)".to_owned()
                    } else {
                        c.summary.clone()
                    }
                })
                .unwrap_or_default()
        })
        .collect()
}

/// Skipped commits on a reformatted file: the runtime saving and clearing
/// a skip first, then the backend reading the user's choices, the
/// repository's ignore file and git's config.
#[test]
fn skipped_commits_from_the_runtime_the_choices_the_file_and_the_config() {
    let repo = reformatted();
    let reformat = repo.head();
    let common = repo.path().join(".git");

    // Skipping a commit blames again and is saved for every worktree.
    let (mut rt, key) = open(&repo);
    open_history(&mut rt, &key, "a.txt");
    blame_version(&mut rt, &key, FileSelection::Working);
    assert_eq!(
        blamed(&rt, &key),
        ["Reformat", "Write", "Reformat", "Reformat"]
    );
    rt.set_blame_skip(&key, &reformat, true).expect("a job");
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key)
            .and_then(|s| s.blame())
            .is_some_and(|b| b.load() == BlameLoad::Done && b.table().skips().contains(&reformat))
    });
    assert_eq!(blamed(&rt, &key), ["Write", "Write", "Write", "Reformat"]);
    let saved = blame_skips::read_choices(&common).expect("read");
    assert!(saved.skip.contains(&reformat), "saved in the common dir");
    rt.set_blame_skip(&key, &reformat, false).expect("a job");
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key)
            .and_then(|s| s.blame())
            .is_some_and(|b| b.load() == BlameLoad::Done && b.table().skips().is_empty())
    });
    assert_eq!(
        blamed(&rt, &key),
        ["Reformat", "Write", "Reformat", "Reformat"]
    );
    rt.set_blame_skip(&key, &reformat, true).expect("a job");
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key)
            .and_then(|s| s.blame())
            .is_some_and(|b| b.load() == BlameLoad::Done && !b.table().skips().is_empty())
    });
    rt.clear_blame_skips(&key).expect("a job");
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key)
            .and_then(|s| s.blame())
            .is_some_and(|b| b.load() == BlameLoad::Done && b.table().skips().is_empty())
    });
    assert!(blame_skips::read_choices(&common).expect("read").is_empty());
    drop(rt);

    // A skipped commit's lines go to the commit before.
    let plain = blame_skipping(&repo, &[]);
    assert_eq!(
        subjects(&plain),
        ["Reformat", "Write", "Reformat", "Reformat"]
    );
    assert!(plain.table().skips().is_empty());
    let skipping = blame_skipping(&repo, std::slice::from_ref(&reformat));
    assert_eq!(subjects(&skipping), ["Write", "Write", "Write", "Reformat"]);
    let table = skipping.table();
    assert!(table.skips().contains(&reformat));
    let marked: Vec<bool> = (0..4).map(|line| table.is_skipped(line)).collect();
    assert_eq!(
        marked,
        [false, false, false, true],
        "the line only the skipped commit has stays on it, marked"
    );
    drop(table);

    // Saved choices skip and take back commits.
    blame_skips::set_skip(&common, &reformat, true, false).expect("skip");
    let skipping = blame_skipping(&repo, &[]);
    assert_eq!(subjects(&skipping), ["Write", "Write", "Write", "Reformat"]);
    assert!(
        skipping.table().skips().listed.is_empty(),
        "the user's, not listed"
    );
    // A commit the ignore file names, taken back, is blamed again.
    blame_skips::clear(&common).expect("clear");
    repo.write(".git-blame-ignore-revs", &format!("{reformat}\n"));
    blame_skips::set_skip(&common, &reformat, false, true).expect("keep");
    let kept = blame_skipping(&repo, &[]);
    assert_eq!(
        subjects(&kept),
        ["Reformat", "Write", "Reformat", "Reformat"]
    );
    assert!(kept.table().skips().named.contains(&reformat));
    blame_skips::clear(&common).expect("clear");
    let back = blame_skipping(&repo, &[]);
    assert!(
        back.table().skips().contains(&reformat),
        "Clear: the file again"
    );

    // The repository's ignore file, abbreviated with a comment (git hosts'
    // format); a name that is no commit is left out.
    repo.write(
        ".git-blame-ignore-revs",
        &format!("# Reformat\n{}\nnot-a-commit\n", &reformat[..10]),
    );
    let skipping = blame_skipping(&repo, &[]);
    assert_eq!(subjects(&skipping), ["Write", "Write", "Write", "Reformat"]);
    assert_eq!(
        skipping.table().skips().listed.iter().collect::<Vec<_>>(),
        [&reformat],
        "resolved to the full hash"
    );
    // A file git's config names counts too; a name in it that is no
    // commit and a configured file that is missing are left out, where
    // git's own blame would fail on them.
    std::fs::remove_file(repo.path().join(".git-blame-ignore-revs")).expect("remove");
    repo.write("revs.txt", &format!("{reformat}\nnot-a-commit\n"));
    repo.git(&["config", "blame.ignoreRevsFile", "revs.txt"]);
    repo.git(&["config", "--add", "blame.ignoreRevsFile", "missing.txt"]);
    let configured = blame_skipping(&repo, &[]);
    assert_eq!(
        subjects(&configured),
        ["Write", "Write", "Write", "Reformat"]
    );
    assert_eq!(configured.table().skips().listed.len(), 1);
}

/// The runtime's blame of a renamed file's versions: focusing a commit,
/// Blame before, then the working copy's blame following the file (which
/// writes it: last).
#[test]
fn the_runtime_blames_versions_focuses_and_follows_the_working_copy() {
    let repo = renamed();
    let (mut rt, key) = open(&repo);
    open_history(&mut rt, &key, NEW);
    let head = oid_of(&rt, &key, "Rename and edit");
    blame_version(&mut rt, &key, FileSelection::Version(head.clone()));
    assert_eq!(
        blamed(&rt, &key),
        ["Add file", "Rename and edit", "Add file", "Add d"]
    );
    let request = rt
        .repo(&key)
        .and_then(|s| s.blame())
        .expect("open")
        .request()
        .clone();
    assert_eq!(request.rev.as_deref(), Some(head.as_str()));
    assert_eq!(request.path, PathBuf::from(NEW));

    // Blame before finds the version the line came from: line 2 was edited
    // by the rename; before it, the file was "Add d"'s.
    let job = rt.blame_before(&key, 1).expect("the line existed before");
    let events = poll_until(&mut rt, |_, events| {
        events
            .iter()
            .any(|e| matches!(e, RuntimeEvent::BlameVersionFound { .. }))
    });
    let found = events.iter().find_map(|e| match e {
        RuntimeEvent::BlameVersionFound { oid, .. } => Some(oid.clone()),
        _ => None,
    });
    assert_eq!(found, Some(Some(oid_of(&rt, &key, "Add d"))));
    assert!(job > 0);
    // A line its commit added with the file has no version before.
    assert!(rt.blame_before(&key, 0).is_none());

    // Focusing a commit loads its details.
    let added = oid_of(&rt, &key, "Add file");
    rt.focus_blame_commit(&key, Some(&added));
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key)
            .and_then(|s| s.blame())
            .is_some_and(|b| b.details().is_some())
    });
    let blame = rt.repo(&key).and_then(|s| s.blame()).expect("open");
    assert_eq!(blame.focus(), Some(added.as_str()));
    assert_eq!(blame.details().map(|d| d.summary()), Some("Add file"));
    // An older version is blamed under its old name; the focus stays.
    let older = oid_of(&rt, &key, "Add d");
    blame_version(&mut rt, &key, FileSelection::Version(older));
    assert_eq!(
        blamed(&rt, &key),
        ["Add file", "Add file", "Add file", "Add d"]
    );
    let blame = rt.repo(&key).and_then(|s| s.blame()).expect("open");
    assert_eq!(blame.request().path, PathBuf::from(OLD));
    assert_eq!(blame.focus(), Some(added.as_str()));
    // Closing the history ends the blame.
    rt.close_file_history(&key);
    assert!(rt.repo(&key).and_then(|s| s.blame()).is_none());

    // The working copy's blame follows the file.
    repo.write(NEW, "a\nB\nc\nd\nnew\n");
    settle(&mut rt, &key);
    open_history(&mut rt, &key, NEW);
    blame_version(&mut rt, &key, FileSelection::Working);
    assert_eq!(
        blamed(&rt, &key),
        [
            "Add file",
            "Rename and edit",
            "Add file",
            "Add d",
            "(uncommitted)"
        ]
    );
    // The file changes: the next status refresh blames it again.
    repo.write(NEW, "a\nB\nc\nd\nnew\nand more\n");
    settle(&mut rt, &key);
    wait_blamed(&mut rt, &key);
    assert_eq!(blamed(&rt, &key).len(), 6);
    // A commit's blame does not run again.
    blame_version(&mut rt, &key, FileSelection::Version(head));
    repo.write(NEW, "a\n");
    settle(&mut rt, &key);
    let events = rt.poll();
    assert!(!events
        .iter()
        .any(|e| matches!(e, RuntimeEvent::BlameChanged { .. })));
    assert_eq!(blamed(&rt, &key).len(), 4);
}

#[test]
fn a_deleting_commit_has_nothing_to_blame() {
    let repo = TestRepo::init();
    repo.commit("gone.txt", "a\n", "Add");
    repo.git(&["rm", "gone.txt"]);
    repo.git(&["commit", "-m", "Delete"]);
    let (mut rt, key) = open(&repo);
    let add = repo.git(&["rev-parse", "HEAD~1"]).trim().to_owned();
    rt.open_file_history(
        &key,
        FileHistoryRequest {
            path: PathBuf::from("gone.txt"),
            start: Some("HEAD".to_owned()),
            start_name: "main".to_owned(),
        },
    );
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key)
            .and_then(|s| s.file_history())
            .is_some_and(|h| !h.is_loading())
    });
    let deleted = oid_of(&rt, &key, "Delete");
    rt.blame_file_version(
        &key,
        &FileSelection::Version(deleted),
        BlameOptions::default(),
    );
    assert!(rt.repo(&key).and_then(|s| s.blame()).is_none());
    // A history read from a fixed commit has no working copy to blame.
    rt.blame_file_version(&key, &FileSelection::Working, BlameOptions::default());
    assert!(rt.repo(&key).and_then(|s| s.blame()).is_none());
    blame_version(&mut rt, &key, FileSelection::Version(add));
    assert_eq!(blamed(&rt, &key), ["Add"]);
}
