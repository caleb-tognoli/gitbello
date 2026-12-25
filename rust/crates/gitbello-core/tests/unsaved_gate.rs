//! What can rewrite a worktree's files refuses while the ones it would
//! write have unsaved edits: nothing starts, nothing is taken off an undo
//! stack, and the files in the way are named.

use crate::support;

use std::path::{Path, PathBuf};

use gitbello_core::absorb::AbsorbSource;
use gitbello_core::apply_patch::ApplyHow;
use gitbello_core::compare::{CompareRequest, CompareSide, OnlyOn};
use gitbello_core::diff::PatchMode;
use gitbello_core::draft::EditKind;
use gitbello_core::history_edit::RewriteAction;
use gitbello_core::ignore::{IgnoreRule, IgnoreTarget, Untrack};
use gitbello_core::jobs::{JobId, RefreshSet};
use gitbello_core::merge::{BlockChoice, FileChoice, MergeMode, UndoMode};
use gitbello_core::ops::{CheckoutChanges, CheckoutTarget, PullMode, RefOp, WorktreeOp};
use gitbello_core::repo::Operation;
use gitbello_core::reset::ResetMode;
use gitbello_core::runtime::{
    BranchDelete, CleanupPick, DiffSlot, DraftOp, FileHistoryRequest, Runtime, RuntimeEvent,
    WorktreeRemoval, WriteReach,
};
use gitbello_core::search::{PreviewLoad, SearchQuery};
use gitbello_core::search_files::ReplaceScope;
use support::rt::{finish, ok, open, poll_until, settle};
use support::{path_arg, TestRepo};

const CHANGES: DiffSlot = DiffSlot::Changes;

type Start = Box<dyn Fn(&mut Runtime, &Path) -> Option<JobId>>;
/// A call with what a failed check names it.
type Case = (&'static str, Start);

/// Selects `path` in Changes and types `!` at its start.
pub fn type_in(rt: &mut Runtime, key: &Path, path: &str) {
    rt.select_change(key, Path::new(path), false);
    poll_until(rt, |rt, _| {
        let status = rt.repo(key).map(|s| s.draft_status_in(CHANGES));
        status.is_some_and(|s| s.ready && s.path == Path::new(path))
    });
    let op = DraftOp::Replace {
        from: (0, 0),
        to: (0, 0),
        text: "!".to_owned(),
        kind: EditKind::Type,
    };
    assert!(rt.edit_draft_in(key, CHANGES, op).is_some(), "{path}");
}

/// The unsaved text of `path`.
fn text(rt: &Runtime, key: &Path, path: &str) -> Option<String> {
    let draft = rt.repo(key)?.draft_of(Path::new(path))?;
    draft
        .is_dirty()
        .then(|| String::from_utf8_lossy(&draft.file_bytes()).into_owned())
}

fn read(repo: &TestRepo, path: &str) -> String {
    std::fs::read_to_string(repo.path().join(path)).unwrap_or_else(|_| "(gone)".to_owned())
}

/// `start` is refused for the unsaved edits of `path` in session `at`, and
/// only for them.
fn refused(rt: &mut Runtime, key: &Path, (at, path): (&Path, &str), what: &str, start: &Start) {
    poll_until(rt, |rt, _| rt.pending_jobs() == 0);
    rt.poll();
    let undo = rt.newest_undo_id(key);
    let before = text(rt, at, path);
    assert!(before.is_some(), "{what}: nothing unsaved");
    assert_eq!(start(rt, key), None, "{what} started");
    assert_eq!(rt.pending_jobs(), 0, "{what} left a job");
    let named: Vec<(PathBuf, PathBuf)> = rt
        .poll()
        .into_iter()
        .filter_map(|e| match e {
            RuntimeEvent::UnsavedInTheWay { repo, files } if repo == key => Some(files),
            _ => None,
        })
        .flatten()
        .map(|f| (f.repo, f.file.path))
        .collect();
    assert_eq!(named, [(at.to_path_buf(), path.into())], "{what}: named");
    assert_eq!(rt.newest_undo_id(key), undo, "{what}: the undo stack");
    assert_eq!(text(rt, at, path), before, "{what}: the typing");
}

fn shelving(path: PathBuf) -> WorktreeRemoval {
    WorktreeRemoval {
        path,
        force: true,
        shelve: true,
    }
}

fn case(
    what: &'static str,
    start: impl Fn(&mut Runtime, &Path) -> Option<JobId> + 'static,
) -> Case {
    (what, Box::new(start))
}

/// main (a commit behind its upstream) and `topic` beside it, a shelf of
/// a.txt, and a.txt and b.txt changed.
fn repo_with_everything() -> TestRepo {
    let repo = TestRepo::init();
    repo.write(".gitignore", "*.log\n");
    repo.write("a.txt", "one\ntwo\nthree\n");
    repo.write("b.txt", "bee\n");
    repo.git(&["add", "-A"]);
    repo.git(&["commit", "--quiet", "-m", "base"]);
    repo.commit("a.txt", "one\ntwo\nthree\nfour\n", "add four");
    repo.add_remote();
    repo.branch("topic");
    repo.checkout("topic");
    repo.commit("c.txt", "sea\n", "add c");
    let ahead = repo.head();
    repo.checkout("main");
    repo.git(&["update-ref", "refs/remotes/origin/main", &ahead]);
    repo.commit("d.txt", "dee\n", "local");
    repo.stash("a.txt", "shelved\n", "a shelf");
    repo.write("a.txt", "one\ntwo\nthree\nfour\nfive\n");
    repo.write("b.txt", "bee\nbuzz\n");
    repo
}

#[test]
fn what_rewrites_the_worktree_waits_for_unsaved_edits() {
    let repo = repo_with_everything();
    let head = repo.head();
    let (mut rt, key) = open(&repo);
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key)
            .is_some_and(|s| s.rewrite_reach(&head, &RewriteAction::Drop).is_ok())
    });
    let mail = repo.sibling("topic.patch");
    let patch = repo.git(&["format-patch", "--stdout", "main...topic"]);
    std::fs::write(&mail, format!("{patch}\n")).expect("the mailbox");
    type_in(&mut rt, &key, "a.txt");
    let one = head.clone();
    let of = move |f: fn(&mut Runtime, &Path, &str) -> Option<JobId>| {
        let one = one.clone();
        move |rt: &mut Runtime, key: &Path| f(rt, key, &one)
    };
    let cases = [
        case("pull", |rt, key| rt.pull(key, Some(PullMode::Merge))),
        case("switch", |rt, key| {
            let to = CheckoutTarget::Branch("topic".into());
            rt.checkout(key, to, CheckoutChanges::Bring)
        }),
        case(
            "switch to a commit",
            of(|rt, key, one| {
                rt.ref_op(
                    key,
                    RefOp::Checkout(CheckoutTarget::Detach(format!("{one}~1"))),
                )
            }),
        ),
        case("new branch", |rt, key| {
            rt.ref_op(
                key,
                RefOp::CreateBranch {
                    name: "fresh".into(),
                    start: "topic".into(),
                    checkout: true,
                },
            )
        }),
        case("merge", |rt, key| {
            rt.merge(key, "topic", MergeMode::NoFastForward, None, true)
        }),
        case("rebase", |rt, key| rt.rebase(key, "topic", true)),
        case("cherry-pick", |rt, key| {
            rt.cherry_pick(key, vec!["topic".into()], false, true)
        }),
        case(
            "revert",
            of(|rt, key, one| {
                rt.ref_op(
                    key,
                    RefOp::Revert {
                        commits: vec![one.into()],
                    },
                )
            }),
        ),
        case(
            "reset",
            of(|rt, key, one| rt.reset_head(key, &format!("{one}~1"), ResetMode::Discard, "")),
        ),
        case(
            "drop a commit",
            of(|rt, key, one| rt.rewrite_history(key, one, RewriteAction::Drop)),
        ),
        case("absorb", |rt, key| {
            rt.absorb(key, AbsorbSource::Working, false, Vec::new())
        }),
        case("fold in", of(|rt, key, one| rt.fold_in(key, one))),
        case("shelve all", |rt, key| rt.shelve(key, Vec::new(), "x")),
        case("shelve the file", |rt, key| {
            rt.shelve(key, vec!["a.txt".into()], "x")
        }),
        case("shelve the ticked", |rt, key| {
            rt.shelve_picked(key, vec!["a.txt".into()], "x")
        }),
        case("restore the shelf", |rt, key| {
            let oid = rt.repo(key)?.shelves().first()?.oid.clone();
            rt.restore_shelf(key, &oid)
        }),
        case("restore a shelved file", |rt, key| {
            let oid = rt.repo(key)?.shelves().first()?.oid.clone();
            rt.restore_shelf_files(key, &oid, &["a.txt".into()])
        }),
        case("line endings", |rt, key| {
            rt.restore_line_endings(key, vec!["a.txt".into(), "b.txt".into()])
        }),
        case("byte order mark", |rt, key| {
            rt.restore_bom(key, vec!["a.txt".into()])
        }),
        case("discard lines", |rt, key| {
            rt.apply_lines(key, &[1, 2, 3, 4, 5], PatchMode::Discard)
        }),
    ];
    for (what, start) in &cases {
        refused(&mut rt, &key, (&key, "a.txt"), what, start);
    }

    // Those that need something loaded first.
    rt.load_patch_check(&key, vec![mail]);
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key).is_some_and(|s| s.patch_check().is_some())
    });
    let commits = case("a mailbox", |rt, key| {
        rt.apply_patch_file(key, ApplyHow::Commits)
    });
    refused(&mut rt, &key, (&key, "a.txt"), commits.0, &commits.1);
    let history = FileHistoryRequest {
        path: "a.txt".into(),
        start: None,
        start_name: String::new(),
    };
    rt.open_file_history(&key, history);
    rt.open_compare(
        &key,
        CompareRequest {
            left: "HEAD~2".into(),
            right: CompareSide::WorkingCopy,
            mode: None,
        },
    );
    let query = SearchQuery {
        text: "two".into(),
        ..SearchQuery::default()
    };
    rt.search_repo(&key, query);
    poll_until(&mut rt, |rt, _| {
        let state = rt.repo(&key).expect("open");
        state.file_history().is_some_and(|h| !h.is_loading())
            && state
                .compare()
                .is_some_and(|c| !c.is_loading() && c.comparison().is_some())
            && state
                .repo_search()
                .and_then(|s| s.preview())
                .is_some_and(|p| p.load() == PreviewLoad::Text)
    });
    let first = repo.git(&["rev-parse", "HEAD~2"]);
    let cases = [
        case("restore a version", move |rt, key| {
            rt.restore_file_version(key, &first)
        }),
        case("restore from a comparison", |rt, key| {
            rt.restore_compare_files(key, &["a.txt".into()], OnlyOn::Left)
        }),
        case("replace", |rt, key| {
            rt.replace_search(key, ReplaceScope::All, "2")
        }),
    ];
    for (what, start) in &cases {
        refused(&mut rt, &key, (&key, "a.txt"), what, start);
    }

    // The patch as changes writes c.txt alone, line endings b.txt alone.
    assert!(rt.unsaved_in_reach(&key, &WriteReach::Patch).is_empty());
    let other = WriteReach::Files(vec!["b.txt".into()]);
    assert!(rt.unsaved_in_reach(&key, &other).is_empty());
    ok(&mut rt, &key, |rt| {
        rt.apply_patch_file(&key, ApplyHow::Changes)
    });
    assert_eq!(read(&repo, "c.txt"), "sea\n");
    // Nor does a reset that keeps the changes write any.
    ok(&mut rt, &key, |rt| {
        rt.reset_head(&key, "HEAD~1", ResetMode::KeepChanges, "")
    });
    ok(&mut rt, &key, |rt| rt.undo_rebase(&key));
    assert_eq!(repo.head(), head);
    assert_eq!(
        text(&rt, &key, "a.txt").as_deref(),
        Some("!one\ntwo\nthree\nfour\nfive\n")
    );

    // An ignore rule only when its file is the unsaved one.
    let rule = |pattern: &str| IgnoreRule {
        pattern: pattern.to_owned(),
        target: IgnoreTarget::Shared {
            dir: PathBuf::new(),
        },
    };
    ok(&mut rt, &key, |rt| {
        rt.add_ignore_rule(&key, rule("*.tmp"), Untrack::Keep)
    });
    rt.discard_drafts(&key, &["a.txt".into()]);
    type_in(&mut rt, &key, ".gitignore");
    let cases = [
        case("ignore", move |rt, key| {
            rt.add_ignore_rule(key, rule("*.bak"), Untrack::Keep)
        }),
        case("undo ignore", |rt, key| rt.undo_ignore(key)),
    ];
    for (what, start) in &cases {
        refused(&mut rt, &key, (&key, ".gitignore"), what, start);
    }
}

#[test]
fn undos_wait_for_unsaved_edits() {
    let repo = repo_with_everything();
    let (mut rt, key) = open(&repo);
    let steps: [(Case, Case); 5] = [
        (
            case("discard", |rt, key| {
                rt.discard_files(key, vec!["b.txt".into(), "a.txt".into()])
            }),
            case("undo discard", |rt, key| rt.undo_discard(key)),
        ),
        (
            case("replace", |rt, key| {
                rt.replace_search(key, ReplaceScope::All, "2")
            }),
            case("undo replace", |rt, key| rt.undo_search_replace(key)),
        ),
        (
            case("cherry-pick two", |rt, key| {
                let picks = vec!["topic".into(), "extra".into()];
                rt.cherry_pick(key, picks, false, true)
            }),
            case("undo the run", |rt, key| rt.undo_rebase(key)),
        ),
        (
            case("reset", |rt, key| {
                rt.reset_head(key, "HEAD~1", ResetMode::Discard, "")
            }),
            case("undo reset", |rt, key| rt.undo_rebase(key)),
        ),
        (
            case("merge", |rt, key| {
                rt.merge(key, "topic", MergeMode::NoFastForward, None, true)
            }),
            case("undo merge", |rt, key| {
                let oid = rt.repo(key)?.undoable_commit()?.oid.clone();
                rt.undo_commit(key, &oid, UndoMode::RemoveMerge)
            }),
        ),
    ];
    repo.git(&["branch", "extra", "topic"]);
    let extra = repo.sibling("extra");
    repo.git(&["worktree", "add", "--quiet", &path_arg(&extra), "extra"]);
    std::fs::write(extra.join("e.txt"), "eee\n").expect("write");
    let there = |args: &[&str]| {
        let run = repo.command_in(&extra).args(args.iter().copied()).run();
        run.expect("git in the worktree");
    };
    there(&["add", "-A"]);
    there(&["commit", "--quiet", "-m", "add e"]);
    let query = SearchQuery {
        text: "two".into(),
        ..SearchQuery::default()
    };
    rt.search_repo(&key, query);
    settle(&mut rt, &key);
    for ((what, start), (undo_what, undo)) in &steps {
        let before = (repo.head(), read(&repo, "a.txt"));
        let job = start(&mut rt, &key);
        assert!(job.is_some(), "{what}");
        assert_eq!(finish(&mut rt, &key, job).map(|e| e.stderr), None, "{what}");
        repo.write("a.txt", "one\ntwo\nchanged\n");
        settle(&mut rt, &key);
        if *undo_what == "undo replace" {
            repo.write("a.txt", &before.1.replace("two", "2"));
        } else if *undo_what != "undo discard" {
            repo.write("a.txt", &before.1);
        }
        settle(&mut rt, &key);
        type_in(&mut rt, &key, "a.txt");
        refused(&mut rt, &key, (&key, "a.txt"), undo_what, undo);
        rt.discard_drafts(&key, &["a.txt".into()]);
        if *undo_what != "undo replace" && *undo_what != "undo discard" {
            repo.git(&["checkout", "--quiet", "HEAD", "--", "a.txt", "b.txt"]);
            settle(&mut rt, &key);
        }
        let job = undo(&mut rt, &key);
        assert!(job.is_some(), "{undo_what}");
        assert_eq!(
            finish(&mut rt, &key, job).map(|e| e.stderr),
            None,
            "{undo_what}"
        );
        assert_eq!(repo.head(), before.0, "{undo_what}");
    }
}

#[test]
fn conflicts_and_the_operation_in_progress_wait_for_unsaved_edits() {
    let repo = TestRepo::init();
    repo.commit("g.txt", "gee\n", "other file");
    let path = repo.start_conflicting_merge("f.txt");
    repo.write("g.txt", "gee\nwhiz\n");
    let _ = path;
    let (mut rt, key) = open(&repo);
    let choose = |rt: &mut Runtime, key: &Path| {
        rt.resolve_block(key, Path::new("f.txt"), 0, BlockChoice::Ours)
    };
    rt.select_change(&key, Path::new("f.txt"), false);
    poll_until(&mut rt, |rt, _| {
        let state = rt.repo(&key).expect("open");
        state.conflict().is_some_and(|c| c.file().is_some()) && state.draft_status_in(CHANGES).ready
    });
    // Outside the block: the end of the file.
    let f = read(&repo, "f.txt");
    let last = f.lines().count();
    let op = DraftOp::Replace {
        from: (last, 0),
        to: (last, 0),
        text: "end\n".to_owned(),
        kind: EditKind::Type,
    };
    let typed = rt.edit_draft_in(&key, CHANGES, op).is_some();
    assert!(typed, "{f}");
    let cases = [
        case("a block", choose),
        case("a side", |rt, key| {
            rt.resolve_file(key, Path::new("f.txt"), FileChoice::Theirs)
        }),
        case("reopen", |rt, key| {
            rt.reopen_conflicts(key, Path::new("f.txt"), true)
        }),
        case("abort", |rt, key| {
            rt.ref_op(key, RefOp::Abort(Operation::Merge))
        }),
        case("skip", |rt, key| rt.skip_operation(key)),
    ];
    for (what, start) in &cases {
        refused(&mut rt, &key, (&key, "f.txt"), what, start);
    }
    rt.discard_drafts(&key, &["f.txt".into()]);

    // Another file's edits leave the choice alone, not its Continue.
    type_in(&mut rt, &key, "g.txt");
    ok(&mut rt, &key, |rt| {
        rt.resolve_file(&key, Path::new("f.txt"), FileChoice::Theirs)
    });
    let go_on = case("continue", |rt, key| rt.continue_operation(key, None));
    refused(&mut rt, &key, (&key, "g.txt"), go_on.0, &go_on.1);
}

#[test]
fn other_worktrees_are_asked_about_too() {
    let repo = repo_with_everything();
    let wt = repo.add_worktree("side", "wt side");
    // `side` is behind its upstream.
    repo.git(&["update-ref", "refs/remotes/origin/side", &repo.head()]);
    let run = repo
        .command_in(&wt)
        .args(["reset", "--quiet", "--hard", "HEAD~1"])
        .run();
    run.expect("reset the worktree");
    repo.git(&["config", "branch.side.remote", "origin"]);
    repo.git(&["config", "branch.side.merge", "refs/heads/side"]);
    std::fs::write(wt.join("b.txt"), "bee\nthere\n").expect("write");
    let (mut rt, key) = open(&repo);
    let there = rt.open(&wt);
    poll_until(&mut rt, |rt, _| {
        rt.repo(&there).is_some_and(|s| s.status().is_some())
    });
    settle(&mut rt, &key);
    type_in(&mut rt, &there, "b.txt");
    let at = |f: fn(&mut Runtime, &Path, PathBuf) -> Option<JobId>| {
        let wt = wt.clone();
        move |rt: &mut Runtime, key: &Path| f(rt, key, wt.clone())
    };
    let cases = [
        case("fast-forward", |rt, key| rt.fast_forward_branches(key, &[])),
        case(
            "delete the worktree",
            at(|rt, key, path| rt.worktree_op(key, WorktreeOp::Remove { path, force: true })),
        ),
        case(
            "shelve and delete the worktree",
            at(|rt, key, path| rt.delete_worktree(key, shelving(path), None)),
        ),
        case(
            "clean up",
            at(|rt, key, path| {
                let pick = CleanupPick {
                    folders: vec![path.clone()],
                    changed: vec![path],
                    shelve: true,
                    ..CleanupPick::default()
                };
                rt.clean_up(key, pick)
            }),
        ),
        case(
            "delete the branch",
            at(|rt, key, path| {
                let delete = BranchDelete {
                    branch: Some("side".into()),
                    remote: None,
                    worktree: Some(shelving(path)),
                };
                rt.delete_branch(key, delete)
            }),
        ),
        case(
            "move",
            at(|rt, key, path| {
                let to = path.with_file_name("moved");
                rt.move_worktree(key, &path, &to)
            }),
        ),
    ];
    for (what, start) in &cases {
        refused(&mut rt, &key, (&there, "b.txt"), what, start);
    }
    // This worktree's own operations go on; the repository's do not.
    assert!(rt.unsaved_in_reach(&key, &WriteReach::Worktree).is_empty());
    assert_eq!(rt.unsaved_in_reach(&key, &WriteReach::Repository).len(), 1);
    let side = WriteReach::Branches(vec!["side".into()]);
    assert_eq!(rt.unsaved_in_reach(&key, &side).len(), 1);
    let main = WriteReach::Branches(vec!["main".into(), "topic".into()]);
    assert!(rt.unsaved_in_reach(&key, &main).is_empty());

    // Its folder gone for a while: the session goes on where it was.
    let (link, away) = (wt.join(".git"), wt.join("git-away"));
    std::fs::rename(&link, &away).expect("take the link away");
    rt.on_focus(&there);
    poll_until(&mut rt, |rt, _| {
        rt.repo(&there).is_some_and(|s| s.is_missing())
    });
    rt.refresh(&there, RefreshSet::all());
    assert!(rt.repo(&there).expect("open").is_missing());
    std::fs::rename(&away, &link).expect("put it back");
    rt.refresh(&there, RefreshSet::all());
    assert!(!rt.repo(&there).expect("open").is_missing());
    settle(&mut rt, &there);
    assert_eq!(text(&rt, &there, "b.txt").as_deref(), Some("!bee\nthere\n"));

    // Its folder moved by hand: the typing goes to the session opened there.
    let found = repo.sibling("found");
    std::fs::rename(&wt, &found)
        .or_else(|_| {
            rt.close(&key);
            std::fs::rename(&wt, &found)
        })
        .expect("move the folder");
    let locate = rt.locate_worktree(&key, &wt, &found);
    assert!(finish(&mut rt, &key, locate).is_none());
    let new = rt.open(&found);
    poll_until(&mut rt, |rt, _| {
        rt.repo(&new).is_some_and(|s| s.status().is_some())
    });
    assert!(rt.move_drafts(&there, &new));
    rt.close(&there);
    assert_eq!(text(&rt, &new, "b.txt").as_deref(), Some("!bee\nthere\n"));
    let job = rt.save_drafts(&new, &["b.txt".into()], false);
    assert!(finish(&mut rt, &new, job).is_none());
    let saved = std::fs::read_to_string(found.join("b.txt")).expect("b.txt");
    assert_eq!(saved, "!bee\nthere\n");
}

/// A discard takes unsaved edits along, and its undo brings back both the
/// file on disk and the typing, also of a file that changed on disk under
/// it, is gone there, or has nothing but the typing.
#[test]
fn discarding_unsaved_edits_and_undoing_it() {
    let repo = TestRepo::init();
    for name in ["a.txt", "b.txt", "c.txt", "d.txt"] {
        repo.write(name, "one\n");
    }
    repo.git(&["add", "-A"]);
    repo.git(&["commit", "--quiet", "-m", "base"]);
    let names = ["a.txt", "b.txt", "c.txt", "d.txt", "new.txt"];
    for name in names {
        repo.write(name, "one\ntwo\n");
    }
    let (mut rt, key) = open(&repo);
    for name in names {
        type_in(&mut rt, &key, name);
    }
    repo.write("b.txt", "outside\n");
    std::fs::remove_file(repo.path().join("c.txt")).expect("remove");
    repo.write("d.txt", "one\n");
    settle(&mut rt, &key);
    let unsaved = |rt: &Runtime| -> Vec<(PathBuf, bool)> {
        let files = rt.repo(&key).expect("open").unsaved_files();
        files
            .into_iter()
            .map(|f| (f.path, f.changed_on_disk))
            .collect()
    };
    poll_until(&mut rt, |rt, _| {
        unsaved(rt).iter().filter(|(_, changed)| *changed).count() == 3
    });
    let before = unsaved(&rt);
    let all: Vec<PathBuf> = names.iter().map(PathBuf::from).collect();

    ok(&mut rt, &key, |rt| rt.discard_files(&key, all.clone()));
    assert_eq!(unsaved(&rt), []);
    assert_eq!(repo.git(&["status", "--porcelain"]), "");
    ok(&mut rt, &key, |rt| rt.undo_discard(&key));
    assert_eq!(read(&repo, "a.txt"), "one\ntwo\n");
    assert_eq!(read(&repo, "b.txt"), "outside\n");
    assert_eq!(read(&repo, "c.txt"), "(gone)");
    assert_eq!(read(&repo, "d.txt"), "one\n");
    assert_eq!(read(&repo, "new.txt"), "one\ntwo\n");
    poll_until(&mut rt, |rt, _| unsaved(rt) == before);
    for name in names {
        assert_eq!(
            text(&rt, &key, name).as_deref(),
            Some("!one\ntwo\n"),
            "{name}"
        );
    }

    // One that fails discards nothing, the typing included.
    let lock = repo.path().join(".git").join("index.lock");
    std::fs::write(&lock, "").expect("lock");
    let job = rt.discard_files(&key, vec!["a.txt".into()]);
    assert!(finish(&mut rt, &key, job).is_some());
    std::fs::remove_file(&lock).expect("unlock");
    assert_eq!(read(&repo, "a.txt"), "one\ntwo\n");
    assert_eq!(text(&rt, &key, "a.txt").as_deref(), Some("!one\ntwo\n"));

    // d.txt has nothing but typing, so no backup of it: typed in again, the
    // undo waits for it too and keeps what it set aside.
    let undo: Start = Box::new(|rt, key| rt.undo_discard(key));
    ok(&mut rt, &key, |rt| {
        rt.discard_files(&key, vec!["d.txt".into()])
    });
    repo.write("d.txt", "one\nagain\n");
    settle(&mut rt, &key);
    type_in(&mut rt, &key, "d.txt");
    refused(&mut rt, &key, (&key, "d.txt"), "undo discard", &undo);
    rt.discard_drafts(&key, &["d.txt".into()]);
    ok(&mut rt, &key, |rt| rt.undo_discard(&key));
    assert_eq!(read(&repo, "d.txt"), "one\nagain\n");
    poll_until(&mut rt, |rt, _| {
        text(rt, &key, "d.txt").as_deref() == Some("!one\ntwo\n")
    });
}

/// Typed while an operation that had nothing in its way runs: kept, over a
/// file that reads as changed on disk.
#[test]
fn text_typed_while_an_operation_runs_is_kept() {
    let repo = TestRepo::init();
    repo.commit("a.txt", "one\n", "one");
    repo.commit("a.txt", "one\ntwo\n", "two");
    repo.write("b.txt", "new\n");
    repo.write("a.txt", "one\ntwo\nthree\n");
    let (mut rt, key) = open(&repo);
    rt.select_change(&key, Path::new("a.txt"), false);
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key)
            .is_some_and(|s| s.draft_status_in(CHANGES).ready)
    });
    let job = rt.reset_head(&key, "HEAD~1", ResetMode::Discard, "");
    assert!(job.is_some());
    type_in(&mut rt, &key, "a.txt");
    assert!(finish(&mut rt, &key, job).is_none());
    poll_until(&mut rt, |rt, _| {
        let files = rt.repo(&key).expect("open").unsaved_files();
        files.len() == 1 && files[0].changed_on_disk
    });
    assert_eq!(read(&repo, "a.txt"), "one\n");
    assert_eq!(
        text(&rt, &key, "a.txt").as_deref(),
        Some("!one\ntwo\nthree\n")
    );

    // While a delete shelves another worktree that git then refuses to
    // remove: its changes go back under the typing.
    let wt = repo.add_worktree("side", "side");
    let side_file = wt.join("a.txt");
    std::fs::write(&side_file, "side\n").expect("write");
    let there = rt.open(&wt);
    settle(&mut rt, &key);
    let lock = WorktreeOp::Lock {
        path: wt.clone(),
        reason: String::new(),
    };
    ok(&mut rt, &key, |rt| rt.worktree_op(&key, lock));
    rt.select_change(&there, Path::new("a.txt"), false);
    poll_until(&mut rt, |rt, _| {
        rt.repo(&there)
            .is_some_and(|s| s.draft_status_in(CHANGES).ready)
    });
    let removal = WorktreeRemoval {
        force: false,
        ..shelving(wt.clone())
    };
    let job = rt.delete_worktree(&key, removal, None);
    type_in(&mut rt, &there, "a.txt");
    assert!(finish(&mut rt, &key, job).is_some(), "locked");
    rt.refresh(&there, RefreshSet::all());
    settle(&mut rt, &there);
    assert_eq!(std::fs::read_to_string(&side_file).unwrap(), "side\n");
    assert_eq!(text(&rt, &there, "a.txt").as_deref(), Some("!side\n"));

    // Saved first, the typing goes on the shelf the delete makes, and the
    // worktree's row counts the file.
    let save = rt.save_drafts(&there, &["a.txt".into()], false);
    assert!(finish(&mut rt, &there, save).is_none());
    settle(&mut rt, &there);
    let badge = rt.repo(&key).and_then(|s| s.worktree_badge(&wt).cloned());
    assert_eq!(badge.map(|b| b.changed), Some(1));
    rt.close(&there);
    ok(&mut rt, &key, |rt| {
        rt.delete_worktree(&key, shelving(wt.clone()), None)
    });
    let shelf = rt.deleted_worktree_shelf(&wt).expect("shelved");
    let shelved = repo.git(&["show", &format!("{}:a.txt", shelf.oid)]);
    assert_eq!(shelved, "!side");
}
