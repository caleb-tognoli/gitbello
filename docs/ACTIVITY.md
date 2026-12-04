# Activity

What you did across every repository of the library in one week, and the work left behind
in them, on the Activity tab. Core: `gitbello-core/src/activity.rs` (the model and `read_activity`) and
`backend/activity.rs` (the git reads); the runtime queues one read per library repository.

## The tab

A page kind (`&"activity"`, UX.md Repo tabs): View → Activity, the palette or its tile in
Home's Views open it, at most once; no default shortcut. UI: `godot/app/activity/`.

```
[‹] [This week] [›]  Nov 23 – 29, 2026  │  [ Filter activity…                ] [⟳]
═══════════ (the loading line, while reads run) ═══════════════════════════════════════

           Mon 23  Tue 24  Wed 25  Thu 26  Fri 27  Sat 28  Sun 29   Left   ┌ This week                      [⧉] ┐
gitbello   ▓▓▓▓▓   ▓▓▓▓▓   ░░░░░   ▒▒▒▒▒   █████   ░░░░░   ┆   ┆     3    │ (○ 11 commits) (⑂ 3 branches) (▭ 2 …) │
api        ░░░░░   ▒▒▒▒▒   ░░░░░   ▒▒▒▒▒   ░░░░░   ▒▒▒▒▒   ┆   ┆     1    │ Left behind (4)                    │
                                                                        │ gitbello                           │
                                                                        │ ✎ tabs                 2 files  3h │
                                                                        └────────────────────────────────────┘
```

- **The grid**: a row per repository with an event that week or something left behind,
  the most events first. Names trim with an ellipsis past the name column; two
  repositories with the same name show their parent folders (`Paths.short_labels`), and
  the name's hover card has the full path. Each day's cell is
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
  repositories), then the rows: with nothing picked every item left behind. Events sit
  under a subheading per branch (its icon and name, the middle trimmed when long), the
  branch with the latest event first; where repositories mix (a day, the week's Left
  behind) each repository is a bold heading with a line above all but the first. A row is
  its kind's icon, what it is in clear (the subject, the shelf's name; a left-behind
  item's branch, or its worktree's folder), muted for a branch move ("Created from
  origin/main", "Rebased onto 511c10f", "Fast-forwarded to feat"), a left-behind amount
  muted ("2 files", "3 commits"), then the time or age, always shown: the text trims with
  an ellipsis instead. Past 50 rows a heading ends in "N more". A row's hover card has the
  whole text, then what happened (Committed, Merged, Created branch, Rebased,
  Fast-forwarded, Shelved; Uncommitted, To push, Never pushed) with the branch and the
  repository, then the short hash and time, or the worktree's folder. The panel takes the
  width the grid leaves (at least 400 px; the page is at most 1600 px wide), and goes
  under the grid when the window is too narrow for both.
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
- Rows fill in as reads arrive. A repository not read yet is a placeholder row (faint
  cells and Left, not pickable), as many as the grid shows at once, in library order; once
  every repository's events are in, rows sort by events, so a row with none whose loose
  ends are still read sits at the end and only ever leaves from there. A Left cell still
  being read is a placeholder too. The loading line runs along the top while reads run;
  meanwhile the summary says "Reading…" instead of "No activity", and Left behind ends in
  "Reading…". Repositories that failed to read are counted ("1 could not be read", their
  names in its tooltip); missing folders and idle repositories are left out silently.
- Paging keeps the week shown, faded, until the new week's events are all in, then swaps
  it in place; the loose ends already read are kept. The week is read again, loose ends
  included, when the tab shows a minute or more after its last read, or on Refresh.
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

Read as of now, in every library repository (open ones included), and kept to the week
shown (`activity::left_for_week`): the current week lists everything still open; a past
week only what was last touched in it (by the dates below; an undated item only in the
current week).

- **Uncommitted:** each worktree (bare and prunable ones skipped) with changed files,
  ignored files left out; dated by the newest modification time of its first 200 changed
  files.
- **Unpushed:** a local branch with an upstream (not gone) that is ahead of it as of the last
  fetch; dated by its last commit.
- **Never pushed:** a local branch without an upstream (whatever its age), counting its
  commits that no remote branch and no branch with an upstream has, so a branch cut from an
  unpushed `main` does not repeat `main`'s commits; dated by its last commit. One
  `rev-list --parents --stdin --not --remotes` call (the tips, then `^<tracked branch>`
  lines, on stdin) lists those commits for every branch at once, and each tip counts the
  ones it reaches. A repository without remote branches has none.
- **Shelf:** every shelf, with its name and when it was made.

They come uncommitted first, then unpushed, never pushed and shelves, each newest first.

## Reads

- Two background reads per repository (`ACTIVITY_JOB_LABEL`, background priority), at
  most two at a time (`ACTIVITY_JOBS`), so open tabs keep their workers: the week's events
  (`activity::read_events`: `git var`, `for-each-ref`, `log`, `log --walk-reflogs
  --branches`, `stash list`; tens of milliseconds) and the work left behind
  (`activity::read_left`: `stash list`, `worktree list`, `status` per worktree,
  `for-each-ref` for the branches and one `rev-list` for the never-pushed counts). Every
  repository's events are read before any left-behind work. Nothing is fetched, watched or
  written. `activity::read_activity` does both, for the CLI and tests.
- `Runtime::load_activity(start, now, left)` queues every library entry and returns them in
  library order; each read arrives as `RuntimeEvent::ActivityLoaded`. The left-behind work
  is kept across weeks and read again only with `left` (Refresh, a stale tab) or when a
  repository has none yet. Asking for another week drops the last week's events, and a read
  of the old week that finishes later is dropped too. `Runtime::activity(path)` combines
  what has arrived (`events_read`, `left_read`) with the left-behind work kept to the week;
  `Runtime::activity_busy()` says reads are queued or running.
- A missing folder reads as `missing`; the first failing read is kept as `error` with what
  the others found.
- gdext: `Core.activity_week_start(time, offset)`, `Core.load_activity(start, now, left)`,
  `Core.activity(path)`, `Core.activity_busy()` and the `activity_ready(path)` signal.
- `gitbello-cli activity [--week YYYY-MM-DD] [--utc-offset <minutes>] <repo>...` prints the
  same reads with the time of each part (read-only).
