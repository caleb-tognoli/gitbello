//! All files mode in Compare and the shelf preview on real throwaway
//! repositories: each host's list as entries, its cards, the Find count
//! and steps, F7 and what the host's own changes do to the stream.

use crate::support;

use std::path::{Path, PathBuf};

use gitbello_core::backend::{ChunkDiff, CliBackend, GitBackend};
use gitbello_core::compare::{CompareRequest, CompareSide};
use gitbello_core::diff::find::FindQuery;
use gitbello_core::diff::{CommitSide, DiffKind, DiffTarget};
use gitbello_core::folded::FoldGroup;
use gitbello_core::git::CancelToken;
use gitbello_core::jobs::{RefreshKind, RefreshSet};
use gitbello_core::runtime::{
    ChangeStop, DiffSlot, Runtime, RuntimeEvent, StreamEntry, StreamFrom, StreamHost,
};
use support::rt::{open, poll_until, succeed};
use support::TestRepo;

const C: StreamHost = StreamHost::Compare;
const S: StreamHost = StreamHost::Shelf;

fn query(text: &str) -> Option<FindQuery> {
    FindQuery::new(text, false, false)
}

fn rev(spec: &str) -> CompareSide {
    CompareSide::Rev(spec.to_owned())
}

/// `main`, then `topic` with three files changed in two commits (each
/// holding `needle` lines), and an older `a.txt` changed too.
fn topic_repo() -> (TestRepo, String) {
    let repo = TestRepo::init();
    repo.commit("a.txt", "a 1\na 2\n", "Base a");
    repo.commit("b.txt", "b 1\nb 2\n", "Base b");
    repo.branch("topic");
    repo.checkout("topic");
    repo.commit("a.txt", "a 1 needle\na 2\n", "Edit a");
    repo.write("b.txt", "b 1\nb 2 needle\nb 3\n");
    repo.write("c.txt", "c needle\nc needle again\n");
    repo.git(&["add", "-A"]);
    repo.git(&["commit", "--quiet", "-m", "Edit b, add c"]);
    let second = repo.head();
    (repo, second)
}

fn request(left: &str, right: CompareSide) -> CompareRequest {
    CompareRequest {
        left: left.to_owned(),
        right,
        mode: None,
    }
}

/// Opens `request` with Compare's All files mode on and waits for its
/// entries.
fn compare_on(repo: &TestRepo, request: CompareRequest) -> (Runtime, PathBuf) {
    let (mut rt, key) = open(repo);
    rt.set_stream(&key, C, true);
    rt.open_compare(&key, request);
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key).is_some_and(|s| {
            s.compare().is_some_and(|c| !c.is_loading()) && s.stream_entry_count(C) > 0
        })
    });
    (rt, key)
}

/// The host's entries as paths, collapsed ones marked.
fn entries(rt: &Runtime, key: &Path, host: StreamHost) -> Vec<String> {
    let state = rt.repo(key).expect("test setup");
    let list = state.stream_list(host).expect("a list");
    (0..state.stream_entry_count(host))
        .map(
            |row| match state.stream_entry(host, row).expect("test setup") {
                StreamEntry::File {
                    file, collapsed, ..
                } => {
                    let path = list.files()[file].path.to_string_lossy().replace('\\', "/");
                    if collapsed {
                        format!("{path} (collapsed)")
                    } else {
                        path
                    }
                }
                StreamEntry::Group(g) => format!("[group {g}]"),
            },
        )
        .collect()
}

fn file_of(rt: &Runtime, key: &Path, host: StreamHost, path: &str) -> usize {
    rt.repo(key)
        .expect("test setup")
        .stream_list(host)
        .expect("a list")
        .files()
        .iter()
        .position(|f| f.path == Path::new(path))
        .unwrap_or_else(|| panic!("{path} in the stream"))
}

fn slot(host: StreamHost, file: usize) -> DiffSlot {
    DiffSlot::Stream(host, u32::try_from(file).expect("test setup"))
}

fn loaded(rt: &Runtime, key: &Path, host: StreamHost, file: usize) -> bool {
    rt.repo(key)
        .expect("test setup")
        .diff_in(slot(host, file))
        .is_some_and(|d| !d.is_loading() && d.diff().is_some())
}

/// Shows every entry and waits for their cards.
fn load_all(rt: &mut Runtime, key: &Path, host: StreamHost) {
    let count = rt.repo(key).expect("test setup").stream_entry_count(host);
    rt.set_stream_window(key, host, 0..count);
    poll_until(rt, |rt, _| {
        let state = rt.repo(key).expect("test setup");
        (0..state.stream_entry_count(host)).all(|row| match state.stream_entry(host, row) {
            Some(StreamEntry::File { file, .. }) => loaded(rt, key, host, file),
            _ => true,
        })
    });
}

fn wait_counted(rt: &mut Runtime, key: &Path, host: StreamHost) {
    poll_until(rt, |rt, _| {
        rt.repo(key)
            .and_then(|s| s.stream_find_info(host))
            .is_some_and(|i| i.done)
    });
}

/// One topic repository walks Compare's All files mode: the cards follow
/// the list and its filter, Find and F7 cross files, a focused commit shows
/// its own files, then the working copy side reloads a card that changed.
#[test]
fn compare_cards_find_a_focused_commit_and_the_working_copy() {
    let (repo, second) = topic_repo();
    let (mut rt, key) = compare_on(&repo, request("main", rev("topic")));

    // The cards follow the list and its filter.
    assert_eq!(entries(&rt, &key, C), ["a.txt", "b.txt", "c.txt"]);
    let generation = rt.repo(&key).unwrap().stream_generation(C);

    load_all(&mut rt, &key, C);
    let b = file_of(&rt, &key, C, "b.txt");
    let target = rt
        .repo(&key)
        .unwrap()
        .diff_in(slot(C, b))
        .unwrap()
        .target()
        .clone();
    assert_eq!(target.kind, DiffKind::Commit);
    let base = repo.git(&["rev-parse", "main"]).trim().to_owned();
    assert_eq!(
        target.commit.as_ref().and_then(|c| c.parent.as_deref()),
        Some(base.as_str()),
        "against the comparison's base"
    );

    // The filter narrows the entries; the cards and their addresses stay.
    rt.set_compare_filter(&key, "b.");
    assert_eq!(entries(&rt, &key, C), ["b.txt"]);
    let state = rt.repo(&key).unwrap();
    assert_eq!(state.stream_generation(C), generation);
    assert!(loaded(&rt, &key, C, b));
    rt.set_compare_filter(&key, "");
    assert_eq!(entries(&rt, &key, C), ["a.txt", "b.txt", "c.txt"]);

    // History's stream is another host: it stays off.
    assert!(!rt.repo(&key).unwrap().stream_on(StreamHost::Commit));

    // Find and F7 cross files.
    rt.set_stream_find(&key, C, query("needle"));
    wait_counted(&mut rt, &key, C);
    let info = rt.repo(&key).unwrap().stream_find_info(C).unwrap();
    assert_eq!(info.total, 4, "{info:?}");
    assert!(info.fallbacks.is_empty(), "one chunk reads them: {info:?}");
    assert!(info.processes <= 2, "{info:?}");

    load_all(&mut rt, &key, C);
    let (a, b, c) = (
        file_of(&rt, &key, C, "a.txt"),
        file_of(&rt, &key, C, "b.txt"),
        file_of(&rt, &key, C, "c.txt"),
    );
    let state = rt.repo(&key).unwrap();
    let step = |file, from| state.stream_find_step(C, file, from, 0, None, false, true);
    let first = step(a, StreamFrom::Top).unwrap();
    assert_eq!((first.file, first.index), (a, Some(0)));
    let into_b = step(a, StreamFrom::Row(usize::MAX)).unwrap();
    assert_eq!(into_b.file, b);
    assert_eq!(state.stream_find_ordinal(C, c, 1, false), Some(3));
    let wrapped = step(c, StreamFrom::Row(usize::MAX)).unwrap();
    assert_eq!(wrapped.file, a, "wraps around the comparison");

    let change = state
        .stream_change_step(C, a, StreamFrom::Row(usize::MAX), false, true)
        .unwrap();
    assert_eq!(change.file, b);
    assert!(matches!(change.to, ChangeStop::Row(_)));

    // A focused commit shows its own files, and back.
    let generation = |rt: &Runtime| rt.repo(&key).unwrap().stream_generation(C);
    let before = generation(&rt);
    rt.set_stream_collapsed(&key, C, 0, true);

    rt.focus_compare_commit(&key, Some(&second));
    assert_eq!(rt.repo(&key).unwrap().stream_entry_count(C), 0, "loading");
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key).unwrap().stream_entry_count(C) > 0
    });
    assert_eq!(entries(&rt, &key, C), ["b.txt", "c.txt"]);
    assert!(generation(&rt) > before);

    let during = generation(&rt);
    rt.focus_compare_commit(&key, None);
    assert_eq!(
        entries(&rt, &key, C),
        ["a.txt (collapsed)", "b.txt", "c.txt"],
        "kept by comparison"
    );
    assert!(generation(&rt) > during);

    // Against the working copy, a card loads again when its file changes.
    repo.write("a.txt", "a 1 edited\na 2\n");
    rt.open_compare(&key, request("topic", CompareSide::WorkingCopy));
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key).is_some_and(|s| {
            s.compare().is_some_and(|c| !c.is_loading()) && s.stream_entry_count(C) == 1
        })
    });
    assert_eq!(entries(&rt, &key, C), ["a.txt"]);
    load_all(&mut rt, &key, C);
    let a = file_of(&rt, &key, C, "a.txt");
    let text = |rt: &Runtime| {
        let diff = rt.repo(&key).unwrap().diff_in(slot(C, a)).unwrap();
        diff.diff()
            .map(|d| {
                d.lines(0, usize::MAX)
                    .map(|l| String::from_utf8_lossy(l.text).into_owned())
                    .collect::<Vec<_>>()
                    .join("\n")
            })
            .unwrap_or_default()
    };
    assert!(text(&rt).contains("edited"));
    let generation = rt.repo(&key).unwrap().stream_generation(C);

    repo.write("a.txt", "a 1 changed again\na 2\n");
    rt.refresh(&key, RefreshSet::EMPTY.with(RefreshKind::Status));
    poll_until(&mut rt, |rt, _| {
        loaded(rt, &key, C, a) && text(rt).contains("changed again")
    });
    assert_eq!(
        rt.repo(&key).unwrap().stream_generation(C),
        generation,
        "the same files keep their cards"
    );
}

#[test]
fn compare_groups_hide_their_cards_until_find_reveals_them() {
    let (repo, _) = topic_repo();
    repo.write("deps.lock", "needle lock\n");
    repo.git(&["add", "-A"]);
    repo.git(&["commit", "--quiet", "-m", "Lock"]);
    let (mut rt, key) = open(&repo);
    rt.set_global_folded(vec![FoldGroup::new("Lockfiles", &["*.lock"])])
        .unwrap();
    rt.set_stream(&key, C, true);
    rt.open_compare(&key, request("main", rev("topic")));
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key).unwrap().stream_entry_count(C) > 0
    });
    assert_eq!(
        entries(&rt, &key, C),
        ["a.txt", "b.txt", "c.txt", "[group 0]"]
    );
    let lock = file_of(&rt, &key, C, "deps.lock");
    assert_eq!(rt.repo(&key).unwrap().stream_entry_of_file(C, lock), None);
    assert_eq!(rt.repo(&key).unwrap().stream_order(C).last(), Some(&lock));

    rt.stream_reveal(&key, C, lock);
    assert_eq!(
        entries(&rt, &key, C),
        ["a.txt", "b.txt", "c.txt", "[group 0]", "deps.lock"],
        "opened in the list too, the card open"
    );
    assert!(rt.repo(&key).unwrap().compare().unwrap().rows().groups()[0].open);
}

#[test]
fn shelf_cards_show_tracked_staged_and_untracked_files() {
    let repo = TestRepo::init();
    repo.commit("tracked.txt", "one\n", "Base tracked");
    repo.commit("staged.txt", "s\n", "Base staged");
    repo.write("tracked.txt", "one needle\n");
    repo.write("staged.txt", "s needle\n");
    repo.git(&["add", "staged.txt"]);
    repo.write("new.txt", "new needle\n");
    let (mut rt, key) = open(&repo);
    let paths = vec![
        PathBuf::from("staged.txt"),
        PathBuf::from("tracked.txt"),
        PathBuf::from("new.txt"),
    ];
    let job = rt.shelve(&key, paths, "three kinds");
    succeed(&mut rt, &key, job);
    let oid = rt.repo(&key).unwrap().shelves()[0].oid.clone();

    rt.set_stream(&key, S, true);
    rt.set_stream_shelf(&key, Some(&oid));
    assert_eq!(
        rt.repo(&key).unwrap().stream_entry_count(S),
        0,
        "files not read yet"
    );
    rt.load_shelf_files(&key, &oid).expect("load");
    poll_until(&mut rt, |rt, events| {
        events
            .iter()
            .any(|e| matches!(e, RuntimeEvent::StreamChanged { host: S, .. }))
            && rt.repo(&key).unwrap().stream_entry_count(S) == 3
    });
    assert_eq!(rt.repo(&key).unwrap().stream_shelf(), Some(oid.as_str()));
    load_all(&mut rt, &key, S);
    let new = file_of(&rt, &key, S, "new.txt");
    let target = rt
        .repo(&key)
        .unwrap()
        .diff_in(slot(S, new))
        .unwrap()
        .target()
        .clone();
    assert_eq!(target.commit.map(|c| c.oid), Some(format!("{oid}^3")));

    rt.set_stream_find(&key, S, query("needle"));
    wait_counted(&mut rt, &key, S);
    let info = rt.repo(&key).unwrap().stream_find_info(S).unwrap();
    assert_eq!(info.total, 3, "{info:?}");

    // Another shelf (none here): the stream empties and its cards go.
    let generation = rt.repo(&key).unwrap().stream_generation(S);
    rt.set_stream_shelf(&key, None);
    assert_eq!(rt.repo(&key).unwrap().stream_entry_count(S), 0);
    assert!(rt.repo(&key).unwrap().stream_generation(S) > generation);
    assert!(rt.repo(&key).unwrap().diff_in(slot(S, new)).is_none());
}

#[test]
fn a_versions_pair_reads_its_interdiffs_in_one_chunk() {
    let repo = TestRepo::init();
    repo.commit("long.txt", "1\n2\n3\n4\n5\n6\n7\n8\n", "Base");
    repo.branch("topic");
    repo.checkout("topic");
    repo.write("long.txt", "1\n2\n3\n4\nfive\n6\n7\n8\n");
    repo.write("other.txt", "x\n");
    repo.git(&["add", "-A"]);
    repo.git(&["commit", "--quiet", "-m", "Edit"]);
    let old = repo.head();
    repo.git(&["checkout", "--quiet", "-B", "topic", "main"]);
    repo.write("long.txt", "1\n2\n3\n4\nFIVE\n6\n7\n8\n");
    repo.write("other.txt", "y\n");
    repo.git(&["add", "-A"]);
    repo.git(&["commit", "--quiet", "-m", "Edit"]);
    let new = repo.head();
    let target = |path: &str| DiffTarget {
        kind: DiffKind::Interdiff,
        path: PathBuf::from(path),
        original_path: None,
        commit: Some(CommitSide {
            oid: new.clone(),
            parent: Some(old.clone()),
        }),
        ignore_whitespace: false,
    };
    let backend = CliBackend::new(repo.app_runner());
    let targets = [target("long.txt"), target("other.txt"), target("same.txt")];
    let read = backend
        .commit_file_diffs(repo.path(), &targets, 1 << 20, 1 << 26, &CancelToken::new())
        .expect("read");
    for (target, read) in targets.iter().zip(read) {
        let ChunkDiff::Read(diff) = read else {
            panic!("{} read alone", target.path.display());
        };
        let alone = backend
            .diff(repo.path(), target, None, &CancelToken::new())
            .expect("diff");
        assert_eq!(*diff, alone, "{}", target.path.display());
    }
}
