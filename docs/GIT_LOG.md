# Git log

What gitbello did, on the Git log tab: a row per action, with the git commands it ran and
what they printed. The [Operation log](OPERATION_LOG.md) is the other log: per repository,
what moved the branches, also outside gitbello, with Restore.

Core: `gitbello-core/src/action_log.rs` (the model), `action_log/` (`file.rs` saving,
`text.rs` cleaning output, `timeline.rs` the rows) and `runtime/git_log.rs` (which jobs are
actions, the filter). UI: `godot/app/git_log/`.

## The tab

A page kind (`&"git_log"`, UX.md Repo tabs): Ctrl+Shift+L, View → Git log, the palette or
its tile in Home's Views open it, at most once.

```
[All repositories ▾] [⊗ Failed  2] [ Filter actions, commands and output        ⚙ ]
 Today                                              │ ⊗ Push main                 [⧉]
 ◌ Fetch          origin        gitbello  4 s   [×] │ Today 14:32:07 · 1.2 s · gitbello
 ⊗ Push           main  rejected  gitbello   14:32  │ The remote has new commits
 ▸ 42 in background                                 │ ▸ 3 checks
 ✓ Commit         Fix the caret   gitbello   14:30  │ git push origin main   1.1 s   exit 1
 Yesterday                                          │  ! [rejected] main -> main (fetch first)
```

- **A row** is one job: the state's icon, the verb (`JobVerbs`, shared with the Operation
  log), what it acted on, the error of a failed one, the repository's chip and the time.
  One object shows its name (a commit its subject), several their count ("3 files"); a job
  without one shows its main git command. Newest first, under a header per day.
- **Actions and background.** An action is a write job, a Fetch, a worktree's setup or a
  saved patch. Everything else, and the few writes gitbello starts by itself
  (`AUTOMATIC_WRITES`), is background: folded between the actions into "42 in background",
  which opens in place (Enter, a click, Right). Options → Background: Hidden leaves the
  folds out; the choice is saved. A background job that fails, an auto-fetch too, gets a row
  of its own; the same failure again right after, in the same repository, adds to that row
  ("×12", with its first and last time).
- **Failed** means the job failed. A check that answers by its exit code
  (`git merge-base --is-ancestor`) is no failure, and neither is a stopped job.
- **Running actions** stay on top with a spinner and the elapsed time; Stop shows on those
  gitbello can cancel.
- **Details**, beside the list: when it ran, for how long and where, the error, then the
  commands. Commands that change something, and those that failed the job, show with their
  output; the read-only ones between them fold into "3 checks" (a click, or Enter on the
  row). A running action ends with the command git runs now. The text can be selected; Copy takes the commands and their output.
- **Filters.** The text matches rows (verbs in the app's language too), commands and
  output, and is marked in all of them. The picker lists one repository, its linked
  worktrees included. Failed lists failures only, with their count. A filter that leaves the shown
  action out shows the first one it lists.
- **Reading is never disturbed.** The selection stays on its action. A list scrolled down or
  under the mouse keeps its rows in place when new ones arrive; one left at the top
  follows the newest.
- **Row menu:** Stop, Copy commands, Copy with output, Open repository.
- **Clear log…** (the tab's menu and the palette, `git_log.clear`) asks, then forgets
  every row of every repository.

An error toast's **Details** window (`ErrorDetails`) has Show in Git log: it opens the tab
at the action that failed and drops the filters that would hide it. The error carries the
row's id (`run`, 0 when no job of the log caused it: no button then).

## What is kept

- Actions and failures of the last 14 days (`KEEP_DAYS`), in the file `git-log` beside the
  UI state. Successful background work stays in memory, 3,000 jobs at most, until the app
  closes.
- The file is read the first time the tab opens (job `read git log`), so a launch pays
  nothing. An action is appended in one write as it ends, so several gitbello processes can
  share the file. Reading drops what is too old and keeps the file under 8 MB.
- Before anything is kept, URLs lose their credentials and progress lines are dropped; a
  command's output is cut to 16 KB (its start and end stay). Answers to sign-in prompts never
  reach the log ([ASKPASS.md](ASKPASS.md)).

## How commands find their action

The job scheduler starts a run (`ActionLog::begin`) before a job and ends it with the job's
result. While the job runs, a thread-local names the run, and `GitRunner` adds each command
to it; helper threads take it along with `carry_run`. A job names its object with
`ctx.about(Object…)` or when it is queued. The app-wide list of commands (`CommandLog`, 500
of them) is separate, for tests and `gitbello-cli`.

`AppCore.git_log_changed` tells the tab something changed; it then asks for the rows on
screen (`git_log_rows(start, count)`), never the whole log.
