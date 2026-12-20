use std::path::{Path, PathBuf};

use super::*;
use crate::changes::Selection;
use crate::commit_groups::{FileStamp, LineCounts, WholeLines};
use crate::diff::FileDiff;
use crate::repo::{parse_status, RepoStatus};

const F: &str = "f.txt";

fn path(p: &str) -> &Path {
    Path::new(p)
}

fn status() -> RepoStatus {
    let out = "# branch.oid 1111111111111111111111111111111111111111\0# branch.head main\0\
1 .M N... 100644 100644 100644 a a f.txt\0";
    parse_status(out.as_bytes()).unwrap()
}

/// `l1`..`l10`.
fn head() -> Vec<u8> {
    (1..=10)
        .map(|i| format!("l{i}\n"))
        .collect::<String>()
        .into_bytes()
}

/// HEAD's `l2` replaced by `A2` and `B2`, `l4` removed, `A5` added after
/// `l5`. Rows: 0 hunk, 1 l1, 2 -l2, 3 +A2, 4 +B2, 5 l3, 6 -l4, 7 l5, 8 +A5,
/// 9 l6, 10 l7, 11 l8.
const FULL: &[u8] = b"diff --git a/f.txt b/f.txt
index 1111111..2222222 100644
--- a/f.txt
+++ b/f.txt
@@ -1,8 +1,9 @@
 l1
-l2
+A2
+B2
 l3
-l4
 l5
+A5
 l6
 l7
 l8
";

/// The diff's rows as git prints them (hunk headers whole).
fn rows(diff: &FileDiff) -> String {
    (0..diff.line_count())
        .filter_map(|i| diff.line(i))
        .map(|line| {
            let text = String::from_utf8_lossy(line.text);
            match line.kind {
                LineKind::Hunk => format!("{text}\n"),
                LineKind::Context => format!(" {text}\n"),
                LineKind::Added => format!("+{text}\n"),
                LineKind::Removed => format!("-{text}\n"),
            }
        })
        .collect()
}

/// Group 1 holds `-l2`, `+A2`, `+A5`; group 2 (selected) `+B2`, `-l4`.
fn two_groups(full: &FileDiff) -> Selection {
    let mut selection = Selection::default();
    selection.reconcile(&status());
    assert!(selection.pick_lines(path(F), full, &[4, 6], false));
    assert_eq!(selection.new_group(), 2);
    assert!(selection.pick_lines(path(F), full, &[4, 6], true));
    selection
}

fn view_of(selection: &Selection, view: GroupView, full: &FileDiff, head: &[u8]) -> ViewDiff {
    let in_view = selection.view_rows(view, path(F), full).unwrap();
    ViewDiff::build(full, head, &in_view).unwrap()
}

#[test]
fn a_view_shows_its_lines_on_the_other_changes() {
    let full = parse_diff(FULL).unwrap();
    let head = head();
    let selection = two_groups(&full);

    // Group 1: group 2's added line is context, its removed line gone.
    let one = view_of(&selection, GroupView::Group(1), &full, &head);
    assert_eq!(
        String::from_utf8(one.old.clone()).unwrap(),
        "l1\nl2\nB2\nl3\nl5\nl6\nl7\nl8\nl9\nl10\n"
    );
    assert_eq!(
        rows(&one.diff),
        "@@ -1,8 +1,9 @@\n l1\n-l2\n+A2\n B2\n l3\n l5\n+A5\n l6\n l7\n l8\n"
    );
    assert!(is_view_oid(one.diff.header.old_oid.as_deref().unwrap()));
    assert_eq!(one.diff.header.old_oid.as_deref(), Some(one.oid.as_str()));
    assert_eq!(one.diff.header.new_oid.as_deref(), Some("2222222"));
    // Its rows map back to the full diff's: -l2, +A2, +A5.
    let mapped: Vec<Option<usize>> = (0..one.diff.line_count())
        .map(|r| one.full_row(r))
        .collect();
    assert_eq!(
        mapped,
        [
            None,
            None,
            Some(2),
            Some(3),
            None,
            None,
            None,
            Some(8),
            None,
            None,
            None
        ]
    );
    assert_eq!(
        one.full_rows(&one.diff, &[0]),
        [2, 3, 8],
        "a hunk header takes its hunk"
    );

    // Group 2: group 1's lines are applied, so the old side has A2 and A5.
    let two = view_of(&selection, GroupView::Group(2), &full, &head);
    assert_eq!(
        rows(&two.diff),
        "@@ -1,7 +1,7 @@\n l1\n A2\n+B2\n l3\n-l4\n l5\n A5\n l6\n"
    );
    assert_eq!(two.full_rows(&two.diff, &[3, 5]), [4, 6]);
    assert_ne!(one.oid, two.oid);

    // Nothing is ungrouped; a file one view holds whole shows as it is.
    assert!(!selection.view_holds(GroupView::Ungrouped, path(F)));
    assert!(selection.view_holds(GroupView::Group(1), path(F)));
    let mut whole = Selection::default();
    whole.reconcile(&status());
    whole.new_group();
    whole.select_group(1);
    assert_eq!(whole.view_rows(GroupView::Group(1), path(F), &full), None);
}

/// `h1`..`h20`; `h2` changed and `h6` changed by group 1, eight lines added
/// after `h4` by group 2: one hunk in full, two in group 1's view.
#[test]
fn a_view_splits_hunks_and_numbers_its_own_old_side() {
    let head: Vec<u8> = (1..=20)
        .map(|i| format!("h{i}\n"))
        .collect::<String>()
        .into_bytes();
    let mut text = String::from(
        "diff --git a/f.txt b/f.txt\n--- a/f.txt\n+++ b/f.txt\n@@ -1,9 +1,17 @@\n h1\n-h2\n+a2\n h3\n h4\n",
    );
    for i in 1..=8 {
        text.push_str(&format!("+b{i}\n"));
    }
    text.push_str(" h5\n-h6\n+a6\n h7\n h8\n h9\n");
    let full = parse_diff(text.as_bytes()).unwrap();
    // Rows: 0 hunk, 1 h1, 2 -h2, 3 +a2, 4 h3, 5 h4, 6..=13 +b, 14 h5,
    // 15 -h6, 16 +a6, 17 h7, 18 h8, 19 h9.
    let mut selection = Selection::default();
    selection.reconcile(&status());
    let b: Vec<usize> = (6..=13).collect();
    assert!(selection.pick_lines(path(F), &full, &b, false));
    selection.new_group();
    assert!(selection.pick_lines(path(F), &full, &b, true));

    let one = view_of(&selection, GroupView::Group(1), &full, &head);
    assert_eq!(
        rows(&one.diff),
        "@@ -1,5 +1,5 @@\n h1\n-h2\n+a2\n h3\n h4\n b1\n\
@@ -11,7 +11,7 @@ b6\n b7\n b8\n h5\n-h6\n+a6\n h7\n h8\n h9\n"
    );
    // The gap's old lines are the view's old side's: b1..b8 sit in it.
    let old = crate::diff::OldFile::new(one.oid.clone(), one.old.clone());
    assert_eq!(old.line(5), Some(&b"b1"[..]));
    assert_eq!(old.line(14), Some(&b"h6"[..]));
    assert_eq!(one.full_rows(&one.diff, &[11, 12]), [15, 16]);
}

#[test]
fn moves_by_view_rows_touch_exactly_those_keys() {
    let full = parse_diff(FULL).unwrap();
    let head = head();
    let mut selection = two_groups(&full);
    let owners = |s: &Selection| -> Vec<Option<u64>> {
        s.line_groups(path(F), &full)
            .into_iter()
            .enumerate()
            .filter(|(i, _)| [2, 3, 4, 6, 8].contains(i))
            .map(|(_, g)| g)
            .collect()
    };
    assert_eq!(
        owners(&selection),
        [Some(1), Some(1), Some(2), Some(2), Some(1)]
    );

    // From group 1's view: +A5 (view row 7) to group 2.
    let one = view_of(&selection, GroupView::Group(1), &full, &head);
    let rows = one.full_rows(&one.diff, &[7]);
    assert!(selection.move_lines(MoveTarget::Group(2), path(F), &full, &rows));
    assert_eq!(
        owners(&selection),
        [Some(1), Some(1), Some(2), Some(2), Some(2)]
    );

    // -l2 (view row 2) to Ungrouped: no group holds it.
    let rows = one.full_rows(&one.diff, &[2]);
    assert!(selection.move_lines(MoveTarget::Ungrouped, path(F), &full, &rows));
    assert_eq!(
        owners(&selection),
        [None, Some(1), Some(2), Some(2), Some(2)]
    );
    assert!(selection.view_holds(GroupView::Ungrouped, path(F)));
    let ungrouped = selection.view_keys(GroupView::Ungrouped, path(F)).unwrap();
    assert_eq!(ungrouped.len(), 1);
    assert_eq!(&*ungrouped[0].text, b"l2");

    // +A2 to a new group: made after the others, the selection stays.
    let selected = selection.selected_group().id;
    let rows = one.full_rows(&one.diff, &[3]);
    assert!(selection.move_lines(MoveTarget::NewGroup, path(F), &full, &rows));
    assert_eq!(selection.groups().len(), 3);
    assert_eq!(selection.selected_group().id, selected);
    assert_eq!(
        owners(&selection),
        [None, Some(3), Some(2), Some(2), Some(2)]
    );
    assert!(
        !selection.view_holds(GroupView::Group(1), path(F)),
        "group 1 is empty"
    );

    // The file from Ungrouped's view to group 1: only its ungrouped line.
    assert!(selection.move_files(
        MoveTarget::Group(1),
        &[PathBuf::from(F)],
        Some(GroupView::Ungrouped)
    ));
    assert_eq!(
        owners(&selection),
        [Some(1), Some(3), Some(2), Some(2), Some(2)]
    );

    // The file from group 2's view to Ungrouped: its three lines.
    assert!(selection.move_files(
        MoveTarget::Ungrouped,
        &[PathBuf::from(F)],
        Some(GroupView::Group(2))
    ));
    assert_eq!(owners(&selection), [Some(1), Some(3), None, None, None]);
}

/// [`FULL`] after typing `T` where `at` says (a line of the new diff's
/// text), with the rest as it was.
fn typed(lines: &[&str]) -> FileDiff {
    let mut text = String::from("diff --git a/f.txt b/f.txt\n--- a/f.txt\n+++ b/f.txt\n");
    for line in lines {
        text.push_str(line);
        text.push('\n');
    }
    parse_diff(text.as_bytes()).unwrap()
}

#[test]
fn lines_typed_in_a_view_join_it_unless_beside_one_other_group() {
    let full = parse_diff(FULL).unwrap();
    // Each case: the diff after typing `T`, the view it was typed in, and
    // the group `T` ends in (0: ungrouped).
    let far = typed(&[
        "@@ -1,10 +1,12 @@",
        " l1",
        "-l2",
        "+A2",
        "+B2",
        " l3",
        "-l4",
        " l5",
        "+A5",
        " l6",
        " l7",
        " l8",
        "+T",
        " l9",
        " l10",
    ]);
    let beside_two = typed(&[
        "@@ -1,8 +1,10 @@",
        " l1",
        "-l2",
        "+A2",
        "+B2",
        " l3",
        "-l4",
        "+T",
        " l5",
        "+A5",
        " l6",
        " l7",
        " l8",
    ]);
    let shared = typed(&[
        "@@ -1,8 +1,10 @@",
        " l1",
        "-l2",
        "+A2",
        "+B2",
        "+T",
        " l3",
        "-l4",
        " l5",
        "+A5",
        " l6",
        " l7",
        " l8",
    ]);
    let cases: [(&FileDiff, Option<u64>, u64); 7] = [
        // A new block away from everything.
        (&far, Some(1), 1),
        (&far, None, 0),
        // Touching only group 2's -l4.
        (&beside_two, Some(1), 2),
        (&beside_two, None, 2),
        // In the block groups 1 and 2 share.
        (&shared, Some(1), 1),
        (&shared, Some(2), 2),
        (&shared, None, 0),
    ];
    for (i, (diff, view, expected)) in cases.into_iter().enumerate() {
        let mut selection = two_groups(&full);
        assert!(!selection.reconcile_file(path(F), &full, None));
        if let Some(id) = view {
            selection.typed_in(path(F), id);
        }
        selection.reconcile_file(path(F), diff, None);
        let keys = line_keys(diff);
        let groups = selection.line_groups(path(F), diff);
        let t = keys
            .iter()
            .position(|k| k.as_ref().is_some_and(|k| &*k.text == b"T"))
            .unwrap();
        assert_eq!(groups[t].unwrap_or(0), expected, "case {i}");
    }

    // A third group's view, typed in the block groups 1 and 2 share.
    let mut selection = two_groups(&full);
    selection.new_group();
    selection.reconcile_file(path(F), &full, None);
    selection.typed_in(path(F), 3);
    selection.reconcile_file(path(F), &shared, None);
    let t = line_keys(&shared)
        .iter()
        .position(|k| k.as_ref().is_some_and(|k| &*k.text == b"T"))
        .unwrap();
    assert_eq!(selection.line_groups(path(F), &shared)[t], Some(3));
}

/// A draft of the working file diffed against group 1's old side: its rows
/// compose into the keys git's diff against HEAD gives, and typed rows
/// show the group they will join.
#[test]
fn draft_rows_compose_into_head_keys() {
    let full = parse_diff(FULL).unwrap();
    let head = head();
    let selection = two_groups(&full);
    let one = view_of(&selection, GroupView::Group(1), &full, &head);
    // The working file with `T` typed after `l8` and `B2` (group 2's line,
    // context here) changed to `B3`.
    let working = "l1\nA2\nB3\nl3\nl5\nA5\nl6\nl7\nl8\nT\nl9\nl10\n";
    let options = crate::draft::xdiff::Options::default();
    let draft = parse_diff(&crate::draft::xdiff::unified(
        &crate::draft::xdiff::records(&one.old),
        &crate::draft::xdiff::records(working.as_bytes()),
        &options,
    ))
    .unwrap();
    let against_head = parse_diff(&crate::draft::xdiff::unified(
        &crate::draft::xdiff::records(&head),
        &crate::draft::xdiff::records(working.as_bytes()),
        &options,
    ))
    .unwrap();
    let full_keys = line_keys(&full);
    let composed = one.compose(&draft, &full_keys);
    let mut keys: Vec<LineKey> = composed
        .iter()
        .filter_map(|r| match r {
            RowKey::Key(k) => Some(k.clone()),
            _ => None,
        })
        .collect();
    keys.sort();
    let mut expected: Vec<LineKey> = line_keys(&against_head)
        .into_iter()
        .flatten()
        .filter(|k| &*k.text != b"l4")
        .collect();
    expected.sort();
    assert_eq!(
        keys, expected,
        "every key but group 2's -l4 (not in this view)"
    );
    // The removed B2 is group 2's line.
    assert!(composed.iter().any(|r| matches!(r, RowKey::Other(4))));

    let groups =
        selection.composed_groups(path(F), &composed, &full_keys, Some(GroupView::Group(1)));
    let by_text = |text: &[u8], added: bool| -> Option<u64> {
        let row = (0..draft.line_count()).find(|&i| {
            draft.line(i).is_some_and(|l| {
                l.text == text
                    && (l.kind == LineKind::Added) == added
                    && l.kind != LineKind::Context
            })
        })?;
        groups[row]
    };
    assert_eq!(by_text(b"T", true), Some(1), "a new block joins the view");
    assert_eq!(by_text(b"B2", false), Some(2), "group 2's line");
    assert_eq!(
        by_text(b"B3", true),
        Some(1),
        "typed over group 2's line, in the block it shares with this group's"
    );
    assert_eq!(by_text(b"A2", true), Some(1));
}

/// f.txt as in [`status`] and g.txt modified.
fn status_with_g() -> RepoStatus {
    let out = "# branch.oid 1111111111111111111111111111111111111111\0# branch.head main\0\
1 .M N... 100644 100644 100644 a a f.txt\0\
1 .M N... 100644 100644 100644 b b g.txt\0";
    parse_status(out.as_bytes()).unwrap()
}

#[test]
fn group_counts_take_keys_and_whole_files_counted_once_per_stamp() {
    let full = parse_diff(FULL).unwrap();
    let mut selection = Selection::default();
    selection.reconcile(&status_with_g());
    assert!(selection.pick_lines(path(F), &full, &[4, 6], false));
    assert_eq!(selection.new_group(), 2);
    assert!(selection.pick_lines(path(F), &full, &[4, 6], true));
    let mut counts = LineCounts::default();

    // g.txt is group 1's whole: its lines are unknown until counted.
    let one = selection.group_counts(GroupView::Group(1), &counts);
    assert_eq!((one.files, one.lines), (2, None));
    let two = selection.group_counts(GroupView::Group(2), &counts);
    assert_eq!((two.files, two.lines), (1, Some(2)));
    let ungrouped = selection.group_counts(GroupView::Ungrouped, &counts);
    assert_eq!((ungrouped.files, ungrouped.lines), (0, Some(0)));

    // Only the whole file is checked; once counted, the same stamp needs
    // no count, another stamp or HEAD does.
    let checks = counts.checks(&selection, |_| false);
    assert_eq!(checks.len(), 1);
    assert_eq!(checks[0].path, PathBuf::from("g.txt"));
    let stamp = FileStamp {
        modified: None,
        len: 9,
    };
    assert!(checks[0].needs_count(Some(stamp)));
    let lines = WholeLines {
        stamp: Some(stamp),
        head: selection.head.clone(),
        lines: 5,
        estimate: false,
    };
    counts.update(vec![(PathBuf::from("g.txt"), lines)], &selection);
    let one = selection.group_counts(GroupView::Group(1), &counts);
    assert_eq!((one.files, one.lines), (2, Some(8)));
    let checks = counts.checks(&selection, |_| false);
    assert!(!checks[0].needs_count(Some(stamp)));
    assert!(checks[0].needs_count(Some(FileStamp {
        modified: None,
        len: 10,
    })));
    selection.head = Some("2".repeat(40));
    assert!(counts.checks(&selection, |_| false)[0].needs_count(Some(stamp)));
    assert_eq!(
        selection.group_counts(GroupView::Group(1), &counts).lines,
        None
    );

    // The whole file moved into group 2: its count follows, no new read.
    selection.head = Some("1".repeat(40));
    assert!(selection.move_files(MoveTarget::Group(2), &[PathBuf::from("g.txt")], None));
    let two = selection.group_counts(GroupView::Group(2), &counts);
    assert_eq!((two.files, two.lines), (2, Some(7)));

    // Ungrouped counts a split file's lines no group holds.
    assert!(selection.move_lines(MoveTarget::Ungrouped, path(F), &full, &[2]));
    let ungrouped = selection.group_counts(GroupView::Ungrouped, &counts);
    assert_eq!((ungrouped.files, ungrouped.lines), (1, Some(1)));

    // With one group nothing is checked.
    let mut one_group = Selection::default();
    one_group.reconcile(&status_with_g());
    assert!(counts.checks(&one_group, |_| false).is_empty());
}

#[test]
fn a_deleted_group_comes_back_with_the_lines_still_ungrouped() {
    let full = parse_diff(FULL).unwrap();
    let mut selection = two_groups(&full);
    assert!(selection.set_group_message(2, "Second", "why"));
    assert_eq!(selection.new_group(), 3);

    // Group 2 (+B2, -l4) deleted, then -l4 moved into group 1.
    let deleted = selection.delete_group_kept(2).expect("deleted");
    assert_eq!(deleted.id(), 2);
    assert!(selection.move_lines(MoveTarget::Group(1), path(F), &full, &[6]));

    // Undo: back between 1 and 3 with its message and only +B2; 3 stays
    // selected.
    assert!(selection.restore_group(deleted.clone()));
    let ids: Vec<GroupId> = selection.groups().iter().map(|g| g.id).collect();
    assert_eq!(ids, [1, 2, 3]);
    assert_eq!(selection.groups()[1].summary, "Second");
    assert_eq!(selection.groups()[1].body, "why");
    assert_eq!(selection.selected_group().id, 3);
    let owners = selection.line_groups(path(F), &full);
    let changed: Vec<Option<GroupId>> = [2, 3, 4, 6, 8].iter().map(|&r| owners[r]).collect();
    assert_eq!(changed, [Some(1), Some(1), Some(2), Some(1), Some(1)]);
    assert!(!selection.restore_group(deleted), "already back");

    // A whole file comes back whole when no group took any of it.
    let mut selection = Selection::default();
    selection.reconcile(&status_with_g());
    assert_eq!(selection.new_group(), 2);
    assert!(selection.move_files(MoveTarget::Group(2), &[PathBuf::from("g.txt")], None));
    let deleted = selection.delete_group_kept(2).expect("deleted");
    assert_eq!(selection.groups().len(), 1);
    assert!(selection.restore_group(deleted));
    assert_eq!(
        selection
            .group_counts(GroupView::Group(2), &LineCounts::default())
            .files,
        1
    );
    assert_eq!(selection.selected_group().id, 2, "it was selected");
}
