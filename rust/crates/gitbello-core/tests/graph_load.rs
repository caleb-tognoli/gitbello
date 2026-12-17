use crate::support;

use std::fmt::Write as _;

use gitbello_core::git::GitErrorKind;
use gitbello_core::graph::{
    GraphLoadError, GraphLoader, LoadState, SegmentKind, CHECKPOINT_INTERVAL,
};
use support::TestRepo;

fn load(repo: &TestRepo) -> GraphLoader {
    let loader = GraphLoader::start(repo.runner().clone(), repo.path().to_path_buf());
    let progress = loader.progress();
    assert!(matches!(
        progress.state,
        LoadState::Loading | LoadState::Done
    ));
    loader
}

fn wait_done(loader: GraphLoader) -> GraphLoader {
    // Polls instead of `wait` so the caller keeps the handle to read the index.
    let progress = {
        let mut progress = loader.progress();
        while progress.state == LoadState::Loading {
            std::thread::sleep(std::time::Duration::from_millis(5));
            progress = loader.progress();
        }
        progress
    };
    assert_eq!(progress.state, LoadState::Done, "{progress:?}");
    assert!(progress.total.is_some() && progress.first_page.is_some());
    loader
}

/// A linear history, loaded on this thread and as a scheduler job.
#[test]
fn loads_linear_history_newest_first_alone_and_as_a_job() {
    use gitbello_core::backend::CliBackend;
    use gitbello_core::jobs::{EventKind, JobOutput, JobScheduler};
    use std::sync::Arc;
    use std::time::Duration;

    let repo = TestRepo::init();
    let hashes: Vec<String> = (0..5)
        .map(|i| repo.commit("f.txt", &format!("{i}\n"), &format!("commit {i}")))
        .collect();

    let loader = wait_done(load(&repo));
    let index = loader.index();
    assert_eq!(index.row_count(), 5);
    for row in 0..5 {
        let commit = index.commit(row).unwrap();
        assert_eq!(commit.hash_hex(), hashes[4 - row]);
        assert_eq!(commit.subject, format!("commit {}", 4 - row));
        assert_eq!(commit.author_name, "Ada Lövelace");
    }
    assert!(index.layouts(0, 5).iter().all(|row| row.column == 0));
    assert_eq!(index.max_width(), 1);
    drop(index);

    // As a scheduler job, reporting its events.
    let (scheduler, events) =
        JobScheduler::new(Arc::new(CliBackend::new(repo.runner().clone())), 2);
    let (loader, job) =
        GraphLoader::submit(&scheduler, repo.runner().clone(), repo.path().to_path_buf());
    let finished = loop {
        let event = events.recv_timeout(Duration::from_secs(10)).unwrap();
        if event.job == job && !matches!(event.kind, EventKind::Started) {
            break event.kind;
        }
    };
    assert_eq!(finished, EventKind::Finished(Ok(JobOutput::Done)));
    assert_eq!(loader.index().row_count(), 5);
    assert_eq!(loader.progress().state, LoadState::Done);
}

/// A feature branch merged into main: the current branch's scope before
/// and after the merge, and the merge's layout.
#[test]
fn a_feature_branch_merge_its_layout_and_the_current_branch_scope() {
    use gitbello_core::graph::HistoryScope;
    let repo = TestRepo::init();
    let base = repo.commit("base", "base", "base");
    repo.branch("feature");
    let main = repo.commit("main", "main", "main work");
    repo.checkout("feature");
    let feature = repo.commit("feature", "feature", "feature work");
    repo.git(&["tag", "feature-tag"]);
    repo.checkout("main");
    let current = || {
        wait_done(GraphLoader::start_scoped(
            repo.runner().clone(),
            repo.path().into(),
            HistoryScope::CurrentBranch,
        ))
    };

    // The current branch leaves out unmerged refs.
    let loader = current();
    let index = loader.index();
    assert_eq!(index.row_count(), 2);
    assert_eq!(index.row_for_oid(&main), Some(0));
    assert_eq!(index.row_for_oid(&base), Some(1));
    assert_eq!(index.row_for_oid(&feature), None);
    assert_eq!(index.row_for_oid("invalid"), None);
    assert_eq!(wait_done(load(&repo)).row_count(), 3);
    drop(index);

    // Merged, it keeps the feature's commits.
    let merge = repo.merge("feature", "merge feature");
    let loader = current();
    let index = loader.index();
    assert_eq!(index.row_count(), 4);
    assert!(index.row_for_oid(&feature).is_some());
    assert_eq!(index.commit(0).unwrap().parent_rows.len(), 2);
    drop(index);

    // The merge's layout: two lanes out, both closed by the base.
    let loader = wait_done(load(&repo));
    let index = loader.index();
    assert_eq!(index.row_count(), 4);
    let top = index.commit(0).unwrap();
    assert_eq!(top.hash_hex(), merge);
    assert_eq!(top.parent_rows.len(), 2);
    let layouts = index.layouts(0, 4);
    let merge_outs = layouts[0]
        .segments
        .iter()
        .filter(|s| s.kind == SegmentKind::Out)
        .count();
    assert_eq!(merge_outs, 2, "{:?}", layouts[0]);
    assert_eq!(index.max_width(), 2);
    let base_ins = layouts[3]
        .segments
        .iter()
        .filter(|s| s.kind == SegmentKind::In)
        .count();
    assert_eq!(base_ins, 2, "{:?}", layouts[3]);
}

/// An empty repository and a folder that is none, then the current scope
/// on a detached and an unborn HEAD.
#[test]
fn empty_missing_detached_and_unborn() {
    use gitbello_core::backend::CliBackend;
    use gitbello_core::graph::HistoryScope;
    use gitbello_core::jobs::{EventKind, JobScheduler};
    use std::sync::Arc;
    use std::time::Duration;

    let repo = TestRepo::init();
    let current = || {
        wait_done(GraphLoader::start_scoped(
            repo.runner().clone(),
            repo.path().into(),
            HistoryScope::CurrentBranch,
        ))
    };

    // An empty repository loads zero rows, in either scope.
    let loader = wait_done(load(&repo));
    assert_eq!(loader.index().row_count(), 0);
    assert_eq!(current().row_count(), 0);

    // A folder that is no repository fails with a classified error, on
    // this thread and as a scheduler job.
    let loader = GraphLoader::start(repo.runner().clone(), repo.non_repo_dir());
    let progress = loader.wait();
    match progress.state {
        LoadState::Failed(GraphLoadError::Git(err)) => {
            assert_eq!(err.kind, GitErrorKind::NotARepository)
        }
        other => panic!("unexpected state {other:?}"),
    }
    let (scheduler, events) =
        JobScheduler::new(Arc::new(CliBackend::new(repo.runner().clone())), 1);
    let (loader, job) = GraphLoader::submit(&scheduler, repo.runner().clone(), repo.non_repo_dir());
    let finished = loop {
        let event = events.recv_timeout(Duration::from_secs(10)).unwrap();
        if event.job == job && !matches!(event.kind, EventKind::Started) {
            break event.kind;
        }
    };
    assert!(
        matches!(&finished, EventKind::Finished(Err(err)) if err.kind == GitErrorKind::NotARepository),
        "{finished:?}"
    );
    assert!(matches!(loader.progress().state, LoadState::Failed(_)));

    // The current scope on a detached HEAD, then an unborn one.
    let base = repo.commit("a", "a", "base");
    repo.commit("b", "b", "later");
    repo.git(&["checkout", "--detach", &base]);
    let loader = current();
    assert_eq!(loader.row_count(), 1);
    assert_eq!(loader.index().row_for_oid(&base), Some(0));
    repo.git(&["checkout", "--orphan", "unborn"]);
    assert_eq!(current().row_count(), 0);
    assert_eq!(wait_done(load(&repo)).row_count(), 2);
}

/// A fast-import stream with `commits` commits on a few branches that merge
/// back into `main` regularly.
fn branchy_history(commits: usize) -> String {
    let mut out = String::new();
    let mut branch_tips: Vec<Option<usize>> = vec![None; 4];
    let mut main_tip: Option<usize> = None;
    for i in 1..=commits {
        let branch = i % 5;
        let time = 1_700_000_000 + i as i64 * 60;
        let ref_name = if branch == 0 {
            "refs/heads/main".to_owned()
        } else {
            format!("refs/heads/topic-{branch}")
        };
        _ = writeln!(out, "commit {ref_name}\nmark :{i}");
        _ = writeln!(out, "committer Ada <ada@example.com> {time} +0000");
        let msg = format!("commit {i}");
        _ = writeln!(out, "data {}\n{msg}", msg.len());
        if branch == 0 {
            if let Some(tip) = main_tip {
                _ = writeln!(out, "from :{tip}");
            }
            for tip in branch_tips.iter_mut() {
                if let Some(t) = tip.take() {
                    _ = writeln!(out, "merge :{t}");
                }
            }
            main_tip = Some(i);
        } else {
            let slot = &mut branch_tips[branch - 1];
            match (*slot, main_tip) {
                (Some(t), _) | (None, Some(t)) => _ = writeln!(out, "from :{t}"),
                (None, None) => {}
            }
            *slot = Some(i);
        }
        _ = writeln!(
            out,
            "M 644 inline f{branch}.txt\ndata {}\n{i}\n",
            i.to_string().len() + 1
        );
    }
    out
}

#[test]
fn large_history_slices_match_and_parents_resolve() {
    let repo = TestRepo::init();
    let commits = 3 * CHECKPOINT_INTERVAL + 17;
    repo.fast_import(&branchy_history(commits));
    let expected = repo.git(&["rev-list", "--all", "--count"]);

    let loader = wait_done(load(&repo));
    let index = loader.index();
    assert_eq!(index.row_count().to_string(), expected);

    let full = index.layouts(0, index.row_count());
    for start in (0..index.row_count()).step_by(53) {
        assert_eq!(
            index.layouts(start, 40),
            full[start..(start + 40).min(full.len())]
        );
    }
    // Topological order: every parent appears below its child.
    for row in 0..index.row_count() {
        let commit = index.commit(row).unwrap();
        assert!(commit.parent_rows.iter().all(|&p| p > row), "row {row}");
    }
    assert!(index.max_width() >= 3);
}

#[test]
fn reads_co_authors_from_trailers_in_the_graph_and_the_details() {
    use gitbello_core::backend::{CliBackend, GitBackend};
    use gitbello_core::git::CancelToken;

    let repo = TestRepo::init();
    repo.commit(
        "a.txt",
        "a\n",
        "Plain\n\nCo-authored-by: In The Body <body@example.com>\nmore text",
    );
    let paired = repo.commit(
        "b.txt",
        "b\n",
        "Pair on it\n\nBody.\n\nSigned-off-by: Ada <ada@example.com>\nCo-authored-by: Bob Ünïcode <bob@example.com>\nco-authored-by: Carol <carol@example.com>\nCo-authored-by: Bob again <BOB@example.com>\n",
    );

    let loader = wait_done(load(&repo));
    let index = loader.index();
    assert_eq!(
        index.commit(0).unwrap().coauthors,
        vec![
            ("Bob Ünïcode", "bob@example.com"),
            ("Carol", "carol@example.com")
        ]
    );
    // Only the trailer block counts.
    assert!(index.commit(1).unwrap().coauthors.is_empty());

    let backend = CliBackend::new(repo.app_runner());
    let details = backend
        .commit_details(repo.path(), &paired, &CancelToken::new())
        .unwrap();
    assert_eq!(
        details.coauthors(),
        vec![
            ("Bob Ünïcode", "bob@example.com"),
            ("Carol", "carol@example.com")
        ]
    );
}

/// Loads `repo` as the app does (all branches) on `scheduler`, reusing
/// `previous` when given, and waits for it.
fn reload(
    scheduler: &gitbello_core::jobs::JobScheduler,
    repo: &TestRepo,
    previous: Option<&GraphLoader>,
) -> GraphLoader {
    let (loader, _) = GraphLoader::submit_reload(
        scheduler,
        repo.runner().clone(),
        repo.path().to_path_buf(),
        gitbello_core::graph::HistoryScope::AllBranches,
        previous.map(GraphLoader::reader),
    );
    wait_done(loader)
}

fn hashes(loader: &GraphLoader) -> Vec<String> {
    let index = loader.index();
    (0..index.row_count())
        .map(|row| index.commit(row).expect("row in range").hash_hex())
        .collect()
}

fn graph_text(loader: &GraphLoader) -> String {
    let index = loader.index();
    let mut out = String::new();
    for (row, layout) in index.layouts(0, index.row_count()).iter().enumerate() {
        let commit = index.commit(row).expect("row in range");
        let _ = writeln!(
            out,
            "{} {} {:?} {:?}",
            commit.subject, layout.column, commit.parent_rows, layout.segments
        );
    }
    out
}

fn scheduler_for(repo: &TestRepo) -> gitbello_core::jobs::JobScheduler {
    use gitbello_core::backend::CliBackend;
    use std::sync::Arc;
    gitbello_core::jobs::JobScheduler::new(Arc::new(CliBackend::new(repo.runner().clone())), 2).0
}

/// A commit reachable only from `refname`: committed on a scratch branch that
/// is then deleted.
fn commit_only_under(repo: &TestRepo, refname: &str, subject: &str) -> String {
    repo.git(&["checkout", "-q", "-b", "scratch"]);
    let hash = repo.commit("hidden.txt", subject, subject);
    repo.git(&["update-ref", refname, &hash]);
    repo.git(&["checkout", "-q", "main"]);
    repo.git(&["branch", "-q", "-D", "scratch"]);
    hash
}

/// A replace ref for a commit nothing reaches, so it changes no shown commit;
/// returns the replacement, reachable only from the replace ref.
fn replace_ref(repo: &TestRepo) -> String {
    let replaced = commit_only_under(repo, "refs/scratch", "replaced");
    repo.git(&["update-ref", "-d", "refs/scratch"]);
    commit_only_under(repo, &format!("refs/replace/{replaced}"), "replacement")
}

/// Reloads on one repository as it changes: nothing new, new commits and
/// a merge (incremental), then rewritten history (in full).
#[test]
fn reloads_keep_read_only_what_is_new_or_load_in_full() {
    let repo = TestRepo::init();
    repo.commit("f.txt", "1\n", "one");
    repo.commit("f.txt", "2\n", "two");
    repo.branch("side");
    repo.checkout("side");
    repo.commit("s.txt", "s\n", "side work");
    repo.checkout("main");
    let scheduler = scheduler_for(&repo);
    let first = reload(&scheduler, &repo, None);
    assert!(!first.is_unchanged());
    assert_eq!(first.index().row_count(), 3);

    // A reload with nothing new keeps the previous load: moving HEAD
    // between existing branches changes no tip.
    repo.branch("other");
    let same = reload(&scheduler, &repo, Some(&first));
    let again = reload(&scheduler, &repo, Some(&same));
    assert!(again.is_unchanged());
    assert_eq!(
        again.index().row_count(),
        0,
        "an unchanged reload reads no rows"
    );

    // New commits: read alone, matching a full load.
    repo.commit("f.txt", "3\n", "three");
    let merge = repo.merge("side", "merge side");
    let next = reload(&scheduler, &repo, Some(&first));
    assert!(next.is_incremental());
    assert!(!next.is_unchanged());
    let full = reload(&scheduler, &repo, None);
    assert!(!full.is_incremental());
    // The same commits as a full load, children above parents, the new
    // ones on top. (The order may differ from git's: the full load keeps
    // `side work` next to the merge, the reload keeps it where it was.)
    let mut a = hashes(&next);
    let mut b = hashes(&full);
    assert_eq!(a.len(), 5);
    assert_eq!(a[0], repo.head());
    {
        let index = next.index();
        for row in 0..index.row_count() {
            let commit = index.commit(row).unwrap();
            assert!(
                commit.parent_rows.iter().all(|&p| p > row),
                "row {row}: {commit:?}"
            );
        }
        assert_eq!(index.commit(1).unwrap().subject, "three");
        assert_eq!(index.commit(2).unwrap().subject, "side work");
    }
    assert!(graph_text(&next).starts_with("merge side 0 [1, 2]"));
    a.sort();
    b.sort();
    assert_eq!(a, b);

    // Rewritten history loads in full: the dropped merge is gone.
    repo.git(&["reset", "-q", "--hard", "HEAD~1"]);
    repo.commit("f.txt", "3b\n", "three again");
    let rewritten = reload(&scheduler, &repo, Some(&full));
    assert!(!rewritten.is_incremental() && !rewritten.is_unchanged());
    let rows = hashes(&rewritten);
    assert_eq!(rows.len(), 5, "one, two, side work, three, three again");
    assert_eq!(rows[0], repo.head());
    assert!(!rows.contains(&merge), "the dropped commit is gone");
}

#[test]
fn all_branches_leaves_out_notes_prefetch_original_replace_and_gitbello_refs() {
    let repo = TestRepo::init();
    repo.commit("f.txt", "1\n", "one");
    let two = repo.commit("f.txt", "2\n", "two");
    let scheduler = scheduler_for(&repo);
    let first = reload(&scheduler, &repo, None);
    assert_eq!(first.index().row_count(), 2);

    // A note (its own root history), what `git maintenance` prefetches, a
    // filter-branch backup, a replace ref and gitbello's own refs (the
    // operation log's kept commits, shelf backups, renamed-shelf
    // protection): none of them is a branch.
    repo.git(&["notes", "add", "-m", "a note", &two]);
    let hidden = [
        commit_only_under(&repo, "refs/prefetch/remotes/origin/main", "prefetched"),
        commit_only_under(&repo, "refs/original/refs/heads/main", "backup"),
        replace_ref(&repo),
        commit_only_under(&repo, "refs/gitbello/oplog/1", "kept for the log"),
        commit_only_under(&repo, "refs/gitbello/shelf-backup/abc", "shelf backup"),
        commit_only_under(&repo, "refs/gitbello/rename-shelf/def", "renamed shelf"),
    ];
    // Fetched namespaces stay.
    let pull = commit_only_under(&repo, "refs/pull/1/head", "pull request");
    let three = repo.commit("f.txt", "3\n", "three");

    let next = reload(&scheduler, &repo, Some(&first));
    assert!(next.is_incremental(), "the old tips are all still there");
    let full = reload(&scheduler, &repo, None);
    for loader in [&next, &full] {
        let rows = hashes(loader);
        let index = loader.index();
        let subjects: Vec<String> = (0..index.row_count())
            .map(|row| index.commit(row).unwrap().subject.to_owned())
            .collect();
        assert!(
            rows.contains(&three) && rows.contains(&pull),
            "{subjects:?}"
        );
        for hash in &hidden {
            assert!(!rows.contains(hash), "{subjects:?}");
        }
        assert!(
            !subjects.iter().any(|s| s.starts_with("Notes added by")),
            "{subjects:?}"
        );
    }
    assert_eq!(hashes(&full).len(), 4, "one, two, pull request, three");
}
