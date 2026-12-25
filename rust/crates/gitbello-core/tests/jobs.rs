//! Scheduler ordering, coalescing and cancellation, with a fake backend.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};
use std::thread::sleep;
use std::time::{Duration, Instant};

use gitbello_core::backend::{ContentMerge, GitBackend, PatchGuard, ProgressSink, ShelfChange};
use gitbello_core::diff::{DiffTarget, FileDiff, PatchMode};
use gitbello_core::git::{CancelToken, GitError, GitErrorKind};
use gitbello_core::jobs::{
    Event, EventKind, JobId, JobOutput, JobPriority, JobScheduler, JobSpec, RefreshKind, RefreshSet,
};
use gitbello_core::merge::{
    ConflictFile, ConflictKind, ConflictOp, HeadInfo, MergeMode, MergePreview, OperationDetails,
    PickCheck, RebaseCheck, UndoMode,
};
use gitbello_core::new_repo::CloneOptions;
use gitbello_core::ops::{RefOp, SyncOp, WorktreeOp};
use gitbello_core::repo::{Operation, Ref, Remote, RepoPaths, RepoStatus, StashEntry, Worktree};

#[derive(Default)]
pub struct FakeBackend {
    status_calls: AtomicUsize,
    refs_calls: AtomicUsize,
    /// [`GitBackend::ignored_entries`] calls, which answer only once cancelled.
    pub ignored_calls: AtomicUsize,
}

impl GitBackend for FakeBackend {
    fn repo_paths(&self, repo: &Path, _: &CancelToken) -> Result<RepoPaths, GitError> {
        Ok(RepoPaths {
            git_dir: repo.join(".git"),
            common_dir: repo.join(".git"),
            bare: false,
        })
    }
    fn toplevel(&self, repo: &Path, _: &CancelToken) -> Result<PathBuf, GitError> {
        Ok(repo.to_path_buf())
    }
    fn status(&self, _: &Path, _: &CancelToken) -> Result<RepoStatus, GitError> {
        self.status_calls.fetch_add(1, Ordering::SeqCst);
        Ok(RepoStatus::default())
    }
    fn refs(&self, _: &Path, _: &CancelToken) -> Result<Vec<Ref>, GitError> {
        self.refs_calls.fetch_add(1, Ordering::SeqCst);
        Ok(Vec::new())
    }
    fn worktrees(&self, _: &Path, _: &CancelToken) -> Result<Vec<Worktree>, GitError> {
        Ok(Vec::new())
    }
    fn operation(&self, _: &Path, _: &CancelToken) -> Result<Option<Operation>, GitError> {
        Ok(None)
    }
    fn stashes(&self, _: &Path, _: &CancelToken) -> Result<Vec<StashEntry>, GitError> {
        Ok(Vec::new())
    }
    fn ignored_entries(&self, _: &Path, cancel: &CancelToken) -> Result<Vec<PathBuf>, GitError> {
        self.ignored_calls.fetch_add(1, Ordering::SeqCst);
        let deadline = Instant::now() + Duration::from_secs(20);
        while !cancel.is_cancelled() && Instant::now() < deadline {
            sleep(Duration::from_millis(5));
        }
        Ok(Vec::new())
    }
    fn ignored(&self, _: &Path, _: &[PathBuf], _: &CancelToken) -> Result<Vec<PathBuf>, GitError> {
        Ok(Vec::new())
    }
    fn diff(
        &self,
        _: &Path,
        _: &DiffTarget,
        _: Option<usize>,
        _: &CancelToken,
    ) -> Result<FileDiff, GitError> {
        Ok(FileDiff::default())
    }
    fn blob(
        &self,
        _: &Path,
        _: &str,
        _: usize,
        _: &CancelToken,
    ) -> Result<Option<Vec<u8>>, GitError> {
        Ok(None)
    }
    fn head_message(&self, _: &Path, _: &CancelToken) -> Result<String, GitError> {
        Ok(String::new())
    }
    fn stage(&self, _: &Path, _: Option<&[PathBuf]>, _: &CancelToken) -> Result<(), GitError> {
        Ok(())
    }
    fn unstage(&self, _: &Path, _: Option<&[PathBuf]>, _: &CancelToken) -> Result<(), GitError> {
        Ok(())
    }
    fn commit(&self, _: &Path, _: &str, _: bool, _: &CancelToken) -> Result<(), GitError> {
        Ok(())
    }
    fn commit_selection(
        &self,
        _: &Path,
        _: &gitbello_core::backend::IndexWrite,
        _: &str,
        _: gitbello_core::backend::CommitOptions,
        _: &CancelToken,
    ) -> Result<(), GitError> {
        Ok(())
    }
    fn commit_details(
        &self,
        _: &Path,
        _: &str,
        _: &CancelToken,
    ) -> Result<gitbello_core::repo::CommitDetails, GitError> {
        Ok(Default::default())
    }
    fn apply_patch(
        &self,
        _: &Path,
        _: &[u8],
        _: PatchMode,
        _: &PatchGuard,
        _: &CancelToken,
    ) -> Result<(), GitError> {
        Ok(())
    }
    fn backup(
        &self,
        _: &Path,
        _: &[PathBuf],
        _: &CancelToken,
    ) -> Result<Vec<(PathBuf, String)>, GitError> {
        Ok(Vec::new())
    }
    fn discard(
        &self,
        _: &Path,
        _: &[PathBuf],
        _: &[PathBuf],
        _: &CancelToken,
    ) -> Result<(), GitError> {
        Ok(())
    }
    fn restore_backup(
        &self,
        _: &Path,
        _: &[(PathBuf, String)],
        _: &CancelToken,
    ) -> Result<(), GitError> {
        Ok(())
    }
    fn init(&self, _: &Path, _: &str, _: bool, _: &CancelToken) -> Result<(), GitError> {
        Ok(())
    }
    fn clone(
        &self,
        _: &str,
        _: &Path,
        _: &CloneOptions,
        _: ProgressSink,
        _: &CancelToken,
    ) -> Result<(), GitError> {
        Ok(())
    }
    fn write_commit_graph(&self, _: &Path, _: &CancelToken) -> Result<(), GitError> {
        Ok(())
    }
    fn trust_folder(&self, _: &Path, _: &CancelToken) -> Result<bool, GitError> {
        Ok(false)
    }
    fn commit_identity(
        &self,
        _: &Path,
        _: &CancelToken,
    ) -> Result<Option<gitbello_core::identity::CommitIdentity>, GitError> {
        Ok(None)
    }
    fn global_identity(&self, _: &CancelToken) -> Result<Option<(String, String)>, GitError> {
        Ok(None)
    }
    fn set_identity(
        &self,
        _: &Path,
        _: &str,
        _: &str,
        _: gitbello_core::identity::IdentityScope,
        _: &CancelToken,
    ) -> Result<(), GitError> {
        Ok(())
    }
    fn unset_identity(&self, _: &Path, _: &CancelToken) -> Result<(), GitError> {
        Ok(())
    }
    fn global_default_branch(&self, _: &CancelToken) -> Result<Option<String>, GitError> {
        Ok(None)
    }
    fn root_commit(&self, _: &Path, _: &CancelToken) -> Result<Option<String>, GitError> {
        Ok(None)
    }
    fn remotes(&self, _: &Path, _: &CancelToken) -> Result<Vec<Remote>, GitError> {
        Ok(Vec::new())
    }
    fn sync(&self, _: &Path, _: &SyncOp, _: ProgressSink, _: &CancelToken) -> Result<(), GitError> {
        Ok(())
    }
    fn ref_op(&self, _: &Path, _: &RefOp, _: &CancelToken) -> Result<(), GitError> {
        Ok(())
    }
    fn stash_push(&self, _: &Path, _: &str, _: &CancelToken) -> Result<Option<String>, GitError> {
        Ok(None)
    }
    fn stash_pop(&self, _: &Path, _: &str, _: bool, _: &CancelToken) -> Result<(), GitError> {
        Ok(())
    }
    fn shelve(
        &self,
        _: &Path,
        _: &[PathBuf],
        _: &str,
        _: &CancelToken,
    ) -> Result<Option<String>, GitError> {
        Ok(None)
    }
    fn restore_shelf(&self, _: &Path, _: &str, _: &CancelToken) -> Result<(), GitError> {
        Ok(())
    }
    fn restore_shelf_files(
        &self,
        _: &Path,
        _: &str,
        _: &[PathBuf],
        _: &CancelToken,
    ) -> Result<ShelfChange, GitError> {
        unreachable!()
    }
    fn discard_shelf_files(
        &self,
        _: &Path,
        _: &str,
        _: &[PathBuf],
        _: &CancelToken,
    ) -> Result<ShelfChange, GitError> {
        unreachable!()
    }
    fn undo_shelf_change(
        &self,
        _: &Path,
        _: &ShelfChange,
        _: &CancelToken,
    ) -> Result<(), GitError> {
        unreachable!()
    }
    fn forget_shelf_change(&self, _: &Path, _: &str, _: &CancelToken) -> Result<(), GitError> {
        unreachable!()
    }
    fn drop_shelf(&self, _: &Path, _: &str, _: &CancelToken) -> Result<(), GitError> {
        Ok(())
    }
    fn store_shelf(&self, _: &Path, _: &str, _: &str, _: &CancelToken) -> Result<(), GitError> {
        Ok(())
    }
    fn rename_shelf(&self, _: &Path, _: &str, _: &str, _: &CancelToken) -> Result<(), GitError> {
        Ok(())
    }
    fn shelf_files(
        &self,
        _: &Path,
        _: &str,
        _: &CancelToken,
    ) -> Result<Vec<gitbello_core::repo::ShelfFile>, GitError> {
        Ok(Vec::new())
    }
    fn worktree_op(&self, _: &Path, _: &WorktreeOp, _: &CancelToken) -> Result<(), GitError> {
        Ok(())
    }
    fn first_parent_line(
        &self,
        _: &Path,
        _: &str,
        _: usize,
        _: &CancelToken,
    ) -> Result<Vec<String>, GitError> {
        Ok(Vec::new())
    }
    fn merged_branches(&self, _: &Path, _: &str, _: &CancelToken) -> Result<Vec<String>, GitError> {
        Ok(Vec::new())
    }
    fn count_commits(
        &self,
        _: &Path,
        _: &[String],
        _: &str,
        _: &CancelToken,
    ) -> Result<u32, GitError> {
        Ok(0)
    }
    fn merged_by_content(
        &self,
        _: &Path,
        _: &[String],
        tips: &[String],
        _: usize,
        _: &CancelToken,
    ) -> Result<Vec<ContentMerge>, GitError> {
        Ok(vec![ContentMerge::default(); tips.len()])
    }
    fn unreferenced_count(&self, _: &Path, _: &str, _: &CancelToken) -> Result<u32, GitError> {
        Ok(0)
    }
    fn resolve(&self, _: &Path, _: &str, _: &CancelToken) -> Result<Option<String>, GitError> {
        Ok(None)
    }
    fn merge_preview(
        &self,
        _: &Path,
        _: &str,
        _: &str,
        _: Option<&str>,
        _: &CancelToken,
    ) -> Result<MergePreview, GitError> {
        Ok(MergePreview::default())
    }
    fn merge(
        &self,
        _: &Path,
        _: &str,
        _: MergeMode,
        _: Option<&str>,
        _: &CancelToken,
    ) -> Result<(), GitError> {
        Ok(())
    }
    fn rebase_check(&self, _: &Path, _: &str, _: &CancelToken) -> Result<RebaseCheck, GitError> {
        Ok(RebaseCheck::default())
    }
    fn pick_check(&self, _: &Path, _: &[String], _: &CancelToken) -> Result<PickCheck, GitError> {
        Ok(PickCheck::default())
    }
    fn rebase(&self, _: &Path, _: &str, _: &CancelToken) -> Result<(), GitError> {
        Ok(())
    }
    fn undo_rebase(&self, _: &Path, _: &str, _: &str, _: &CancelToken) -> Result<(), GitError> {
        Ok(())
    }
    fn operation_details(
        &self,
        _: &Path,
        _: &CancelToken,
    ) -> Result<Option<OperationDetails>, GitError> {
        Ok(None)
    }
    fn conflict_file(
        &self,
        _: &Path,
        path: &Path,
        kind: ConflictKind,
        _: &CancelToken,
    ) -> Result<ConflictFile, GitError> {
        Ok(ConflictFile::new(path.to_path_buf(), kind, None))
    }
    fn resolved_paths(&self, _: &Path, _: &CancelToken) -> Result<Vec<PathBuf>, GitError> {
        Ok(Vec::new())
    }
    fn conflict_op(&self, _: &Path, _: &ConflictOp, _: &CancelToken) -> Result<(), GitError> {
        Ok(())
    }
    fn continue_operation(
        &self,
        _: &Path,
        _: Operation,
        _: Option<&str>,
        _: bool,
        _: &CancelToken,
    ) -> Result<(), GitError> {
        Ok(())
    }
    fn skip_operation(&self, _: &Path, _: Operation, _: &CancelToken) -> Result<(), GitError> {
        Ok(())
    }
    fn head_info(&self, _: &Path, _: &CancelToken) -> Result<HeadInfo, GitError> {
        Ok(HeadInfo::default())
    }
    fn undo_commit(
        &self,
        _: &Path,
        _: &str,
        _: UndoMode,
        _: &CancelToken,
    ) -> Result<String, GitError> {
        Ok(String::new())
    }
}

type Timeline = Arc<Mutex<Vec<(String, Instant, Instant)>>>;

/// A job that records when it ran and sleeps for `ms`.
fn timed(
    name: &str,
    timeline: &Timeline,
    ms: u64,
) -> impl FnOnce(&gitbello_core::jobs::JobContext) -> Result<JobOutput, GitError> + Send + 'static {
    let (name, timeline) = (name.to_owned(), Arc::clone(timeline));
    move |_| {
        let start = Instant::now();
        sleep(Duration::from_millis(ms));
        timeline
            .lock()
            .expect("timeline")
            .push((name, start, Instant::now()));
        Ok(JobOutput::Done)
    }
}

fn span(timeline: &Timeline, name: &str) -> (Instant, Instant) {
    let t = timeline.lock().expect("timeline");
    let (_, s, e) = t
        .iter()
        .find(|(n, _, _)| n == name)
        .unwrap_or_else(|| panic!("{name} did not run"));
    (*s, *e)
}

fn scheduler(workers: usize) -> (JobScheduler, Receiver<Event>, Arc<FakeBackend>) {
    let backend = Arc::new(FakeBackend::default());
    let (scheduler, events) = JobScheduler::new(backend.clone(), workers);
    (scheduler, events, backend)
}

/// Collects events until every id in `ids` has a final event.
fn wait_final(events: &Receiver<Event>, ids: &[JobId]) -> Vec<Event> {
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut seen = Vec::new();
    let is_final = |e: &Event| matches!(e.kind, EventKind::Finished(_) | EventKind::Cancelled);
    while ids
        .iter()
        .any(|id| !seen.iter().any(|e: &Event| e.job == *id && is_final(e)))
    {
        let left = deadline.saturating_duration_since(Instant::now());
        match events.recv_timeout(left) {
            Ok(event) => seen.push(event),
            Err(_) => panic!("timed out waiting for {ids:?}; got {seen:#?}"),
        }
    }
    seen
}

#[test]
fn writes_to_one_repository_run_one_at_a_time_in_order() {
    let (scheduler, events, _) = scheduler(4);
    let timeline = Timeline::default();
    let ids: Vec<JobId> = ["w1", "w2", "w3"]
        .iter()
        .map(|n| {
            scheduler.submit(JobSpec::write(
                "/repo/a",
                *n,
                RefreshSet::EMPTY,
                timed(n, &timeline, 40),
            ))
        })
        .collect();
    wait_final(&events, &ids);
    let (w1, w2, w3) = (
        span(&timeline, "w1"),
        span(&timeline, "w2"),
        span(&timeline, "w3"),
    );
    assert!(
        w1.1 <= w2.0 && w2.1 <= w3.0,
        "writes overlapped or reordered"
    );
}

#[test]
fn writes_to_different_repositories_run_concurrently() {
    let (scheduler, events, _) = scheduler(4);
    let timeline = Timeline::default();
    let a = scheduler.submit(JobSpec::write(
        "/repo/a",
        "a",
        RefreshSet::EMPTY,
        timed("a", &timeline, 150),
    ));
    let b = scheduler.submit(JobSpec::write(
        "/repo/b",
        "b",
        RefreshSet::EMPTY,
        timed("b", &timeline, 150),
    ));
    wait_final(&events, &[a, b]);
    let (a, b) = (span(&timeline, "a"), span(&timeline, "b"));
    assert!(
        b.0 < a.1 && a.0 < b.1,
        "writes on different repos did not overlap"
    );
}

#[test]
fn reads_wait_for_a_queued_or_running_write_on_the_same_repository() {
    let (scheduler, events, _) = scheduler(4);
    let timeline = Timeline::default();
    let write = scheduler.submit(JobSpec::write(
        "/repo/a",
        "write",
        RefreshSet::EMPTY,
        timed("write", &timeline, 120),
    ));
    let read_same = scheduler.submit(JobSpec::read(
        "/repo/a",
        "read a",
        timed("read a", &timeline, 1),
    ));
    let read_other = scheduler.submit(JobSpec::read(
        "/repo/b",
        "read b",
        timed("read b", &timeline, 1),
    ));
    wait_final(&events, &[write, read_same, read_other]);
    let write = span(&timeline, "write");
    assert!(
        span(&timeline, "read a").0 >= write.1,
        "read raced the write"
    );
    assert!(
        span(&timeline, "read b").0 < write.1,
        "other repo was blocked"
    );
}

#[test]
fn reads_run_concurrently() {
    let (scheduler, events, _) = scheduler(4);
    let timeline = Timeline::default();
    let ids: Vec<JobId> = ["r1", "r2", "r3"]
        .iter()
        .map(|n| scheduler.submit(JobSpec::read("/repo/a", *n, timed(n, &timeline, 120))))
        .collect();
    wait_final(&events, &ids);
    let (r1, r3) = (span(&timeline, "r1"), span(&timeline, "r3"));
    assert!(r3.0 < r1.1, "reads were serialized");
}

#[test]
fn duplicate_refreshes_coalesce_while_queued() {
    let (scheduler, events, backend) = scheduler(2);
    let timeline = Timeline::default();
    // Hold the repository with a write so the refreshes stay queued.
    let write = scheduler.submit(JobSpec::write(
        "/repo/a",
        "hold",
        RefreshSet::EMPTY,
        timed("hold", &timeline, 100),
    ));
    let status = RefreshSet::EMPTY.with(RefreshKind::Status);
    let first = scheduler.request_refresh(Path::new("/repo/a"), status);
    let second = scheduler.request_refresh(Path::new("/repo/a"), status);
    let both = scheduler.request_refresh(Path::new("/repo/a"), status.with(RefreshKind::Refs));
    assert_eq!(first, second);
    assert_eq!(both[0], first[0]);
    // Another repository gets its own refresh.
    let other = scheduler.request_refresh(Path::new("/repo/b"), status);
    assert_ne!(other, first);

    let events = wait_final(&events, &[write, first[0], both[1], other[0]]);
    assert_eq!(
        backend.status_calls.load(Ordering::SeqCst),
        2,
        "a and b once each"
    );
    assert_eq!(backend.refs_calls.load(Ordering::SeqCst), 1);
    let finished_status = events
        .iter()
        .filter(|e| {
            e.job == first[0] && matches!(e.kind, EventKind::Finished(Ok(JobOutput::Status(_))))
        })
        .count();
    assert_eq!(finished_status, 1);
}

#[test]
fn pending_refreshes_cover_queued_refreshes_until_they_report() {
    let (scheduler, events, _) = scheduler(2);
    let timeline = Timeline::default();
    let write = scheduler.submit(JobSpec::write(
        "/repo/a",
        "hold",
        RefreshSet::EMPTY,
        timed("hold", &timeline, 100),
    ));
    let both = RefreshSet::EMPTY
        .with(RefreshKind::Status)
        .with(RefreshKind::Refs);
    let ids = scheduler.request_refresh(Path::new("/repo/a"), both);
    assert_eq!(scheduler.pending_refreshes(Path::new("/repo/a")), both);
    assert!(scheduler.pending_refreshes(Path::new("/repo/b")).is_empty());

    wait_final(&events, &[write, ids[0], ids[1]]);
    // The final event goes out before the job leaves the scheduler.
    let deadline = Instant::now() + Duration::from_secs(5);
    while !scheduler.pending_refreshes(Path::new("/repo/a")).is_empty() {
        assert!(Instant::now() < deadline, "refreshes never left");
        sleep(Duration::from_millis(5));
    }
}

#[test]
fn successful_writes_queue_their_refreshes_after_finishing() {
    let (scheduler, events, backend) = scheduler(2);
    let refresh = RefreshSet::EMPTY
        .with(RefreshKind::Status)
        .with(RefreshKind::Refs);
    let write = scheduler.submit(JobSpec::write("/repo/a", "commit", refresh, |_| {
        Ok(JobOutput::Done)
    }));
    let failing = scheduler.submit(JobSpec::write("/repo/b", "fails", refresh, |_| {
        Err(GitError::new("x", GitErrorKind::Other, "boom"))
    }));
    let mut seen = wait_final(&events, &[write, failing]);
    // Wait for the two follow-up refreshes of the successful write.
    let deadline = Instant::now() + Duration::from_secs(5);
    while seen
        .iter()
        .filter(|e| e.label.starts_with("refresh") && matches!(e.kind, EventKind::Finished(_)))
        .count()
        < 2
    {
        let left = deadline.saturating_duration_since(Instant::now());
        seen.push(events.recv_timeout(left).expect("refreshes after write"));
    }
    let write_done = seen
        .iter()
        .position(|e| e.job == write && matches!(e.kind, EventKind::Finished(_)))
        .unwrap();
    let first_refresh = seen
        .iter()
        .position(|e| e.label.starts_with("refresh"))
        .unwrap();
    assert!(
        write_done < first_refresh,
        "refresh started before the write finished"
    );
    assert!(seen
        .iter()
        .filter(|e| e.label.starts_with("refresh"))
        .all(|e| e.repo == Path::new("/repo/a")));
    assert_eq!(backend.status_calls.load(Ordering::SeqCst), 1);
    assert_eq!(backend.refs_calls.load(Ordering::SeqCst), 1);
}

#[test]
fn every_job_reports_started_then_one_final_event() {
    let (scheduler, events, _) = scheduler(3);
    let ids: Vec<JobId> = (0..10)
        .map(|i| {
            scheduler.submit(JobSpec::read(
                format!("/repo/{}", i % 3),
                format!("r{i}"),
                |_| Ok(JobOutput::Done),
            ))
        })
        .collect();
    let seen = wait_final(&events, &ids);
    for id in ids {
        let kinds: Vec<&EventKind> = seen
            .iter()
            .filter(|e| e.job == id)
            .map(|e| &e.kind)
            .collect();
        assert_eq!(kinds.len(), 2, "{kinds:?}");
        assert_eq!(kinds[0], &EventKind::Started);
        assert!(matches!(kinds[1], EventKind::Finished(Ok(JobOutput::Done))));
    }
}

#[test]
fn completed_shelf_swaps_deliver_their_result_even_after_cancellation() {
    let (scheduler, events, _) = scheduler(1);
    let job = scheduler.submit(JobSpec::write(
        "/repo/a",
        "discard shelf file",
        RefreshSet::EMPTY,
        |ctx| {
            ctx.cancel_token().cancel();
            Ok(JobOutput::ShelfChanged {
                change: ShelfChange {
                    old_oid: "old".into(),
                    new_oid: Some("new".into()),
                    subject: "shelf".into(),
                },
                remember: true,
            })
        },
    ));
    let seen = wait_final(&events, &[job]);
    assert!(seen.iter().any(|e| matches!(
        e.kind,
        EventKind::Finished(Ok(JobOutput::ShelfChanged { remember: true, .. }))
    )));
}

#[test]
fn cancelling_a_queued_job_skips_it() {
    let (scheduler, events, _) = scheduler(1);
    let timeline = Timeline::default();
    let hold = scheduler.submit(JobSpec::write(
        "/repo/a",
        "hold",
        RefreshSet::EMPTY,
        timed("hold", &timeline, 100),
    ));
    let ran = Arc::new(AtomicUsize::new(0));
    let flag = Arc::clone(&ran);
    let queued = scheduler.submit(JobSpec::read("/repo/a", "queued", move |_| {
        flag.fetch_add(1, Ordering::SeqCst);
        Ok(JobOutput::Done)
    }));
    assert!(scheduler.cancel(queued));
    let seen = wait_final(&events, &[hold, queued]);
    assert_eq!(ran.load(Ordering::SeqCst), 0);
    let kinds: Vec<&EventKind> = seen
        .iter()
        .filter(|e| e.job == queued)
        .map(|e| &e.kind)
        .collect();
    assert_eq!(kinds, [&EventKind::Cancelled]);
}

#[test]
fn cancelling_a_running_job_sets_its_token() {
    let (scheduler, events, _) = scheduler(2);
    let started = Arc::new(AtomicUsize::new(0));
    let flag = Arc::clone(&started);
    let job = scheduler.submit(JobSpec::read("/repo/a", "long", move |ctx| {
        flag.store(1, Ordering::SeqCst);
        let deadline = Instant::now() + Duration::from_secs(5);
        while !ctx.is_cancelled() && Instant::now() < deadline {
            sleep(Duration::from_millis(5));
        }
        Err(GitError::new("long", GitErrorKind::Cancelled, ""))
    }));
    while started.load(Ordering::SeqCst) == 0 {
        sleep(Duration::from_millis(1));
    }
    assert!(scheduler.cancel(job));
    let seen = wait_final(&events, &[job]);
    assert_eq!(seen.last().map(|e| &e.kind), Some(&EventKind::Cancelled));
    // The final event goes out just before the job leaves the running set.
    let deadline = Instant::now() + Duration::from_secs(5);
    while scheduler.cancel(job) && Instant::now() < deadline {
        sleep(Duration::from_millis(1));
    }
    assert!(!scheduler.cancel(job), "finished jobs are unknown");
}

#[test]
fn cancel_repo_cancels_queued_and_running_jobs_for_that_repo_only() {
    let (scheduler, events, _) = scheduler(2);
    let long = |ctx: &gitbello_core::jobs::JobContext| {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !ctx.is_cancelled() && Instant::now() < deadline {
            sleep(Duration::from_millis(5));
        }
        if ctx.is_cancelled() {
            Err(GitError::new("w", GitErrorKind::Cancelled, ""))
        } else {
            Ok(JobOutput::Done)
        }
    };
    let running = scheduler.submit(JobSpec::write("/repo/a", "w", RefreshSet::EMPTY, long));
    let queued = scheduler.submit(JobSpec::read("/repo/a", "r", |_| Ok(JobOutput::Done)));
    let other = scheduler.submit(JobSpec::read("/repo/b", "other", |_| Ok(JobOutput::Done)));
    sleep(Duration::from_millis(50));
    scheduler.cancel_repo(Path::new("/repo/a"));
    let seen = wait_final(&events, &[running, queued, other]);
    let last = |id: JobId| {
        seen.iter()
            .rev()
            .find(|e| e.job == id)
            .map(|e| e.kind.clone())
    };
    assert_eq!(last(running), Some(EventKind::Cancelled));
    assert_eq!(last(queued), Some(EventKind::Cancelled));
    assert!(matches!(last(other), Some(EventKind::Finished(Ok(_)))));
}

#[test]
fn a_panicking_job_reports_an_error_and_frees_its_repository() {
    let (scheduler, events, _) = scheduler(1);
    let bad = scheduler.submit(JobSpec::write(
        "/repo/a",
        "bad",
        RefreshSet::EMPTY,
        |_| -> Result<JobOutput, GitError> { panic!("bug in a job") },
    ));
    let next = scheduler.submit(JobSpec::write("/repo/a", "next", RefreshSet::EMPTY, |_| {
        Ok(JobOutput::Done)
    }));
    let seen = wait_final(&events, &[bad, next]);
    assert!(seen.iter().any(|e| e.job == bad
        && matches!(&e.kind, EventKind::Finished(Err(err)) if err.stderr.contains("panicked"))));
    assert!(seen
        .iter()
        .any(|e| e.job == next && matches!(e.kind, EventKind::Finished(Ok(_)))));
}

#[test]
fn dropping_the_scheduler_cancels_running_jobs_and_joins() {
    let (scheduler, _events, _) = scheduler(2);
    let observed = Arc::new(AtomicUsize::new(0));
    let flag = Arc::clone(&observed);
    scheduler.submit(JobSpec::read("/repo/a", "long", move |ctx| {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !ctx.is_cancelled() && Instant::now() < deadline {
            sleep(Duration::from_millis(5));
        }
        flag.store(usize::from(ctx.is_cancelled()), Ordering::SeqCst);
        Ok(JobOutput::Done)
    }));
    sleep(Duration::from_millis(50));
    let started = Instant::now();
    drop(scheduler);
    assert!(started.elapsed() < Duration::from_secs(2));
    assert_eq!(observed.load(Ordering::SeqCst), 1);
}

/// Quitting: a read that ignores its cancel is left behind after the grace,
/// a write or a finishing read is waited for past it, and what is queued
/// never starts.
#[test]
fn shutting_down_waits_for_what_must_finish_and_not_for_slow_reads() {
    let grace = Duration::from_millis(100);
    // Runs for `ms` whatever its token says, then counts itself.
    let slow = |ms: u64, ended: &Arc<AtomicUsize>| {
        let ended = Arc::clone(ended);
        move |_: &gitbello_core::jobs::JobContext| {
            sleep(Duration::from_millis(ms));
            ended.fetch_add(1, Ordering::SeqCst);
            Ok(JobOutput::Done)
        }
    };
    let ended = Arc::new(AtomicUsize::new(0));

    let (stuck, _events, _) = scheduler(1);
    stuck.submit(JobSpec::read("/repo/a", "stuck", slow(10_000, &ended)));
    stuck.submit(JobSpec::read("/repo/a", "queued", slow(0, &ended)));
    sleep(Duration::from_millis(50));
    let started = Instant::now();
    assert!(!stuck.shut_down(grace));
    drop(stuck);
    assert!(started.elapsed() < Duration::from_secs(5));
    assert_eq!(ended.load(Ordering::SeqCst), 0);

    let (busy, _events, _) = scheduler(2);
    busy.submit(JobSpec::write(
        "/repo/a",
        "write",
        RefreshSet::EMPTY,
        slow(500, &ended),
    ));
    busy.submit(JobSpec::read("/repo/b", "save", slow(700, &ended)).finishing());
    sleep(Duration::from_millis(50));
    assert!(busy.shut_down(grace));
    assert_eq!(ended.load(Ordering::SeqCst), 2);
}

#[test]
fn the_most_urgent_queued_job_starts_first() {
    let (scheduler, events, _) = scheduler(1);
    let timeline = Timeline::default();
    // Holds the only worker while the others queue up.
    let first = scheduler.submit(JobSpec::read(
        "/repo/a",
        "first",
        timed("first", &timeline, 120),
    ));
    sleep(Duration::from_millis(30));
    let background = scheduler.submit(
        JobSpec::read("/repo/a", "background", timed("background", &timeline, 1))
            .with_priority(JobPriority::Background),
    );
    let normal = scheduler.submit(JobSpec::read(
        "/repo/a",
        "normal",
        timed("normal", &timeline, 1),
    ));
    let urgent = scheduler.submit(
        JobSpec::read("/repo/a", "urgent", timed("urgent", &timeline, 1))
            .with_priority(JobPriority::Interactive),
    );
    wait_final(&events, &[first, background, normal, urgent]);
    let start = |name| span(&timeline, name).0;
    assert!(
        start("urgent") < start("normal"),
        "urgent waited for normal"
    );
    assert!(
        start("normal") < start("background"),
        "normal waited for background"
    );
}

#[test]
fn background_jobs_leave_a_worker_free() {
    let (scheduler, events, _) = scheduler(2);
    let timeline = Timeline::default();
    let slow: Vec<JobId> = ["b1", "b2"]
        .iter()
        .map(|n| {
            scheduler.submit(
                JobSpec::read("/repo/a", *n, timed(n, &timeline, 200))
                    .with_priority(JobPriority::Background),
            )
        })
        .collect();
    sleep(Duration::from_millis(30));
    let diff = scheduler.submit(JobSpec::read(
        "/repo/a",
        "diff",
        timed("diff", &timeline, 1),
    ));
    let mut ids = slow.clone();
    ids.push(diff);
    wait_final(&events, &ids);
    let first_background_end = span(&timeline, "b1").1.min(span(&timeline, "b2").1);
    assert!(
        span(&timeline, "diff").0 < first_background_end,
        "background jobs took every worker"
    );
    // ... and they still ran one after the other on the remaining worker.
    let (b1, b2) = (span(&timeline, "b1"), span(&timeline, "b2"));
    assert!(
        b2.0 >= b1.1 || b1.0 >= b2.1,
        "both background jobs ran at once"
    );
}

#[test]
fn the_shown_worktree_goes_before_the_others() {
    let read = |repo: &str, name: &str, timeline: &Timeline, ms: u64| {
        JobSpec::read(repo, name, timed(name, timeline, ms))
    };

    // Queued while another worktree is on screen: showing `b` reorders them.
    let (one, events, _) = scheduler(1);
    let timeline = Timeline::default();
    one.set_shown(Some(Path::new("/repo/a")));
    let mut ids = vec![one.submit(read("/repo/a", "running", &timeline, 120))];
    sleep(Duration::from_millis(30));
    ids.extend([
        one.submit(
            read("/repo/b", "b background", &timeline, 1).with_priority(JobPriority::Background),
        ),
        one.submit(
            read("/repo/a", "a urgent", &timeline, 1).with_priority(JobPriority::Interactive),
        ),
        one.submit(read("/repo/b", "b normal", &timeline, 1)),
        one.submit(
            read("/repo/b", "b urgent", &timeline, 1).with_priority(JobPriority::Interactive),
        ),
        one.submit(JobSpec::write(
            "/repo/c",
            "c write",
            RefreshSet::EMPTY,
            timed("c write", &timeline, 1),
        )),
    ]);
    one.set_shown(Some(Path::new("/repo/b")));
    wait_final(&events, &ids);
    let order: Vec<String> = timeline
        .lock()
        .expect("timeline")
        .iter()
        .map(|(name, _, _)| name.clone())
        .collect();
    assert_eq!(
        order,
        [
            "running",
            "c write",
            "b urgent",
            "b normal",
            "a urgent",
            "b background"
        ]
    );

    // The other worktrees' reads leave a worker free while one is on
    // screen, and take both while none is.
    for shown in [Some(Path::new("/repo/a")), None] {
        let (two, events, _) = scheduler(2);
        let timeline = Timeline::default();
        two.set_shown(shown);
        let mut ids: Vec<JobId> = ["/repo/b", "/repo/c"]
            .iter()
            .map(|repo| {
                two.submit(read(repo, repo, &timeline, 200).with_priority(JobPriority::Interactive))
            })
            .collect();
        sleep(Duration::from_millis(30));
        ids.push(two.submit(read("/repo/a", "a", &timeline, 1)));
        wait_final(&events, &ids);
        let others_end = span(&timeline, "/repo/b")
            .1
            .min(span(&timeline, "/repo/c").1);
        assert_eq!(
            span(&timeline, "a").0 < others_end,
            shown.is_some(),
            "shown: {shown:?}"
        );
    }
}

#[test]
fn a_superseding_job_cancels_queued_and_running_jobs_with_its_label() {
    let (scheduler, events, _) = scheduler(1);
    let started = Arc::new(AtomicUsize::new(0));
    let running = {
        let started = Arc::clone(&started);
        scheduler.submit(JobSpec::read("/repo/a", "load diff", move |ctx| {
            started.fetch_add(1, Ordering::SeqCst);
            while !ctx.is_cancelled() {
                sleep(Duration::from_millis(5));
            }
            Err(GitError::new("diff", GitErrorKind::Cancelled, ""))
        }))
    };
    while started.load(Ordering::SeqCst) == 0 {
        sleep(Duration::from_millis(5));
    }
    let queued = scheduler.submit(JobSpec::read("/repo/a", "load diff", |_| {
        Ok(JobOutput::Done)
    }));
    let other = scheduler.submit(JobSpec::read("/repo/b", "load diff", |_| {
        Ok(JobOutput::Done)
    }));
    let newest = scheduler
        .submit(JobSpec::read("/repo/a", "load diff", |_| Ok(JobOutput::Done)).superseding());
    let seen = wait_final(&events, &[running, queued, other, newest]);
    let last = |id: JobId| {
        seen.iter()
            .rev()
            .find(|e| e.job == id)
            .map(|e| e.kind.clone())
            .unwrap()
    };
    assert_eq!(last(running), EventKind::Cancelled);
    assert_eq!(last(queued), EventKind::Cancelled);
    assert_eq!(last(other), EventKind::Finished(Ok(JobOutput::Done)));
    assert_eq!(last(newest), EventKind::Finished(Ok(JobOutput::Done)));
}

#[test]
fn a_policy_sets_the_priority_of_reads_by_label() {
    let (scheduler, events, _) = scheduler(1);
    scheduler.set_policy(|label| (label == "urgent").then_some((JobPriority::Interactive, false)));
    let timeline = Timeline::default();
    let first = scheduler.submit(JobSpec::read(
        "/repo/a",
        "first",
        timed("first", &timeline, 120),
    ));
    sleep(Duration::from_millis(30));
    let normal = scheduler.submit(JobSpec::read(
        "/repo/a",
        "normal",
        timed("normal", &timeline, 1),
    ));
    let urgent = scheduler.submit(JobSpec::read(
        "/repo/a",
        "urgent",
        timed("urgent", &timeline, 1),
    ));
    wait_final(&events, &[first, normal, urgent]);
    assert!(span(&timeline, "urgent").0 < span(&timeline, "normal").0);
}
