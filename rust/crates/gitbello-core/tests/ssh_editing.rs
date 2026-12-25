//! Editing files of a repository on an SSH host (the stand-in): typing and
//! saving through a dropped connection, replacing in many files, and ignore
//! rules in the host's own files (docs/SSH.md, Editing files).

use crate::support;

use std::fs;
use std::path::{Path, PathBuf};

use gitbello_core::backend::{CliBackend, GitBackend};
use gitbello_core::config::Config;
use gitbello_core::draft::EditKind;
use gitbello_core::files;
use gitbello_core::git::{CancelToken, GitErrorKind};
use gitbello_core::ignore::{IgnoreRule, IgnoreTarget, Untrack};
use gitbello_core::jobs::{RefreshKind, RefreshSet};
use gitbello_core::runtime::{
    DiffSlot, DraftOp, DraftStatus, ReplaceScope, ReplaceSummary, Runtime,
};
use gitbello_core::search::{SearchLoad, SearchQuery};
use gitbello_core::search_files::{replace_all_in_files, undo_replace, WholeFileEdit};
use gitbello_core::ssh::{self, Host};
use gitbello_core::undo_order::UndoKind;
use support::rt::{outcome, poll_until, settle, succeed};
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

/// `repo` opened as a repository on `host`.
fn open_on(host: &str, repo: &TestRepo) -> (Runtime, PathBuf) {
    ssh::enable_stand_in();
    let mut config = Config::default();
    config.auto_fetch_minutes = 0;
    let mut rt = Runtime::with_runner(config, None, repo.app_runner());
    let key = rt.open(&standin_url(host, repo.path()));
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key)
            .is_some_and(|s| s.status().is_some() && s.refs().is_some())
    });
    (rt, key)
}

fn status(rt: &Runtime, key: &Path) -> DraftStatus {
    rt.repo(key).map(|s| s.draft_status()).unwrap_or_default()
}

fn text(rt: &Runtime, key: &Path) -> String {
    rt.repo(key)
        .and_then(|s| s.draft())
        .map(|d| String::from_utf8_lossy(&d.file_bytes()).into_owned())
        .expect("a draft")
}

fn typed(text: &str, at: (usize, usize)) -> DraftOp {
    DraftOp::Replace {
        from: at,
        to: at,
        text: text.to_owned(),
        kind: EditKind::Type,
    }
}

fn up(host: &Host) {
    ssh::set_stand_in_down(host, false);
    ssh::retry(host);
}

/// The host drops with unsaved typing: typing goes on, a save fails and
/// keeps the edits (never "changed on disk"), a refresh leaves them, and
/// the save, its undo and an undo cut off by a drop all work once the host
/// answers. The Files view types in the same text the same way.
#[test]
fn typing_and_saves_survive_a_dropped_host() {
    let repo = TestRepo::init();
    repo.commit("a.txt", "one\ntwo\n", "base");
    repo.write("a.txt", "one\ntwo\nthree\n");
    let on_disk = || fs::read_to_string(repo.path().join("a.txt")).unwrap();
    let (mut rt, key) = open_on("edit.standin", &repo);
    let host = Host::parse("edit.standin").unwrap();
    rt.select_change(&key, Path::new("a.txt"), false);
    poll_until(&mut rt, |rt, _| status(rt, &key).ready);

    rt.edit_draft(&key, typed("!", (0, 3)));
    ssh::set_stand_in_down(&host, true);
    for force in [false, true] {
        let err = outcome(&mut rt, &key, |rt| rt.save_draft(&key, force)).expect("the save fails");
        assert_eq!(err.kind, GitErrorKind::SshConnect, "{err:?}");
        let s = status(&rt, &key);
        assert!(s.dirty && !s.conflict && !s.saving, "{s:?}");
    }
    rt.edit_draft(&key, typed("?", (0, 4)));
    rt.refresh(&key, RefreshSet::EMPTY.with(RefreshKind::Status));
    poll_until(&mut rt, |rt, _| rt.pending_jobs() == 0);
    let s = status(&rt, &key);
    assert!(s.dirty && !s.conflict && s.error.is_none(), "{s:?}");
    assert_eq!(text(&rt, &key), "one!?\ntwo\nthree\n");
    assert_eq!(on_disk(), "one\ntwo\nthree\n");

    up(&host);
    settle(&mut rt, &key);
    let job = rt.save_draft(&key, false);
    succeed(&mut rt, &key, job);
    settle(&mut rt, &key);
    assert_eq!(on_disk(), "one!?\ntwo\nthree\n");
    assert!(!status(&rt, &key).dirty);

    // An undo the drop cut off stays the newest one.
    ssh::set_stand_in_down(&host, true);
    let err = outcome(&mut rt, &key, |rt| rt.undo_save(&key)).expect("the undo fails");
    assert_eq!(err.kind, GitErrorKind::SshConnect, "{err:?}");
    assert_eq!(
        rt.repo(&key).and_then(|s| s.newest_undo()),
        Some(UndoKind::Save)
    );
    up(&host);
    let job = rt.undo_save(&key);
    succeed(&mut rt, &key, job);
    settle(&mut rt, &key);
    assert_eq!(on_disk(), "one\ntwo\nthree\n");
    assert_eq!(rt.repo(&key).and_then(|s| s.newest_undo()), None);

    // Saved and taken back before a refresh: git's diff is the one shown
    // before, and the draft still follows the file.
    let s = status(&rt, &key);
    assert!(s.dirty && !s.conflict, "the text stays, unsaved: {s:?}");
    rt.discard_draft(&key);
    poll_until(&mut rt, |rt, _| status(rt, &key).ready);

    // In Files: typed while the host is down, refused, then saved.
    rt.set_files_visible(&key, true);
    rt.open_in_files(&key, "a.txt", false);
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key)
            .and_then(|s| s.files_view())
            .is_some_and(|f| f.is_settled() && f.file().is_some())
    });
    assert!(rt.begin_draft(&key, DiffSlot::Files));
    poll_until(&mut rt, |rt, _| status(rt, &key).ready);
    ssh::set_stand_in_down(&host, true);
    rt.edit_draft_in(&key, DiffSlot::Files, typed("#", (0, 0)));
    let err = outcome(&mut rt, &key, |rt| rt.save_draft(&key, false)).expect("the save fails");
    assert_eq!(err.kind, GitErrorKind::SshConnect, "{err:?}");
    let files = rt.repo(&key).and_then(|s| s.files_view()).unwrap();
    let shown = files.file().and_then(|f| f.old_file()).unwrap();
    assert_eq!(shown.line(1), Some(b"#one".as_slice()), "it stays");
    up(&host);
    let job = rt.save_draft(&key, false);
    succeed(&mut rt, &key, job);
    settle(&mut rt, &key);
    assert_eq!(on_disk(), "#one\ntwo\nthree\n");
    let job = rt.undo_save(&key);
    succeed(&mut rt, &key, job);
    settle(&mut rt, &key);
    rt.discard_draft(&key);
    poll_until(&mut rt, |rt, _| status(rt, &key).ready);

    // Edited on the host under unsaved typing: a conflict, as locally.
    rt.edit_draft(&key, typed("!", (0, 3)));
    repo.write("a.txt", "one\ntwo\nthree\nfour\n");
    let job = rt.save_draft(&key, false);
    succeed(&mut rt, &key, job);
    assert!(status(&rt, &key).conflict);
    assert_eq!(on_disk(), "one\ntwo\nthree\nfour\n");
}

/// Search's Replace all over several files on a host, with a host that
/// drops before a replace and before its undo.
#[test]
fn replaces_in_a_hosts_files_and_undoes() {
    let repo = TestRepo::init();
    repo.write("a.txt", "one x\n");
    repo.write("b ü.txt", "x\r\nx x\r\n");
    fs::write(repo.path().join("bin.txt"), b"x \xe9\n").unwrap();
    let read = |path: &str| fs::read_to_string(repo.path().join(path)).unwrap();
    let (mut rt, key) = open_on("replace.standin", &repo);
    let host = Host::parse("replace.standin").unwrap();
    rt.search_repo(
        &key,
        SearchQuery {
            text: "x".to_owned(),
            ..Default::default()
        },
    );
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key)
            .and_then(|s| s.repo_search())
            .is_some_and(|s| s.load() != Some(SearchLoad::Loading) && !s.is_reloading())
    });

    ssh::set_stand_in_down(&host, true);
    let err = outcome(&mut rt, &key, |rt| {
        rt.replace_search(&key, ReplaceScope::All, "y")
    })
    .expect("nothing replaced");
    assert_eq!(err.kind, GitErrorKind::SshConnect, "{err:?}");
    assert_eq!(rt.repo(&key).and_then(|s| s.newest_undo()), None);
    up(&host);

    let job = rt.replace_search(&key, ReplaceScope::All, "y");
    succeed(&mut rt, &key, job);
    let summary = rt
        .repo(&key)
        .and_then(|s| s.search_replaced(job.unwrap()).cloned());
    assert_eq!(
        summary,
        Some(ReplaceSummary::Replaced {
            replaced: 4,
            files: 2,
            changed: Vec::new(),
            not_text: vec![PathBuf::from("bin.txt")],
            removed: 0,
            in_blocks: 0,
            stopped: None,
        })
    );
    assert_eq!(
        (read("a.txt"), read("b ü.txt")),
        ("one y\n".into(), "y\r\ny y\r\n".into())
    );

    ssh::set_stand_in_down(&host, true);
    outcome(&mut rt, &key, |rt| rt.undo_search_replace(&key)).expect("the undo fails");
    assert_eq!(
        rt.repo(&key).and_then(|s| s.newest_undo()),
        Some(UndoKind::SearchReplace)
    );
    up(&host);
    let job = rt.undo_search_replace(&key);
    succeed(&mut rt, &key, job);
    assert_eq!(
        (read("a.txt"), read("b ü.txt")),
        ("one x\n".into(), "x\r\nx x\r\n".into())
    );
}

/// A replace stopped by a file it can't write keeps what it wrote, to undo.
#[test]
fn a_replace_stopped_halfway_can_be_undone() {
    let repo = TestRepo::init();
    for file in ["a.txt", "b.txt", "c.txt"] {
        repo.write(file, "x\n");
    }
    let locked = repo.path().join("b.txt");
    let lock = |on: bool| {
        let mut perms = fs::metadata(&locked).unwrap().permissions();
        perms.set_readonly(on);
        fs::set_permissions(&locked, perms).unwrap();
    };
    lock(true);
    if fs::OpenOptions::new().write(true).open(&locked).is_ok() {
        return; // root writes read-only files
    }
    let edits: Vec<WholeFileEdit> = ["a.txt", "b.txt", "c.txt"]
        .map(|path| WholeFileEdit {
            path: path.into(),
            conflicted: false,
            counted: 1,
        })
        .into();
    let query = gitbello_core::diff::find::FindQuery::new("x", false, false).expect("a query");
    let run = |edits: &[WholeFileEdit]| {
        replace_all_in_files(repo.path(), edits, &query, "y", &CancelToken::new())
    };
    assert!(run(&edits[1..2]).is_err(), "nothing written: it failed");
    let done = run(&edits).expect("one file was written");
    lock(false);
    assert_eq!((done.replaced, done.written.len()), (1, 1));
    assert!(done.stopped.is_some() && done.unsure.is_empty());
    let read = |path: &str| fs::read_to_string(repo.path().join(path)).unwrap();
    assert_eq!(["a.txt", "b.txt", "c.txt"].map(read), ["y\n", "x\n", "x\n"]);
    let undone = undo_replace(repo.path(), &done.written).unwrap();
    assert_eq!(undone.restored, [PathBuf::from("a.txt")]);
    // Again (an undo cut off halfway runs whole): nothing left to do.
    let again = undo_replace(repo.path(), &done.written).unwrap();
    assert!(again.restored.is_empty() && again.left.is_empty());
    assert_eq!(read("a.txt"), "x\n");
}

/// Rules on a host go to the host's files: `.gitignore`, `info/exclude` and
/// the global file git reads there, set or not.
#[test]
fn ignore_rules_go_to_the_hosts_files() {
    ssh::enable_stand_in();
    let repo = TestRepo::init();
    repo.commit("a.txt", "a\n", "base");
    let url = standin_url("ignore.standin", repo.path());
    let backend = CliBackend::new(repo.app_runner());
    let unset = backend
        .global_excludes_file(&url, &CancelToken::new())
        .unwrap()
        .expect("git's default file");
    assert!(files::is_remote(&unset), "{unset:?}");
    assert!(support::path_arg(&unset).ends_with("/git/ignore"));

    let global = repo.sibling("host ignore");
    fs::write(&global, "*.bak\n").unwrap();
    repo.git(&[
        "config",
        "--global",
        "core.excludesFile",
        &support::path_arg(&global),
    ]);
    assert_eq!(
        backend
            .global_excludes_file(&url, &CancelToken::new())
            .unwrap(),
        Some(standin_url("ignore.standin", &global))
    );
    let (mut rt, key) = open_on("ignore.standin", &repo);
    let exclude = repo.path().join(".git/info/exclude");
    for (target, file) in [
        (IgnoreTarget::Global, global.clone()),
        (IgnoreTarget::Local, exclude),
        (
            IgnoreTarget::Shared {
                dir: PathBuf::new(),
            },
            repo.path().join(".gitignore"),
        ),
    ] {
        let before = fs::read_to_string(&file).ok();
        let rule = IgnoreRule {
            pattern: "*.swp".into(),
            target,
        };
        let job = rt.add_ignore_rule(&key, rule, Untrack::Keep);
        succeed(&mut rt, &key, job);
        let text = fs::read_to_string(&file).unwrap();
        assert!(text.ends_with("*.swp\n"), "{file:?}: {text}");
        let job = rt.undo_ignore(&key);
        succeed(&mut rt, &key, job);
        assert_eq!(fs::read_to_string(&file).ok(), before, "{file:?}");
    }
}
