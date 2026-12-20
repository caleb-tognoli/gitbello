//! Core's file reads and the writes git operations need, on a repository on
//! an SSH host (the stand-in: a local sh speaking the same protocol). Every
//! path the backend gets is an `ssh://` URL, so a read or write that went
//! to the local disk instead of through `gitbello_core::files` fails here.

use crate::support;

use std::path::{Path, PathBuf};

use gitbello_core::backend::{CliBackend, CommitOptions, GitBackend, IndexWrite};
use gitbello_core::diff::image::{read_sides, SideImage};
use gitbello_core::diff::{DiffKind, DiffTarget};
use gitbello_core::files;
use gitbello_core::git::{CancelToken, GitErrorKind};
use gitbello_core::merge::{ConflictKind, ConflictOp, MergeMode};
use gitbello_core::oplog::OpLog;
use gitbello_core::ssh::{self, Host};
use support::TestRepo;

/// A local folder as a stand-in host's URL (`/c/…` on Windows, for Git Bash).
fn standin_url(host: &str, path: &Path) -> PathBuf {
    let text = support::path_arg(path);
    let host_path = match text.as_bytes() {
        [drive, b':', rest @ ..] if cfg!(windows) => format!(
            "/{}{}",
            char::from(*drive).to_ascii_lowercase(),
            String::from_utf8_lossy(rest)
        ),
        _ => text,
    };
    PathBuf::from(format!("ssh://{host}{host_path}"))
}

fn target(kind: DiffKind, path: &str) -> DiffTarget {
    DiffTarget {
        kind,
        path: PathBuf::from(path),
        original_path: None,
        commit: None,
        ignore_whitespace: false,
    }
}

/// A PNG signature and IHDR of 2 × 2, then `tag` so versions differ.
fn png(tag: &str) -> Vec<u8> {
    let mut bytes = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
    bytes.extend_from_slice(&2u32.to_be_bytes());
    bytes.extend_from_slice(&2u32.to_be_bytes());
    bytes.extend_from_slice(&[8, 6, 0, 0, 0]);
    bytes.extend_from_slice(tag.as_bytes());
    bytes
}

/// A repository with `c.txt` and `img.png` committed, its stand-in URL on
/// `host` (each test its own host, so taking one down touches no other).
fn on_host(host: &str) -> (TestRepo, PathBuf, CliBackend) {
    ssh::enable_stand_in();
    let repo = TestRepo::init();
    std::fs::write(repo.path().join("img.png"), png("one")).expect("an image");
    repo.git(&["add", "img.png"]);
    repo.commit("c.txt", "base\n", "base");
    let url = standin_url(host, repo.path());
    let backend = CliBackend::new(repo.app_runner());
    (repo, url, backend)
}

fn whole(paths: &[&str]) -> IndexWrite {
    let paths: Vec<PathBuf> = paths.iter().map(PathBuf::from).collect();
    IndexWrite {
        whole: paths.clone(),
        paths,
        ..IndexWrite::default()
    }
}

#[test]
fn reads_diffs_and_discards_on_a_host() {
    let (repo, url, backend) = on_host("reads.standin");
    let cancel = CancelToken::new();
    let local = |rel: &str| repo.path().join(rel);

    // An untracked file's diff and an image's working side, read on the host.
    std::fs::write(local("new.txt"), "hello from the host\n").unwrap();
    let diff = backend
        .diff(&url, &target(DiffKind::Untracked, "new.txt"), None, &cancel)
        .expect("the untracked diff");
    assert_eq!(diff.additions, 1);
    assert_eq!(
        diff.line(1).map(|line| line.text.to_vec()),
        Some(b"hello from the host".to_vec())
    );
    std::fs::write(local("img.png"), png("two")).unwrap();
    let image = target(DiffKind::Unstaged, "img.png");
    let diff = backend
        .diff(&url, &image, None, &cancel)
        .expect("the image diff");
    let sides = read_sides(&backend, &url, &image, &diff, None, &cancel)
        .expect("the sides")
        .expect("an image");
    match &sides.new {
        SideImage::Loaded { bytes, .. } => assert_eq!(&bytes[..], &png("two")[..]),
        other => panic!("the working side: {other:?}"),
    }

    // Discard of an untracked file, then its Undo.
    let backups = backend
        .backup(&url, &[PathBuf::from("new.txt")], &cancel)
        .unwrap();
    backend
        .discard(&url, &[], &[PathBuf::from("new.txt")], &cancel)
        .expect("the discard");
    assert!(!local("new.txt").exists());
    backend
        .restore_backup(&url, &backups, &cancel)
        .expect("the undo");
    assert_eq!(
        std::fs::read_to_string(local("new.txt")).unwrap(),
        "hello from the host\n"
    );

    // A host that stops answering: errors, never "no merge" or "not there".
    let host = Host::parse("reads.standin").unwrap();
    ssh::set_stand_in_down(&host, true);
    assert!(backend.operation(&url, &CancelToken::new()).is_err());
    assert!(files::try_exists(url.join("c.txt")).is_err());
    ssh::set_stand_in_down(&host, false);
    ssh::retry(&host);
    assert!(files::try_exists(url.join("c.txt")).unwrap());
}

#[test]
fn commits_and_amends_on_a_host() {
    let (repo, url, backend) = on_host("commit.standin");
    let cancel = CancelToken::new();
    std::fs::write(repo.path().join("new.txt"), "hello\n").unwrap();

    // A commit through a scratch index in the host's git dir, recorded in
    // the operation log there.
    let oplog = OpLog::new();
    let capture = oplog.begin(&backend, &url, "commit").expect("a capture");
    backend
        .commit_selection(
            &url,
            &whole(&["new.txt"]),
            "add new",
            CommitOptions::default(),
            &cancel,
        )
        .expect("the commit");
    let entry = oplog.finish(&backend, capture).expect("an entry");
    assert_eq!(repo.git(&["log", "-1", "--format=%s"]).trim(), "add new");
    let paths = backend.repo_paths(&url, &cancel).unwrap();
    assert!(files::is_remote(&paths.common_dir));
    let log = files::read_to_string(paths.common_dir.join("gitbello").join("oplog"))
        .expect("the log on the host");
    assert!(!log.is_empty());
    let entries = oplog.entries(&backend, &url, &cancel).unwrap();
    assert_eq!(entries.last().map(|e| e.id), Some(entry.id));

    // That commit amended: a snapshot and a scratch index in the git dir.
    std::fs::write(repo.path().join("new.txt"), "hello again\n").unwrap();
    let write = whole(&["new.txt"]);
    backend
        .prepare_amend(&url, &repo.head(), &write, &cancel)
        .expect("the amend snapshot");
    backend
        .commit_selection(
            &url,
            &write,
            "add new, amended",
            CommitOptions {
                amend: true,
                ..CommitOptions::default()
            },
            &cancel,
        )
        .expect("the amend");
    assert_eq!(
        repo.git(&["log", "-1", "--format=%s"]).trim(),
        "add new, amended"
    );
    assert_eq!(repo.git(&["rev-list", "--count", "HEAD"]).trim(), "2");
    let left: Vec<String> = std::fs::read_dir(repo.path().join(".git"))
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with("gitbello-"))
        .collect();
    assert!(left.is_empty(), "scratch files left: {left:?}");
}

#[test]
fn shelves_on_a_host() {
    let (repo, url, backend) = on_host("shelf.standin");
    let cancel = CancelToken::new();
    let local = |rel: &str| repo.path().join(rel);

    // A shelf, and one of its files restored (a scratch index and the
    // shelf lock on the host).
    std::fs::write(local("c.txt"), "shelved\n").unwrap();
    std::fs::write(local("d.txt"), "also shelved\n").unwrap();
    let shelf = backend
        .shelve(
            &url,
            &[PathBuf::from("c.txt"), PathBuf::from("d.txt")],
            "two files",
            &cancel,
        )
        .expect("the shelf")
        .expect("something shelved");
    assert!(!local("d.txt").exists());
    backend
        .restore_shelf_files(&url, &shelf, &[PathBuf::from("d.txt")], &cancel)
        .expect("one file restored");
    assert_eq!(
        std::fs::read_to_string(local("d.txt")).unwrap(),
        "also shelved\n"
    );
    assert_eq!(std::fs::read_to_string(local("c.txt")).unwrap(), "base\n");
    assert!(!local(".git/gitbello-shelf-edit.lock").exists());
}

#[test]
fn resolves_a_conflict_on_a_host() {
    let (repo, url, backend) = on_host("conflict.standin");
    let cancel = CancelToken::new();
    repo.git(&["branch", "other"]);
    repo.git(&["checkout", "-q", "other"]);
    repo.commit("c.txt", "theirs\n", "theirs");
    repo.git(&["checkout", "-q", "main"]);
    repo.commit("c.txt", "ours\n", "ours");

    // A merge conflict, read on the host, and a block choice written there.
    let err = backend
        .merge(&url, "other", MergeMode::Default, None, &cancel)
        .expect_err("a conflict");
    assert_eq!(err.kind, GitErrorKind::Conflict, "{err:?}");
    let details = backend
        .operation_details(&url, &cancel)
        .unwrap()
        .expect("a merge in progress");
    assert!(
        details.message.contains("Merge branch 'other'"),
        "{details:?}"
    );
    let file = backend
        .conflict_file(&url, Path::new("c.txt"), ConflictKind::Content, &cancel)
        .unwrap();
    assert_eq!(file.blocks.len(), 1);
    backend
        .conflict_op(
            &url,
            &ConflictOp::Write {
                path: PathBuf::from("c.txt"),
                expected: file.content.clone(),
                content: b"ours\n".to_vec(),
                stage: true,
            },
            &cancel,
        )
        .expect("the choice");
    assert_eq!(
        std::fs::read_to_string(repo.path().join("c.txt")).unwrap(),
        "ours\n"
    );
    assert_eq!(repo.git(&["ls-files", "-u"]), "");
}
