# Activity

What you did across every repository of the library in one week, and the work left behind
in them, on the Activity tab. Core: `gitbello-core/src/activity.rs` (the model and `read_activity`) and
`backend/activity.rs` (the git reads); the runtime queues one read per library repository.

## The tab

A page kind (`&"activity"`, UX.md Repo tabs): View → Activity, the palette or its tile in
Home's Views open it, at most once; no default shortcut. UI: `godot/app/activity/`.

```
[‹] [This week] [›]  Nov 23 – 29, 2026  │  [ Filter activity…                ] [⟳]
Reading 3 of 12 repositories…

           Mon 23  Tue 24  Wed 25  Thu 26  Fri 27  Sat 28  Sun 29   Left   ┌ This week                      [⧉] ┐
gitbello   ▓▓▓▓▓   ▓▓▓▓▓   ░░░░░   ▒▒▒▒▒   █████   ░░░░░   ┆   ┆     3    │ (○ 11 commits) (⑂ 3 branches) (▭ 2 …) │
api        ░░░░░   ▒▒▒▒▒   ░░░░░   ▒▒▒▒▒   ░░░░░   ▒▒▒▒▒   ┆   ┆     1    │ Left behind (4)                    │
3 idle repositories                                                     │ ✎ Uncommitted  gitbello · tabs 2 files │
                                                                        └────────────────────────────────────┘
```

- **The grid**: a row per repository with an event that week or something left behind,
  the most events first; a dim "N idle repositories" line closes it. Each day's cell is
  shaded in the accent colour by its events, in fixed steps (1, 2–3, 4–6, 7+); every event
  counts (commits, merges, branches created, rebases, fast-forwards, shelves). Cells have
  no numbers: the hover card names the repository, the day and the counts. Days still to
  come are dashed outlines. Left counts what the repository left behind.
- **Picking** fills the panel: a cell (that repository's day, ringed), a repository's name
  (its week, newest day first, then what it left behind) or a day's header (that day
  across repositories), each drawn on a band, or a Left cell (its loose ends, ringed). The
  picked cell's day header and the picked repository's name stay bright while the other
  names dim. Hovering a cell outlines it; hovering a name or a header shows a light band.
  The arrow keys move the pick; Escape goes back to the summary. Changing the week goes
  back to the summary too.
- **The panel** opens with its title and its counts as chips (commits, branches created,
  rebases, fast-forwards, shelves; with nothing picked, the week's commits, branches and
  repositories), then the rows: with nothing picked every item left behind. A row is its
  icon, a muted verb (Committed, Merged, Created branch, Rebased, Fast-forwarded, Shelved;
  Uncommitted, To push, Never pushed), what it acted on in clear (the subject, the branch
  or the shelf; a left-behind item's repository and branch), the rest muted ("onto
  511c10f", "2 files"), a commit's or shelf's branch as a chip, and the time or age. The
  object trims when the row is narrow. Events are grouped by repository and branch; past
  50 rows a heading ends in "N more". A row's tooltip names the commit's short hash and
  branch, or the worktree's folder. The panel sits right of the grid, and under it when
  the window is too narrow for both.
- **Copy** (the panel's button) copies what the panel shows as plain text: its title, the
  counts, each heading, then `- <text> (<branch>)` lines ("Rebased onto 511c10f").
- A click on a row opens where it lives: a commit on History in a worktree that has its
  branch checked out (the tab's current worktree otherwise); uncommitted work on that
  worktree's Changes; a shelf selected in Shelves. Activity stays open.
- ‹ and › page weeks (› stops at this week); This week jumps back. The title names the
  week's dates.
- The filter keeps a whole repository when its name contains the text; otherwise only the
  events and left-behind items whose branch or text contains it, and the cells and totals
  count only those. With no match, Clear filter.
- Rows fill in as reads arrive, with "Reading N of M repositories…" meanwhile, and the
  folders missing or failing to read after it (the failing ones in its tooltip). The week
  is read again when the tab shows a minute or more after its last read, or on Refresh.
- With nothing this week and nothing left behind: "Nothing this week"; with an empty
  library, a button to Home.

## The week

- A week runs Monday 00:00 to the next Monday in local time: `activity::week_start(time,
  offset)` takes the UTC offset in seconds. A daylight-saving change inside the week shifts
  its days by that hour.
- Each event has a `day`, 0 (Monday) to 6, counted from the week's start.

## What counts as yours

- Commits whose author email equals, ignoring case, the email git uses in that repository
  (`git var GIT_AUTHOR_IDENT`: `user.email`, `GIT_AUTHOR_EMAIL`). A repository without a git
  identity has no commits of yours.
- A commit is dated by its author date. `git log --branches --remotes` walks commits with a
  committer date in the week or later (`--max-age`), so a commit rebased this week but
  written earlier lands on the week it was written.
- Reflogs are local, so every branch move they record is yours.

## Events

| Kind | From |
|---|---|
| `commit`, `merge` | Your commits on every local and remote branch (`log --branches --remotes --source`, remotes' `HEAD` left out); `merge` when it has several parents. |
| `branch_created` | A branch reflog's `branch: Created from <x>` (`x` empty for `HEAD`). |
| `rebase` | `rebase (finish): refs/heads/<b> onto <oid>` (`-i` too); the text is the commit it went onto. |
| `fast_forward` | `merge <x>: Fast-forward`; the text is what the branch moved to. `pull: Fast-forward` brings others' work and is left out. |
| `shelf` | A shelf (stash) made that week; the text is its name. |

A commit's branch is the branch whose reflog recorded it (a `commit`, a merge commit or a
cherry-pick), so merged work stays on the branch it was made on; a commit made elsewhere
(fetched) takes the ref the log walk reached it from. Events come newest first.

## Left behind

Read whatever week is shown, in every library repository (open ones included):

- **Uncommitted:** each worktree (bare and prunable ones skipped) with changed files,
  ignored files left out; dated by the newest modification time of its first 200 changed
  files.
- **Unpushed:** a local branch with an upstream (not gone) that is ahead of it as of the last
  fetch; dated by its last commit.
- **Never pushed:** a local branch without an upstream whose last commit is under 30 days
  old, counting its commits that no remote branch and no branch with an upstream has
  (`rev-list --count <tip> --not --remotes <tracked branches>`), so a branch cut from an
  unpushed `main` does not repeat `main`'s commits. A repository without remote branches
  has none.
- **Shelf:** every shelf, with its name and when it was made.

They come uncommitted first, then unpushed, never pushed and shelves, each newest first.

## Reads

- One background read per repository (`ACTIVITY_JOB_LABEL`, background priority), at most
  two at a time (`ACTIVITY_JOBS`), so open tabs keep their workers. Each read runs
  `git var`, `for-each-ref`, `log`, `log --walk-reflogs --branches`, `stash list`,
  `worktree list`, `status` per worktree, `for-each-ref` for the branches and one
  `rev-list --count` per recent branch without an upstream. Nothing is fetched, watched or
  written.
- `Runtime::load_activity(start, now)` queues every library entry and returns them in
  library order; each result arrives as `RuntimeEvent::ActivityLoaded`. Asking for another
  week drops the last week's results, and a read of the old week that finishes later is
  dropped too.
- A missing folder reads as `missing`; the first failing read is kept as `error` with what
  the others found.
- gdext: `Core.activity_week_start(time, offset)`, `Core.load_activity(start, now)`,
  `Core.activity(path)` and the `activity_ready(path)` signal.
- `gitbello-cli activity [--week YYYY-MM-DD] [--utc-offset <minutes>] <repo>...` prints the
  same reads with their times (read-only).
