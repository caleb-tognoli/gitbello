# Apply patch

**Repository → Apply patch…** (`repo.apply_patch`, also in the command palette) applies
`.patch`, `.diff`, `.mbox` and `.eml` files: a plain diff to the working copy, a mailbox
(`git format-patch` output, an e-mail) as commits or as changes only. Dropping patch files
on a repository tab does the same.

## Picking and reading

- The native open dialog (several files at once) starts in the folder a patch was last
  picked or saved in (shared with Save as patch), else the repository's parent folder. Its
  filters are Patches (`*.patch, *.diff, *.mbox, *.eml`) and All files.
- **Dropped files** (on the window while a repository tab is in front) go to Apply patch
  when their first 64 KiB look like a diff or a mailbox (`runtime::is_patch_file`); other
  dropped folders open as repositories as before. With no repository open, a toast says
  "Open a repository first".
- **Several files** are one series, read in file-name order (`0001-…`, `0002-…`), up to
  64 MB together. A file that is neither a diff nor a mailbox fails the whole pick with the
  toast "Cannot apply the patch · Not a patch".
- **Parsing** (`apply_patch::parse_patch`, pure Rust): git diffs (renames, copies, mode
  changes, binary files) and plain `diff -u` output; mailboxes split on `From <hash>`
  lines, a single `.eml` without one, folded headers, RFC 2047 encoded subjects and
  authors, and `[PATCH n/m]` stripped from subjects. A file several mails touch is one row
  with their line counts added up.

## The check

A read job (`check patch`) reads the files, parses them and asks git whether they fit:
`git apply --check` on the whole series; when that refuses, its errors are read per file
("does not apply", "already exists", "does not exist", "does not match index") and
`git apply --3way --check` says whether a 3-way merge can take it, and which files would
conflict ("Applied patch to 'f' with conflicts."). A check that takes longer than 0.2 s
opens the form with a spinner first.

## The form

- **Rows:** a plain diff lists its files with their status icons and `+N −M` (a rename or
  mode change alone shows no counts; its tooltip names the old path). A mailbox adds an
  **As commits | Changes only** switch (As commits first): As commits lists the commits
  (subject, author) above the files, Changes only the files alone. The whole patch is
  applied: rows are not ticked one by one.
- **Facts on a file:** `conflict` (3-way, it will need resolving), `doesn't fit`,
  `already exists`, `missing`, `differs from staged` (each with why in its tooltip),
  `edited` (As commits: it has uncommitted edits), `binary`.
- **Button:** Apply, Apply 3 commits, or Apply with conflicts (a plain diff or Changes
  only that needs the 3-way merge, with the note "Doesn't apply cleanly: 2 files to
  resolve"). As commits keeps its count when a commit will stop on a conflict, with the
  same note.
- **Greyed:** a patch that does not fit even with a 3-way merge ("It doesn't fit this
  working copy", or git's message); As commits while anything is staged ("Commit or
  shelve your staged changes first") or while a file the patch touches has unstaged edits
  ("Commit or shelve your edits to its files first"). The form follows the status: an
  edit committed or undone while it is open updates it.
- **Apply patch… itself is greyed** while amending ("Finish or cancel amend first"),
  during a merge, rebase, cherry-pick, revert or `git am` ("Finish the operation in
  progress first") and while files are conflicted ("Resolve conflicts first").

## Applying

A write job (`apply patch`), refreshing everything after:

- **Changes (a plain diff, or Changes only):** the files the patch touches are backed up
  first (a missing one as "did not exist"), and for a 3-way apply the index entries of
  those paths too, then `git apply` (`git apply --3way`, which leaves conflicts staged as
  a merge would). The toast "Applied patch" offers **Undo**, and so does Edit → Undo
  ("Undo apply patch", `changes.undo_discard`, which the command palette and the Changes
  list's menu name so too while it would take back a patch): the files go back as they were (new ones
  deleted), then the backed-up index entries (one `update-index --index-info` run, then a
  stat refresh, so the files match their entries again). A file edited since keeps those edits,
  or is left with its index entries when they touch the same lines (UX.md, Undo keeps newer edits). A 3-way apply shows Changes at
  the first conflicted file.
- **As commits:** `git am --3way` with the messages and authors from the mails. Several
  commits that land cleanly are one run: the undo strip reads "Applied 3 patches" and
  Undo moves the branch back to before them (as a checkout would, as after cherry-picking a
  run; UX.md, Undo commit strip). One commit undoes as HEAD's own commit.
- **When `git am` stops** on a commit that conflicts, the operation banner reads
  "Applying patches 2 / 3 <subject> · 1 file to resolve" with **Skip** (Skip this commit,
  `git am --skip`), **Continue** (once resolved, `git am --continue`) and **Abort**
  (`git am --abort`). The resolver names the patch's side by its subject, as for a
  cherry-pick. Finished with Continue or Skip, the commits applied count as one run for
  the undo strip (its start is `ORIG_HEAD`, which `git am` sets).
- A `git am` that fails before applying anything (a dirty index) is aborted so no
  `rebase-apply` folder is left behind, and the error shows as a toast.

## Core and API

- `apply_patch.rs`: reading (`read_patch_files`, `looks_like_patch`), parsing
  (`parse_patch` → `ParsedPatch { format, commits, files }`) and reading git's answers
  (`parse_apply_errors`, `parse_three_way_conflicts`), all unit-tested on captured output.
- `backend/apply.rs`: `check_patch`, `apply_patch_file`, `apply_mailbox`, `backup_index`
  and `restore_index` on `GitBackend` (patch bytes through stdin).
- `runtime/apply_patch.rs`: `load_patch_check`, `apply_patch_file(ApplyHow)`, the
  `PatchCheckLoaded` event, the blocks; an applied patch's backup is a `DiscardBackup`
  (with `patch: true` and the index) on the discard undo stack.
- `RepoSession`: `load_patch_check(files)`, `patch_check()` (the rows, `three_way`,
  `commits_block`, `edited`), `patch_check_error()`, `apply_patch_block()`,
  `apply_patch(how)`, the `patch_check_ready` signal; `Core.is_patch_file(path)`.
- GDScript: `ApplyPatchFlow` (`app/apply_patch/`), owned by `RepoOps`.
- `gitbello-cli apply-patch <root> <file>... [--changes|--commits] [--time]` prints what
  the form shows and the check's time, and applies with `--changes` or `--commits`.
- Tests: `tests/apply_patch.rs` (core), `apply_patch_smoke.gd`, and the visual script
  `apply_patch_screenshots.tscn`.
