# Operation log

**Edit → Operation log…** (`edit.operation_log`, also in the command palette) lists what
moved a repository's local branches, tags and checked-out commits, newest first, and puts
them back as they were before any entry. It covers every worktree of the repository and is
local only: remotes and remote-tracking branches are never touched or recorded.

## What is recorded

- **Refs:** local branches (`refs/heads/*`), tags (`refs/tags/*`) and each worktree's HEAD
  (a branch, or a commit when detached). Not upstream settings, shelves or worktrees
  themselves: adding or removing a worktree alone makes no entry.
- **gitbello's own writes:** the job worker snapshots those refs before and after every
  write job, under a per-repository lock (`oplog::OpLog::begin` / `finish`, called from
  `jobs.rs`). An entry is written only when something moved; it is named after the job
  (commit, checkout, merge, rebase, reset, create branch, …). Write jobs that never move
  refs (stage, discard, push, shelve, ignore, … `oplog::NOT_CAPTURED`) take no snapshot.
- **Fetches** (Sync's fetch and auto-fetch) run as read jobs, so commits don't wait for the
  network, but are captured all the same (`oplog::captures_read`): the tags they bring in
  make a **Fetch** entry. A write in another worktree still running when a fetch ends
  lands in that entry too.
- **Changes made outside gitbello** (a terminal, another tool) become **Outside gitbello**
  entries. They are noticed the next time the refs are read: before gitbello's next write,
  or when the log loads. Their time is when they were noticed.
- **Storage:** `<git common dir>/gitbello/oplog` (the entries, appended) and
  `oplog-state` (the last recorded refs and the next entry number), shared by the
  worktrees. Each entry keeps the refs it changed (before → after), HEAD changes and the
  subjects of the commits it names.
- **Retention:** the newest 200 entries or the last 90 days, whichever keeps more. A commit
  only the log still names (a branch deleted, a commit rewritten away) is kept alive under
  `refs/gitbello/oplog/<oid>` until its entries go; History's All branches leaves those
  refs out.

## The dialog

- A filter field (matches the verb, the object, ref names and commit subjects; Up and Down
  move the selection, Enter restores) over a list: a muted verb column ("Commit", "Switch",
  "Branch", "Outside", …), the object (the subject of the commit the main branch moved to,
  the ref made or deleted, or what a checkout switched to, with "+N more" when it moved
  more), the moved branch as a chip and the time (exact time and worktree in its tooltip).
- The selected entry opens to list every ref it moved ("moved", "created", "deleted",
  "switched"), with the commits' subjects in the tooltips.
- **Restore…** (the dialog's button, the row's menu `oplog.restore` and Enter) is greyed
  with a reason while nothing is selected or a merge, rebase, cherry-pick or revert is in
  progress ("Finish the operation in progress first").

## Restore

- **What it does:** every recorded ref goes back to how it was just before the entry, so
  later entries are undone too. Branches that were made since are deleted, deleted ones are
  recreated, and each worktree's HEAD goes back to what it had checked out.
- **The confirmation** (always shown, once a read job worked out the plan:
  `RepoSession.load_restore_plan`) lists the refs under **Moves**, **Recreates**,
  **Deletes** and **Kept**, each with its commit and the worktree it moves in, then
  **Checks out** for the HEADs, a ⚠ "main was pushed since: the next push needs force" for
  each branch whose upstream has commits the restored one lacks, and "Local changes stay".
- **Kept:** a branch the restore would delete but a worktree has checked out (made after
  the entry) stays, and so does a tag a fetch, auto-fetch or pull brought in since (its
  tooltip says so: the next fetch would bring it back). Restore never creates or removes
  worktrees.
- **Blocked** (Restore greyed in the confirmation, with why): an operation in progress in
  any worktree, local changes in any worktree to files the restore would change, untracked
  files the restore's checkout would overwrite (a path it adds, or a file or folder in its
  way; ignored files are not checked, git overwrites them), or a branch to check out that
  another worktree has checked out.
- **How it applies** (`oplog::apply`): one atomic `update-ref --stdin` for the refs no
  worktree has checked out, `switch` (or `switch --detach`) for each HEAD, a second batch
  for refs those switches freed, then in each worktree whose checked-out branch moves,
  a move as a checkout makes it (`read-tree -m -u` and a guarded `update-ref`), so local
  changes and what is staged are carried.
- **Undo:** the restore is itself an entry ("Restore"), and its toast offers Undo
  (`undo_restore`: restores to before the newest entry when it is that restore).

## Command line

`gitbello-cli oplog <root> [--restore N [--dry-run]] [--time]` prints the log, or the plan
of restoring to before entry N (and restores it without `--dry-run`), with timings.
