//! History's All files mode on real repositories: the stream's rows, lazy
//! loads, supersede, eviction, collapse, Find and F7 across files, and the
//! per-card calls on stream files.

use crate::support;

use std::path::{Path, PathBuf};

use gitbello_core::backend::{ChunkDiff, CliBackend, GitBackend, ALONE_BINARY};
use gitbello_core::config::Config;
use gitbello_core::diff::find::FindQuery;
use gitbello_core::diff::version::VersionSide;
use gitbello_core::diff::{CommitSide, DiffContent, DiffKind, DiffTarget, Expand};
use gitbello_core::folded::{FoldGroup, FoldList};
use gitbello_core::git::CancelToken;
use gitbello_core::runtime::{
    CardRows, ChangeStop, DiffSlot, FindSlot, Runtime, RuntimeEvent, StreamEntry, StreamFrom,
    StreamHost, STREAM_MAX_LOADING,
};
use support::rt::{open, poll_until};
use support::TestRepo;

/// History's stream: these tests drive the commit host.
const H: StreamHost = StreamHost::Commit;

/// A PNG signature and IHDR of `width` × `height`, then `tag` so versions differ.
fn png(width: u32, height: u32, tag: &str) -> Vec<u8> {
    let mut bytes = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
    bytes.extend_from_slice(&width.to_be_bytes());
    bytes.extend_from_slice(&height.to_be_bytes());
    bytes.extend_from_slice(&[8, 6, 0, 0, 0]);
    bytes.extend_from_slice(tag.as_bytes());
    bytes
}

fn put(repo: &TestRepo, file: &str, bytes: &[u8]) {
    std::fs::write(repo.path().join(file), bytes).expect("write the file");
}

fn commit_all(repo: &TestRepo, message: &str) -> String {
    repo.git(&["add", "-A"]);
    repo.git(&["commit", "--quiet", "-m", message]);
    repo.head()
}

/// `count` numbered lines, `changed` ones (1-based) edited.
fn lines(count: u32, changed: &[u32], word: &str) -> String {
    (1..=count)
        .map(|n| {
            if changed.contains(&n) {
                format!("line {n} {word}\n")
            } else {
                format!("line {n}\n")
            }
        })
        .collect()
}

fn lockfiles() -> FoldGroup {
    FoldGroup::new("Lockfiles", &["*.lock"])
}

fn query(text: &str) -> Option<FindQuery> {
    FindQuery::new(text, false, false)
}

/// Opens `repo` with All files mode on, showing commit `oid`.
fn stream_on(repo: &TestRepo, oid: &str) -> (Runtime, PathBuf) {
    let (mut rt, key) = open(repo);
    rt.set_stream(&key, H, true);
    show(&mut rt, &key, oid);
    (rt, key)
}

fn show(rt: &mut Runtime, key: &Path, oid: &str) {
    rt.load_commit(key, oid);
    poll_until(rt, |rt, _| {
        rt.repo(key).is_some_and(|s| {
            s.commit().is_some_and(|c| c.oid == oid) && s.stream_entry_count(H) > 0
        })
    });
}

fn file_of(rt: &Runtime, key: &Path, path: &str) -> usize {
    let commit = rt
        .repo(key)
        .expect("test setup")
        .commit()
        .expect("test setup");
    commit
        .files
        .iter()
        .position(|f| f.path == Path::new(path))
        .unwrap_or_else(|| panic!("{path} in the commit"))
}

fn slot(file: usize) -> DiffSlot {
    DiffSlot::Stream(H, u32::try_from(file).expect("test setup"))
}

/// The stream's rows: paths, `(collapsed)`, and `[group]` headers.
fn entries(rt: &Runtime, key: &Path) -> Vec<String> {
    let state = rt.repo(key).expect("test setup");
    let commit = state.commit().expect("test setup");
    (0..state.stream_entry_count(H))
        .map(
            |row| match state.stream_entry(H, row).expect("test setup") {
                StreamEntry::File {
                    file, collapsed, ..
                } => {
                    let path = commit.files[file].path.display().to_string();
                    if collapsed {
                        format!("{path} (collapsed)")
                    } else {
                        path
                    }
                }
                StreamEntry::Group(g) => {
                    let group = &state.commit_rows().groups()[g];
                    let open = if group.open { "open" } else { "closed" };
                    format!("[{} {open}]", group.name)
                }
            },
        )
        .collect()
}

fn kept(rt: &Runtime, key: &Path, file: usize) -> bool {
    rt.repo(key)
        .expect("test setup")
        .diff_in(slot(file))
        .is_some()
}

fn loaded(rt: &Runtime, key: &Path, file: usize) -> bool {
    rt.repo(key)
        .expect("test setup")
        .diff_in(slot(file))
        .is_some_and(|d| !d.is_loading() && (d.diff().is_some() || d.error().is_some()))
}

fn wait_loaded(rt: &mut Runtime, key: &Path, files: &[usize]) {
    poll_until(rt, |rt, _| files.iter().all(|&f| loaded(rt, key, f)));
}

/// Shows every row and waits until every open file loaded.
fn load_all(rt: &mut Runtime, key: &Path) {
    let count = rt.repo(key).expect("test setup").stream_entry_count(H);
    rt.set_stream_window(key, H, 0..count);
    poll_until(rt, |rt, _| {
        let state = rt.repo(key).expect("test setup");
        (0..state.stream_entry_count(H)).all(|row| match state.stream_entry(H, row) {
            Some(StreamEntry::File {
                file,
                collapsed: false,
                ..
            }) => loaded(rt, key, file),
            _ => true,
        })
    });
}

/// `count` files `f00.txt`… each changed by the head commit.
fn many_files(count: usize) -> (TestRepo, String) {
    let repo = TestRepo::init();
    for i in 0..count {
        put(
            &repo,
            &format!("f{i:02}.txt"),
            lines(10, &[], "").as_bytes(),
        );
    }
    commit_all(&repo, "base");
    for i in 0..count {
        put(
            &repo,
            &format!("f{i:02}.txt"),
            lines(10, &[5], "changed").as_bytes(),
        );
    }
    let head = commit_all(&repo, "change every file");
    (repo, head)
}

#[test]
fn rows_follow_the_file_list_and_its_folded_groups() {
    let repo = TestRepo::init();
    repo.commit("a.rs", "a\n", "base");
    put(&repo, "Cargo.lock", b"lock\n");
    put(&repo, "b.rs", b"b\n");
    put(&repo, "z.lock", b"z\n");
    let head = commit_all(&repo, "second");
    let (mut rt, key) = open(&repo);
    rt.set_global_folded(vec![lockfiles()]).unwrap();
    rt.set_stream(&key, H, true);
    show(&mut rt, &key, &head);

    assert_eq!(entries(&rt, &key), ["b.rs", "[Lockfiles closed]"]);
    rt.poll();
    rt.set_fold_open(&key, FoldList::Commit, "Lockfiles", true);
    let events = rt.poll();
    assert!(
        events
            .iter()
            .any(|e| matches!(e, RuntimeEvent::StreamChanged { .. })),
        "opening a group lays the stream out again: {events:?}"
    );
    assert_eq!(
        entries(&rt, &key),
        [
            "b.rs",
            "[Lockfiles open]",
            "Cargo.lock (collapsed)",
            "z.lock (collapsed)"
        ],
        "folded files start collapsed"
    );
    let state = rt.repo(&key).unwrap();
    let lock = file_of(&rt, &key, "z.lock");
    assert_eq!(state.stream_entry_of_file(H, lock), Some(3));
    assert!(matches!(
        state.stream_entry(H, 2),
        Some(StreamEntry::File { folded: true, .. })
    ));
}

#[test]
fn a_window_loads_its_open_files_from_the_top_a_few_at_a_time() {
    let (repo, head) = many_files(20);
    let (mut rt, key) = stream_on(&repo, &head);
    rt.set_stream_collapsed(&key, H, 2, true);
    rt.set_stream_window(&key, H, 0..10);

    let state = rt.repo(&key).unwrap();
    assert_eq!(state.stream_loading(H), STREAM_MAX_LOADING);
    let started: Vec<usize> = (0..20).filter(|&f| kept(&rt, &key, f)).collect();
    assert_eq!(
        started,
        [0, 1, 3, 4, 5, 6],
        "the top first, collapsed skipped"
    );

    wait_loaded(&mut rt, &key, &[0, 1, 3, 4, 5, 6, 7, 8, 9]);
    assert!(!kept(&rt, &key, 2), "a collapsed file does not load");
    assert!(
        (10..20).all(|f| !kept(&rt, &key, f)),
        "nothing past the window"
    );
    let card = rt.repo(&key).unwrap().diff_in(slot(4)).unwrap();
    assert_eq!(card.diff().unwrap().additions, 1);
    assert_eq!(card.target().kind, DiffKind::Commit);
    assert!(card.layout().row_count(false) > 0);
    assert!(card.layout().row_count(true) > 0);

    // Opening the collapsed card in the window loads it.
    rt.set_stream_collapsed(&key, H, 2, false);
    wait_loaded(&mut rt, &key, &[2]);
}

#[test]
fn a_new_window_drops_the_loads_the_old_one_started() {
    let (repo, head) = many_files(20);
    let (mut rt, key) = stream_on(&repo, &head);
    rt.set_stream_window(&key, H, 0..6);
    assert!((0..6).all(|f| kept(&rt, &key, f)));
    rt.set_stream_window(&key, H, 14..20);
    assert!(
        (0..6).all(|f| !kept(&rt, &key, f)),
        "loads of the old window are dropped"
    );
    wait_loaded(&mut rt, &key, &[14, 15, 16, 17, 18, 19]);
    poll_until(&mut rt, |rt, _| rt.pending_jobs() == 0);
    rt.poll();
    assert!(
        (0..6).all(|f| !kept(&rt, &key, f)),
        "late results of dropped loads are not kept"
    );
}

#[test]
fn files_far_from_the_window_go_past_the_budget() {
    let (repo, head) = many_files(20);
    let (mut rt, key) = stream_on(&repo, &head);
    rt.set_stream_budget(&key, H, 4, usize::MAX);
    for window in [0..3, 5..8, 15..18] {
        rt.set_stream_window(&key, H, window.clone());
        wait_loaded(&mut rt, &key, &window.collect::<Vec<_>>());
    }
    let kept_files: Vec<usize> = (0..20).filter(|&f| kept(&rt, &key, f)).collect();
    assert_eq!(kept_files.len(), 4, "{kept_files:?}");
    assert!(
        [15, 16, 17].iter().all(|f| kept_files.contains(f)),
        "the window's files stay: {kept_files:?}"
    );
    assert!(
        kept_files.contains(&7),
        "the nearest other file stays: {kept_files:?}"
    );

    // A byte budget too: everything out of the window goes.
    rt.set_stream_budget(&key, H, 100, 1);
    rt.set_stream_window(&key, H, 10..12);
    wait_loaded(&mut rt, &key, &[10, 11]);
    let kept_files: Vec<usize> = (0..20).filter(|&f| kept(&rt, &key, f)).collect();
    assert_eq!(kept_files, [10, 11]);
}

#[test]
fn collapse_is_kept_by_commit_and_path_and_folded_files_start_collapsed() {
    let repo = TestRepo::init();
    repo.commit("x.txt", "x\n", "base");
    put(&repo, "x.txt", b"x2\n");
    put(&repo, "y.txt", b"y\n");
    put(&repo, "z.lock", b"z\n");
    let first = commit_all(&repo, "first");
    put(&repo, "x.txt", b"x3\n");
    let second = commit_all(&repo, "second");
    let (mut rt, key) = open(&repo);
    rt.set_global_folded(vec![lockfiles()]).unwrap();
    rt.set_stream(&key, H, true);
    show(&mut rt, &key, &first);
    rt.set_fold_open(&key, FoldList::Commit, "Lockfiles", true);
    let x = file_of(&rt, &key, "x.txt");
    rt.set_stream_collapsed(&key, H, x, true);
    assert_eq!(
        entries(&rt, &key),
        [
            "x.txt (collapsed)",
            "y.txt",
            "[Lockfiles open]",
            "z.lock (collapsed)"
        ]
    );

    show(&mut rt, &key, &second);
    assert_eq!(entries(&rt, &key), ["x.txt"], "another commit's x.txt");
    show(&mut rt, &key, &first);
    assert_eq!(entries(&rt, &key)[0], "x.txt (collapsed)");

    rt.set_stream(&key, H, false);
    rt.set_stream(&key, H, true);
    assert_eq!(
        entries(&rt, &key)[0],
        "x.txt (collapsed)",
        "kept across the mode"
    );

    // Expand all skips folded files; Collapse all takes every card.
    rt.set_stream_all_collapsed(&key, H, false);
    assert_eq!(
        entries(&rt, &key),
        ["x.txt", "y.txt", "[Lockfiles open]", "z.lock (collapsed)"]
    );
    rt.set_stream_all_collapsed(&key, H, true);
    assert_eq!(
        entries(&rt, &key),
        [
            "x.txt (collapsed)",
            "y.txt (collapsed)",
            "[Lockfiles open]",
            "z.lock (collapsed)"
        ]
    );
    assert!(
        rt.repo(&key).unwrap().commit_rows().groups()[0].open,
        "groups stay as they are"
    );
}

#[test]
fn the_generation_moves_with_the_commit_and_the_mode() {
    let repo = TestRepo::init();
    let first = repo.commit("a.txt", "a\n", "first");
    let second = repo.commit("a.txt", "b\n", "second");
    let (mut rt, key) = stream_on(&repo, &first);
    let generation = |rt: &Runtime| rt.repo(&key).unwrap().stream_generation(H);
    let before = generation(&rt);
    show(&mut rt, &key, &second);
    assert!(generation(&rt) > before);
    let before = generation(&rt);
    rt.set_stream(&key, H, false);
    assert!(generation(&rt) > before);
    assert_eq!(rt.repo(&key).unwrap().stream_entry_count(H), 0);
}

#[test]
fn a_large_file_in_the_middle_waits_for_load_anyway() {
    let repo = TestRepo::init();
    repo.commit("a.txt", "a\n", "base");
    put(&repo, "a.txt", b"a2\n");
    let big: String = (0..200_000).map(|n| format!("big line {n}\n")).collect();
    assert!(big.len() > 2 * 1024 * 1024);
    put(&repo, "m-big.txt", big.as_bytes());
    put(&repo, "z.txt", b"z\n");
    let head = commit_all(&repo, "big in the middle");
    let (mut rt, key) = stream_on(&repo, &head);
    load_all(&mut rt, &key);
    let big = file_of(&rt, &key, "m-big.txt");
    let card = rt.repo(&key).unwrap().diff_in(slot(big)).unwrap();
    assert!(matches!(
        card.diff().unwrap().content,
        DiffContent::TooLarge { .. }
    ));
    let z = file_of(&rt, &key, "z.txt");
    assert_eq!(
        rt.repo(&key)
            .unwrap()
            .diff_in(slot(z))
            .unwrap()
            .diff()
            .unwrap()
            .additions,
        1,
        "the file after it loads"
    );

    rt.stream_load_full(&key, H, u32::try_from(big).unwrap());
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key)
            .unwrap()
            .diff_in(slot(big))
            .and_then(|d| d.diff())
            .is_some_and(|d| d.content == DiffContent::Text)
    });
    assert_eq!(
        rt.repo(&key)
            .unwrap()
            .diff_in(slot(big))
            .unwrap()
            .diff()
            .unwrap()
            .additions,
        200_000
    );
}

/// A commit for Find: `a.txt` with a match on a changed line and one
/// between hunks, `b.txt` without, an image, a file over the size limit
/// and a folded lock file, both with a match.
fn find_commit() -> (TestRepo, String) {
    let repo = TestRepo::init();
    let mut a = lines(40, &[], "");
    a = a.replace("line 30\n", "line 30 needle\n");
    put(&repo, "a.txt", a.as_bytes());
    put(&repo, "b.txt", b"b\n");
    put(&repo, "img.png", &png(2, 2, "one"));
    commit_all(&repo, "base");
    let a = a.replace("line 5\n", "line 5 needle\n");
    put(&repo, "a.txt", a.as_bytes());
    put(&repo, "b.txt", b"b2\n");
    put(&repo, "img.png", &png(2, 2, "two"));
    let mut big: String = (0..200_000).map(|n| format!("big line {n}\n")).collect();
    big.push_str("needle\n");
    put(&repo, "m-big.txt", big.as_bytes());
    put(&repo, "z.lock", b"needle\n");
    let head = commit_all(&repo, "find me");
    (repo, head)
}

fn find_info(rt: &Runtime, key: &Path) -> gitbello_core::runtime::StreamFindInfo {
    rt.repo(key)
        .expect("test setup")
        .stream_find_info(H)
        .expect("test setup")
}

fn wait_find(rt: &mut Runtime, key: &Path) {
    poll_until(rt, |rt, _| {
        rt.repo(key)
            .and_then(|s| s.stream_find_info(H))
            .is_some_and(|i| i.done)
    });
}

#[test]
fn find_counts_every_file_and_skips_large_ones_until_load_anyway() {
    let (repo, head) = find_commit();
    let (mut rt, key) = open(&repo);
    rt.set_global_folded(vec![lockfiles()]).unwrap();
    rt.set_stream(&key, H, true);
    show(&mut rt, &key, &head);
    rt.set_stream_find(&key, H, query("needle"));
    wait_find(&mut rt, &key);

    let info = find_info(&rt, &key);
    assert_eq!(
        info.total, 3,
        "a.txt twice and the closed group's lock file"
    );
    assert_eq!(info.files, 5);
    assert_eq!(info.counted, 5);
    assert_eq!(info.too_large, 1);
    let img = file_of(&rt, &key, "img.png");
    assert_eq!(
        info.fallbacks,
        [(u32::try_from(img).unwrap(), ALONE_BINARY)],
        "only the image is read alone"
    );
    assert!(
        info.processes <= 4,
        "one diff-tree, the image, one cat-file: {}",
        info.processes
    );
    let a = file_of(&rt, &key, "a.txt");
    let found = rt.repo(&key).unwrap().stream_file_found(H, a).unwrap();
    assert_eq!(found.count, 2);
    assert_eq!(found.positions.len(), 2);
    assert!(found.positions[0] < found.positions[1]);

    let big = file_of(&rt, &key, "m-big.txt");
    rt.stream_load_full(&key, H, u32::try_from(big).unwrap());
    wait_find(&mut rt, &key);
    assert_eq!(find_info(&rt, &key).total, 4, "counted once loaded whole");
    assert_eq!(find_info(&rt, &key).too_large, 0);
}

#[test]
fn the_chunk_read_matches_reading_each_file_alone() {
    let repo = TestRepo::init();
    put(&repo, "keep.txt", lines(30, &[], "").as_bytes());
    put(&repo, "old name.txt", lines(20, &[], "").as_bytes());
    put(&repo, "img.png", &png(2, 2, "one"));
    put(&repo, "big.txt", lines(200, &[], "").as_bytes());
    commit_all(&repo, "base");
    put(&repo, "keep.txt", lines(30, &[3, 25], "edited").as_bytes());
    repo.git(&["mv", "old name.txt", "new näme.txt"]);
    put(&repo, "new näme.txt", lines(20, &[10], "moved").as_bytes());
    put(&repo, "img.png", &png(2, 2, "two"));
    let every_fourth: Vec<u32> = (1..=200).step_by(4).collect();
    put(&repo, "big.txt", lines(200, &every_fourth, "x").as_bytes());
    put(&repo, "added.txt", b"new\n");
    let head = commit_all(&repo, "many kinds");
    let backend = CliBackend::new(repo.app_runner());
    let cancel = CancelToken::new();
    let details = backend.commit_details(repo.path(), &head, &cancel).unwrap();
    let targets: Vec<DiffTarget> = details
        .files
        .iter()
        .map(|f| DiffTarget {
            kind: DiffKind::Commit,
            path: f.path.clone(),
            original_path: f.original_path.clone(),
            commit: Some(CommitSide {
                oid: details.oid.clone(),
                parent: details.parents.first().cloned(),
            }),
            ignore_whitespace: false,
        })
        .collect();
    let limit = 600;
    let chunk = backend
        .commit_file_diffs(repo.path(), &targets, limit, 1 << 20, &cancel)
        .unwrap();
    assert_eq!(chunk.len(), targets.len());
    for (target, read) in targets.iter().zip(chunk) {
        let alone = backend
            .diff(repo.path(), target, Some(limit), &cancel)
            .unwrap();
        match read {
            ChunkDiff::Read(diff) => {
                let name = target.path.display();
                assert_eq!(diff.content, alone.content, "{name}");
                assert_eq!(diff.additions, alone.additions, "{name}");
                assert_eq!(diff.deletions, alone.deletions, "{name}");
                assert_eq!(diff.hunks, alone.hunks, "{name}");
                assert_eq!(diff.line_count(), alone.line_count(), "{name}");
                assert_eq!(diff.header.old_oid, alone.header.old_oid, "{name}");
                assert_eq!(diff.header.renamed_from, alone.header.renamed_from);
            }
            ChunkDiff::Alone(why) => {
                assert_eq!(target.path, Path::new("img.png"), "only the image");
                assert_eq!(why, ALONE_BINARY);
            }
        }
    }
    let big = targets
        .iter()
        .position(|t| t.path == Path::new("big.txt"))
        .unwrap();
    let again = backend
        .commit_file_diffs(repo.path(), &targets, limit, 1 << 20, &cancel)
        .unwrap();
    assert!(
        matches!(&again[big], ChunkDiff::Read(d) if matches!(d.content, DiffContent::TooLarge { .. })),
        "a section past the limit is too large, like a card"
    );
    // Past the chunk's cap every file is read alone.
    let capped = backend
        .commit_file_diffs(repo.path(), &targets, limit, 100, &cancel)
        .unwrap();
    assert!(capped.iter().all(|r| matches!(r, ChunkDiff::Alone(_))));

    // Blobs in one batch: present, missing and over the limit.
    let keep = targets
        .iter()
        .position(|t| t.path == Path::new("keep.txt"))
        .unwrap();
    let keep_old = backend
        .diff(repo.path(), &targets[keep], None, &cancel)
        .unwrap()
        .header
        .old_oid
        .unwrap();
    let blobs = backend
        .blobs(
            repo.path(),
            &[
                keep_old.clone(),
                "0123456789012345678901234567890123456789".into(),
                keep_old.clone(),
            ],
            usize::MAX,
            &cancel,
        )
        .unwrap();
    assert_eq!(blobs.len(), 3);
    assert!(blobs[0]
        .as_ref()
        .is_some_and(|b| b.starts_with(b"line 1\n")));
    assert_eq!(blobs[1], None);
    assert_eq!(blobs[0], blobs[2]);
    let small = backend
        .blobs(repo.path(), &[keep_old], 10, &cancel)
        .unwrap();
    assert_eq!(small, [None]);
}

#[test]
fn find_steps_across_files_into_closed_groups_and_gaps_and_wraps() {
    let (repo, head) = find_commit();
    let (mut rt, key) = open(&repo);
    rt.set_global_folded(vec![lockfiles()]).unwrap();
    rt.set_stream(&key, H, true);
    show(&mut rt, &key, &head);
    rt.set_stream_find(&key, H, query("needle"));
    load_all(&mut rt, &key);
    wait_find(&mut rt, &key);
    let a = file_of(&rt, &key, "a.txt");
    let lock = file_of(&rt, &key, "z.lock");
    // The old file is read for the lines between hunks.
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key)
            .unwrap()
            .with_found(FindSlot::Diff(slot(a)), false, |found, _| found.len())
            == Some(2)
    });

    let step = |rt: &Runtime, file, from, forward| {
        rt.repo(&key)
            .unwrap()
            .stream_find_step(H, file, from, 0, None, false, forward)
            .unwrap()
    };
    let first = step(&rt, a, StreamFrom::Top, true);
    assert_eq!((first.file, first.index), (a, Some(0)));
    assert_eq!(
        rt.repo(&key).unwrap().stream_find_ordinal(H, a, 1, false),
        Some(1)
    );

    // The second match sits in a collapsed gap; revealing it opens the gap.
    let placed = |rt: &Runtime| {
        rt.repo(&key)
            .unwrap()
            .with_found(FindSlot::Diff(slot(a)), false, |found, rows| {
                found.locate(rows, 1)
            })
            .flatten()
            .unwrap()
    };
    let (gap, offset) = placed(&rt).gap.expect("in a gap");
    rt.reveal_found_line(&key, slot(a), gap, offset);
    poll_until(&mut rt, |rt, _| placed(rt).gap.is_none());

    // Past a.txt's last match: the lock file in the closed group, unloaded.
    let rows = rt
        .repo(&key)
        .unwrap()
        .diff_in(slot(a))
        .unwrap()
        .layout()
        .row_count(false);
    let next = step(&rt, a, StreamFrom::Row(rows), true);
    assert_eq!((next.file, next.index), (lock, None));
    rt.stream_reveal(&key, H, lock);
    assert_eq!(
        entries(&rt, &key).last().map(String::as_str),
        Some("z.lock"),
        "its group and card open"
    );
    load_all(&mut rt, &key);
    let arrived = step(&rt, lock, StreamFrom::Arrive, true);
    assert_eq!((arrived.file, arrived.index), (lock, Some(0)));
    assert_eq!(
        rt.repo(&key)
            .unwrap()
            .stream_find_ordinal(H, lock, 0, false),
        Some(2)
    );

    // Past the last match: back to the first; backward wraps the other way.
    let wrapped = step(&rt, lock, StreamFrom::Row(99), true);
    assert_eq!((wrapped.file, wrapped.index), (a, Some(0)));
    let back = step(&rt, a, StreamFrom::Top, false);
    assert_eq!((back.file, back.index), (lock, Some(0)));
}

#[test]
fn f7_steps_through_changes_then_stops_on_every_file_and_wraps() {
    let repo = TestRepo::init();
    put(&repo, "a.txt", lines(40, &[], "").as_bytes());
    put(&repo, "b.png", &png(2, 2, "one"));
    put(&repo, "c0.txt", b"same\n");
    put(&repo, "d.txt", lines(10, &[], "").as_bytes());
    commit_all(&repo, "base");
    put(&repo, "a.txt", lines(40, &[3, 30], "changed").as_bytes());
    put(&repo, "b.png", &png(2, 2, "two"));
    repo.git(&["mv", "c0.txt", "c.txt"]);
    put(&repo, "d.txt", lines(10, &[5], "changed").as_bytes());
    let head = commit_all(&repo, "kinds");
    let (mut rt, key) = stream_on(&repo, &head);
    let d = file_of(&rt, &key, "d.txt");
    rt.set_stream_collapsed(&key, H, d, true);
    load_all(&mut rt, &key);
    let (a, b, c) = (
        file_of(&rt, &key, "a.txt"),
        file_of(&rt, &key, "b.png"),
        file_of(&rt, &key, "c.txt"),
    );
    let step = |rt: &Runtime, file, from, forward| {
        let change = rt
            .repo(&key)
            .unwrap()
            .stream_change_step(H, file, from, false, forward)
            .unwrap();
        (change.file, change.to)
    };

    let (file, first) = step(&rt, a, StreamFrom::Top, true);
    let ChangeStop::Row(first) = first else {
        panic!("a change row, got {first:?}");
    };
    assert_eq!(file, a);
    let (_, second) = step(&rt, a, StreamFrom::Row(first), true);
    let ChangeStop::Row(second) = second else {
        panic!("a second block");
    };
    assert!(second > first);
    assert_eq!(
        step(&rt, a, StreamFrom::Row(second), true),
        (b, ChangeStop::Top)
    );
    assert_eq!(step(&rt, b, StreamFrom::Top, true), (c, ChangeStop::Top));
    assert_eq!(
        step(&rt, c, StreamFrom::Top, true),
        (d, ChangeStop::Load),
        "a collapsed file loads first"
    );
    rt.stream_reveal(&key, H, d);
    load_all(&mut rt, &key);
    let (file, stop) = step(&rt, d, StreamFrom::Arrive, true);
    assert_eq!(file, d);
    let ChangeStop::Row(d_row) = stop else {
        panic!("d's change");
    };
    assert_eq!(
        step(&rt, d, StreamFrom::Row(d_row), true),
        (a, ChangeStop::Row(first)),
        "wraps to the first file"
    );
    assert_eq!(
        step(&rt, a, StreamFrom::Top, false),
        (d, ChangeStop::Row(d_row)),
        "backward from the top takes the file before"
    );
    assert_eq!(
        step(&rt, a, StreamFrom::Row(second), false),
        (a, ChangeStop::Row(first))
    );
}

#[test]
fn whitespace_follows_one_file_mode_on_every_card() {
    let repo = TestRepo::init();
    put(&repo, "a.txt", b"a\nb\n");
    put(&repo, "b.txt", b"c\nd\n");
    commit_all(&repo, "base");
    put(&repo, "a.txt", b"\ta\n\tb\n");
    put(&repo, "b.txt", b"\tc\n\td\n");
    let head = commit_all(&repo, "indent");
    let mut config = Config::default();
    config.auto_fetch_minutes = 0;
    config.diff_ignore_whitespace = true;
    let mut rt = Runtime::with_runner(config, None, repo.app_runner());
    let key = rt.open(repo.path());
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key)
            .is_some_and(|s| s.status().is_some() && s.refs().is_some())
    });
    rt.set_stream(&key, H, true);
    show(&mut rt, &key, &head);
    load_all(&mut rt, &key);
    let (a, b) = (file_of(&rt, &key, "a.txt"), file_of(&rt, &key, "b.txt"));
    let whitespace_only = |rt: &Runtime, file| {
        let card = rt.repo(&key).unwrap().diff_in(slot(file)).unwrap();
        (
            card.target().ignore_whitespace,
            card.diff().unwrap().whitespace_only,
        )
    };
    assert_eq!(whitespace_only(&rt, a), (true, true));

    rt.show_whitespace(&key, slot(a));
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key)
            .unwrap()
            .diff_in(slot(a))
            .is_some_and(|d| !d.is_loading() && !d.target().ignore_whitespace)
    });
    assert_eq!(whitespace_only(&rt, a), (false, false));
    assert_eq!(whitespace_only(&rt, b), (true, true), "only that card");

    rt.set_diff_ignore_whitespace(false).unwrap();
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key)
            .unwrap()
            .diff_in(slot(b))
            .is_some_and(|d| !d.is_loading() && !d.target().ignore_whitespace)
    });
    assert_eq!(
        whitespace_only(&rt, b),
        (false, false),
        "the setting reloads it"
    );
}

#[test]
fn per_card_calls_work_on_stream_files() {
    let repo = TestRepo::init();
    put(&repo, "a.txt", lines(40, &[], "").as_bytes());
    put(&repo, "b.png", &png(3, 4, "one"));
    put(&repo, "c.md", b"# Title\n\nOne.\n\nTwo.\n\nThree.\n");
    commit_all(&repo, "base");
    put(&repo, "a.txt", lines(40, &[3, 30], "changed").as_bytes());
    put(&repo, "b.png", &png(3, 4, "two"));
    put(
        &repo,
        "c.md",
        b"# Title\n\nOne.\n\nTwo changed.\n\nThree.\n",
    );
    let head = commit_all(&repo, "kinds");
    let (mut rt, key) = stream_on(&repo, &head);
    load_all(&mut rt, &key);
    let (a, b, c) = (
        file_of(&rt, &key, "a.txt"),
        file_of(&rt, &key, "b.png"),
        file_of(&rt, &key, "c.md"),
    );

    // Lines, side by side, a gap opened and the whole file.
    let rows = |rt: &Runtime, split| {
        rt.repo(&key)
            .unwrap()
            .diff_in(slot(a))
            .unwrap()
            .layout()
            .row_count(split)
    };
    let (unified, split) = (rows(&rt, false), rows(&rt, true));
    assert!(unified > split, "{unified} unified, {split} side by side");
    rt.expand_diff(&key, slot(a), 1, Expand::All);
    poll_until(&mut rt, |rt, _| rows(rt, false) > unified);
    rt.show_whole_diff(&key, slot(a), true);
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key)
            .unwrap()
            .diff_in(slot(a))
            .is_some_and(|d| d.expansion().is_whole() && d.layout().row_count(false) >= 40)
    });

    // The image's sides and the Markdown preview.
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key)
            .unwrap()
            .diff_in(slot(b))
            .is_some_and(|d| d.images().is_some() && !d.images_pending())
    });
    let images = rt
        .repo(&key)
        .unwrap()
        .diff_in(slot(b))
        .unwrap()
        .images()
        .unwrap()
        .clone();
    assert!(matches!(
        images.new,
        gitbello_core::diff::image::SideImage::Loaded { .. }
    ));
    let preview = rt.repo(&key).unwrap().diff_in(slot(c)).unwrap();
    assert!(preview.markdown().is_some());
    assert!(!preview.preview_layout().rows().is_empty());

    // Open: the card's version is written out.
    let dir = repo
        .path()
        .join("..")
        .join(format!("stream-versions-{}", std::process::id()));
    rt.set_versions_dir(dir.clone());
    assert!(rt.open_version(&key, slot(a), VersionSide::Old).is_some());
    let events = poll_until(&mut rt, |_, ev| {
        ev.iter()
            .any(|e| matches!(e, RuntimeEvent::VersionReady { .. }))
    });
    let path = events
        .iter()
        .find_map(|e| match e {
            RuntimeEvent::VersionReady { result, .. } => Some(result.clone().unwrap()),
            _ => None,
        })
        .unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), lines(40, &[], ""));
    let _ = std::fs::remove_dir_all(dir);

    // Another commit's files start unloaded.
    let other = repo.commit("only.txt", "o\n", "other");
    show(&mut rt, &key, &other);
    assert!(rt.repo(&key).unwrap().diff_in(slot(a)).is_none());
    rt.expand_diff(&key, slot(a), 0, Expand::All);
    assert!(rt.repo(&key).unwrap().diff_in(slot(a)).is_none());
}

#[test]
fn the_overviews_cover_each_open_file_in_its_band() {
    let (repo, head) = find_commit();
    let (mut rt, key) = stream_on(&repo, &head);
    rt.set_stream_find(&key, H, query("needle"));
    load_all(&mut rt, &key);
    wait_find(&mut rt, &key);
    let state = rt.repo(&key).unwrap();
    let rows = state.stream_entry_count(H);
    let heights = vec![10.0; rows];
    let marks = state.stream_overview(H, &heights, false, rows * 10, false);
    let a = file_of(&rt, &key, "a.txt");
    let a_row = state.stream_entry_of_file(H, a).unwrap();
    assert!(marks[a_row * 10..a_row * 10 + 10].iter().any(|&m| m != 0));
    let found = state.stream_find_overview(H, &heights, rows * 10, None);
    assert!(found[a_row * 10..a_row * 10 + 10].contains(&1));
    let b = file_of(&rt, &key, "b.txt");
    let b_row = state.stream_entry_of_file(H, b).unwrap();
    assert!(found[b_row * 10..b_row * 10 + 10].iter().all(|&m| m == 0));
}

#[test]
fn find_marks_follow_a_cards_rows_and_a_collapsed_cards_header() {
    let (repo, head) = find_commit();
    let (mut rt, key) = stream_on(&repo, &head);
    rt.set_stream_find(&key, H, query("needle"));
    load_all(&mut rt, &key);
    wait_find(&mut rt, &key);
    let a = file_of(&rt, &key, "a.txt");
    let cards = CardRows {
        header: 30.0,
        row: 20.0,
        split: false,
    };
    // One strip pixel per bucket: a.txt as tall as its header and rows,
    // every other row 10 px.
    let (heights, a_row, rows) = {
        let state = rt.repo(&key).unwrap();
        let a_row = state.stream_entry_of_file(H, a).unwrap();
        let rows = state.diff_in(slot(a)).unwrap().layout().row_count(false);
        let mut heights = vec![10.0; state.stream_entry_count(H)];
        heights[a_row] = 30.0 + rows as f64 * 20.0;
        (heights, a_row, rows)
    };
    let top: usize = heights[..a_row].iter().map(|h| *h as usize).sum();
    let total: usize = heights.iter().map(|h| *h as usize).sum();
    let state = rt.repo(&key).unwrap();
    let placed: Vec<usize> = state
        .with_found(FindSlot::Diff(slot(a)), false, |found, rows| {
            (0..found.len())
                .filter_map(|i| found.locate(rows, i))
                .map(|p| p.row)
                .collect()
        })
        .unwrap();
    assert_eq!(placed.len(), 2, "line 5's match and the gap's");
    let marks = state.stream_find_overview(H, &heights, total, Some(cards));
    for row in &placed {
        let y = top + 30 + row * 20 + 10;
        assert_eq!(marks[y], 1, "row {row} of {rows}");
    }
    let band = &marks[top..top + heights[a_row] as usize];
    assert_eq!(band.iter().filter(|&&m| m == 1).count(), 2);

    // Collapsed: its header holds the mark.
    rt.set_stream_collapsed(&key, H, a, true);
    let state = rt.repo(&key).unwrap();
    let mut heights = heights;
    heights[a_row] = 30.0;
    let total: usize = heights.iter().map(|h| *h as usize).sum();
    let marks = state.stream_find_overview(H, &heights, total, Some(cards));
    assert_eq!(marks[top], 1);
    assert!(marks[top + 1..top + 30].iter().all(|&m| m == 0));
    // Without the cards' geometry: no change for a collapsed card either.
    assert_eq!(state.stream_find_overview(H, &heights, total, None)[top], 1);
}

#[test]
fn whole_file_opens_a_card_while_its_line_states_read_the_old_side() {
    // Long GDScript files: their line states read the old side (and keep
    // it for the gaps), a while after the diff loads.
    let repo = TestRepo::init();
    for name in ["a.gd", "b.gd", "c.gd"] {
        put(&repo, name, lines(20_000, &[], "").as_bytes());
    }
    commit_all(&repo, "base");
    for name in ["a.gd", "b.gd", "c.gd"] {
        put(&repo, name, lines(20_000, &[3], "changed").as_bytes());
    }
    let head = commit_all(&repo, "edit near the top");
    let (mut rt, key) = stream_on(&repo, &head);
    let a = file_of(&rt, &key, "a.gd");
    let row = rt
        .repo(&key)
        .expect("test setup")
        .stream_entry_of_file(H, a)
        .expect("a row");
    // Fewer open files than the loads in flight.
    rt.set_stream_window(&key, H, row..row + 1);
    wait_loaded(&mut rt, &key, &[a]);
    let card = |rt: &Runtime| {
        let d = rt.repo(&key).unwrap().diff_in(slot(a)).unwrap();
        (d.old_file().is_some(), d.layout().row_count(false))
    };
    let (old, before) = card(&rt);
    assert!(!old, "the line states are still reading the old side");

    rt.show_whole_diff(&key, slot(a), true);
    poll_until(&mut rt, |rt, _| card(rt).0);
    let (_, after) = card(&rt);
    assert!(
        after >= 20_000,
        "the whole file once the old side is in: {before} -> {after} rows"
    );
    assert!(rt
        .repo(&key)
        .unwrap()
        .diff_in(slot(a))
        .unwrap()
        .expansion()
        .is_whole());
}
