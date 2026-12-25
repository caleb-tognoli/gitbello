# Clean up

**Repository → Clean up…** (also in the palette) lists what finished work leaves behind and deletes the parts you leave selected, in one step with one Undo. It is the only place for this: worktrees, branches and shelves have no clean up of their own. Core: `gitbello-core/src/runtime/cleanup.rs`; window: `godot/app/manage/cleanup_*.gd`.

## What is listed

One read job (`check clean up`, `scan_cleanup`) looks at the branches, worktrees and shelves. Each row is one piece of work, in one of four sections:

| Section | A row is | Starts on |
|---|---|---|
| **Finished** | a branch merged or squash-merged into the default branch, or whose upstream is gone, with its worktree, remote branch and shelves | what cannot lose anything |
| **Idle worktrees** | a worktree unused for 2 weeks (`IDLE_SECONDS`), or a detached one whose commits are all on a branch or tag; its folder only, the branch stays | off |
| **Missing worktrees** | a worktree whose folder is gone, with its branch when that is finished | on |
| **Shelves** | a shelf of no finished branch, whose branch was deleted or which is over three months old | on when the branch is gone |

- **Merged** means into the default base (`origin/main`) or its local branch (`main`). A branch needs commits of its own to be finished; one that sits on the base's own line (just created, or fast-forwarded into it) counts only once it has no worktree and was not used for 2 weeks. Squash merges and rebases are found by content (`merged_by_content`). Without a base no branch is finished; the other sections still work.
- **Last used** is the newest of the worktree's index, its HEAD's reflog and its changed files.
- A shelf's branch is **gone** when neither a local nor a remote branch has its name. Automatic shelves and your own follow the same rule.
- **Never listed:** the default branch and shared-looking ones (`develop`, `release/…`), the worktree shown and the main one with their branches, a branch another one is stacked on (unless that one goes too), a worktree in the middle of a rebase or bisect, and a detached worktree with commits on no branch.

What starts **off** in a Finished row:

- a folder with local changes (`3 changed`) or a lock, and so its branch;
- a branch with commits the base lacks (`2 not in main`), with its folder;
- a remote branch with commits the local one lacks (`2 more commits`), or with another name. One that other branches track, or that is shared, is not offered.

## The window

`CleanupDialog`, a manage window: a filter (it matches the names) with **Delete** after it, then the sections. Delete counts the rows shown that have something on and adds up their folders ("Delete 5 · 1.4 GB"); it acts only on the rows the filter shows.

- A row's parts are **chips** (`CleanupChip`) with their full names, wrapping onto more lines: branch, folder, remote branch, shelves. A click turns one on (filled: it goes) or off (dashed: it stays). At the right end stands why the row is there.
- The **box** before the chips sums them up: all, some or none. Clicking it turns all on, or all off when all were on. A section's box does the same for its rows.
- git deletes no branch that is checked out, so turning a folder off turns its branch off, and turning a branch on turns its folder on (`CleanupParts`).
- **Sizes** come after the list, one folder at a time (`measure worktree`); there are none on SSH hosts. Closing the window stops the scan and the measuring.
- Keyboard: Down from the filter goes to the lines, Up and Down between them, Left and Right between the box and the chips, Space or Enter turns the marked one on or off.

## Delete

- With **unsaved edits** in a selected folder's worktree (a missing one's too), Delete asks about them first ("Unsaved edits": Save, Discard or Cancel; [DIFF_VIEW.md](DIFF_VIEW.md#unsaved-edits)). Files just saved then count as local changes, though the folder had none when it was looked at.
- With local changes in a selected folder, Delete asks once for all of them ("Local changes"): **Shelve and delete**, **Discard and delete** or Cancel. Changes with conflicts can't be shelved, nor those in a submodule or a repository inside the folder: Shelve and delete leaves that worktree and its branch. Edits hidden with Hide my edits are shelved without asking. Cancel in either question goes back to the window with what was selected.
- The window closes and one write job (`clean up`) deletes the worktrees, the remote branches (one push per remote), the local branches, then the shelves. Views of the worktrees close.
- It deletes only what the scan saw and what the question named: a folder changed since stays, a branch that moved since stays, and so does a remote branch that changed since the last fetch (the push carries a lease). A remote branch someone else already deleted counts as deleted.
- A failure does not stop the rest. A branch stays when its worktree or its remote branch does. The toast lists what went and "Kept: …", with **Details** saying why; **Show shelf** opens a shelf made of local changes.
- **Undo** (the toast, and Edit → Undo as "Undo clean up") puts back the branches at their commits, the remote branches (a plain push, which never overwrites newer commits), the upstreams and the shelves. The folders do not come back. The last 20 are kept until gitbello closes.

## Interface

`RepoSession` (gdext):

| Function | Returns | Job label |
|---|---|---|
| `load_cleanup()` | job id; signal `cleanup_loaded()` follows, then `cleanup_sized()` per folder | `check clean up`, `measure worktree` |
| `stop_cleanup()` | stops both | |
| `cleanup_rows()` | `Array[Dictionary]`: `section, why, since` (Unix seconds) and the parts `branch`, `folder`, `remote`, `shelves`, each with `on` | |
| `cleanup_sizes()` | bytes by folder path | |
| `clean_up(folders, changed, branches, remotes, shelves, shelve)` (`changed`: the folders whose changes go) | job id, -1 when nothing is left to do or unsaved edits are in the way | `clean up` |
| `cleaned_up(job)` | `{branches, remotes, folders, shelves, failed: [{name, error}]}` | |
| `undo_cleanup()` | job id | `undo clean up` |

`gitbello-cli cleanup <root> [--time]` prints the rows with `*` after what starts on, and the time of the scan and of measuring (read-only).
