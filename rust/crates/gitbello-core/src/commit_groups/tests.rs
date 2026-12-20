use std::path::{Path, PathBuf};

use super::*;
use crate::changes::{PickState, Selection};
use crate::diff::parse_diff;
use crate::repo::parse_status;

const HEAD_A: &str = "1111111111111111111111111111111111111111";
const HEAD_B: &str = "2222222222222222222222222222222222222222";

fn status_at(head: &str, entries: &str) -> RepoStatus {
    let out = format!("# branch.oid {head}\0# branch.head main\0{entries}");
    parse_status(out.as_bytes()).unwrap()
}

/// f.txt and g.txt modified in the working tree only (index blob `a`).
fn status() -> RepoStatus {
    status_at(
        HEAD_A,
        "1 .M N... 100644 100644 100644 a a f.txt\x001 .M N... 100644 100644 100644 a a g.txt\0",
    )
}

/// HEAD's f.txt is `a`..`l`; the working copy changes `b` and adds two `x`
/// after `k`. Lines: 0 hunk, 1 a, 2 -b, 3 +B, 4 c, 5 d, 6 hunk, 7 j, 8 k,
/// 9 +x, 10 +x, 11 l.
const DIFF: &[u8] = b"diff --git a/f.txt b/f.txt
--- a/f.txt
+++ b/f.txt
@@ -1,4 +1,4 @@
 a
-b
+B
 c
 d
@@ -10,3 +10,5 @@
 j
 k
+x
+x
 l
";

/// [`DIFF`] after typing `B2` under `B`, changing `f`, and the two `x`
/// replaced by one `y`. Lines: 0 hunk, 1 a, 2 -b, 3 +B, 4 +B2, 5 c, 6 d,
/// 7 hunk, 8 e, 9 -f, 10 +F, 11 g, 12 hunk, 13 j, 14 k, 15 +y, 16 l.
const EDITED: &[u8] = b"diff --git a/f.txt b/f.txt
--- a/f.txt
+++ b/f.txt
@@ -1,4 +1,5 @@
 a
-b
+B
+B2
 c
 d
@@ -5,3 +6,3 @@
 e
-f
+F
 g
@@ -10,3 +11,4 @@
 j
 k
+y
 l
";

const F: &str = "f.txt";
const G: &str = "g.txt";

fn path(p: &str) -> &Path {
    Path::new(p)
}

/// Each changed line of `diff`'s file with its group (`0` for ungrouped),
/// as `-b:1`.
fn owned(selection: &Selection, diff: &FileDiff) -> Vec<String> {
    let groups = selection.line_groups(path(F), diff);
    let keys = line_keys(diff);
    keys.iter()
        .zip(groups)
        .filter_map(|(key, group)| {
            let key = key.as_ref()?;
            let sign = if key.added { '+' } else { '-' };
            let text = String::from_utf8_lossy(&key.text);
            Some(format!("{sign}{text}:{}", group.unwrap_or(0)))
        })
        .collect()
}

/// Two groups over [`DIFF`]: group 1 holds the first hunk, group 2 (selected) the
/// second; g.txt whole in group 1.
fn two_groups() -> (Selection, FileDiff) {
    let diff = parse_diff(DIFF).unwrap();
    let mut selection = Selection::default();
    selection.reconcile(&status());
    assert!(selection.pick_lines(path(F), &diff, &[6], false));
    assert_eq!(selection.new_group(), 2);
    assert!(selection.pick_lines(path(F), &diff, &[6], true));
    (selection, diff)
}

#[test]
fn groups_hold_disjoint_lines_and_plan_in_order() {
    let diff = parse_diff(DIFF).unwrap();
    let mut selection = Selection::default();
    selection.reconcile(&status());
    assert!(!selection.has_groups());
    assert!(
        selection.ungrouped().is_empty(),
        "no Ungrouped with one group"
    );
    selection.set_group_message(1, "First", "");
    selection.pick_lines(path(F), &diff, &[6], false);

    // New group: what is ticked stays group 1 with its message; the new
    // group starts empty and selected.
    let second = selection.new_group();
    assert!(selection.has_groups());
    assert_eq!(selection.groups()[0].summary, "First");
    assert_eq!(selection.selected_group().id, second);
    assert_eq!(selection.state(path(F)), PickState::None);
    assert_eq!(selection.state(path(G)), PickState::None);
    assert_eq!(owned(&selection, &diff), ["-b:1", "+B:1", "+x:0", "+x:0"]);
    assert_eq!(
        selection.ungrouped(),
        [UngroupedFile {
            path: PathBuf::from(F),
            whole: false
        }]
    );

    // Ticking lines another group holds moves them here.
    selection.pick_lines(path(F), &diff, &[6, 2], true);
    assert_eq!(owned(&selection, &diff), ["-b:2", "+B:1", "+x:2", "+x:2"]);
    assert!(selection.ungrouped().is_empty());
    assert_eq!(selection.file_groups(path(F)), [1, 2]);
    assert_eq!(selection.file_groups(path(G)), [1]);

    // Check-all takes everything, other groups' files and lines included.
    selection.pick_all(true);
    assert_eq!(owned(&selection, &diff), ["-b:2", "+B:2", "+x:2", "+x:2"]);
    assert_eq!(selection.group_pick(1, path(G)), Some(&FilePick::Excluded));
    assert_eq!(selection.group_summary(1, |_| true).unwrap().picked, 0);

    // Unticking leaves lines ungrouped; Move to group puts them anywhere.
    selection.pick_lines(path(F), &diff, &[0], false);
    assert_eq!(owned(&selection, &diff), ["-b:0", "+B:0", "+x:2", "+x:2"]);
    assert!(selection.move_lines_to(1, path(F), &diff, &[0]));
    assert!(selection.move_files_to(1, &[PathBuf::from(G)]));
    assert_eq!(owned(&selection, &diff), ["-b:1", "+B:1", "+x:2", "+x:2"]);

    // Plans: one group's, and groups 1..k's together.
    let status = status();
    let first = selection.group_plan(1, &status).unwrap();
    assert_eq!(first.whole, [PathBuf::from(G)]);
    assert_eq!(first.lines[0].1.len(), 2);
    let both = selection.groups_plan(2, &status);
    assert_eq!(both.whole, [PathBuf::from(G)]);
    assert_eq!(both.lines[0].1.len(), 4);
    assert_eq!(
        selection.plan(&status).lines[0].1.len(),
        2,
        "the selected group's"
    );

    // Reorder keeps the selection on its group.
    assert!(selection.move_group(second, 0));
    assert_eq!(selection.groups()[0].id, second);
    assert_eq!(selection.selected_group().id, second);
    assert_eq!(
        selection.groups_plan(1, &status).whole,
        Vec::<PathBuf>::new()
    );
    assert!(selection.select_group(1));
    assert_eq!(selection.state(path(G)), PickState::All);

    // Down to one group: today's single selection, its lines unpicked.
    assert!(selection.delete_group(1));
    assert!(!selection.delete_group(second), "the last group stays");
    assert!(!selection.has_groups());
    assert_eq!(selection.selected_group().id, second);
    assert_eq!(selection.state(path(G)), PickState::None);
    assert_eq!(owned(&selection, &diff), ["-b:0", "+B:0", "+x:2", "+x:2"]);
    assert!(selection.ungrouped().is_empty());
}

#[test]
fn status_changes_with_groups() {
    let (mut selection, diff) = two_groups();
    selection.move_files_to(2, &[PathBuf::from(G)]);

    // A new file is ungrouped; f.txt and g.txt keep their groups.
    let with_new = status_at(
        HEAD_A,
        "1 .M N... 100644 100644 100644 a a f.txt\x001 .M N... 100644 100644 100644 a a g.txt\0? new.txt\0",
    );
    selection.reconcile(&with_new);
    assert_eq!(
        selection.file_groups(path("new.txt")),
        Vec::<GroupId>::new()
    );
    assert_eq!(
        selection.ungrouped(),
        [UngroupedFile {
            path: PathBuf::from("new.txt"),
            whole: true
        }]
    );
    assert_eq!(owned(&selection, &diff), ["-b:1", "+B:1", "+x:2", "+x:2"]);

    // Staged outside gitbello: that file's lines go ungrouped.
    let staged = status_at(
        HEAD_A,
        "1 MM N... 100644 100644 100644 a c f.txt\x001 .M N... 100644 100644 100644 a a g.txt\0",
    );
    selection.reconcile(&staged);
    assert_eq!(owned(&selection, &diff), ["-b:0", "+B:0", "+x:0", "+x:0"]);
    assert_eq!(selection.file_groups(path(G)), [2], "g.txt is untouched");

    // After HEAD moves, index changes are the move's: picks are kept.
    selection.move_lines_to(1, path(F), &diff, &[0]);
    let moved = status_at(
        HEAD_B,
        "1 .M N... 100644 100644 100644 d d f.txt\x001 .M N... 100644 100644 100644 e e g.txt\0",
    );
    selection.reconcile(&moved);
    assert_eq!(selection.file_groups(path(F)), [1]);
    assert_eq!(selection.file_groups(path(G)), [2]);
}

#[test]
fn edited_lines_join_their_blocks_group() {
    let edited = parse_diff(EDITED).unwrap();
    let stamp = Some(FileStamp {
        modified: None,
        len: 1,
    });

    // Group 1's block takes a typed line; group 2's retyped block keeps its
    // group; a new block is ungrouped.
    let (mut selection, _) = two_groups();
    assert_eq!(
        selection.stale_split_files(|_| stamp),
        [SplitFile {
            path: PathBuf::from(F),
            stamp
        }]
    );
    assert!(selection.reconcile_file(path(F), &edited, stamp));
    assert_eq!(
        owned(&selection, &edited),
        ["-b:1", "+B:1", "+B2:1", "-f:0", "+F:0", "+y:2"]
    );
    assert!(selection.stale_split_files(|_| stamp).is_empty(), "checked");
    assert_eq!(
        selection.stale_split_files(|_| None).len(),
        1,
        "changed on disk"
    );

    // A block whose grouped lines are one group's (the rest ungrouped)
    // takes it too; a block two groups share does not.
    let diff = parse_diff(DIFF).unwrap();
    let (mut mixed, _) = two_groups();
    mixed.pick_lines(path(F), &diff, &[3], true);
    mixed.pick_lines(path(F), &diff, &[3], false);
    assert_eq!(owned(&mixed, &diff), ["-b:1", "+B:0", "+x:2", "+x:2"]);
    mixed.reconcile_file(path(F), &edited, stamp);
    assert_eq!(
        owned(&mixed, &edited),
        ["-b:1", "+B:0", "+B2:1", "-f:0", "+F:0", "+y:2"]
    );
    let (mut shared, _) = two_groups();
    shared.pick_lines(path(F), &diff, &[3], true);
    shared.reconcile_file(path(F), &edited, stamp);
    assert_eq!(
        owned(&shared, &edited),
        ["-b:1", "+B:2", "+B2:0", "-f:0", "+F:0", "+y:2"]
    );

    // A line typed but not saved: picked in the draft's diff, it stays
    // where it was picked when the saved diff comes in, and nothing else
    // moves before then.
    let draft = parse_diff(
        b"diff --git a/f.txt b/f.txt
--- a/f.txt
+++ b/f.txt
@@ -1,4 +1,5 @@
 a
-b
+B
+B2
 c
 d
@@ -10,3 +11,5 @@
 j
 k
+x
+x
 l
",
    )
    .unwrap();
    let (mut typing, _) = two_groups();
    assert_eq!(typing.selected_group().id, 2);
    typing.pick_lines(path(F), &draft, &[4], true);
    assert_eq!(owned(&typing, &diff), ["-b:1", "+B:1", "+x:2", "+x:2"]);
    typing.reconcile_file(path(F), &draft, stamp);
    assert_eq!(
        owned(&typing, &draft),
        ["-b:1", "+B:1", "+B2:2", "+x:2", "+x:2"]
    );

    // A whole file stays whole: no diffs needed, new changes are its group's.
    let (mut whole, _) = two_groups();
    whole.move_files_to(1, &[PathBuf::from(F)]);
    assert!(whole.stale_split_files(|_| stamp).is_empty());
    assert!(!whole.reconcile_file(path(F), &edited, stamp));
    assert!(owned(&whole, &edited).iter().all(|o| o.ends_with(":1")));
}

#[test]
fn a_head_move_matches_lines_by_content() {
    // Group 1 adds B2 under B; group 2 holds the two x. Group 1 commits:
    // the x are now after HEAD's line 12, and one of them was edited.
    let before = parse_diff(EDITED).unwrap();
    let mut selection = Selection::default();
    selection.reconcile(&status());
    selection.pick_lines(path(F), &before, &[7, 12], false);
    let second = selection.new_group();
    selection.pick_lines(path(F), &before, &[12], true);
    assert_eq!(
        owned(&selection, &before),
        ["-b:1", "+B:1", "+B2:1", "-f:0", "+F:0", "+y:2"]
    );
    let after = parse_diff(
        b"diff --git a/f.txt b/f.txt
--- a/f.txt
+++ b/f.txt
@@ -6,3 +6,3 @@
 e
-f
+F
 g
@@ -11,3 +11,5 @@
 j
 k
+y
+z
 l
",
    )
    .unwrap();
    let first = selection.groups()[0].id;
    assert!(selection.commit_landed(first));
    selection.reconcile(&status_at(
        HEAD_B,
        "1 .M N... 100644 100644 100644 b b f.txt\x001 .M N... 100644 100644 100644 a a g.txt\0",
    ));
    assert!(!selection.has_groups());
    assert_eq!(selection.selected_group().id, second);
    assert_eq!(
        selection.stale_split_files(|_| None).len(),
        1,
        "keys anchor to the old HEAD"
    );
    selection.reconcile_file(path(F), &after, None);
    assert_eq!(owned(&selection, &after), ["-f:0", "+F:0", "+y:2", "+z:0"]);
    assert_eq!(selection.state(path(F)), PickState::Partial);
    assert!(selection.stale_split_files(|_| None).is_empty());
}

#[test]
fn lcs_matches_in_order_and_falls_back_past_its_cap() {
    let same = |a: &char, b: &char| a == b;
    let a: Vec<char> = "xabcay".chars().collect();
    let b: Vec<char> = "xbacy".chars().collect();
    let pairs = match_in_order(&a, &b, same);
    assert_eq!(pairs.len(), 4);
    assert!(pairs.windows(2).all(|w| w[0].0 < w[1].0 && w[0].1 < w[1].1));
    assert!(pairs.iter().all(|&(i, j)| a[i] == b[j]));
    // A long run: past the cap the match is greedy but still in order.
    let long: Vec<u32> = (0..3000).map(|i| i % 7).collect();
    let other: Vec<u32> = (0..3000).map(|i| (i + 3) % 7).collect();
    let pairs = match_in_order(&long, &other, |a, b| a == b);
    assert!(pairs.windows(2).all(|w| w[0].0 < w[1].0 && w[0].1 < w[1].1));
}

#[test]
fn groups_save_and_restore() {
    let (mut selection, diff) = two_groups();
    selection.set_group_message(2, "Second", "Body\nmore");
    let saved = selection.saved_groups().unwrap();
    assert_eq!(saved.selected, 1);
    assert_eq!(saved.files.len(), 2, "f.txt split, g.txt whole");
    assert_eq!(saved.files[0].keys.len(), 4);

    // Through a TOML file and back, with a key that is not UTF-8.
    let mut odd = saved.clone();
    odd.files[0].keys.push(LineKey {
        added: true,
        old_line: 7,
        nth: 2,
        text: vec![0xff, b' ', b'x'].into(),
    });
    odd.files[0].picks[1] = SavedPick::Lines(vec![2, 3, 4]);
    let text =
        toml::Table::from_iter([("g".to_owned(), toml::Value::Table(odd.to_table()))]).to_string();
    let read: toml::Table = text.parse().unwrap();
    assert_eq!(SavedGroups::from_table(read["g"].as_table().unwrap()), odd);
    assert!(text.contains("\"lines 2-4\""), "{text}");

    // A new session: the same groups, messages and lines.
    let mut restored = Selection::default();
    assert!(restored.restore_groups(&saved));
    restored.reconcile(&status());
    assert_eq!(restored.groups().len(), 2);
    assert_eq!(restored.selected_group().summary, "Second");
    assert_eq!(restored.selected_group().body, "Body\nmore");
    assert_eq!(owned(&restored, &diff), ["-b:1", "+B:1", "+x:2", "+x:2"]);
    assert_eq!(restored.file_groups(path(G)), [1]);
    assert_eq!(
        restored.stale_split_files(|_| None).len(),
        1,
        "checked on disk first"
    );

    // One group saves nothing.
    selection.delete_group(1);
    assert_eq!(selection.saved_groups(), None);
    assert!(!Selection::default().restore_groups(&SavedGroups::default()));
}

#[test]
fn a_run_plans_cumulative_writes_from_one_snapshot() {
    use crate::changes::IndexEntry;
    use std::collections::HashMap;

    let (mut selection, diff) = two_groups();
    let status = status();
    let third = selection.new_group();
    assert_eq!(selection.selected_group().id, third);

    // Empty groups are skipped; a group holding lines needs a message, the
    // selected one's being the commit box's.
    assert_eq!(selection.run_groups(&status), [1, 2]);
    assert_eq!(
        selection.run_block(&status, None),
        Some(RunBlock::NoMessage(1))
    );
    selection.set_group_message(1, "First", "");
    selection.set_group_message(2, "Second", "Why");
    assert_eq!(selection.run_block(&status, Some("")), None);
    assert!(selection
        .only_step(third, &status, Some("Third\n"))
        .is_none());
    let steps = selection.run_steps(&status, None).unwrap();
    let messages: Vec<&str> = steps.iter().map(|s| s.message.as_str()).collect();
    assert_eq!(messages, ["First\n", "Second\n\nWhy\n"]);
    assert_eq!(steps[0].plan.whole, [PathBuf::from(G)]);
    assert_eq!(steps[0].plan.lines[0].1.len(), 2);
    assert_eq!(steps[1].plan.lines[0].1.len(), 4, "groups 1 and 2");

    // What is read before the first commit, and the writes made from it.
    let (whole, targets) = run_inputs(&steps);
    assert_eq!(whole, [PathBuf::from(G)]);
    assert_eq!(targets.len(), 1);
    let g = IndexEntry {
        mode: "100644".into(),
        oid: "b".repeat(40),
        path: PathBuf::from(G),
    };
    let files = HashMap::from([(PathBuf::from(G), g.clone())]);
    let diffs = HashMap::from([(PathBuf::from(F), diff.clone())]);
    let writes = run_writes(&steps, HEAD_A, &files, &diffs).unwrap();
    assert_eq!(writes[0].base.as_deref(), Some(HEAD_A));
    assert_eq!(
        writes[0].staged,
        std::slice::from_ref(&g),
        "g.txt from the snapshot"
    );
    assert!(
        writes[0].whole.is_empty(),
        "nothing read again at commit time"
    );
    let patch = |n: usize| String::from_utf8_lossy(&writes[n].patches[0]).into_owned();
    assert!(patch(0).contains("+B") && !patch(0).contains("+x"));
    assert!(patch(1).contains("+B") && patch(1).contains("+x"));
    assert_eq!(writes[1].paths, [PathBuf::from(G), PathBuf::from(F)]);

    // Group 2's lines gone from the diff: the run stops there before any
    // commit.
    let edited = HashMap::from([(PathBuf::from(F), parse_diff(EDITED).unwrap())]);
    assert_eq!(
        run_writes(&steps, HEAD_A, &files, &edited),
        Err((2, PathBuf::from(F)))
    );

    // Landing: the groups leave; undo puts the snapshot back with the
    // current messages of groups that did not land.
    let before = selection.clone();
    assert!(selection.commit_landed(1));
    selection.set_group_message(2, "Second, edited", "");
    selection.restore_snapshot(before.clone(), &[1]);
    let names =
        |s: &Selection| -> Vec<String> { s.groups().iter().map(|g| g.summary.clone()).collect() };
    assert_eq!(names(&selection), ["First", "Second, edited", ""]);
    assert_eq!(owned(&selection, &diff), ["-b:1", "+B:1", "+x:2", "+x:2"]);
    assert!(selection.files.values().all(|e| e.keep));

    // The last group left stays as the single selection, its message gone.
    let mut all = before;
    assert!(all.commit_landed(1) && all.commit_landed(2));
    assert!(all.commit_landed(third));
    assert_eq!(names(&all), [""]);
    assert!(!all.commit_landed(1));
}
