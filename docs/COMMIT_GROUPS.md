# Commit groups

Commit groups split the local changes into several planned commits, made in
one run: "Fix the parser", then "Add the cache", then "Docs". Each group holds
its files and lines and its own message; Commit commits them in order, one
undo takes the whole run back.

Code: the model in `gitbello-core/src/commit_groups.rs` and
`commit_groups/` (`view.rs` the group views, `counts.rs` the line counts,
`deleted.rs` Delete group's undo), the git work in
`runtime/commit_groups.rs`, the bindings in `gitbello-gdext/src/commit_groups.rs`,
the UI in `godot/app/changes/` (`CommitGroupChips`, `CommitGroupChip`,
`CommitGroupOps`, `CommitGroupActions`, the commit box's group parts). How
the core keeps lines, runs and views is in [ARCHITECTURE.md](ARCHITECTURE.md)
§3.10. CLI: `gitbello-cli group-view` (times the views on a large file).

## Making groups

- **New commit group** (Ctrl+G; the palette, the Commit menu, the changed-file
  header's menu) adds a group after the others and selects it. The first one
  turns what is ticked, with the box's message, into group 1; what is not
  ticked stays ungrouped.
- **Move to new group** (Ctrl+Shift+G, the files' and the diff's menus while
  there are no groups) does the same for the highlighted file or the diff's
  selected lines: they become group 2, and group 1 stays selected.
- With groups, the files' and the diff's menus have **Move to group ▸**: each
  group by number and summary (the one shown checked), **New group** (made
  for them, not selected) and **Ungrouped**. The palette's **Move to group…**
  opens the same list over the chips.
- A line belongs to one group at most; moving it takes it from the group that
  held it.

## The chips

- With two groups or more, a row of chips sits over the filter: each group's
  number in a round badge and its summary ("Untitled" until typed), in commit
  order, then the muted **Ungrouped · 3 files** chip while some lines belong
  to no group. The row wraps onto a second line and scrolls past it.
- A chip's card gives its whole summary and what it holds ("3 files · 12
  lines"; "~12 lines" when a large new file's count is guessed from its
  size; the lines show once counted).
- Left/Right pick the next chip; the menu key or Shift+F10 opens the picked
  group's menu, right-click a chip's: **Commit this group only**, **Move
  left**, **Move right**, **Delete group**. Dragging a chip reorders the groups
  (a bar shows where it drops).
- **Delete group** makes its lines ungrouped, with an Undo toast; Edit → Undo
  ("Undo delete group") puts it back at its place with its message and the
  lines no group took since.
- The chips hide while amending and while a merge, cherry-pick or rebase is
  being finished; the groups wait and come back after.
- Groups are saved per worktree and come back when the repository opens
  again; with one group nothing is saved.

## Group views

With groups, the Changes view shows one group at a time: the picked chip's.

- The list holds only the files the group has lines of, and the header counts
  them ("2 of 5 changed files"). Conflicted and ignored files show as before.
- A file the group holds part of shows only the group's lines as changes:
  the diff's old side is HEAD with every other change applied, so the other
  groups' added lines read as plain lines and their removed lines are gone.
  Expanding the diff shows the whole working file.
- The check boxes become **number buttons**: the group's number on the list's
  rows, the header and the diff's lines (and the All files cards). A click,
  Space or Enter opens **Move to group** for that file, line or selection;
  the header's moves every file listed. For lines, unsaved typing in the file is
  saved (or asked about) first.
- **Ungrouped** shows the lines no group holds, with a muted dash for the
  buttons; the commit box is greyed and empty there (Commit still commits the
  groups with their stored messages).
- A group whose lines all moved away says "No changes in this group", with
  **Show ungrouped** while some lines are.
- Discard and Shelve… in a view take only the view's lines of a file split
  between groups (a new file's lines too), with Undo discard as usual.
- The filter's Included and Excluded chips are greyed ("Not with commit
  groups").

## Typing in a view

Lines typed in a group's view (and saved) join that group, unless the new
block touches only one other group's lines: then it joins that group. Outside
a group view (edits made on disk, Ungrouped's view), a new line joins a group
only when the block around it is all that group's lines; other new lines and
new files stay ungrouped.

A line counts as typed where the caret was, not where the file was saved: a
file typed in group 1's view, then in group 2's and then in Search is saved
once, and its lines join group 1, group 2 and none. Until the save, a group's
view shows every line typed in the file as its own. Typing that goes back and
forth between views more than 16 times before a save (or a file whose texts
between them pass 16 MB) counts its oldest lines as typed in the view that came
next. A file a group holds whole stays whole, wherever it was typed in.

## Committing

- The commit box holds the selected group's message: typing names its chip,
  picking another chip swaps it. The button reads **Commit 3 groups to
  main**; a group without a summary blocks it ("Write a summary for group 2"),
  empty groups are skipped.
- The run commits the groups in chip order from the working copy as it was
  when it started, each with its hooks. One that fails (a rejecting hook, a
  signing error) stops the run there: its chip leads with a warning icon, the
  box shows that group's output with **Commit anyway** or **Commit unsigned**,
  which go on with the run, and the strip counts what landed ("Committed 1 of
  3 groups").
- The undo strip's Undo takes back the whole run ("Committed 3 groups") and
  puts the groups back as they were.
- The button's ▾ and a chip's menu have **Commit this group only**; Undo
  commit takes it back and puts the group back too.
