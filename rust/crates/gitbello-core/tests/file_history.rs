//! File history on real repositories: the path log, the names a
//! file had, its versions and their diffs, and restoring a version.

use crate::support;

use std::fs;
use std::path::{Path, PathBuf};

use gitbello_core::backend::{CliBackend, GitBackend};
use gitbello_core::diff::{DiffContent, DiffKind, DiffTarget, LineKind};
use gitbello_core::file_history::{FileHistoryLoader, FileVersion, HistoryLoad};
use gitbello_core::git::{CancelToken, GitErrorKind};
use gitbello_core::path_log::PathCommit;
use gitbello_core::repo::Change;
use gitbello_core::runtime::{
    FileHistoryRequest, FileHistoryState, FileSelection, Runtime, RuntimeEvent,
};
use support::rt::{ok, open, poll_until, settle};
use support::TestRepo;

const OLD: &str = "docs/old name.txt";
const NEW: &str = "docs/nuovo è.txt";

fn backend(repo: &TestRepo) -> CliBackend {
    CliBackend::new(repo.app_runner())
}

fn history(repo: &TestRepo, start: &str, path: &str) -> FileHistoryLoader {
    let loader = FileHistoryLoader::load(&backend(repo), repo.path(), start, Path::new(path));
    assert_eq!(loader.state(), HistoryLoad::Done, "history of {path}");
    loader
}

fn subjects(loader: &FileHistoryLoader) -> Vec<String> {
    loader.rows().iter().map(|v| v.subject.clone()).collect()
}

fn slashed(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

fn version(loader: &FileHistoryLoader, subject: &str) -> FileVersion {
    loader
        .rows()
        .iter()
        .find(|v| v.subject == subject)
        .cloned()
        .unwrap_or_else(|| panic!("no version `{subject}`"))
}

/// `main` renames the file and edits it; `side`, split off before the
/// rename, edits it under its old name and is merged afterwards.
fn renamed_with_side_edit() -> TestRepo {
    let repo = TestRepo::init();
    let mut b = repo.build();
    b.commit(OLD, "a\nb\nc\n", "Add file");
    b.commit("other.txt", "x\n", "Unrelated");
    b.commit(OLD, "a\nb\nc\nd\n", "Edit");
    b.branch("side");
    b.mv(OLD, NEW);
    b.commit(NEW, "a\nB\nc\nd\n", "Rename and edit");
    b.switch("side");
    b.commit(OLD, "a\nb\nc\nd\nside\n", "Side edit");
    b.switch("main");
    // git follows the rename and merges the side's line into the new name.
    let merged = [(NEW, Some("a\nB\nc\nd\nside\n")), (OLD, None)];
    b.merge("side", "Merge side", &merged);
    b.commit(NEW, "a\nB\nc\nd\nside\nlast\n", "Last");
    b.finish();
    repo
}

/// The path log, the loader and the version diffs on one renamed file,
/// then restoring its versions (which write the working tree: last).
#[test]
fn a_renamed_file_s_history_versions_and_restores() {
    let repo = renamed_with_side_edit();
    let backend = backend(&repo);
    let cancel = CancelToken::new();

    // The path log lists the commits of the given paths.
    let mut commits: Vec<PathCommit> = Vec::new();
    backend
        .path_log(
            repo.path(),
            "HEAD",
            &[PathBuf::from("other.txt")],
            &cancel,
            &mut |commit| commits.push(commit),
        )
        .expect("path log");
    assert_eq!(commits.len(), 1);
    assert_eq!(commits[0].subject, "Unrelated");
    assert_eq!(commits[0].author, "Ada Lövelace");
    assert_eq!(commits[0].files.len(), 1);
    assert_eq!(commits[0].files[0].change, Change::Added);
    assert_eq!(commits[0].files[0].stats, Some((1, 0)));

    // It takes a folder and several paths.
    let mut listed: Vec<String> = Vec::new();
    backend
        .path_log(
            repo.path(),
            "HEAD",
            &[PathBuf::from("docs"), PathBuf::from("other.txt")],
            &cancel,
            &mut |commit| listed.push(commit.subject),
        )
        .expect("path log");
    assert_eq!(
        listed,
        [
            "Last",
            "Merge side",
            "Side edit",
            "Rename and edit",
            "Edit",
            "Unrelated",
            "Add file"
        ]
    );

    // It refuses options; a revision git does not know lists nothing, like
    // an unborn branch.
    let paths = [PathBuf::from(NEW)];
    let err = backend
        .path_log(repo.path(), "--all", &paths, &cancel, &mut |_| {})
        .expect_err("an option is not a revision");
    assert_eq!(err.kind, GitErrorKind::UnknownRevision);
    let mut count = 0;
    backend
        .path_log(repo.path(), "no-such-branch", &paths, &cancel, &mut |_| {
            count += 1
        })
        .expect("unknown revision");
    assert_eq!(count, 0);

    // A cancelled load stops.
    let cancelled = CancelToken::new();
    cancelled.cancel();
    let err = backend
        .path_log(repo.path(), "HEAD", &paths, &cancelled, &mut |_| {})
        .expect_err("cancelled");
    assert_eq!(err.kind, GitErrorKind::Cancelled);

    // A rename keeps the commits made under the old name.
    let loader = history(&repo, "HEAD", NEW);
    assert_eq!(
        subjects(&loader),
        [
            "Last",
            "Merge side",
            "Side edit",
            "Rename and edit",
            "Edit",
            "Add file"
        ]
    );
    assert_eq!(loader.names(), [PathBuf::from(NEW), PathBuf::from(OLD)]);
    assert_eq!(loader.progress().passes, 2);

    let rename = version(&loader, "Rename and edit");
    assert_eq!(rename.change, Change::Renamed);
    assert_eq!(slashed(&rename.path), NEW);
    assert_eq!(
        rename.original_path.as_deref().map(slashed).as_deref(),
        Some(OLD)
    );
    assert_eq!(rename.stats, Some((1, 1)));

    let side = version(&loader, "Side edit");
    assert_eq!(side.change, Change::Modified);
    assert_eq!(slashed(&side.path), OLD);
    assert_eq!(side.stats, Some((1, 0)));

    let added = version(&loader, "Add file");
    assert_eq!(added.change, Change::Added);
    assert_eq!(slashed(&added.path), OLD);
    assert_eq!(added.stats, Some((3, 0)));
    assert!(added.parents.is_empty());

    // A merge row is diffed against its first parent: the side's line
    // arrives on main with the merge.
    let merge = version(&loader, "Merge side");
    assert_eq!(merge.parents.len(), 2);
    assert_eq!(merge.change, Change::Modified);
    assert_eq!(slashed(&merge.path), NEW);
    assert_eq!(merge.stats, Some((1, 0)));
    let diff = backend
        .diff(repo.path(), &merge.target(), None, &cancel)
        .expect("merge diff");
    assert_eq!(diff.content, DiffContent::Text);
    let added_lines: Vec<&[u8]> = diff
        .lines(0, 99)
        .filter(|l| l.kind == LineKind::Added)
        .map(|l| l.text)
        .collect();
    assert_eq!(added_lines, [&b"side"[..]]);

    // A version's diff follows the rename.
    let diff = backend
        .diff(repo.path(), &rename.target(), None, &cancel)
        .expect("rename diff");
    assert_eq!(diff.content, DiffContent::Text);
    let changed: Vec<(LineKind, &[u8])> = diff
        .lines(0, 99)
        .filter(|l| matches!(l.kind, LineKind::Added | LineKind::Removed))
        .map(|l| (l.kind, l.text))
        .collect();
    assert_eq!(
        changed,
        [(LineKind::Removed, &b"b"[..]), (LineKind::Added, &b"B"[..])]
    );

    // git's own follow setting changes nothing.
    repo.git(&["config", "log.follow", "true"]);
    assert_eq!(history(&repo, "HEAD", NEW).row_count(), 6);

    // Restoring a version of the renamed file writes the current name,
    // unstaged, and the backup undoes it.
    let edit = version(&loader, "Edit");
    assert_eq!(slashed(&edit.path), OLD);
    let backups = backend
        .restore_file_as(repo.path(), &edit.oid, &edit.path, Path::new(NEW), &cancel)
        .expect("restore");
    assert_eq!(
        fs::read_to_string(repo.path().join(NEW)).expect("read"),
        "a\nb\nc\nd\n"
    );
    assert!(!repo.path().join(OLD).exists(), "the old name stays gone");
    assert_eq!(backups.len(), 1);
    assert_eq!(slashed(&backups[0].0), NEW);
    assert!(!backups[0].1.is_empty());
    assert_eq!(repo.git(&["diff", "--cached", "--name-only"]), "");
    backend
        .restore_backup(repo.path(), &backups, &cancel)
        .expect("undo");
    assert_eq!(
        fs::read_to_string(repo.path().join(NEW)).expect("read"),
        "a\nB\nc\nd\nside\nlast\n"
    );

    // Restoring under the same name restores in place.
    let backups = backend
        .restore_file_as(
            repo.path(),
            &rename.oid,
            &rename.path,
            Path::new(NEW),
            &cancel,
        )
        .expect("restore");
    assert_eq!(
        fs::read_to_string(repo.path().join(NEW)).expect("read"),
        "a\nB\nc\nd\n"
    );
    assert_eq!(backups.len(), 1);
}

/// Histories that start nowhere, follow two renames, end in a deletion or
/// have no line counts, read from one repository.
#[test]
fn renames_deletions_binaries_and_missing_files() {
    let repo = TestRepo::init();
    // An unborn branch has no history.
    assert_eq!(history(&repo, "HEAD", "one.txt").row_count(), 0);

    let mut b = repo.build();
    b.commit("one.txt", "1\n2\n3\n4\n5\n", "Add one");
    b.mv("one.txt", "two.txt");
    b.commit("two.txt", "1\n2\n3\n4\n5\n6\n", "One becomes two");
    b.commit("two.txt", "1\n2\n3\n4\n5\n6\n7\n", "Edit two");
    b.mv("two.txt", "thrée.txt");
    b.commit("thrée.txt", "1\n2\n3\n4\n5\n6\n7\n8\n", "Two becomes three");
    b.commit("gone.txt", "a\n", "Add gone");
    let kept = b.commit("gone.txt", "a\nb\n", "Edit gone");
    b.rm("gone.txt");
    b.commit("other.txt", "x\n", "Delete gone");
    b.commit("pic.bin", "pic\0bin\n", "Add a picture");
    let kept = b.finish().oid(kept);

    // Two renames in a row are followed.
    let loader = history(&repo, "HEAD", "thrée.txt");
    assert_eq!(
        subjects(&loader),
        [
            "Two becomes three",
            "Edit two",
            "One becomes two",
            "Add one"
        ]
    );
    assert_eq!(
        loader.names(),
        [
            PathBuf::from("thrée.txt"),
            PathBuf::from("two.txt"),
            PathBuf::from("one.txt")
        ]
    );
    assert_eq!(loader.progress().passes, 3);
    assert_eq!(slashed(&version(&loader, "Edit two").path), "two.txt");

    // A file deleted since: its history from HEAD ends in the deletion, from
    // an older start it does not.
    let from_head = history(&repo, "HEAD", "gone.txt");
    assert_eq!(
        subjects(&from_head),
        ["Delete gone", "Edit gone", "Add gone"]
    );
    let deleted = version(&from_head, "Delete gone");
    assert_eq!(deleted.change, Change::Deleted);
    assert!(!deleted.exists());
    assert_eq!(deleted.stats, Some((0, 2)));
    let from_older = history(&repo, &kept, "gone.txt");
    assert_eq!(subjects(&from_older), ["Edit gone", "Add gone"]);

    // A binary file has no line counts.
    let loader = history(&repo, "HEAD", "pic.bin");
    assert_eq!(subjects(&loader), ["Add a picture"]);
    assert_eq!(loader.rows()[0].stats, None);

    // An unknown file has no history.
    let unknown = history(&repo, "HEAD", "no such file.txt");
    assert_eq!(unknown.row_count(), 0);
    assert_eq!(unknown.names(), [PathBuf::from("no such file.txt")]);
}

fn request(path: &str, start: Option<&str>) -> FileHistoryRequest {
    FileHistoryRequest {
        path: PathBuf::from(path),
        start: start.map(str::to_owned),
        start_name: start.map(|_| "a commit".to_owned()).unwrap_or_default(),
    }
}

/// Opens the history and waits until it is loaded.
fn open_history(rt: &mut Runtime, key: &Path, request: FileHistoryRequest) {
    rt.open_file_history(key, request);
    wait_loaded(rt, key);
}

fn wait_loaded(rt: &mut Runtime, key: &Path) {
    poll_until(rt, |rt, _| {
        rt.repo(key)
            .and_then(|s| s.file_history())
            .is_some_and(|h| !h.is_loading())
    });
}

fn shown<'a>(rt: &'a Runtime, key: &Path) -> &'a FileHistoryState {
    rt.repo(key)
        .and_then(|s| s.file_history())
        .expect("an open file history")
}

fn listed(rt: &Runtime, key: &Path) -> Vec<String> {
    let history = shown(rt, key);
    history
        .rows(0, usize::MAX)
        .into_iter()
        .map(|v| v.subject)
        .collect()
}

fn oid_of(rt: &Runtime, key: &Path, subject: &str) -> String {
    let history = shown(rt, key);
    history
        .rows(0, usize::MAX)
        .into_iter()
        .find(|v| v.subject == subject)
        .unwrap_or_else(|| panic!("no version `{subject}`"))
        .oid
}

/// Selects a version and, for a commit, waits for its details.
fn select(rt: &mut Runtime, key: &Path, selection: FileSelection) {
    rt.select_file_version(key, Some(selection.clone()));
    assert_eq!(
        shown(rt, key).selected(),
        Some(&selection),
        "the version is selected"
    );
    if let FileSelection::Version(oid) = selection {
        poll_until(rt, |rt, _| {
            shown(rt, key).details().is_some_and(|d| d.oid == oid)
        });
    }
}

/// What Open version opens: the selected version as a diff target.
fn target(rt: &Runtime, key: &Path) -> DiffTarget {
    rt.repo(key)
        .and_then(|s| s.file_version_target())
        .expect("a selected version")
}

/// The runtime on one renamed file: listing, selecting, another file, the
/// filter (refs first, then text), then a history from a fixed commit.
#[test]
fn the_runtime_lists_selects_and_filters_a_history() {
    let repo = renamed_with_side_edit();
    let before_rename = repo.git(&["rev-parse", "main~2^1"]);
    let (mut rt, key) = open(&repo);

    // Listing and showing a version.
    rt.open_file_history(&key, request(NEW, None));
    let events = poll_until(&mut rt, |rt, _| {
        rt.repo(&key)
            .and_then(|s| s.file_history())
            .is_some_and(|h| !h.is_loading())
    });
    assert!(events
        .iter()
        .any(|e| matches!(e, RuntimeEvent::FileHistoryChanged { .. })));
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, RuntimeEvent::Job { label, .. } if label == "file history")),
        "the load reports through FileHistoryChanged only"
    );
    assert_eq!(listed(&rt, &key).len(), 6);
    let state = rt.repo(&key).unwrap();
    let history = state.file_history().unwrap();
    assert_eq!(history.names(), [PathBuf::from(NEW), PathBuf::from(OLD)]);
    assert!(history.error().is_none());
    assert!(!state.file_history_has_working());
    assert_eq!(history.rows(1, 2).len(), 2);
    assert_eq!(history.rows(5, 10).len(), 1);
    assert!(history.rows(9, 3).is_empty());

    let rename = oid_of(&rt, &key, "Rename and edit");
    assert_eq!(history.index_of(&rename), Some(3));
    select(&mut rt, &key, FileSelection::Version(rename.clone()));
    let renamed = target(&rt, &key);
    assert_eq!(renamed.kind, DiffKind::Commit);
    assert_eq!(renamed.path, PathBuf::from(NEW));
    assert_eq!(renamed.original_path, Some(PathBuf::from(OLD)));
    assert_eq!(renamed.commit.map(|c| c.oid), Some(rename.clone()));
    // Another version: its own details load.
    let edit = oid_of(&rt, &key, "Edit");
    select(&mut rt, &key, FileSelection::Version(edit));
    // No diff is loaded, here or in the other slots.
    let state = rt.repo(&key).unwrap();
    assert!(state.diff().is_none());
    assert!(state.commit_diff().is_none());
    assert!(state.compare_diff().is_none());

    rt.select_file_version(&key, None);
    assert!(rt.repo(&key).unwrap().file_version_target().is_none());
    rt.close_file_history(&key);
    assert!(rt.repo(&key).unwrap().file_history().is_none());

    // Opening another file replaces the history.
    rt.open_file_history(&key, request(NEW, None));
    rt.open_file_history(&key, request("other.txt", None));
    wait_loaded(&mut rt, &key);
    assert_eq!(listed(&rt, &key), ["Unrelated"]);
    let state = rt.repo(&key).unwrap();
    assert_eq!(
        state.file_history().unwrap().request().path,
        PathBuf::from("other.txt")
    );
    settle(&mut rt, &key);
    assert_eq!(rt.pending_jobs(), 0);

    // The filter finds the versions that refs and revisions name.
    let unrelated = repo.git(&["rev-list", "-1", "--grep=Unrelated", "HEAD"]);
    let edit = repo.git(&["rev-list", "-1", "--grep=^Edit$", "HEAD"]);
    repo.git(&["tag", "v1", &unrelated]);
    repo.git(&["tag", "-a", "release-old", "-m", "Old release", &edit]);
    settle(&mut rt, &key);
    open_history(&mut rt, &key, request(NEW, None));
    let filtered = |rt: &mut Runtime, text: &str, expected: &[&str]| {
        rt.set_file_history_filter(&key, text);
        let expected: Vec<String> = expected.iter().map(|s| (*s).to_owned()).collect();
        poll_until(rt, |rt, _| listed(rt, &key) == expected);
    };
    // A tag on a commit that left the file alone: the version current there.
    filtered(&mut rt, "v1", &["Add file"]);
    // Its hash, and a commit link to it, the same.
    filtered(&mut rt, &unrelated, &["Add file"]);
    let link = format!("https://gitlab.com/g/r/-/commit/{unrelated}");
    filtered(&mut rt, &link, &["Add file"]);
    // An annotated tag's name containing the text, any case.
    filtered(&mut rt, "RELEASE", &["Edit"]);
    // A branch: its tip changed the file; the merge's subject matches.
    filtered(&mut rt, "side", &["Merge side", "Side edit"]);
    // A revision: HEAD~1 is the merge, whose version is the merge itself or
    // the newest before it.
    rt.set_file_history_filter(&key, "HEAD~1");
    poll_until(&mut rt, |rt, _| listed(rt, &key).len() == 1);
    assert!(
        ["Merge side", "Rename and edit", "Side edit"].contains(&listed(&rt, &key)[0].as_str()),
        "{:?}",
        listed(&rt, &key)
    );
    // Text naming nothing.
    filtered(&mut rt, "zzz", &[]);
    // The tags go again, so no ref name matches the text below.
    repo.git(&["tag", "-d", "v1", "release-old"]);
    rt.set_file_history_filter(&key, " ");
    settle(&mut rt, &key);

    // The filter narrows the history and hides the uncommitted changes.
    repo.write(NEW, "a\nB\nc\nd\nside\nlast\nlocal\n");
    settle(&mut rt, &key);
    open_history(&mut rt, &key, request(NEW, None));
    assert_eq!(listed(&rt, &key).len(), 6);
    assert!(rt.repo(&key).unwrap().file_history_has_working());
    let last = oid_of(&rt, &key, "Last");
    // By subject, any case.
    rt.set_file_history_filter(&key, "  EDIT ");
    let events = rt.poll();
    assert!(events
        .iter()
        .any(|e| matches!(e, RuntimeEvent::FileHistoryChanged { .. })));
    assert_eq!(listed(&rt, &key), ["Side edit", "Rename and edit", "Edit"]);
    let state = rt.repo(&key).unwrap();
    let history = state.file_history().unwrap();
    assert_eq!(history.filter(), "EDIT");
    assert_eq!((history.row_count(), history.total_count()), (3, 6));
    assert_eq!(history.index_of(&rename), Some(1));
    assert_eq!(history.index_of(&last), None);
    assert_eq!(history.rows(1, 5).len(), 2);
    assert!(history.version_of(&last).is_some());
    assert!(!state.file_history_has_working());

    // By the start of a hash, and by author.
    rt.set_file_history_filter(&key, &rename[..7]);
    assert_eq!(listed(&rt, &key), ["Rename and edit"]);
    // Fewer than 4 hex characters match a hash only when nothing else
    // does: "add" finds "Add file", not a hash starting with it; the start
    // of a hash no subject or person has finds its commits.
    rt.set_file_history_filter(&key, "add");
    assert_eq!(listed(&rt, &key), ["Add file"]);
    rt.set_file_history_filter(&key, " ");
    let versions = shown(&rt, &key).rows(0, usize::MAX);
    let has_text = |text: &str| {
        versions.iter().any(|v| {
            [&v.subject, &v.author, &v.email]
                .iter()
                .any(|field| field.to_lowercase().contains(text))
        })
    };
    let prefix = versions
        .iter()
        .flat_map(|v| [v.oid[..3].to_owned(), v.oid[..2].to_owned()])
        .find(|prefix| !has_text(prefix))
        .expect("a hash start no subject or person has");
    let expected: Vec<String> = versions
        .iter()
        .filter(|v| v.oid.starts_with(&prefix))
        .map(|v| v.subject.clone())
        .collect();
    rt.set_file_history_filter(&key, &prefix.to_uppercase());
    assert!(!expected.is_empty());
    assert_eq!(listed(&rt, &key), expected, "{prefix}");
    rt.set_file_history_filter(&key, "lövelace");
    assert_eq!(listed(&rt, &key).len(), 6);
    rt.set_file_history_filter(&key, "nothing like this");
    assert!(listed(&rt, &key).is_empty());

    // A reload keeps the filter.
    rt.set_file_history_filter(&key, "edit");
    repo.git(&["checkout", "--", NEW]);
    repo.commit(NEW, "a\nB\nc\nd\nside\nlast\nnewer\n", "Newer edit");
    settle(&mut rt, &key);
    poll_until(&mut rt, |rt, _| listed(rt, &key).len() == 4);
    assert_eq!(listed(&rt, &key)[0], "Newer edit");

    // Cleared: everything shows again.
    rt.set_file_history_filter(&key, " ");
    assert_eq!(listed(&rt, &key).len(), 7);
    assert_eq!(shown(&rt, &key).filter(), "");

    // A history from a fixed commit names the file as it was, and a commit
    // that moves HEAD does not reload it.
    open_history(&mut rt, &key, request(OLD, Some(&before_rename)));
    assert_eq!(listed(&rt, &key), ["Edit", "Add file"]);
    repo.commit("other.txt", "y\n", "Elsewhere");
    settle(&mut rt, &key);
    assert_eq!(listed(&rt, &key), ["Edit", "Add file"]);
    assert!(!rt.repo(&key).unwrap().file_history_has_working());
}

/// Waits for the uncommitted changes' line counts.
fn working_stats(rt: &mut Runtime, key: &Path, expected: Option<(u32, u32)>) {
    poll_until(rt, |rt, _| {
        rt.repo(key)
            .and_then(|s| s.file_history_working())
            .is_some_and(|w| w.stats == expected)
    });
}

/// The runtime on one renamed file as the working copy and HEAD change:
/// the uncommitted changes' row and counts, restoring, and reloads.
#[test]
fn the_runtime_follows_the_working_copy_and_head() {
    let repo = renamed_with_side_edit();
    let (mut rt, key) = open(&repo);
    open_history(&mut rt, &key, request(NEW, None));
    assert!(!rt.repo(&key).unwrap().file_history_has_working());
    assert!(rt.repo(&key).unwrap().file_history_working().is_none());

    // The uncommitted changes' row follows the status.
    repo.write(NEW, "a\nB\nc\nd\nside\nlast\nlocal\n");
    settle(&mut rt, &key);
    assert!(rt.repo(&key).unwrap().file_history_has_working());
    select(&mut rt, &key, FileSelection::Working);
    let working = target(&rt, &key);
    assert_eq!(working.kind, DiffKind::Head);
    assert_eq!(working.path, PathBuf::from(NEW));
    // Reverted: the row and its selection go.
    repo.git(&["checkout", "--", NEW]);
    settle(&mut rt, &key);
    let state = rt.repo(&key).unwrap();
    assert!(!state.file_history_has_working());
    assert!(state.file_version_target().is_none());
    assert!(state.file_history().unwrap().selected().is_none());

    // The row counts its lines: one replaced and one added, part of it
    // staged.
    repo.write(NEW, "a\nB\nc\nD\nside\nlast\n");
    repo.git(&["add", NEW]);
    repo.write(NEW, "a\nB\nc\nD\nside\nlast\nlocal\n");
    settle(&mut rt, &key);
    working_stats(&mut rt, &key, Some((2, 1)));
    let row = rt.repo(&key).unwrap().file_history_working().unwrap();
    assert_eq!(row.code, "M");
    assert_eq!(row.original_path, None);
    // Edited again without a change of status: counted again.
    repo.write(NEW, "a\nB\nc\nD\nside\nlast\nlocal\nmore\n");
    settle(&mut rt, &key);
    working_stats(&mut rt, &key, Some((3, 1)));
    // Deleted.
    fs::remove_file(repo.path().join(NEW)).expect("remove");
    settle(&mut rt, &key);
    working_stats(&mut rt, &key, Some((0, 6)));
    assert_eq!(
        rt.repo(&key).unwrap().file_history_working().unwrap().code,
        "D"
    );
    repo.git(&["checkout", "HEAD", "--", NEW]);
    settle(&mut rt, &key);
    assert!(!rt.repo(&key).unwrap().file_history_has_working());

    // Restoring a version, and undoing it.
    let edit = oid_of(&rt, &key, "Edit");
    ok(&mut rt, &key, |rt| rt.restore_file_version(&key, &edit));
    assert_eq!(
        fs::read_to_string(repo.path().join(NEW)).expect("read"),
        "a\nb\nc\nd\n"
    );
    let state = rt.repo(&key).unwrap();
    assert!(state.file_history_has_working());
    assert!(state.can_undo_discard());
    ok(&mut rt, &key, |rt| rt.undo_discard(&key));
    assert_eq!(
        fs::read_to_string(repo.path().join(NEW)).expect("read"),
        "a\nB\nc\nd\nside\nlast\n"
    );
    assert!(!rt.repo(&key).unwrap().file_history_has_working());
    assert!(rt.restore_file_version(&key, "0000").is_none());

    // A history from HEAD reloads when HEAD moves and keeps the selection.
    select(&mut rt, &key, FileSelection::Version(edit.clone()));
    repo.commit(NEW, "a\nB\nc\nd\nside\nlast\nnewer\n", "Newer");
    settle(&mut rt, &key);
    poll_until(&mut rt, |rt, _| listed(rt, &key).len() == 7);
    wait_loaded(&mut rt, &key);
    assert_eq!(listed(&rt, &key)[0], "Newer");
    let state = rt.repo(&key).unwrap();
    assert_eq!(
        state.file_history().unwrap().selected(),
        Some(&FileSelection::Version(edit))
    );
    assert!(state.file_version_target().is_some());
    // The selected commit leaves the history: its selection goes.
    let newer = oid_of(&rt, &key, "Newer");
    select(&mut rt, &key, FileSelection::Version(newer));
    repo.git(&["reset", "--quiet", "--hard", "HEAD~1"]);
    settle(&mut rt, &key);
    poll_until(&mut rt, |rt, _| listed(rt, &key).len() == 6);
    wait_loaded(&mut rt, &key);
    let state = rt.repo(&key).unwrap();
    assert!(state.file_history().unwrap().selected().is_none());
    assert!(state.file_version_target().is_none());
}

/// The runtime on files with little or no history: a deleting commit,
/// untracked files and a rename that is not committed yet.
#[test]
fn the_runtime_on_untracked_deleted_and_uncommitted_renamed_files() {
    let repo = TestRepo::init();
    let mut b = repo.build();
    b.commit("before.txt", "1\n2\n3\n", "Add before");
    b.commit("before.txt", "1\n2\n3\n4\n", "Edit before");
    b.commit("gone.txt", "a\n", "Add gone");
    b.rm("gone.txt");
    let deleted = b.commit("other.txt", "x\n", "Delete gone");
    let deleted = b.finish().oid(deleted);
    repo.write("new file.txt", "one\ntwo\n");
    repo.write("data.bin", "a\0b\n");
    let (mut rt, key) = open(&repo);

    // A deleting commit cannot be restored.
    open_history(&mut rt, &key, request("gone.txt", None));
    assert_eq!(listed(&rt, &key), ["Delete gone", "Add gone"]);
    assert!(rt.restore_file_version(&key, &deleted).is_none());

    // An untracked file has only its uncommitted changes, counted.
    open_history(&mut rt, &key, request("new file.txt", None));
    assert!(listed(&rt, &key).is_empty());
    assert!(rt.repo(&key).unwrap().file_history_has_working());
    working_stats(&mut rt, &key, Some((2, 0)));
    assert_eq!(
        rt.repo(&key).unwrap().file_history_working().unwrap().code,
        "?"
    );
    select(&mut rt, &key, FileSelection::Working);
    assert_eq!(target(&rt, &key).kind, DiffKind::Untracked);

    // An untracked binary file has no counts.
    open_history(&mut rt, &key, request("data.bin", None));
    settle(&mut rt, &key);
    working_stats(&mut rt, &key, None);

    // A rename that is not committed yet reads the old name's history and
    // counts its edit.
    repo.git(&["mv", "before.txt", "áfter.txt"]);
    settle(&mut rt, &key);
    open_history(&mut rt, &key, request("áfter.txt", None));
    assert_eq!(listed(&rt, &key), ["Edit before", "Add before"]);
    assert!(rt.repo(&key).unwrap().file_history_has_working());
    repo.write("áfter.txt", "1\n2\n3\n4\n5\n");
    settle(&mut rt, &key);
    working_stats(&mut rt, &key, Some((1, 0)));
    let row = rt.repo(&key).unwrap().file_history_working().unwrap();
    assert_eq!(row.code, "R");
    assert_eq!(row.original_path, Some(PathBuf::from("before.txt")));
}
