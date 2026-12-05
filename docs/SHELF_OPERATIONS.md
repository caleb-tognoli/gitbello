# Shelf operations

Operations on a branch's shelves rather than on one shelf's files ([SHELF_FILE_ACTIONS.md](SHELF_FILE_ACTIONS.md) covers those; [UX.md](UX.md#shelves) the Shelves view). All of them live in core (`runtime/shelf_ops.rs`); the UI only calls them.

## Moving a shelf is a re-store

A shelf belongs to the branch named in its stash message. Every move uses Rename shelf's re-store (`GitBackend::rename_shelf`): `stash store` the same commit with the new message, then drop the old entry, with the `refs/gitbello/rename-shelf/<oid>` guard while the shelf is `stash@{0}`. The commit stays, so the shelf keeps its contents, its date (the commit's time) and its automatic flag. Only the message changes:

- a gitbello shelf: `gitbello-shelf: <branch>: <name>` (or `gitbello-shelf (auto): …`) with the new branch;
- a stash made outside gitbello: `On <branch>: <message>`, as git names a stash, so it still reads as that branch's.

git cannot insert into the stash list, so a re-stored shelf moves to `stash@{0}`; its date does not change.

## Shelves follow a renamed branch

- A branch renamed in gitbello (`RefOp::RenameBranch` through `Runtime::ref_op`, whose job then returns `JobOutput::BranchRenamed`) starts a follow-up write job, `move shelves`. It reads the stash list fresh and re-stores every shelf of the old name under the new one, oldest first, so they keep their order. It runs only when a known shelf is on the old branch. No other flow starts it: renames made outside gitbello are left alone.
- All or nothing: when one re-store fails, the shelves already moved go back, and the job fails with "Could not move the shelves of `<old>`: …; the shelves stayed on `<old>`". The branch stays renamed.
- **Undo** (`Runtime::undo_rename_branch(old, new)`, the last 20 renames per repository): renames `new` back to `old`, refused as stale when `old` exists again or `new` is gone, and the same follow-up moves every shelf of `new` back (including any made since the rename).

## Move to branch

`Runtime::move_shelf(oid, branch)` re-stores one shelf on another branch (`move shelf`; refused when the shelf is unknown or already there). The last 20 moves are remembered, and `Runtime::undo_shelf_move(oid)` moves the shelf back to where its last move took it from (`undo shelf move`). It is refused as stale when the shelf has moved since or is gone. This undo is for the toast only: it is not on Edit → Undo.

## Clean up shelves

- **Which shelves** (`Runtime::load_shelf_cleanup`, read job `check shelves`, then `RuntimeEvent::ShelfCleanupLoaded`, then `RepoState::shelf_cleanup()`): every shelf is listed once, newest first, with all of its reasons and its file count:
  - **gone:** it names a branch and no local branch has that name;
  - **old:** its commit is more than 90 days old (`OLD_SHELF_SECONDS`);
  - **merged:** its branch is merged into the default base (`RepoState::default_base`, such as `origin/main`), by the rule of Clean up merged worktrees: `for-each-ref --merged`, plus branches whose change the base has (squashed or rebased, `merged_by_content`). A branch still at the base's commit counts as merged. The base's own branch never does.

  A shelf made on a detached HEAD (branch `HEAD`, or git's `(no branch)`) is listed only when it is old.
- **Discard several** (`Runtime::discard_shelves(oids)`, write job `discard shelves`): drops the shelves in one job, newest first. Each stash index is looked up right before its drop, as every shelf write does. Shelves already gone (dropped from another worktree) are skipped. If a drop fails, the shelves already dropped are stored back and the job reports the error.
- **Undo:** the drop is one entry on the shelf-discard undo stack (`UndoKind::ShelfDiscard`). The toast's Undo and Edit → Undo ("Undo shelf discard") go through `Runtime::undo_shelf_discard`, which stores every shelf back, oldest first, so they return in their order.

## Restore in new worktree

`Runtime::restore_shelf_in_new_worktree(key, path, oid)` (write job `restore shelf in new worktree`) restores a known shelf in the worktree at `path`, which must be one this session just created (`created_worktree`). It applies the shelf there as Restore does and drops it, and remembers the shelf (`RestoredShelf { oid, subject }`) on that create. The UI runs it after the create job, before the setup.

Undoing that create (`undo_new_worktree`) first checks that the worktree still holds exactly what the restore put there (`GitBackend::worktree_holds_shelf`): its tracked files match the shelf's work commit (`diff --quiet <oid>`), its index the shelf's index commit or its base (`diff --cached --quiet`), and each untracked file the shelf held is there unchanged (`ls-tree` of the third parent, `hash-object --stdin-paths`); other untracked files, like a setup's copies, do not count. Then it stores the shelf back with its message (`stash store`, so it keeps its date and branch) and removes the worktree and its branch as before. Otherwise it is refused ("the worktree changed since the shelf was restored") and nothing changes. The check is five git calls at most.

## Interface

`RepoSession` (gdext):

| Function | Returns | Job label |
|---|---|---|
| `rename_branch(old, new)` (existing) | job id; then `move shelves` | `rename branch` |
| `can_undo_rename_branch(old, new)` | bool | |
| `undo_rename_branch(old, new)` | job id | `undo rename branch` |
| `move_shelf(oid, branch)` | job id, -1 when unknown or already there | `move shelf` |
| `can_undo_shelf_move(oid)` | bool | |
| `undo_shelf_move(oid)` | job id | `undo shelf move` |
| `load_shelf_cleanup()` | job id; signal `shelf_cleanup_loaded()` follows | `check shelves` |
| `shelf_cleanup()` | `Array[Dictionary]`: `oid, name, branch` ("" when none)`, auto, made_here, time` (Unix seconds)`, files, gone, old, merged` | |
| `discard_shelves(oids: PackedStringArray)` | job id; `undo_shelf_discard()` undoes it | `discard shelves` |
| `restore_shelf_in_new_worktree(path, oid)` | job id, -1 when `path` is not a just-created worktree or the shelf is unknown; `undo_new_worktree(path)` then stores the shelf back | `restore shelf in new worktree` |

Shelves (`shelves()`) also carry `base`, the commit a shelf was made on (its first parent), which New worktree takes as From, and `base_subject`, its subject, which From shows when no branch or tag points at it. The subject comes with the file counts: the count's `git log` also prints each commit's subject, and the index commit's (`index on <branch>: <hash> <subject>`) names the base's, so it costs no extra git call ("" until counted). All of them are write jobs except `check shelves`. Every shelf write job refreshes the stash list of each open worktree of the repository.

`gitbello-cli`: `shelf-cleanup <root>` (read-only, timed), `shelf-move <root> <oid> <branch>`, `shelf-drop <root> <oid>...` and `rename-branch <root> <old> <new>` (a commit prefix is enough). The last three rewrite the stash list: use throwaway repositories only.

## Tests

`gitbello-core/tests/shelf_ops.rs` (real temporary repositories) covers:

- renaming a branch with an automatic shelf, a manual shelf and a stash made elsewhere, then the undo;
- an undo refused once the old name is taken;
- a follow-up that fails halfway and leaves every shelf on the old name;
- a move and its undo, and an undo refused after the shelf moved again;
- classifying gone, old, merged, squash-merged and detached shelves with their file counts;
- dropping several shelves in one step, with a missing one skipped, then the one undo.

`gitbello-core/tests/worktrees.rs` covers a shelf restored in a new worktree (worktree, index and untracked files) and put back by its undo, and the undo refused after a tracked, staged or untracked change.

Unit tests in `shelf_ops.rs` cover the moved messages and the classification.
