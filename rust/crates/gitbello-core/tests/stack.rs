//! Stacked branches: chains and forks, links inferred only from where a
//! branch was created (not from merely containing another), recorded and
//! hand-made links, renames and deletes, merged parents (plain and squash),
//! out-of-date branches, a moved base, gitbello's own creates and the
//! runtime's reading and recording, on temporary repositories.

use crate::support;

use std::fs;
use std::time::Instant;

use gitbello_core::backend::{CliBackend, GitBackend};
use gitbello_core::git::CancelToken;
use gitbello_core::ops::{NewWorktree, RefOp, WorktreeStart};
use gitbello_core::runtime::{
    check_stacks_merged, read_stacks, read_stacks_from, record_stack_links, remove_from_stack_job,
    set_stack_parent_job, JobState, RuntimeEvent, CHECK_STACKS_MERGED_JOB_LABEL,
    RECORD_STACK_LINKS_JOB_LABEL,
};
use gitbello_core::stack::{LinkEdit, LinkSource, MergeKind, Parent, StackMember, Stacks};
use support::rt::{open, poll_until, settle, succeed};
use support::{path_arg, TestRepo};

fn backend(repo: &TestRepo) -> CliBackend {
    CliBackend::new(repo.app_runner())
}

fn read(repo: &TestRepo) -> Stacks {
    read_stacks(&backend(repo), repo.path(), &CancelToken::new()).expect("read stacks")
}

/// Reads the stacks and records what the read found.
fn read_and_record(repo: &TestRepo) -> Stacks {
    let stacks = read(repo);
    record_stack_links(
        &backend(repo),
        repo.path(),
        &stacks.pending,
        &CancelToken::new(),
    )
    .expect("record");
    stacks
}

fn member<'a>(stacks: &'a Stacks, name: &str) -> &'a StackMember {
    stacks
        .member(name)
        .unwrap_or_else(|| panic!("{name} is not in a stack: {stacks:#?}"))
}

fn parent(stacks: &Stacks, name: &str) -> Parent {
    member(stacks, name).parent.clone()
}

fn branch_parent(name: &str) -> Parent {
    Parent::Branch(name.to_owned())
}

fn oid(repo: &TestRepo, rev: &str) -> String {
    repo.git(&["rev-parse", rev])
}

fn config(repo: &TestRepo, key: &str) -> Option<String> {
    repo.try_git(&["config", "--local", "--get", key])
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
}

/// `main` with a commit, then `feat-a` (one commit) made with `switch -c`.
fn with_feat_a() -> TestRepo {
    let repo = TestRepo::init();
    repo.commit("base.txt", "base\n", "base");
    repo.git(&["switch", "--quiet", "-c", "feat-a"]);
    repo.commit("a.txt", "a\n", "a1");
    repo
}

#[test]
fn infers_a_chain_and_a_fork_from_how_branches_were_created() {
    let repo = with_feat_a();
    // `checkout -b` and `switch -c` say "Created from HEAD".
    repo.git(&["checkout", "--quiet", "-b", "feat-b"]);
    repo.commit("b.txt", "b\n", "b1");
    repo.git(&["switch", "--quiet", "-c", "feat-c"]);
    repo.commit("c.txt", "c\n", "c1");
    // `git branch x y` names it; `worktree add -b` too.
    repo.git(&["branch", "feat-x", "feat-a"]);
    let wt = repo.sibling("wt y");
    repo.git(&[
        "worktree",
        "add",
        "--quiet",
        "-b",
        "feat-y",
        &path_arg(&wt),
        "feat-a",
    ]);
    repo.git(&["switch", "--quiet", "main"]);

    let stacks = read(&repo);
    assert_eq!(stacks.stacks.len(), 1, "{stacks:#?}");
    let stack = &stacks.stacks[0];
    assert_eq!(stack.base, "main");
    assert_eq!(stack.onto, "main");
    let order: Vec<&str> = stack.members.iter().map(|m| m.branch.as_str()).collect();
    assert_eq!(order, ["feat-a", "feat-b", "feat-x", "feat-y", "feat-c"]);
    assert_eq!(parent(&stacks, "feat-a"), Parent::Base);
    assert_eq!(parent(&stacks, "feat-b"), branch_parent("feat-a"));
    assert_eq!(parent(&stacks, "feat-c"), branch_parent("feat-b"));
    assert_eq!(parent(&stacks, "feat-x"), branch_parent("feat-a"));
    assert_eq!(parent(&stacks, "feat-y"), branch_parent("feat-a"));
    assert_eq!(
        member(&stacks, "feat-a").children,
        ["feat-b", "feat-x", "feat-y"]
    );
    assert!(member(&stacks, "feat-y").worktree.is_some());
    for name in ["feat-b", "feat-c", "feat-x", "feat-y"] {
        let m = member(&stacks, name);
        assert_eq!(m.source, Some(LinkSource::Inferred), "{name}");
        assert!(m.state.up_to_date(), "{name}: {:?}", m.state);
        assert_eq!(
            m.parent_tip.as_deref(),
            Some(oid(&repo, m.parent.name().unwrap()).as_str())
        );
    }
    assert_eq!(member(&stacks, "feat-a").ahead_of_parent, 1);
    assert_eq!(member(&stacks, "feat-b").ahead_of_parent, 1);
    assert_eq!(member(&stacks, "feat-x").ahead_of_parent, 0);
    // The chain of feat-b: down to the bottom, up while one child.
    let chain = stack.chain("feat-b").unwrap();
    assert_eq!(chain.below, ["feat-a", "feat-b"]);
    assert_eq!(chain.above, ["feat-c"]);
    assert_eq!(chain.forks, [("feat-a".to_owned(), 2)]);
    assert_eq!(stack.tips().len(), 3);

    // Recorded silently, then read back as recorded with nothing to write.
    assert_eq!(stacks.pending.len(), 4);
    record_stack_links(
        &backend(&repo),
        repo.path(),
        &stacks.pending,
        &CancelToken::new(),
    )
    .unwrap();
    assert_eq!(
        config(&repo, "branch.feat-b.gitbelloParent").as_deref(),
        Some("feat-a")
    );
    let again = read(&repo);
    assert!(again.pending.is_empty(), "{:?}", again.pending);
    assert_eq!(member(&again, "feat-c").source, Some(LinkSource::Recorded));
}

/// No link to a branch merely contained (merged in, or left by a rebase),
/// to a bottom with nothing on it, to a merged branch or to a shared one
/// (a stack on `develop` has it as its base).
#[test]
fn a_branch_merely_containing_or_made_from_a_merged_or_shared_one_gets_no_link() {
    let repo = with_feat_a();
    repo.git(&["switch", "--quiet", "main"]);

    // Case: made from main, then feat-a merged into it: it contains feat-a.
    repo.git(&["switch", "--quiet", "-c", "integration"]);
    repo.git(&["merge", "--quiet", "--no-ff", "-m", "merge a", "feat-a"]);
    // Made from feat-a, then moved onto main by hand: no longer has the
    // commit it started at.
    repo.git(&["switch", "--quiet", "-c", "moved", "feat-a"]);
    repo.commit("m.txt", "m\n", "m1");
    repo.git(&["rebase", "--quiet", "--onto", "main", "feat-a", "moved"]);
    // Made from main: a bottom with nothing on it is in no stack.
    repo.git(&["switch", "--quiet", "-c", "solo", "main"]);
    repo.commit("s.txt", "s\n", "s1");
    repo.git(&["switch", "--quiet", "main"]);
    let stacks = read(&repo);
    assert!(stacks.stacks.is_empty(), "containing: {stacks:#?}");
    assert!(stacks.pending.is_empty(), "containing");

    // Case: made from a merged branch, and a stack on a shared one.
    repo.git(&["merge", "--quiet", "--no-ff", "-m", "merge a", "feat-a"]);
    repo.git(&["switch", "--quiet", "-c", "after", "feat-a"]);
    repo.commit("x.txt", "x\n", "x");
    repo.git(&["switch", "--quiet", "-c", "develop", "main"]);
    repo.commit("d.txt", "d\n", "d");
    repo.git(&["switch", "--quiet", "-c", "on-develop"]);
    repo.commit("o.txt", "o\n", "o");
    repo.git(&["switch", "--quiet", "-c", "above"]);
    repo.commit("p.txt", "p\n", "p");
    let stacks = read(&repo);
    assert!(stacks.member("after").is_none(), "merged: no link");
    assert!(stacks.member("develop").is_none(), "shared: not a member");
    // A stack on develop: develop is its base, not a member.
    let stack = stacks.stack_of("above").expect("stack on develop");
    assert_eq!(stack.base, "develop", "shared: the base");
    assert_eq!(parent(&stacks, "on-develop"), Parent::Base, "shared");
    assert_eq!(
        parent(&stacks, "above"),
        branch_parent("on-develop"),
        "shared"
    );
}

/// A parent moving on or rewritten makes its child out of date; a moved
/// base marks only the bottom, and the stack goes onto the upstream when
/// local main is only behind it.
#[test]
fn a_parent_or_base_moving_on_makes_the_branch_above_out_of_date() {
    let repo = with_feat_a();
    repo.git(&["switch", "--quiet", "-c", "feat-b"]);
    repo.commit("b.txt", "b\n", "b1");
    let first = read_and_record(&repo);
    assert!(
        !member(&first, "feat-a").state.base_moved,
        "base: not moved yet"
    );
    let seen = member(&first, "feat-b").parent_tip.clone().unwrap();
    assert_eq!(seen, oid(&repo, "feat-a"));

    // feat-a moves on: feat-b lacks its new commit.
    repo.git(&["switch", "--quiet", "feat-a"]);
    repo.commit("a2.txt", "a2\n", "a2");
    let stacks = read(&repo);
    let b = member(&stacks, "feat-b");
    assert!(b.state.out_of_date);
    assert!(!b.state.up_to_date());
    // The last tip seen inside feat-b stays: Restack's old base.
    assert_eq!(b.parent_tip.as_deref(), Some(seen.as_str()));
    assert!(stacks.pending.is_empty(), "{:?}", stacks.pending);

    // feat-b takes it in: the tip follows.
    repo.git(&["switch", "--quiet", "feat-b"]);
    repo.git(&["rebase", "--quiet", "feat-a"]);
    let stacks = read(&repo);
    assert!(!member(&stacks, "feat-b").state.out_of_date);
    assert_eq!(
        stacks.pending,
        [LinkEdit::Tip {
            branch: "feat-b".into(),
            tip: oid(&repo, "feat-a")
        }]
    );
    read_and_record(&repo);

    // feat-a rewritten (amended): out of date again, old tip kept.
    let before = oid(&repo, "feat-a");
    repo.git(&["switch", "--quiet", "feat-a"]);
    repo.git(&["commit", "--quiet", "--amend", "-m", "a2 reworded"]);
    let stacks = read(&repo);
    let b = member(&stacks, "feat-b");
    assert!(b.state.out_of_date, "rewritten");
    assert_eq!(b.parent_tip.as_deref(), Some(before.as_str()), "rewritten");

    // Case: main moves on: only the bottom is marked.
    repo.git(&["switch", "--quiet", "main"]);
    repo.commit("m.txt", "m\n", "main moves");
    let stacks = read(&repo);
    assert!(member(&stacks, "feat-a").state.base_moved, "base moved");
    assert!(!member(&stacks, "feat-b").state.base_moved, "base moved");
    // Onto: the upstream when local main is only behind it.
    let remote = repo.add_remote();
    let other = repo.clone_remote(&remote, "other");
    repo.push_from(&other, "o.txt", "o\n", "pushed to main");
    repo.git(&["fetch", "--quiet", "origin"]);
    let stacks = read(&repo);
    let stack = stacks.stack_of("feat-a").unwrap();
    assert_eq!(stack.base, "main", "onto");
    assert_eq!(stack.onto, "origin/main", "onto the upstream");
    assert_eq!(stack.onto_oid, oid(&repo, "origin/main"), "onto");
}

#[test]
fn links_by_hand_refuse_cycles_and_removing_relinks_the_branches_above() {
    let repo = with_feat_a();
    repo.git(&["switch", "--quiet", "-c", "feat-b"]);
    repo.commit("b.txt", "b\n", "b1");
    repo.git(&["switch", "--quiet", "-c", "feat-c"]);
    repo.commit("c.txt", "c\n", "c1");
    // Separate from main: stacked on feat-c by hand.
    repo.git(&["switch", "--quiet", "-c", "loose", "main"]);
    repo.commit("l.txt", "l\n", "l1");
    read_and_record(&repo);
    let (b, cancel) = (backend(&repo), CancelToken::new());

    set_stack_parent_job(&b, repo.path(), "loose", "feat-c", &cancel).unwrap();
    let stacks = read(&repo);
    let loose = member(&stacks, "loose");
    assert_eq!(loose.parent, branch_parent("feat-c"));
    assert_eq!(loose.source, Some(LinkSource::Recorded));
    assert!(loose.state.out_of_date, "{:?}", loose.state);
    // The old parent tip is where they meet.
    assert_eq!(
        loose.parent_tip.as_deref(),
        Some(oid(&repo, "main").as_str())
    );

    let err = set_stack_parent_job(&b, repo.path(), "feat-a", "feat-c", &cancel).unwrap_err();
    assert!(err.stderr.contains("already sits on"), "{err}");
    assert!(set_stack_parent_job(&b, repo.path(), "feat-a", "feat-a", &cancel).is_err());

    // Remove feat-b: feat-c moves onto feat-a with feat-b's recorded tip.
    let b_tip = member(&stacks, "feat-b").parent_tip.clone().unwrap();
    remove_from_stack_job(&b, repo.path(), "feat-b", &cancel).unwrap();
    assert_eq!(
        config(&repo, "branch.feat-b.gitbelloParent").as_deref(),
        Some("")
    );
    let stacks = read(&repo);
    assert!(stacks.member("feat-b").is_none(), "{stacks:#?}");
    assert_eq!(parent(&stacks, "feat-c"), branch_parent("feat-a"));
    assert_eq!(
        member(&stacks, "feat-c").parent_tip.as_deref(),
        Some(b_tip.as_str())
    );
    assert!(stacks.pending.is_empty(), "{:?}", stacks.pending);

    // A branch made from the removed one is not linked to it either.
    repo.git(&["switch", "--quiet", "-c", "from-b", "feat-b"]);
    repo.commit("fb.txt", "fb\n", "fb");
    assert!(read(&repo).member("from-b").is_none());

    // Removing a bottom: what sat on it becomes a bottom.
    remove_from_stack_job(&b, repo.path(), "feat-a", &cancel).unwrap();
    let stacks = read(&repo);
    assert!(stacks.member("feat-a").is_none());
    assert_eq!(parent(&stacks, "loose"), branch_parent("feat-c"));
    assert_eq!(parent(&stacks, "feat-c"), Parent::Base);
}

#[test]
fn renames_carry_links_both_ways() {
    let repo = with_feat_a();
    repo.git(&["switch", "--quiet", "-c", "feat-b"]);
    repo.commit("b.txt", "b\n", "b1");
    repo.git(&["switch", "--quiet", "-c", "feat-c"]);
    repo.commit("c.txt", "c\n", "c1");
    read_and_record(&repo);
    // The child renamed: git carries its own section.
    repo.git(&["branch", "-m", "feat-c", "feat-c2"]);
    // The parent renamed: the child's link is repaired from the reflog.
    repo.git(&["branch", "-m", "feat-a", "feat-a2"]);
    let stacks = read(&repo);
    assert_eq!(parent(&stacks, "feat-c2"), branch_parent("feat-b"));
    assert_eq!(
        member(&stacks, "feat-c2").source,
        Some(LinkSource::Recorded)
    );
    assert_eq!(parent(&stacks, "feat-b"), branch_parent("feat-a2"));
    assert_eq!(member(&stacks, "feat-b").source, Some(LinkSource::Renamed));
    read_and_record(&repo);
    assert_eq!(
        config(&repo, "branch.feat-b.gitbelloParent").as_deref(),
        Some("feat-a2")
    );
    assert_eq!(
        member(&read(&repo), "feat-b").source,
        Some(LinkSource::Recorded)
    );
}

#[test]
fn a_deleted_parent_reads_as_merged_or_drops_the_link() {
    let repo = with_feat_a();
    repo.git(&["switch", "--quiet", "-c", "feat-b"]);
    repo.commit("b.txt", "b\n", "b1");
    repo.git(&["switch", "--quiet", "-c", "loose", "feat-a"]);
    repo.commit("l.txt", "l\n", "l1");
    repo.git(&["switch", "--quiet", "-c", "loose-child"]);
    repo.commit("lc.txt", "lc\n", "lc1");
    read_and_record(&repo);
    // feat-a merged into main and deleted: feat-b's parent was merged.
    repo.git(&["switch", "--quiet", "main"]);
    repo.git(&["merge", "--quiet", "--no-ff", "-m", "merge a", "feat-a"]);
    repo.git(&["branch", "-D", "feat-a"]);
    let stacks = read(&repo);
    let b = member(&stacks, "feat-b");
    assert_eq!(b.parent, Parent::Gone("feat-a".into()));
    assert_eq!(b.state.parent_merged, Some(MergeKind::Plain));
    assert!(!b.state.parent_missing);

    // `loose` deleted unmerged: the squash check finds it is not merged, so
    // loose-child's link is forgotten and it is a bottom.
    repo.git(&["branch", "-D", "loose"]);
    let mut stacks = read(&repo);
    assert!(member(&stacks, "loose-child").state.parent_missing);
    check_stacks_merged(
        &backend(&repo),
        repo.path(),
        &mut stacks,
        &CancelToken::new(),
    )
    .unwrap();
    let child = member(&stacks, "loose-child");
    assert_eq!(child.parent, Parent::Base);
    assert!(!child.state.parent_missing);
    assert!(stacks.pending.contains(&LinkEdit::Forget {
        branch: "loose-child".into()
    }));
    record_stack_links(
        &backend(&repo),
        repo.path(),
        &stacks.pending,
        &CancelToken::new(),
    )
    .unwrap();
    assert_eq!(config(&repo, "branch.loose-child.gitbelloParent"), None);
    assert!(read(&repo).member("loose-child").is_none());
}

#[test]
fn a_squash_merged_parent_is_found_by_the_squash_check() {
    let repo = with_feat_a();
    repo.commit("a.txt", "a\nmore\n", "a2");
    repo.git(&["switch", "--quiet", "-c", "feat-b"]);
    repo.commit("b.txt", "b\n", "b1");
    repo.git(&["switch", "--quiet", "-c", "feat-c"]);
    repo.commit("c.txt", "c\n", "c1");
    read_and_record(&repo);
    repo.git(&["switch", "--quiet", "main"]);
    repo.git(&["merge", "--quiet", "--squash", "feat-a"]);
    repo.git(&["commit", "--quiet", "-m", "feat-a (squashed)"]);

    let mut stacks = read(&repo);
    assert_eq!(member(&stacks, "feat-a").state.merged, None);
    assert_eq!(member(&stacks, "feat-b").state.parent_merged, None);
    check_stacks_merged(
        &backend(&repo),
        repo.path(),
        &mut stacks,
        &CancelToken::new(),
    )
    .unwrap();
    assert!(stacks.squash_checked);
    assert_eq!(
        member(&stacks, "feat-a").state.merged,
        Some(MergeKind::Squash)
    );
    assert_eq!(
        member(&stacks, "feat-b").state.parent_merged,
        Some(MergeKind::Squash)
    );
    assert_eq!(member(&stacks, "feat-b").state.merged, None);
    assert_eq!(member(&stacks, "feat-c").state.parent_merged, None);

    // Deleted after the squash merge: still a merged parent.
    repo.git(&["branch", "-D", "feat-a"]);
    let mut stacks = read(&repo);
    assert!(member(&stacks, "feat-b").state.parent_missing);
    check_stacks_merged(
        &backend(&repo),
        repo.path(),
        &mut stacks,
        &CancelToken::new(),
    )
    .unwrap();
    let b = member(&stacks, "feat-b");
    assert_eq!(b.state.parent_merged, Some(MergeKind::Squash));
    assert_eq!(b.parent, Parent::Gone("feat-a".into()));
    assert!(stacks.pending.is_empty(), "{:?}", stacks.pending);
}

#[test]
fn a_stack_squash_merged_whole_marks_the_branches_below_merged() {
    let repo = with_feat_a();
    repo.git(&["switch", "--quiet", "-c", "feat-b"]);
    repo.commit("b.txt", "b\n", "b1");
    repo.git(&["switch", "--quiet", "-c", "feat-c"]);
    repo.commit("c.txt", "c\n", "c1");
    read_and_record(&repo);
    repo.git(&["switch", "--quiet", "main"]);
    repo.git(&["merge", "--quiet", "--squash", "feat-b"]);
    repo.git(&["commit", "--quiet", "-m", "feat-a and feat-b (squashed)"]);

    // feat-b's change matches the squash, and holds feat-a's (which alone
    // does not); feat-c sits on a merged branch but is not merged.
    let mut stacks = read(&repo);
    check_stacks_merged(
        &backend(&repo),
        repo.path(),
        &mut stacks,
        &CancelToken::new(),
    )
    .unwrap();
    assert_eq!(
        member(&stacks, "feat-a").state.merged,
        Some(MergeKind::Squash)
    );
    assert_eq!(
        member(&stacks, "feat-b").state.merged,
        Some(MergeKind::Squash)
    );
    assert_eq!(member(&stacks, "feat-c").state.merged, None);
    assert_eq!(
        member(&stacks, "feat-c").state.parent_merged,
        Some(MergeKind::Squash)
    );
}

#[test]
fn non_ascii_branch_names_go_through_links_and_inference() {
    let repo = with_feat_a();
    repo.git(&["switch", "--quiet", "-c", "fé/ü"]);
    repo.commit("u.txt", "u\n", "u1");
    repo.git(&["switch", "--quiet", "-c", "fé/ü-2"]);
    repo.commit("u2.txt", "u2\n", "u2");
    let stacks = read_and_record(&repo);
    assert_eq!(parent(&stacks, "fé/ü"), branch_parent("feat-a"));
    assert_eq!(parent(&stacks, "fé/ü-2"), branch_parent("fé/ü"));
    assert_eq!(
        config(&repo, "branch.fé/ü-2.gitbelloParent").as_deref(),
        Some("fé/ü")
    );
    let again = read(&repo);
    assert_eq!(member(&again, "fé/ü-2").source, Some(LinkSource::Recorded));
    remove_from_stack_job(&backend(&repo), repo.path(), "fé/ü", &CancelToken::new()).unwrap();
    assert_eq!(parent(&read(&repo), "fé/ü-2"), branch_parent("feat-a"));
}

#[test]
fn without_a_remote_the_base_comes_from_init_default_branch() {
    let repo = TestRepo::init();
    repo.commit("base.txt", "base\n", "base");
    repo.git(&["branch", "-m", "main", "work"]);
    fs::write(
        repo.sibling("global.gitconfig"),
        "[init]\n\tdefaultBranch = work\n",
    )
    .unwrap();
    repo.git(&["switch", "--quiet", "-c", "feat-a"]);
    repo.commit("a.txt", "a\n", "a1");
    repo.git(&["switch", "--quiet", "-c", "feat-b"]);
    repo.commit("b.txt", "b\n", "b1");
    let stacks = read(&repo);
    let stack = stacks.stack_of("feat-b").expect("a stack");
    assert_eq!(stack.base, "work");
    assert_eq!(parent(&stacks, "feat-a"), Parent::Base);
}

/// Record jobs among `events`.
fn records(events: &[RuntimeEvent]) -> usize {
    events
        .iter()
        .filter(|e| {
            matches!(e, RuntimeEvent::Job { label, state: JobState::Finished(None), .. }
                if label == RECORD_STACK_LINKS_JOB_LABEL)
        })
        .count()
}

/// The runtime reads the stacks and records once, and reads again when
/// refs change; then gitbello's own creates link the new branch.
#[test]
fn the_runtime_reads_records_once_and_its_creates_link_the_new_branch() {
    let repo = with_feat_a();
    repo.git(&["switch", "--quiet", "-c", "feat-b"]);
    repo.commit("b.txt", "b\n", "b1");
    let (mut rt, key) = open(&repo);

    // Case: one read and one record.
    rt.load_stacks(&key).expect("read job");
    let events = poll_until(&mut rt, |rt, ev| records(ev) == 1 && rt.pending_jobs() == 0);
    assert_eq!(records(&events), 1);
    let stacks = rt.repo(&key).unwrap().stacks().unwrap().clone();
    assert!(stacks.pending.is_empty());
    assert_eq!(parent(&stacks, "feat-b"), branch_parent("feat-a"));
    assert_eq!(
        config(&repo, "branch.feat-b.gitbelloParent").as_deref(),
        Some("feat-a")
    );
    // The config write does not bring the read (and a record) back.
    settle(&mut rt, &key);
    let started = Instant::now();
    let mut seen = Vec::new();
    while started.elapsed().as_millis() < 500 {
        seen.extend(rt.poll());
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert_eq!(records(&seen), 0, "{seen:#?}");

    // Case: a commit on feat-a: refs change, the stacks are read again.
    repo.git(&["switch", "--quiet", "feat-a"]);
    repo.commit("a2.txt", "a2\n", "a2");
    settle(&mut rt, &key);
    poll_until(&mut rt, |rt, _| {
        rt.pending_jobs() == 0
            && rt
                .repo(&key)
                .and_then(|s| s.stacks())
                .and_then(|s| s.member("feat-b"))
                .is_some_and(|m| m.state.out_of_date)
    });

    // Case: gitbello's own creates. Another branch at feat-a's commit: a
    // create from HEAD (feat-a) is ambiguous by tip, so only the create
    // itself can link it.
    repo.git(&["branch", "twin"]);
    settle(&mut rt, &key);
    let create = |name: &str, start: &str, checkout: bool| RefOp::CreateBranch {
        name: name.into(),
        start: start.into(),
        checkout,
    };
    let job = rt.ref_op(&key, create("from-ref", "refs/heads/feat-a", false));
    succeed(&mut rt, &key, job);
    let job = rt.ref_op(&key, create("from-head", "HEAD", false));
    succeed(&mut rt, &key, job);
    let job = rt.ref_op(&key, create("switched", "HEAD", true));
    succeed(&mut rt, &key, job);
    let request = NewWorktree {
        branch: "in-worktree".into(),
        start: WorktreeStart::NewBranch {
            base: "feat-a".into(),
        },
        path: repo.sibling("wt new"),
    };
    let job = rt.create_worktree(&key, request);
    succeed(&mut rt, &key, job);
    // From main (a base): no link.
    let job = rt.ref_op(&key, create("from-main", "main", false));
    succeed(&mut rt, &key, job);
    for name in ["from-ref", "from-head", "in-worktree"] {
        let key_name = format!("branch.{name}.gitbelloParent");
        assert_eq!(
            config(&repo, &key_name).as_deref(),
            Some("feat-a"),
            "{name}"
        );
    }
    // HEAD was feat-a when `switched` was made from it.
    assert_eq!(
        config(&repo, "branch.switched.gitbelloParent").as_deref(),
        Some("feat-a")
    );
    assert_eq!(config(&repo, "branch.from-main.gitbelloParent"), None);

    // From a commit (the commit menu's New branch): inferred from the one
    // branch at that commit.
    repo.git(&["switch", "--quiet", "feat-a"]);
    repo.commit("a3.txt", "a3\n", "a3");
    let tip = oid(&repo, "feat-a");
    repo.git(&["branch", "from-oid", &tip]);
    let stacks = read(&repo);
    assert_eq!(parent(&stacks, "from-oid"), branch_parent("feat-a"));
    assert_eq!(
        member(&stacks, "from-oid").source,
        Some(LinkSource::Inferred)
    );
}

#[test]
fn reading_two_hundred_branches_takes_two_git_processes() {
    let repo = TestRepo::init();
    repo.commit("base.txt", "base\n", "base");
    let main = repo.head();
    // 200 branches with a commit each, written by fast-import (no reflogs);
    // the first 40 are ten chains of four.
    let mut stream = String::new();
    for i in 0..200 {
        let from = if i < 40 && i % 4 != 0 {
            format!("refs/heads/topic-{:03}", i - 1)
        } else {
            main.clone()
        };
        stream.push_str(&format!(
            "commit refs/heads/topic-{i:03}
committer A <a@b> 1700000000 +0000
data 1
t
from {from}
M 644 inline f{i}.txt
data 2
x

"
        ));
    }
    repo.fast_import(&stream);
    // Ten stacks of four recorded by hand, as Stack on… would.
    let mut config = String::new();
    for s in 0..10 {
        for level in 1..4 {
            let child = s * 4 + level;
            let parent = child - 1;
            config.push_str(&format!(
                "[branch \"topic-{child:03}\"]\n\tgitbelloParent = topic-{parent:03}\n"
            ));
        }
    }
    let git_config = repo.path().join(".git").join("config");
    let mut text = fs::read_to_string(&git_config).unwrap();
    text.push_str(&config);
    fs::write(&git_config, text).unwrap();

    let backend = backend(&repo);
    let cancel = CancelToken::new();
    let refs = backend.refs(repo.path(), &cancel).unwrap();
    let paths = backend.repo_paths(repo.path(), &cancel).unwrap();
    let log = backend.runner().log();
    let before = log.latest_seq();
    let started = Instant::now();
    let stacks =
        read_stacks_from(&backend, repo.path(), &refs, &paths.common_dir, &cancel).unwrap();
    let took = started.elapsed();
    assert_eq!(log.latest_seq() - before, 2, "git processes per read");
    assert_eq!(stacks.stacks.len(), 10, "{stacks:#?}");
    assert!(stacks.stacks.iter().all(|s| s.members.len() == 4));
    eprintln!("read 200 branches in {:.1} ms", took.as_secs_f64() * 1000.0);
}

/// Squash checks started among `events`.
fn squash_checks(events: &[RuntimeEvent]) -> usize {
    events
        .iter()
        .filter(|e| {
            matches!(e, RuntimeEvent::Job { label, state: JobState::Started, .. }
                if label == CHECK_STACKS_MERGED_JOB_LABEL)
        })
        .count()
}

#[test]
fn worktrees_of_one_repository_share_one_squash_check() {
    let repo = TestRepo::init();
    repo.commit("base.txt", "base\n", "base");
    let remote = repo.add_remote();
    repo.git(&["switch", "--quiet", "-c", "feat-a"]);
    repo.commit("a.txt", "a\n", "a1");
    repo.git(&["switch", "--quiet", "-c", "feat-b"]);
    repo.commit("b.txt", "b\n", "b1");
    repo.git(&["switch", "--quiet", "-c", "feat-c"]);
    repo.commit("c.txt", "c\n", "c1");
    repo.git(&["switch", "--quiet", "feat-a"]);
    repo.git(&["push", "--quiet", "origin", "feat-a"]);
    read_and_record(&repo);
    let wt_b = repo.sibling("wt b");
    let wt_c = repo.sibling("wt c");
    repo.git(&["worktree", "add", "--quiet", &path_arg(&wt_b), "feat-b"]);
    repo.git(&["worktree", "add", "--quiet", &path_arg(&wt_c), "feat-c"]);
    // feat-a is squash-merged on the remote, by someone else.
    let other = repo.clone_remote(&remote, "other");
    let run = |args: &[&str]| {
        repo.command_in(&other).args(args).run().unwrap();
    };
    run(&["fetch", "--quiet", "origin", "feat-a"]);
    run(&["merge", "--quiet", "--squash", "FETCH_HEAD"]);
    run(&["commit", "--quiet", "-m", "feat-a (squashed)"]);
    run(&["push", "--quiet", "origin", "main"]);

    let (mut rt, key) = open(&repo);
    let keys = [key.clone(), rt.open(&wt_b), rt.open(&wt_c)];
    poll_until(&mut rt, |rt, _| {
        keys.iter().all(|k| {
            rt.repo(k)
                .is_some_and(|s| s.status().is_some() && s.refs().is_some())
        })
    });
    for k in &keys {
        rt.load_stacks(k);
    }
    let all_checked = |rt: &gitbello_core::runtime::Runtime, merged: bool| {
        keys.iter().all(|k| {
            rt.repo(k).and_then(|s| s.stacks()).is_some_and(|s| {
                s.squash_checked
                    && s.member("feat-b").is_some_and(|m| {
                        m.state.parent_merged == merged.then_some(MergeKind::Squash)
                    })
            })
        })
    };
    let events = poll_until(&mut rt, |rt, _| {
        rt.pending_jobs() == 0 && all_checked(rt, false)
    });
    assert_eq!(squash_checks(&events), 1, "one check on open");

    let log = rt.command_log();
    let before = log.latest_seq();
    rt.fetch(&key).expect("fetch job");
    let events = poll_until(&mut rt, |rt, _| {
        rt.pending_jobs() == 0 && all_checked(rt, true)
    });
    let processes = rt.command_log().latest_seq() - before;
    assert_eq!(squash_checks(&events), 1, "one check after the fetch");
    eprintln!("3 worktrees, one fetch: {processes} git processes in all");
}
