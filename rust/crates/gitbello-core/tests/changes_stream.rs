//! All files mode in Changes on real throwaway repositories: the cards
//! follow the Changes list (tree order, Folded files groups, the filter),
//! status refreshes reload, add and remove cards without a new generation,
//! line picks per card, the amend's targets, conflicted files, the line
//! counts that size cards not loaded yet, and Find and F7 over the cards.

use crate::support;

use std::fs;
use std::path::Path;

use gitbello_core::changes::{ChangeFilter, PickState};
use gitbello_core::diff::find::FindQuery;
use gitbello_core::diff::{DiffKind, LineKind};
use gitbello_core::draft::EditKind;
use gitbello_core::file_tree::TreeList;
use gitbello_core::folded::FoldGroup;
use gitbello_core::highlight::StatesStatus;
use gitbello_core::merge::{BlockChoice, ConflictKind};
use gitbello_core::runtime::{
    ChangeStop, DiffSlot, DraftOp, ReplaceSummary, Runtime, RuntimeEvent, StreamEntry, StreamFrom,
    StreamHost,
};
use gitbello_core::undo_order::UndoKind;
use support::rt::{ok, open, outcome, poll_until, settle, succeed};
use support::TestRepo;

const H: StreamHost = StreamHost::Changes;

/// Two lines changed far apart in `a.txt` (two hunks), one in `b/x.txt`,
/// and an untracked `new.txt`.
fn repo() -> TestRepo {
    let repo = TestRepo::init();
    let long: String = (1..=30).map(|i| format!("line {i}\n")).collect();
    repo.write("a.txt", &long);
    repo.write("b/x.txt", "x 1\nx 2\n");
    repo.git(&["add", "-A"]);
    repo.git(&["commit", "--quiet", "-m", "Base"]);
    repo.write(
        "a.txt",
        &long
            .replace("line 2\n", "line 2 needle\n")
            .replace("line 29\n", "line 29 edited\n"),
    );
    repo.write("b/x.txt", "x 1 needle\nx 2\n");
    repo.write("new.txt", "fresh\nneedle here\n");
    repo
}

/// Turns Changes' All files mode on and waits for its entries.
fn stream_on(rt: &mut Runtime, key: &Path) {
    rt.set_stream(key, H, true);
    poll_until(rt, |rt, _| {
        rt.repo(key).is_some_and(|s| s.stream_entry_count(H) > 0)
    });
}

/// Polls until the Changes stream took the list (and the status) as they
/// are now.
fn take(rt: &mut Runtime, key: &Path) {
    settle(rt, key);
    rt.poll();
}

fn entries(rt: &Runtime, key: &Path) -> Vec<String> {
    let state = rt.repo(key).expect("test setup");
    let Some(list) = state.stream_list(H) else {
        return Vec::new();
    };
    (0..state.stream_entry_count(H))
        .map(
            |row| match state.stream_entry(H, row).expect("test setup") {
                StreamEntry::File { file, .. } => {
                    list.files()[file].path.to_string_lossy().replace('\\', "/")
                }
                StreamEntry::Group(g) => format!("[group {g}]"),
            },
        )
        .collect()
}

fn file_of(rt: &Runtime, key: &Path, path: &str) -> usize {
    rt.repo(key)
        .expect("test setup")
        .stream_list(H)
        .expect("a list")
        .files()
        .iter()
        .position(|f| f.path == Path::new(path))
        .unwrap_or_else(|| panic!("{path} in the stream"))
}

fn slot(file: usize) -> DiffSlot {
    DiffSlot::Stream(H, u32::try_from(file).expect("test setup"))
}

fn loaded(rt: &Runtime, key: &Path, file: usize) -> bool {
    rt.repo(key)
        .expect("test setup")
        .diff_in(slot(file))
        .is_some_and(|d| !d.is_loading() && d.diff().is_some())
}

/// Whether conflicted card `file`'s resolver read its file.
fn resolver_read(rt: &Runtime, key: &Path, file: usize) -> bool {
    rt.repo(key)
        .expect("test setup")
        .conflict_in(slot(file))
        .is_some_and(|c| !c.is_loading() && c.file().is_some())
}

/// Shows every entry and waits for their cards (a conflicted one's
/// resolver).
fn load_all(rt: &mut Runtime, key: &Path) {
    let count = rt.repo(key).expect("test setup").stream_entry_count(H);
    rt.set_stream_window(key, H, 0..count);
    poll_until(rt, |rt, _| {
        let state = rt.repo(key).expect("test setup");
        (0..state.stream_entry_count(H)).all(|row| match state.stream_entry(H, row) {
            Some(StreamEntry::File { file, .. }) if state.stream_conflicted(H, file) => {
                resolver_read(rt, key, file)
            }
            Some(StreamEntry::File { file, .. }) => loaded(rt, key, file),
            _ => true,
        })
    });
}

fn additions(rt: &Runtime, key: &Path, file: usize) -> u32 {
    rt.repo(key)
        .and_then(|s| s.diff_in(slot(file)))
        .and_then(|d| d.diff())
        .map_or(0, |d| d.additions)
}

fn generation(rt: &Runtime, key: &Path) -> u64 {
    rt.repo(key).expect("test setup").stream_generation(H)
}

#[test]
fn changes_cards_follow_the_list_its_tree_groups_and_filter() {
    let repo = repo();
    repo.write("yarn.lock", "lock\n");
    let (mut rt, key) = open(&repo);
    stream_on(&mut rt, &key);
    assert_eq!(
        entries(&rt, &key),
        ["a.txt", "b/x.txt", "new.txt", "yarn.lock"]
    );

    rt.set_global_folded(vec![FoldGroup::new("Lockfiles", &["*.lock"])])
        .expect("save the groups");
    take(&mut rt, &key);
    assert_eq!(
        entries(&rt, &key),
        ["a.txt", "b/x.txt", "new.txt", "[group 0]"]
    );
    let lock = file_of(&rt, &key, "yarn.lock");
    assert_eq!(
        rt.repo(&key).unwrap().stream_entry_of_file(H, lock),
        None,
        "a closed group hides its card"
    );

    rt.set_list_tree(TreeList::Changes, true).expect("tree on");
    take(&mut rt, &key);
    assert_eq!(
        entries(&rt, &key),
        ["b/x.txt", "a.txt", "new.txt", "[group 0]"],
        "the tree's order: folders first"
    );

    let generation_before = generation(&rt, &key);
    rt.set_change_filter(
        &key,
        ChangeFilter {
            text: "x.txt".to_owned(),
            ..ChangeFilter::default()
        },
    );
    take(&mut rt, &key);
    assert_eq!(entries(&rt, &key), ["b/x.txt"], "the filter's files");
    assert_eq!(
        generation(&rt, &key),
        generation_before,
        "no new generation"
    );
}

#[test]
fn an_edit_reloads_its_card_only() {
    let repo = repo();
    let (mut rt, key) = open(&repo);
    stream_on(&mut rt, &key);
    load_all(&mut rt, &key);
    let (a, b) = (file_of(&rt, &key, "a.txt"), file_of(&rt, &key, "b/x.txt"));
    assert_eq!(additions(&rt, &key, b), 1);

    repo.write("b/x.txt", "x 1 needle\nx 2\nx 3 added\n");
    rt.refresh(
        &key,
        gitbello_core::jobs::RefreshSet::EMPTY.with(gitbello_core::jobs::RefreshKind::Status),
    );
    let events = poll_until(&mut rt, |rt, _| additions(rt, &key, b) == 2);
    let changed = |file: usize| {
        events
            .iter()
            .any(|e| matches!(e, RuntimeEvent::DiffChanged { slot: s, .. } if *s == slot(file)))
    };
    assert!(changed(b), "the edited file's card reloaded");
    assert!(!changed(a), "the other card stayed as it was");
    assert!(loaded(&rt, &key, a));
}

#[test]
fn files_come_and_go_without_a_new_generation() {
    let repo = repo();
    let (mut rt, key) = open(&repo);
    stream_on(&mut rt, &key);
    load_all(&mut rt, &key);
    let generation_before = generation(&rt, &key);
    let (a, b) = (file_of(&rt, &key, "a.txt"), file_of(&rt, &key, "b/x.txt"));

    repo.write("c.txt", "c\n");
    take(&mut rt, &key);
    assert_eq!(entries(&rt, &key), ["a.txt", "b/x.txt", "c.txt", "new.txt"]);
    assert_eq!(generation(&rt, &key), generation_before);
    assert_eq!(
        (file_of(&rt, &key, "a.txt"), file_of(&rt, &key, "b/x.txt")),
        (a, b)
    );
    assert!(loaded(&rt, &key, a), "a card on screen keeps its diff");

    // Reverted: its card goes, and comes back with its old index.
    repo.git(&["checkout", "--", "b/x.txt"]);
    take(&mut rt, &key);
    assert_eq!(entries(&rt, &key), ["a.txt", "c.txt", "new.txt"]);
    assert!(
        rt.repo(&key).unwrap().diff_in(slot(b)).is_none(),
        "its diff is dropped"
    );
    repo.write("b/x.txt", "x back\n");
    take(&mut rt, &key);
    assert_eq!(file_of(&rt, &key, "b/x.txt"), b);
    assert_eq!(generation(&rt, &key), generation_before);

    // Many files later the indices and the generation still hold.
    for round in 0..6 {
        let path = format!("tmp-{round}.txt");
        repo.write(&path, "tmp\n");
        take(&mut rt, &key);
        std::fs::remove_file(repo.path().join(&path)).expect("remove");
        take(&mut rt, &key);
    }
    assert_eq!(generation(&rt, &key), generation_before);
    assert_eq!(
        (file_of(&rt, &key, "a.txt"), file_of(&rt, &key, "b/x.txt")),
        (a, b)
    );
    assert_eq!(entries(&rt, &key), ["a.txt", "b/x.txt", "c.txt", "new.txt"]);

    // A commit takes two of them away at once.
    repo.git(&["add", "a.txt", "b/x.txt"]);
    repo.git(&["commit", "--quiet", "-m", "Two"]);
    take(&mut rt, &key);
    assert_eq!(entries(&rt, &key), ["c.txt", "new.txt"]);
    assert_eq!(generation(&rt, &key), generation_before);
}

#[test]
fn line_picks_per_card() {
    let repo = repo();
    let (mut rt, key) = open(&repo);
    stream_on(&mut rt, &key);
    load_all(&mut rt, &key);
    let (a, b) = (file_of(&rt, &key, "a.txt"), file_of(&rt, &key, "b/x.txt"));
    let state = rt.repo(&key).unwrap();
    let b_picks = state.line_picks(slot(b)).to_vec();
    assert!(state.can_pick_lines_in(slot(a)));
    assert!(state.can_pick_lines_in(slot(b)));
    assert!(
        state.line_picks(slot(a)).contains(&PickState::All),
        "picked whole"
    );

    // Unpick a's first hunk (its header is row 0).
    assert!(rt.pick_lines_in(&key, slot(a), &[0], false));
    let state = rt.repo(&key).unwrap();
    assert_eq!(
        state.selection().state(Path::new("a.txt")),
        PickState::Partial
    );
    assert_eq!(
        state.selection().state(Path::new("b/x.txt")),
        PickState::All
    );
    let picks = state.line_picks(slot(a));
    assert!(picks.contains(&PickState::None) && picks.contains(&PickState::All));
    assert_eq!(state.line_picks(slot(b)), b_picks, "b keeps its picks");

    // A whole file unpicked from the list unpicks its card's lines.
    rt.pick_files(&key, &[Path::new("b/x.txt").to_path_buf()], false);
    let state = rt.repo(&key).unwrap();
    assert!(!state.line_picks(slot(b)).contains(&PickState::All));
    // Lines of other hosts' slots are not pickable.
    assert!(!state.can_pick_lines_in(DiffSlot::Commit));
}

#[test]
fn an_amend_shows_its_cards_against_the_amended_commits_parent() {
    let repo = repo();
    let (mut rt, key) = open(&repo);
    stream_on(&mut rt, &key);
    let head = repo.head();
    let job = rt.begin_amend(&key, &head);
    succeed(&mut rt, &key, job);
    take(&mut rt, &key);
    let state = rt.repo(&key).unwrap();
    let list = state.stream_list(H).expect("a list");
    let a = file_of(&rt, &key, "a.txt");
    assert_eq!(list.files()[a].target.kind, DiffKind::Amend);
    load_all(&mut rt, &key);
    assert!(loaded(&rt, &key, a));
}

#[test]
fn a_conflicted_card_loads_its_resolver_and_f7_stops_at_its_block() {
    let repo = TestRepo::init();
    repo.commit("other.txt", "o 1\n", "Other");
    repo.start_conflicting_merge("both.txt");
    repo.write("other.txt", "o 1 edited\n");
    let (mut rt, key) = open(&repo);
    stream_on(&mut rt, &key);
    load_all(&mut rt, &key);
    let conflicted = file_of(&rt, &key, "both.txt");
    let other = file_of(&rt, &key, "other.txt");
    let state = rt.repo(&key).unwrap();
    assert!(state.stream_conflicted(H, conflicted));
    assert!(state.diff_in(slot(conflicted)).is_none(), "no diff loads");
    let resolver = state.resolver_in(slot(conflicted)).expect("its resolver");
    assert_eq!(resolver.file().map(|f| f.blocks.len()), Some(1));
    assert!(
        state.conflict().is_none(),
        "One file's resolver stays empty"
    );
    let step = state
        .stream_change_step(H, other, StreamFrom::Top, false, false)
        .expect("a stop");
    assert_eq!(step.file, conflicted);
    assert!(matches!(step.to, ChangeStop::Row(_)), "{:?}", step.to);
}

#[test]
fn line_counts_size_the_cards_not_loaded() {
    let repo = repo();
    let (mut rt, key) = open(&repo);
    stream_on(&mut rt, &key);
    let (a, new) = (file_of(&rt, &key, "a.txt"), file_of(&rt, &key, "new.txt"));
    let guessed = rt.repo(&key).unwrap().stream_list(H).unwrap().files()[a].clone();
    assert_eq!(
        (guessed.stat, guessed.rows),
        (None, Some(12)),
        "a guess first"
    );
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key)
            .and_then(|s| s.stream_list(H))
            .is_some_and(|l| l.files()[a].stat.is_some())
    });
    let list = rt.repo(&key).unwrap().stream_list(H).unwrap();
    assert_eq!(list.files()[a].stat, Some((2, 2)));
    // 18 bytes: one line of 40 bytes, under its hunk header.
    assert_eq!(
        (list.files()[new].stat, list.files()[new].rows),
        (None, Some(2))
    );
    assert!(rt.repo(&key).unwrap().stream_stats_took().is_some());
}

#[test]
fn find_counts_and_steps_across_changes_cards() {
    let repo = repo();
    let (mut rt, key) = open(&repo);
    stream_on(&mut rt, &key);
    rt.set_stream_find(&key, H, FindQuery::new("needle", false, false));
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key)
            .and_then(|s| s.stream_find_info(H))
            .is_some_and(|i| i.done)
    });
    let info = rt.repo(&key).unwrap().stream_find_info(H).unwrap();
    assert_eq!(
        (info.total, info.files),
        (3, 3),
        "a, b and new hold one each"
    );
    let (a, b) = (file_of(&rt, &key, "a.txt"), file_of(&rt, &key, "b/x.txt"));
    load_all(&mut rt, &key);
    let state = rt.repo(&key).unwrap();
    let first = state
        .stream_find_step(H, a, StreamFrom::Top, 0, None, false, true)
        .expect("a match");
    assert_eq!(first.file, a);
    let next = state
        .stream_find_step(H, a, StreamFrom::Row(usize::MAX - 1), 0, None, false, true)
        .expect("the next");
    assert_eq!(next.file, b, "F3 steps into the next card");

    // A new file with a match is counted.
    repo.write("d.txt", "needle\n");
    take(&mut rt, &key);
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key)
            .and_then(|s| s.stream_find_info(H))
            .is_some_and(|i| i.done && i.total == 4)
    });
}

// --- Typing in a card --------------------------------------------------------

fn draft(rt: &Runtime, key: &Path) -> gitbello_core::runtime::DraftStatus {
    rt.repo(key).map(|s| s.draft_status()).unwrap_or_default()
}

fn typed(text: &str, at: (usize, usize)) -> DraftOp {
    DraftOp::Replace {
        from: at,
        to: at,
        text: text.to_owned(),
        kind: EditKind::Type,
    }
}

/// Aims the draft at card `file` and waits until it can be typed in.
fn begin(rt: &mut Runtime, key: &Path, file: usize) {
    assert!(rt.begin_draft(key, slot(file)), "the card takes the draft");
    poll_until(rt, |rt, _| draft(rt, key).ready);
}

/// Saves the draft and waits until the card shows git's diff of it.
fn save_card(rt: &mut Runtime, key: &Path) {
    let job = rt.save_draft(key, false);
    assert!(job.is_some(), "nothing to save");
    succeed(rt, key, job);
    poll_until(rt, |rt, _| {
        let s = draft(rt, key);
        !s.saving && !s.dirty
    });
}

fn card_text(rt: &Runtime, key: &Path, file: usize) -> String {
    let diff = rt
        .repo(key)
        .and_then(|s| s.diff_in(slot(file)))
        .and_then(|d| d.diff())
        .expect("a loaded card");
    diff.lines(0, diff.line_count())
        .map(|l| String::from_utf8_lossy(l.text).into_owned())
        .collect::<Vec<_>>()
        .join("|")
}

/// A loaded card's removed and added line counts.
fn card_diff(rt: &Runtime, key: &Path, file: usize) -> (usize, usize) {
    let diff = rt
        .repo(key)
        .and_then(|s| s.diff_in(slot(file)))
        .and_then(|d| d.diff())
        .expect("a loaded card");
    let lines: Vec<LineKind> = diff.lines(0, diff.line_count()).map(|l| l.kind).collect();
    let count = |kind: LineKind| lines.iter().filter(|&&k| k == kind).count();
    (count(LineKind::Removed), count(LineKind::Added))
}

#[test]
fn typing_goes_to_one_card_at_a_time() {
    let repo = repo();
    repo.write("s.rs", "fn main() {\n    let a = 1;\n}\n");
    let (mut rt, key) = open(&repo);
    stream_on(&mut rt, &key);
    load_all(&mut rt, &key);
    let (a, b) = (file_of(&rt, &key, "a.txt"), file_of(&rt, &key, "b/x.txt"));
    let changes_before = rt
        .repo(&key)
        .and_then(|s| s.diff())
        .map(|d| d.target().path.clone());

    begin(&mut rt, &key, b);
    let status = draft(&rt, &key);
    assert_eq!(status.target, Some(slot(b)));
    assert_eq!(status.path, Path::new("b/x.txt"));
    rt.edit_draft(&key, typed("typed ", (1, 0)));
    poll_until(&mut rt, |rt, _| {
        card_text(rt, &key, b).contains("typed x 2")
    });
    assert!(draft(&rt, &key).dirty);
    assert_eq!(
        rt.repo(&key)
            .and_then(|s| s.diff())
            .map(|d| d.target().path.clone()),
        changes_before,
        "the Changes slot is untouched"
    );

    // Another card takes the typing; this one keeps its unsaved edits.
    begin(&mut rt, &key, a);
    assert_eq!(draft(&rt, &key).path, Path::new("a.txt"));
    assert!(!draft(&rt, &key).dirty);
    begin(&mut rt, &key, b);
    assert!(draft(&rt, &key).dirty);
    save_card(&mut rt, &key);
    assert_eq!(
        fs::read_to_string(repo.path().join("b/x.txt")).expect("test fixture"),
        "x 1 needle\ntyped x 2\n"
    );
    poll_until(&mut rt, |rt, _| {
        !rt.repo(&key)
            .is_some_and(|s| s.diff_in(slot(b)).is_some_and(|d| d.is_loading()))
            && card_text(rt, &key, b).contains("typed x 2")
    });

    // A card with syntax colours its typing.
    let s = file_of(&rt, &key, "s.rs");
    begin(&mut rt, &key, s);
    rt.edit_draft(&key, typed("    let b = 2;\n", (2, 0)));
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key)
            .and_then(|st| st.diff_in(slot(s)))
            .is_some_and(|d| {
                d.states_status() == StatesStatus::Ready && d.line_states().new.is_some()
            })
            && card_text(rt, &key, s).contains("let b = 2;")
    });

    // All files off: no card to type in, the edits stay.
    rt.set_stream(&key, H, false);
    assert_eq!(draft(&rt, &key).target, None);
    let state = rt.repo(&key).expect("test setup");
    assert_eq!(state.unsaved_files().len(), 1);
}

#[test]
fn a_card_draft_follows_the_disk_and_keeps_unsaved_edits() {
    let repo = repo();
    let (mut rt, key) = open(&repo);
    stream_on(&mut rt, &key);
    load_all(&mut rt, &key);
    let b = file_of(&rt, &key, "b/x.txt");
    begin(&mut rt, &key, b);
    rt.edit_draft(&key, typed("!", (1, 3)));

    repo.write("b/x.txt", "outside\n");
    poll_until(&mut rt, |rt, _| draft(rt, &key).conflict);
    let job = rt.save_draft(&key, false);
    succeed(&mut rt, &key, job);
    assert_eq!(
        fs::read_to_string(repo.path().join("b/x.txt")).expect("test fixture"),
        "outside\n",
        "a file changed on disk is not overwritten without asking"
    );
    let job = rt.save_draft(&key, true);
    succeed(&mut rt, &key, job);
    poll_until(&mut rt, |rt, _| {
        let s = draft(rt, &key);
        !s.conflict && !s.dirty
    });
    assert_eq!(
        fs::read_to_string(repo.path().join("b/x.txt")).expect("test fixture"),
        "x 1 needle\nx 2!\n"
    );

    // Reload drops unsaved edits.
    rt.edit_draft(&key, typed("?", (0, 0)));
    repo.write("b/x.txt", "changed\n");
    poll_until(&mut rt, |rt, _| draft(rt, &key).conflict);
    assert!(rt.reload_draft(&key));
    poll_until(&mut rt, |rt, _| {
        !draft(rt, &key).conflict && card_text(rt, &key, b).contains("changed")
    });
    assert!(!draft(&rt, &key).dirty);
}

#[test]
fn a_file_with_unsaved_edits_keeps_its_row_and_card_when_it_is_no_longer_a_change() {
    let repo = repo();
    let (mut rt, key) = open(&repo);
    stream_on(&mut rt, &key);
    load_all(&mut rt, &key);
    let b = file_of(&rt, &key, "b/x.txt");
    begin(&mut rt, &key, b);
    rt.edit_draft(&key, typed("kept ", (1, 0)));
    let first = generation(&rt, &key);
    let listed = |rt: &Runtime| entries(rt, &key).contains(&"b/x.txt".to_owned());

    // Reverted outside gitbello: git lists it no more, its row and card stay
    // all along.
    repo.write("b/x.txt", "x 1\nx 2\n");
    take(&mut rt, &key);
    assert!(listed(&rt));
    poll_until(&mut rt, |rt, _| {
        assert!(listed(rt), "the card never goes");
        draft(rt, &key).conflict
    });
    take(&mut rt, &key);
    let state = rt.repo(&key).expect("test setup");
    assert!(state.is_unsaved_only(Path::new("b/x.txt")));
    assert!(state.stream_change(b).is_some(), "the list's row");
    assert_eq!(generation(&rt, &key), first);
    assert!(
        card_text(&rt, &key, b).contains("kept x 2"),
        "the card still shows the edits against the commit"
    );
    let shown = card_diff(&rt, &key, b);
    assert_eq!(
        (shown.0, shown.1),
        (2, 2),
        "the two lines changed against the commit, not the whole file added"
    );

    // A filter that hides the row hides the card; the edits stay.
    let filter = ChangeFilter {
        text: "a/".to_owned(),
        ..ChangeFilter::default()
    };
    rt.set_change_filter(&key, filter);
    poll_until(&mut rt, |rt, _| !listed(rt));
    assert!(draft(&rt, &key).dirty);
    rt.set_change_filter(&key, ChangeFilter::default());
    poll_until(&mut rt, |rt, _| listed(rt));

    // Reload: the edits go, and so do the row and the card.
    assert!(rt.reload_draft(&key));
    poll_until(&mut rt, |rt, _| !draft(rt, &key).dirty);
    take(&mut rt, &key);
    poll_until(&mut rt, |rt, _| !listed(rt));
}

#[test]
fn find_counts_a_cards_unsaved_text() {
    let repo = repo();
    let (mut rt, key) = open(&repo);
    stream_on(&mut rt, &key);
    load_all(&mut rt, &key);
    rt.set_stream_find(&key, H, FindQuery::new("needle", false, false));
    let total = |rt: &Runtime| {
        rt.repo(&key)
            .and_then(|s| s.stream_find_info(H))
            .filter(|i| i.done)
            .map(|i| i.total)
    };
    poll_until(&mut rt, |rt, _| total(rt) == Some(3));
    let b = file_of(&rt, &key, "b/x.txt");
    begin(&mut rt, &key, b);

    rt.edit_draft(&key, typed("needle ", (1, 0)));
    // Counted with the keystroke, and said so (the bar's count follows).
    assert_eq!(total(&rt), Some(4));
    let said = rt
        .poll()
        .iter()
        .any(|e| matches!(e, RuntimeEvent::StreamFindChanged { host, .. } if *host == H));
    assert!(said, "StreamFindChanged after the edit");
    let state = rt.repo(&key).expect("test setup");
    let first = state
        .stream_find_step(H, b, StreamFrom::Top, 0, None, false, true)
        .expect("a match");
    assert_eq!(first.file, b);

    // Its matches on disk are not counted twice when the count starts over.
    rt.set_stream_find(&key, H, FindQuery::new("needle", false, false));
    poll_until(&mut rt, |rt, _| total(rt) == Some(4));

    rt.discard_draft(&key);
    poll_until(&mut rt, |rt, _| total(rt) == Some(3));
}

/// Replace all over the cards: a match on a kept line and one on a removed
/// line, a deleted file's, an untracked file's two and a conflicted file's
/// (one between the blocks, one in each side); refused while a card has
/// unsaved typing; one Edit → Undo step.
#[test]
fn replace_all_writes_every_cards_file() {
    let repo = TestRepo::init();
    repo.commit("both.txt", "k needle\nbase\n", "Base");
    repo.branch("conflict");
    repo.commit("both.txt", "k needle\nours needle\n", "Ours");
    repo.checkout("conflict");
    repo.commit("both.txt", "k needle\ntheirs needle\n", "Theirs");
    repo.checkout("main");
    repo.commit("a.txt", "keep needle\nold needle\nplain\n", "A");
    repo.commit("gone.txt", "needle\n", "Gone");
    repo.try_git(&["merge", "--no-edit", "conflict"])
        .expect_err("the merge stops on both.txt");
    repo.write("a.txt", "keep needle\nplain\nnew\n");
    std::fs::remove_file(repo.path().join("gone.txt")).expect("delete");
    repo.write("new.txt", "needle and needle\n");
    let (mut rt, key) = open(&repo);
    stream_on(&mut rt, &key);
    load_all(&mut rt, &key);
    rt.set_stream_find(&key, H, FindQuery::new("needle", false, false));
    let total = |rt: &Runtime| {
        rt.repo(&key)
            .and_then(|s| s.stream_find_info(H))
            .filter(|i| i.done)
            .map(|i| i.total)
    };
    poll_until(&mut rt, |rt, _| total(rt) == Some(8));

    // Unsaved typing in a card: saved or discarded first.
    let new = file_of(&rt, &key, "new.txt");
    begin(&mut rt, &key, new);
    rt.edit_draft(&key, typed("x", (0, 0)));
    assert!(rt.replace_stream_find(&key, "pin").is_none());
    rt.discard_draft(&key);
    // Counted again without the typing.
    poll_until(&mut rt, |rt, _| {
        !draft(rt, &key).dirty && total(rt) == Some(8)
    });

    let job = rt.replace_stream_find(&key, "pin").expect("a replace job");
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key)
            .is_some_and(|s| s.search_replaced(job).is_some())
    });
    let summary = rt.repo(&key).and_then(|s| s.search_replaced(job).cloned());
    assert_eq!(
        summary,
        Some(ReplaceSummary::Replaced {
            replaced: 4,
            files: 3,
            changed: Vec::new(),
            not_text: Vec::new(),
            removed: 2,
            in_blocks: 2,
            stopped: None,
        })
    );
    let read = |path: &str| std::fs::read_to_string(repo.path().join(path)).expect("read");
    assert_eq!(read("a.txt"), "keep pin\nplain\nnew\n");
    assert_eq!(read("new.txt"), "pin and pin\n");
    let both = read("both.txt");
    assert!(both.starts_with("k pin\n<<<<<<<"), "{both}");
    assert_eq!(
        both.matches("needle").count(),
        2,
        "the blocks are left: {both}"
    );
    assert_eq!(
        rt.repo(&key).and_then(|s| s.newest_undo()),
        Some(UndoKind::SearchReplace)
    );

    let undo = rt.undo_search_replace(&key);
    succeed(&mut rt, &key, undo);
    assert_eq!(read("a.txt"), "keep needle\nplain\nnew\n");
    assert_eq!(read("new.txt"), "needle and needle\n");
    assert!(read("both.txt").starts_with("k needle\n"));
}

#[test]
fn the_card_typed_in_keeps_its_diff_out_of_the_window() {
    let repo = repo();
    let (mut rt, key) = open(&repo);
    stream_on(&mut rt, &key);
    load_all(&mut rt, &key);
    let b = file_of(&rt, &key, "b/x.txt");
    begin(&mut rt, &key, b);
    rt.edit_draft(&key, typed("!", (0, 0)));
    let row = rt
        .repo(&key)
        .and_then(|s| s.stream_entry_of_file(H, b))
        .expect("an entry");
    let count = rt.repo(&key).expect("test setup").stream_entry_count(H);
    let away = if row == 0 { count - 1..count } else { 0..1 };
    rt.set_stream_budget(&key, H, 1, usize::MAX);
    rt.set_stream_window(&key, H, away);
    poll_until(&mut rt, |rt, _| {
        let state = rt.repo(&key).expect("test setup");
        state.stream_loading(H) == 0
    });
    assert!(loaded(&rt, &key, b), "the draft's card stays loaded");
    assert!(draft(&rt, &key).dirty);
}

// --- Conflicts in cards ------------------------------------------------------

/// A merge stopped on conflicts: `a.txt` with two blocks, `b.txt` with
/// one, `gone.txt` deleted here and edited there, and a local edit of
/// `z.txt` that conflicts with nothing.
fn conflicts() -> TestRepo {
    let repo = TestRepo::init();
    let lines = |two: &str, ten: &str| -> String {
        (1..=12)
            .map(|i| match i {
                2 => format!("{two}\n"),
                10 => format!("{ten}\n"),
                _ => format!("a {i}\n"),
            })
            .collect()
    };
    repo.write("a.txt", &lines("a 2", "a 10"));
    repo.write("b.txt", "b 1\nb 2\nb 3\n");
    repo.write("gone.txt", "g\n");
    repo.write("z.txt", "z\n");
    repo.git(&["add", "-A"]);
    repo.git(&["commit", "--quiet", "-m", "Base"]);
    repo.branch("feat");
    repo.write("a.txt", &lines("a 2 main", "a 10 main"));
    repo.write("b.txt", "b 1\nb 2 main\nb 3\n");
    repo.git(&["rm", "-q", "gone.txt"]);
    repo.git(&["commit", "-q", "-am", "main"]);
    repo.checkout("feat");
    repo.write("a.txt", &lines("a 2 feat", "a 10 feat"));
    repo.write("b.txt", "b 1\nb 2 feat\nb 3\n");
    repo.write("gone.txt", "g feat\n");
    repo.git(&["commit", "-q", "-am", "feat"]);
    repo.checkout("main");
    assert!(repo
        .try_git(&[
            "-c",
            "merge.conflictStyle=diff3",
            "merge",
            "--no-edit",
            "feat"
        ])
        .is_err());
    repo.write("z.txt", "z edited\n");
    repo
}

fn blocks(rt: &Runtime, key: &Path, file: usize) -> usize {
    rt.repo(key)
        .and_then(|s| s.resolver_in(slot(file)))
        .and_then(|c| c.file())
        .map_or(0, |f| f.blocks.len())
}

/// The green marks card `file` shows.
fn marks(rt: &Runtime, key: &Path, file: usize) -> Vec<std::ops::Range<usize>> {
    let state = rt.repo(key).expect("test setup");
    state
        .resolver_in(slot(file))
        .map(|c| state.conflict_resolved(c).to_vec())
        .unwrap_or_default()
}

/// The green marks One file's resolver shows.
fn one_file_marks(rt: &Runtime, key: &Path) -> Vec<std::ops::Range<usize>> {
    let state = rt.repo(key).expect("test setup");
    state
        .conflict()
        .map(|c| state.conflict_resolved(c).to_vec())
        .unwrap_or_default()
}

fn read(repo: &TestRepo, file: &str) -> String {
    fs::read_to_string(repo.path().join(file))
        .expect("file exists")
        .replace("\r\n", "\n")
}

fn show_in_one_file(rt: &mut Runtime, key: &Path, path: &str) {
    rt.select_change(key, Path::new(path), false);
    poll_until(rt, |rt, _| {
        rt.repo(key)
            .and_then(|s| s.conflict())
            .is_some_and(|c| !c.is_loading() && c.file().is_some())
    });
}

#[test]
fn resolves_blocks_in_two_conflicted_cards() {
    let repo = conflicts();
    let (mut rt, key) = open(&repo);
    stream_on(&mut rt, &key);
    // Find counts the resolvers' rows, read from the files before any
    // card loads: "main" is ours in a.txt's two blocks and b.txt's.
    let total = |rt: &mut Runtime, want: usize| {
        poll_until(rt, |rt, _| {
            rt.repo(&key)
                .and_then(|s| s.stream_find_info(H))
                .is_some_and(|i| i.done && i.total == want)
        });
    };
    rt.set_stream_find(&key, H, FindQuery::new("main", false, false));
    total(&mut rt, 3);
    load_all(&mut rt, &key);
    let (a, b, gone) = (
        file_of(&rt, &key, "a.txt"),
        file_of(&rt, &key, "b.txt"),
        file_of(&rt, &key, "gone.txt"),
    );
    let next = rt
        .repo(&key)
        .unwrap()
        .stream_find_step(H, a, StreamFrom::Row(usize::MAX - 1), 0, None, false, true)
        .expect("the next");
    assert_eq!(next.file, b, "F3 from a.txt's last match goes on to b.txt");
    // a.txt's first block, ours and theirs (its base with Show base).
    rt.set_stream_find(&key, H, FindQuery::new("a 2", false, false));
    total(&mut rt, 2);
    rt.show_conflict_base(&key, true);
    total(&mut rt, 3);
    rt.show_conflict_base(&key, false);
    total(&mut rt, 2);
    assert_eq!((blocks(&rt, &key, a), blocks(&rt, &key, b)), (2, 1));
    let state = rt.repo(&key).unwrap();
    assert_eq!(
        state.resolver_in(slot(gone)).map(|c| c.kind()),
        Some(ConflictKind::ModifyDelete {
            deleted_by_us: true
        })
    );

    // F3 steps into a resolver card's matches.
    let step = state
        .stream_find_step(H, a, StreamFrom::Top, 0, None, false, true)
        .expect("a match");
    assert_eq!((step.file, step.index), (a, Some(0)));

    // A block of a.txt, then b.txt's only block: each card follows its file.
    ok(&mut rt, &key, |rt| {
        rt.resolve_block(&key, Path::new("a.txt"), 0, BlockChoice::Ours)
    });
    load_all(&mut rt, &key);
    assert_eq!(blocks(&rt, &key, a), 1);
    // The card counts its rows as they are now: the chosen line only.
    total(&mut rt, 1);
    assert!(!marks(&rt, &key, a).is_empty(), "the choice is marked");
    assert!(
        rt.repo(&key).unwrap().conflict().is_none(),
        "One file untouched"
    );
    ok(&mut rt, &key, |rt| {
        rt.resolve_block(&key, Path::new("b.txt"), 0, BlockChoice::Theirs)
    });
    take(&mut rt, &key);
    load_all(&mut rt, &key);
    assert_eq!(read(&repo, "b.txt"), "b 1\nb 2 feat\nb 3\n");
    let state = rt.repo(&key).unwrap();
    assert!(
        !state.stream_conflicted(H, b),
        "staged once no block is left"
    );
    assert!(state.resolver_in(slot(b)).is_none());
    assert!(loaded(&rt, &key, b), "its card shows its diff");
    assert_eq!(blocks(&rt, &key, a), 1, "a.txt keeps its block");

    // The last block of a.txt.
    ok(&mut rt, &key, |rt| {
        rt.resolve_block(&key, Path::new("a.txt"), 0, BlockChoice::Theirs)
    });
    take(&mut rt, &key);
    let text = read(&repo, "a.txt");
    assert!(
        text.contains("a 2 main\n") && text.contains("a 10 feat\n"),
        "{text}"
    );
    assert!(!rt.repo(&key).unwrap().stream_conflicted(H, a));
}

#[test]
fn block_choices_stay_with_the_file_across_reloads_and_views() {
    let repo = conflicts();
    let (mut rt, key) = open(&repo);
    stream_on(&mut rt, &key);
    load_all(&mut rt, &key);
    let a = file_of(&rt, &key, "a.txt");
    ok(&mut rt, &key, |rt| {
        rt.resolve_block(&key, Path::new("a.txt"), 0, BlockChoice::Ours)
    });
    load_all(&mut rt, &key);
    let chosen = marks(&rt, &key, a);
    assert!(!chosen.is_empty());

    // Dropped past the budget and read again: the marks come back.
    let row = rt
        .repo(&key)
        .and_then(|s| s.stream_entry_of_file(H, a))
        .expect("an entry");
    let count = rt.repo(&key).expect("test setup").stream_entry_count(H);
    let away = if row == 0 { count - 1..count } else { 0..1 };
    rt.set_stream_budget(&key, H, 1, usize::MAX);
    rt.set_stream_window(&key, H, away);
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key)
            .is_some_and(|s| s.conflict_in(slot(a)).is_none() && s.stream_loading(H) == 0)
    });
    rt.set_stream_budget(&key, H, 300, usize::MAX);
    load_all(&mut rt, &key);
    assert_eq!(marks(&rt, &key, a), chosen, "after eviction");

    // One file shows the same file with the same marks.
    show_in_one_file(&mut rt, &key, "a.txt");
    assert_eq!(one_file_marks(&rt, &key), chosen);

    // A choice shows in both views at once, and Undo brings both back.
    let job = rt.resolve_block(&key, Path::new("a.txt"), 0, BlockChoice::Theirs);
    let state = rt.repo(&key).unwrap();
    let card = state
        .conflict_in(slot(a))
        .and_then(|c| c.file())
        .map(|f| f.content.clone());
    let one = state
        .conflict()
        .and_then(|c| c.file())
        .map(|f| f.content.clone());
    assert_eq!(card, one, "both views took the choice");
    assert_eq!(blocks(&rt, &key, a), 0);
    succeed(&mut rt, &key, job);
    assert_eq!(
        rt.repo(&key).unwrap().last_block_choice_path(),
        Some(Path::new("a.txt"))
    );
    ok(&mut rt, &key, |rt| rt.undo_block_choice(&key));
    load_all(&mut rt, &key);
    show_in_one_file(&mut rt, &key, "a.txt");
    assert_eq!(blocks(&rt, &key, a), 1);
    assert_eq!(marks(&rt, &key, a), chosen, "the card after Undo");
    assert_eq!(one_file_marks(&rt, &key), chosen, "One file after Undo");

    // All files off: One file keeps them.
    rt.set_stream(&key, H, false);
    rt.poll();
    assert_eq!(one_file_marks(&rt, &key), chosen, "after the mode toggle");
}

#[test]
fn undoing_a_choice_outlasts_a_held_file_and_can_be_asked_again() {
    let repo = conflicts();
    let (mut rt, key) = open(&repo);
    stream_on(&mut rt, &key);
    load_all(&mut rt, &key);
    let b = file_of(&rt, &key, "b.txt");
    let conflicted = read(&repo, "b.txt");
    let resolved = "b 1\nb 2 feat\nb 3\n";
    let choose = |rt: &mut Runtime| {
        ok(rt, &key, |rt| {
            rt.resolve_block(&key, Path::new("b.txt"), 0, BlockChoice::Theirs)
        });
        take(rt, &key);
        load_all(rt, &key);
        assert_eq!(read(&repo, "b.txt"), resolved);
    };
    let back = |rt: &mut Runtime, case: &str| {
        take(rt, &key);
        load_all(rt, &key);
        assert_eq!(read(&repo, "b.txt"), conflicted, "{case}");
        assert_eq!(blocks(rt, &key, b), 1, "{case}: conflicted again");
        assert!(!rt.repo(&key).unwrap().can_undo_block_choice(), "{case}");
    };
    // Lets go of what `held` holds in a moment.
    let release = |held: Box<dyn FnOnce() + Send>| {
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(400));
            held();
        })
    };
    let lock = repo.path().join(".git").join("index.lock");
    // Open without sharing its deletion, as an indexer may: git can not
    // replace it.
    #[cfg(windows)]
    let open_file = |path: &str| {
        use std::os::windows::fs::OpenOptionsExt;
        fs::OpenOptions::new()
            .read(true)
            .share_mode(3)
            .open(repo.path().join(path))
            .unwrap()
    };

    // Another git command holds the index for a moment: the undo waits.
    choose(&mut rt);
    fs::write(&lock, "").unwrap();
    let path = lock.clone();
    let held = release(Box::new(move || fs::remove_file(path).unwrap()));
    ok(&mut rt, &key, |rt| rt.undo_block_choice(&key));
    held.join().unwrap();
    back(&mut rt, "a held index");

    #[cfg(windows)]
    {
        choose(&mut rt);
        let file = open_file("b.txt");
        let held = release(Box::new(move || drop(file)));
        ok(&mut rt, &key, |rt| rt.undo_block_choice(&key));
        held.join().unwrap();
        back(&mut rt, "a held file");
    }

    // The index held for longer: the undo fails, changes nothing (on
    // Windows git wrote the markers before it failed) and stays there.
    choose(&mut rt);
    #[cfg(windows)]
    let held = open_file(".git/index");
    #[cfg(not(windows))]
    fs::write(&lock, "").unwrap();
    let err = outcome(&mut rt, &key, |rt| rt.undo_block_choice(&key)).expect("held");
    assert!(err.is_held(), "{err}");
    #[cfg(windows)]
    drop(held);
    #[cfg(not(windows))]
    fs::remove_file(&lock).unwrap();
    take(&mut rt, &key);
    assert_eq!(read(&repo, "b.txt"), resolved);
    let state = rt.repo(&key).unwrap();
    assert_eq!(state.last_block_choice_path(), Some(Path::new("b.txt")));
    assert_eq!(state.newest_undo(), Some(UndoKind::ConflictChoice));
    ok(&mut rt, &key, |rt| rt.undo_block_choice(&key));
    back(&mut rt, "asked again");
}

#[test]
fn aborting_the_merge_drops_its_choices() {
    let repo = conflicts();
    let (mut rt, key) = open(&repo);
    stream_on(&mut rt, &key);
    load_all(&mut rt, &key);
    ok(&mut rt, &key, |rt| {
        rt.resolve_block(&key, Path::new("a.txt"), 0, BlockChoice::Ours)
    });
    assert!(rt.repo(&key).unwrap().can_undo_block_choice());
    repo.git(&["merge", "--abort"]);
    take(&mut rt, &key);
    let state = rt.repo(&key).unwrap();
    assert!(state.operation().is_none());
    assert!(!state.can_undo_block_choice(), "nothing left to undo");
    assert!(state.last_block_choice_path().is_none());

    // The same conflict again starts without marks.
    assert!(repo
        .try_git(&[
            "-c",
            "merge.conflictStyle=diff3",
            "merge",
            "--no-edit",
            "feat"
        ])
        .is_err());
    take(&mut rt, &key);
    load_all(&mut rt, &key);
    let a = file_of(&rt, &key, "a.txt");
    assert_eq!(blocks(&rt, &key, a), 2);
    assert!(marks(&rt, &key, a).is_empty());
}

#[test]
fn a_choice_in_one_card_leaves_the_draft_of_another() {
    let repo = conflicts();
    let (mut rt, key) = open(&repo);
    stream_on(&mut rt, &key);
    load_all(&mut rt, &key);
    let (a, b) = (file_of(&rt, &key, "a.txt"), file_of(&rt, &key, "b.txt"));
    assert!(rt.repo(&key).unwrap().draft_editable_in(slot(a)));
    begin(&mut rt, &key, a);
    let status = draft(&rt, &key);
    assert_eq!(status.target, Some(slot(a)));
    assert_eq!(status.path, Path::new("a.txt"));

    // Typing inside a block is refused; outside it, the resolver shows it.
    assert!(
        rt.edit_draft(&key, typed("X", (2, 0))).is_none(),
        "a marker line"
    );
    rt.edit_draft(&key, typed("top ", (0, 0)));
    assert!(draft(&rt, &key).dirty);
    let first = rt
        .repo(&key)
        .and_then(|s| s.resolver_in(slot(a)))
        .and_then(|c| c.file())
        .and_then(|f| {
            f.line(0)
                .map(|l| String::from_utf8_lossy(l).trim_end().to_owned())
        });
    assert_eq!(first.as_deref(), Some("top a 1"));

    // A choice in b.txt's card writes b.txt only; a.txt keeps its edits.
    ok(&mut rt, &key, |rt| {
        rt.resolve_block(&key, Path::new("b.txt"), 0, BlockChoice::Ours)
    });
    let status = draft(&rt, &key);
    assert!(status.dirty, "a.txt's typing stays");
    assert_eq!(status.target, Some(slot(a)));
    assert!(read(&repo, "a.txt").starts_with("a 1\n"), "not saved");
    assert_eq!(read(&repo, "b.txt"), "b 1\nb 2 main\nb 3\n");

    // A choice in a.txt itself waits for its edits to be saved.
    assert!(rt
        .resolve_block(&key, Path::new("a.txt"), 0, BlockChoice::Ours)
        .is_none());
    save_card(&mut rt, &key);
    assert!(read(&repo, "a.txt").starts_with("top a 1\n"));
    take(&mut rt, &key);
    load_all(&mut rt, &key);
    // b.txt resolved to HEAD's own text: no change left, its card gone.
    assert!(!rt.repo(&key).unwrap().stream_order(H).contains(&b));
    assert_eq!(blocks(&rt, &key, a), 2);
}

#[test]
fn a_choice_right_after_saving_a_card_reads_its_text() {
    let repo = conflicts();
    let (mut rt, key) = open(&repo);
    stream_on(&mut rt, &key);
    load_all(&mut rt, &key);
    let a = file_of(&rt, &key, "a.txt");
    // One file's resolver of a.txt, read before the typing.
    show_in_one_file(&mut rt, &key, "a.txt");
    begin(&mut rt, &key, a);
    rt.edit_draft(&key, typed("top ", (0, 0)));
    // Chosen as soon as the save lands (Save and proceed), before a status
    // refresh reads One file's resolver again: the card's text is the one
    // written.
    let job = rt.save_draft(&key, false).expect("something to save");
    poll_until(&mut rt, |_, ev| support::rt::result(ev, job).is_some());
    assert!(read(&repo, "a.txt").starts_with("top a 1\n"));
    ok(&mut rt, &key, |rt| {
        rt.resolve_block(&key, Path::new("a.txt"), 0, BlockChoice::Ours)
    });
    let text = read(&repo, "a.txt");
    assert!(
        text.starts_with("top a 1\na 2 main\n"),
        "saved, then chosen: {text}"
    );
}

#[test]
fn f8_steps_through_the_conflicted_cards_and_wraps() {
    let repo = conflicts();
    let (mut rt, key) = open(&repo);
    stream_on(&mut rt, &key);
    load_all(&mut rt, &key);
    let (a, b, gone, z) = (
        file_of(&rt, &key, "a.txt"),
        file_of(&rt, &key, "b.txt"),
        file_of(&rt, &key, "gone.txt"),
        file_of(&rt, &key, "z.txt"),
    );
    let state = rt.repo(&key).unwrap();
    let step = |file: usize, from: StreamFrom, forward: bool| {
        let s = state
            .stream_conflict_step(H, file, from, false, forward)
            .expect("a step");
        (s.file, s.to)
    };
    let (_, first) = step(a, StreamFrom::Arrive, true);
    let ChangeStop::Row(first) = first else {
        panic!("a.txt's first block: {first:?}");
    };
    // The second block of a.txt, then on into b.txt.
    let (file, second) = step(a, StreamFrom::Row(first), true);
    assert_eq!(file, a);
    let ChangeStop::Row(second) = second else {
        panic!("{second:?}");
    };
    assert!(second > first);
    assert_eq!(step(a, StreamFrom::Row(second), true).0, b);
    // A card without blocks is a stop at its top; past it, the clean card
    // is skipped and the step wraps to a.txt.
    let (_, only) = step(b, StreamFrom::Arrive, true);
    let ChangeStop::Row(only) = only else {
        panic!("b.txt's block: {only:?}");
    };
    assert_eq!(
        step(b, StreamFrom::Row(only), true),
        (gone, ChangeStop::Top)
    );
    assert_eq!(
        step(gone, StreamFrom::Top, true),
        (a, ChangeStop::Row(first))
    );
    assert_eq!(step(z, StreamFrom::Top, true).0, a);
    // Backwards from a.txt's first block wraps to gone.txt.
    assert_eq!(step(a, StreamFrom::Row(first), false).0, gone);
    // F7 stops at the blocks too, and the strip marks them.
    let f7 = state
        .stream_change_step(H, a, StreamFrom::Top, false, true)
        .expect("a stop");
    assert_eq!(f7.file, a);
    assert!(matches!(f7.to, ChangeStop::Row(_)), "{:?}", f7.to);
    let entries = state.stream_entry_count(H);
    let heights = vec![100.0; entries];
    let strip = state.stream_overview(H, &heights, false, entries * 10, false);
    assert!(
        strip
            .iter()
            .any(|&f| f & gitbello_core::diff::minimap::OVERVIEW_CONFLICT != 0),
        "conflict blocks on the strip"
    );
}

#[test]
fn a_resolver_that_could_not_be_read_is_one_f8_stop() {
    let repo = conflicts();
    // b.txt's working file is a folder: its resolver's first read fails.
    fs::remove_file(repo.path().join("b.txt")).expect("test setup");
    fs::create_dir(repo.path().join("b.txt")).expect("test setup");
    fs::write(repo.path().join("b.txt").join("x"), "x\n").expect("test setup");
    let (mut rt, key) = open(&repo);
    stream_on(&mut rt, &key);
    let (a, b) = (file_of(&rt, &key, "a.txt"), file_of(&rt, &key, "b.txt"));
    rt.set_stream_window(&key, H, 0..rt.repo(&key).unwrap().stream_entry_count(H));
    poll_until(&mut rt, |rt, _| {
        let s = rt.repo(&key).unwrap();
        s.resolver_in(slot(b))
            .is_some_and(|c| !c.is_loading() && c.error().is_some())
            && s.resolver_in(slot(a)).is_some_and(|c| c.file().is_some())
    });
    let state = rt.repo(&key).unwrap();
    assert!(
        state.resolver_in(slot(b)).unwrap().file().is_none(),
        "no text"
    );
    // a.txt's two blocks, then b.txt.
    let mut last = 0;
    let mut from = StreamFrom::Top;
    for _ in 0..2 {
        let stop = state
            .stream_conflict_step(H, a, from, false, true)
            .expect("a stop");
        assert_eq!(stop.file, a, "a.txt's own blocks first");
        let ChangeStop::Row(row) = stop.to else {
            panic!("a row: {:?}", stop.to);
        };
        last = row;
        from = StreamFrom::Row(row);
    }
    let step = state
        .stream_conflict_step(H, a, StreamFrom::Row(last), false, true)
        .expect("a stop");
    assert_eq!(
        (step.file, step.to),
        (b, ChangeStop::Top),
        "b.txt: one stop, its top"
    );
    let next = state
        .stream_conflict_step(H, b, StreamFrom::Top, false, true)
        .expect("a stop");
    assert_ne!(next.file, b, "and on past it");
}

#[test]
fn show_changes_and_show_base_in_cards() {
    let repo = conflicts();
    let (mut rt, key) = open(&repo);
    stream_on(&mut rt, &key);
    load_all(&mut rt, &key);
    let (a, gone) = (file_of(&rt, &key, "a.txt"), file_of(&rt, &key, "gone.txt"));
    rt.show_conflict_changes(&key, slot(gone), true);
    poll_until(&mut rt, |rt, _| loaded(rt, &key, gone));
    let state = rt.repo(&key).unwrap();
    assert!(state.resolver_in(slot(gone)).is_none());
    assert!(state.conflict_bar_in(slot(gone)).is_some());
    assert!(matches!(
        state.diff_in(slot(gone)).map(|d| d.target().kind),
        Some(DiffKind::ConflictSide { .. })
    ));
    // F8 still stops at it: once, its top.
    let b = file_of(&rt, &key, "b.txt");
    let state = rt.repo(&key).unwrap();
    let step = state
        .stream_conflict_step(H, b, StreamFrom::Top, false, true)
        .and_then(|s| {
            state.stream_conflict_step(
                H,
                s.file,
                StreamFrom::Row(match s.to {
                    ChangeStop::Row(row) => row,
                    other => panic!("b.txt's block: {other:?}"),
                }),
                false,
                true,
            )
        })
        .expect("a stop");
    assert_eq!((step.file, step.to), (gone, ChangeStop::Top));
    rt.show_conflict_changes(&key, slot(gone), false);
    let state = rt.repo(&key).unwrap();
    assert!(state.resolver_in(slot(gone)).is_some());
    assert!(state.diff_in(slot(gone)).is_none());

    let rows = |rt: &Runtime| {
        rt.repo(&key)
            .and_then(|s| s.resolver_in(slot(a)))
            .map_or(0, |c| c.layout().unified.len())
    };
    let without = rows(&rt);
    rt.show_conflict_base(&key, true);
    assert!(rows(&rt) > without, "every card follows Show base");
    assert!(rt.repo(&key).unwrap().conflict_shows_base());
}
