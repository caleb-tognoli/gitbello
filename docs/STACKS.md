# Stacked branches

A stack is a chain of local branches each built on the one below it:
`main › feat-a › feat-b › feat-c`. gitbello knows which branch sits on which,
shows the stack as a bar over History and Changes, and moves (Restack) and
pushes (Push stack) the whole stack together, across worktrees.

Code: the model in `gitbello-core/src/stack.rs` and `restack.rs`, the git work in
`runtime/stack.rs` and `runtime/restack.rs`, the bindings in
`gitbello-gdext/src/stack.rs`, the UI in `godot/app/stack/` (`StackBar`,
`StackChip`, `StackActions`, `StackFlows`, `StackRow`). CLI:
`gitbello-cli stack`, `restack`, `stack-push`.

## Links

- A link (branch → parent, plus the parent's tip when last seen inside the
  branch) lives in the repository's local git config:
  `branch.<name>.gitbelloParent` / `branch.<name>.gitbelloParentTip`, so
  `git branch -m` carries it and `git branch -d` drops it. An empty
  `gitbelloParent` marks a branch taken out of its stack by hand.
- A link is inferred only from where a branch was created: its reflog's first
  entry (`branch: Created from feat-a`), when `feat-a` is an unmerged local
  branch that is not a base and the starting commit is still in the branch.
  It is recorded silently then, and its tip refreshes while the link holds. A
  branch that merely contains another's commits gets no link.
- Everything else is linked by hand: **Stack on…** opens the branch list in a
  pick mode ("Stack feat-a on", leaving out the branch and those above it);
  **Remove from stack** clears the link.
- A stack's **base** is the default branch, or a shared-looking name
  (`develop`, `trunk`, `release/*`), at its bottom. It is not a member: a
  worktree on the base shows no bar. Restack goes **onto** the newer of the
  local base and its upstream (`origin/main` as last fetched when local `main`
  is only behind it, else `main`).
- Actions work on chains. A branch with several children is a fork: the bar
  shows `+N` after it, Restack moves every branch above it (one replay per
  tip, one undo) and Push stack covers every branch.
- The stacks are read again after a refs change (a commit, a branch moved,
  created, renamed or deleted, a fetch), a link edit or a push; status
  refreshes do not read them.

## Stack bar

A row over History and Changes while the worktree's branch is in a stack: the
stack icon, `main › feat-a › feat-b › feat-c` chips and ⋯ (the Stack actions).
It wraps when narrow.

- Each chip (`StackChip`) shows the branch and the commits it adds; the current
  branch is outlined; a merged branch has a merged badge; `+N` after a fork
  lists the other branches. A click opens that branch's menu (with Stack ▸);
  the card says "2 commits on feat-a", "Also on this branch" for a fork,
  "Base of the stack" for the base.
- **Out of date is a mark.** A branch whose parent's tip is no longer in its
  history (the parent was edited, rebased or pulled) gets an amber mark, its
  card adding "Out of date with feat-a · Restack". There is no strip, so
  iterating on a lower branch never nags.
- **Merged is a strip.** A lower branch found merged (plain or squash, the
  Delete worktree check) shows "feat-a was merged" with Restack and × in the
  worktrees of the branches above it; × remembers that merge.
- **Paused note.** While a Restack waits on conflicts in another worktree, the
  repository's other worktrees show "Restack paused at feat-b" with Show,
  which selects that worktree.
- **Undo strip.** After a Restack that ended in this worktree: "Restacked 3
  branches onto main" (the moved branches in its tooltip), **Delete feat-a**
  when a merged branch left the stack and still exists (Delete merged ▾ with a
  row each for several), **Undo** and ×. It stays while Undo can put the
  branches back. A Restack that stopped (Abort, or a worktree that changed
  under it) reads "Restack stopped: 1 branch moved".
- One of these rows at a time: the undo strip, else the paused note, else the
  merged strip. A merge the last Restack here took out of the stack never
  shows its strip again, × on the undo strip included.
- Nothing runs by itself.

## Restack

Restack does whatever the stack needs: it moves the bottom branches onto the
newer base when the base moved, replays a branch whose parent was edited
`--onto` the parent's new tip from the tip it last saw, and drops merged
parents (their children go onto the base and are linked to it).

### The check dialog

**Restack…** (`stack.restack`) opens the check dialog
(`StackFlows.restack`). The check (`load_restack_check`, a read job) replays
every moving branch bottom up on throwaway commits (`merge-tree --write-tree`
and an unreachable `commit-tree` per commit). The dialog opens once the check
arrives, or after 0.2 s with a spinner row.

- Title "Restack onto main". One row per branch (`StackRow`), bottom up: a
  merged branch first, dimmed, "merged · leaves the stack"; then each branch
  that moves with its facts as badges: "3 commits" (or "Stops at abc1234
  “subject”" in red where its replay conflicts, "after the conflict" for the
  branches above it), "2 pushed" in amber (the pushed commits it rewrites:
  Push stack then force-pushes them), "1 dropped" (already in what it goes
  onto), "onto main" when its parent left the stack, and the worktree that
  moves with it (a folder badge). Branches already up to date are left out.
- **Runs here:** when the conflicting branch is checked out nowhere, its rebase
  runs in this worktree, switched to it: "Runs here: switches this worktree to
  feat-b".
- **Blockers** are named in amber and grey the button with the first as its
  reason: a worktree of the stack with local changes ("wt-b has local
  changes", worktrees not open in the app included), one in the middle of an
  operation ("wt-b: rebasing"), or a Restack already paused. Restack
  in the menus is greyed for the same reasons ("Stack is up to date", "Restack
  paused at feat-b", "wt-b has local changes").
- The button reads "Restack 3 branches", or "Restack and resolve…" when it
  will stop on a conflict. Nothing to move leaves "Stack is up to date" and
  Close.

### Applying

- **Conflict-free:** the commits are replayed again for real (author and
  message kept, you as committer). Branches checked out nowhere move in one
  guarded `update-ref --stdin`; a branch checked out in a clean worktree moves
  there as a checkout moves it (`read-tree -m -u`), so its files follow and what is
  staged stays staged.
- **Changed since the check:** the apply checks again first. A worktree that
  changed meanwhile stops it before anything moves: the error toast names it
  ("Nothing moved: wt-b has local changes") and the dialog opens again with the
  new check, the blocker named. A stack whose refs moved gets "The stack
  changed since the check; check again".
- **With a conflict:** the branches below the conflicting one move first. The
  conflicting branch is then rebased (`rebase --onto`) in the worktree where it
  is checked out, or in this one switched to it (Runs here). gitbello selects
  that worktree on Changes at the first conflicted file, with the rebase
  banner naming the Restack: "Restacking: rebasing feat-b onto feat-a", the
  dimmed part saying "feat-c follows after Continue" (or "feat-c, feat-d
  follow after Continue"). The resolver works as for any rebase. The paused
  Restack lives under `<common dir>/gitbello/restack`, so whichever worktree
  finishes it carries on.
- **Continue** (or Skip) in the banner finishes the rebase, then the core
  carries on (job `continue restack`): the branches above are checked and
  moved; another conflict pauses again and selects its worktree the same way.
  A worktree that switched to run a rebase goes back to its own branch at the
  end. The undo strip then shows in the worktree where Continue was pressed.
- **Abort** stops there: branches already moved stay moved, the rest stay as
  they were, and the undo strip ("Restack stopped: 1 branch moved") still puts
  back what moved. A rebase ended outside gitbello leaves the paused state
  stale; the next Restack drops it and the branches above read out of date.
- The operation log names the jobs Restack (its carry-on after Continue too),
  Undo restack and Push ([OPERATION_LOG.md](OPERATION_LOG.md)).

### Undo

**Undo** on the strip puts every branch back (in its worktree when checked
out, keeping local changes and what is staged) while each is still where Restack left it, all or nothing; a
branch that moved since is named and nothing moves. The toast reads "Put back 3
branches". **Delete feat-a** runs the usual delete flow: when the merged branch
is checked out in a linked worktree, Delete worktree for that worktree with the
branch ticked (the view moves to the main worktree first when it was the one
shown); in the main worktree or nowhere, Delete branch, which switches to the
base first when it is checked out here.

## Push stack

**Push stack** (`stack.push`) plans every branch of the stack
(`load_stack_push_plan`): a plain push for one ahead of its upstream, publish
(set upstream) for one without an upstream or whose remote branch is gone
(never a force push), and force-with-lease pinned to the remote branch as last
fetched for one rewritten after it was pushed. Branches behind or diverged from
their remote branch, mid-operation or without a remote are left out with the
reason; up-to-date and merged ones silently.

- Without a force push it pushes at once.
- With one, a confirmation lists every push: "Force push · 2" in amber
  (tooltip "Replaces origin/feat-a as last fetched (5 min ago)", without the
  age when the last fetch is not known), "Publish", "Push · 1", the branches left
  out dimmed with why, and "Force pushes replace the remote branches as last
  fetched, 5 min ago". OK reads "Push 3 branches"; its ▾ has **Push without
  force pushes** (greyed "Nothing else to push" when only force pushes are
  planned).
- One toast names what was pushed and what was skipped: "Pushed feat-b, feat-c
  · feat-d skipped: behind, pull first · feat-a not force-pushed".
- Greyed "Nothing to push", or "No remote (Repository → Remotes…)".

## Landing a stacked branch

**Land…** on a stacked branch's worktree starts on the branch below it, or on
the stack's base for the bottom one. With branches stacked on it ("1 stacked on
it"), its folder and branch are kept unless turned on
([UX.md](UX.md#land)). Once the bottom branch landed, the merged strip offers
Restack as after any merge.

## Merge dialog: Move branches above

Rebasing the bottom branch of a stack (its parent is the base) onto the base
or Restack's onto, the merge dialog shows **Move branches above (N)** under the
source row, on by default ([UX.md](UX.md#merge-and-rebase)).

- On: the Restack check's rows for the other branches (as in the check
  dialog), "Runs here" and blockers under it; the button reads "Restack 3
  branches" (or "Restack and resolve…") and runs Restack for the stack. Local
  changes in a stack worktree grey it, naming the worktree; they are not
  shelved.
- Off: a plain rebase of this branch; the branches above get the out-of-date
  mark.
- No box for a branch higher in the stack, onto any other branch, or for a
  branch in no stack.

## Placement

Stack ▸ in the Worktree menu and in every local branch's menu (the branch list,
History's labels, the bar's chips), ⋯ on the bar and the palette: Restack…,
Push stack, Stack on…, Remove from stack. A branch outside any stack offers
Stack on… alone; the base, remote branches and tags offer none. Never in
Sync ▾ (the current branch only). No default shortcuts.
