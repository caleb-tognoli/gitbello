# Compare

Compare two states of a repository: branches, remote branches, tags, commits or the working copy, or two versions of a branch commit by commit ([Versions](#versions)).

```
[ ⎇ main ▾ ] ⇄ [ ⎇ feature ▾ ]  ↑5 ↓2      [ Changes | Versions ] | (🕘)
+------------------------+------------------------------------------+
| All changes            | selected commit's details (as History)   |
| Only on feature (5)    +--------------+---------------------------+
|  Improve login         | files        | diff                      |
|  Add token refresh     |              |                           |
| Only on main (2)  [Include]           |                           |
|  Bump deps             |              |                           |
+------------------------+--------------+---------------------------+
```

## Sides

- Left is the base, right is what is compared; the diff reads left → right. Either side is any revision git resolves (branch, remote branch, tag, hash, `HEAD~3`); the right side can also be **Working copy** (tracked changes and untracked files, as in Changes). ⇄ swaps them.
- Each side is a chip button with the ref's icon that opens a filterable picker (`compare_picker.gd`): Working copy (right side only), local branches, remote branches, tags, recent commits (listed by subject: History's top 20, or, while History has loaded none, HEAD's newest 20 read for the picker, `RepoSession.load_recent_commits`; the commit shown now is added when it is not one of them). The text filters the rows. A revision git knows (a hash, `HEAD~3`, `v1.2^`) lists its commit under **Commit**, its subject and short hash (`RepoSession.find_revision`, 150 ms after the last key; not for a listed ref's own name, nor for a commit already listed, which is selected instead), and picking it picks that commit, not the expression: it stays on it. Text that matches nothing lists nothing, and closing the picker then changes nothing. Enter takes the selected row; with none listed yet it waits for git's answer and takes the commit. File history's start chip, Search's version button (docs/SEARCH.md) and the picker here are one and the same. A side that is a plain commit shows its subject (the hash in the tooltip); lists, chips, menus and toasts name commits by subject.
- **Since the fork** is what All changes shows: `merge-base(left, right)` diffed against the right side (what the right side added since it split off, like a pull request). The "Only on <left> (N)" header has an **Include** pill at its right (outlined off, filled on; `compare.full_difference`, "Include the left side's commits"): off, the left side's commits are dimmed; on, All changes is the full difference from the left side's tip (so those commits show undone, as its tooltip says). Clicking it from a commit selects All changes. Unrelated histories keep it on, locked.

## View

- A *Compare* view joins the switch only while a comparison is open, with a close × on its tab. One comparison per worktree: opening another replaces it. Not restored on restart. Compare keeps its own diff slot, so the History and Changes selections are untouched.
- **Bar:** at the left, the two side chips (bordered, with a ▾ for the picker) with ⇄ between them and the ↑↓ counts; at the right, **Changes | Versions** (a quiet switch: the chosen one raised), a divider, **Merge…**, **Pull request** (Merge request on GitLab: Create pull request for the right side's branch into the left side's, shown when both sides are branches on a remote with web pages; its tooltip says what it pushes first) and a Recent button (`compare.recent`) that opens a popover of the repository's last 5 comparisons (kept per repository in its UI state, with the Include setting and the subjects of commit sides; the one open is skipped). A line under the bar. **Merge…** (`compare.merge`) while the left side is the checked-out branch and the right side a branch, tag or commit: it opens the merge dialog on the right side, greyed with why when there is nothing to merge ("main already has everything in topic") or an operation is in progress.
- **Left:** the commit list (`CompareCommitList`, a `CommitList` with History's two-line rows without the graph): All changes ("N changed files"), then "Only on <right> (N)" and "Only on <left> (N)" as one-line section headers with a fold arrow (a click folds the section, moving the cursor to All changes when its commit is folded away; the cursor skips section names). The list stops at 2000 commits with a "More commits are not listed" row.
- **Right:** the selected commit's details (`CommitHeader`, without a merge's parent links, which navigate History; Copy through `compare.copy_hash`) over its files beside the diff. All changes shows every file of the comparison, without a details block. Narrowing to a commit compares it with its first parent (a root commit with the empty tree). The details' height and the files' width follow History's.
- **Files:** like Changes without checkboxes: status letters, renames as old → new, the filter field (a filter in double quotes names one exact path, or one renamed from it: `compare::filter_files`). The diff is read-only and keeps the diff modes, the minimap and the image viewer. File rows have no `+N −M`; the list header keeps the totals. Large ranges stay in Rust: the list is fetched in slices.
- **Refresh:** a working-copy side refreshes with the file watcher like Changes; ref sides refresh when refs move (commit, fetch, checkout). The selected file and commit are kept when they still exist.

## All files

- **The toggle:** **Diff: One file / All files** in the filter field's options popover (beside **Show: List / Tree**: [UX.md](UX.md#file-lists-as-a-tree)), **All files** in the palette (`compare.all_files`, "Show all files of the comparison") shows every file of what the commit list selects (All changes, a commit, a Versions pair's interdiff with its Message card) as cards in one scroll in the diff's place, like History's All files ([HISTORY.md](HISTORY.md#all-files)). Saved (`compare_all_files` in the config), apart from History's; one file is the default.
- **Cards and the list:** the cards follow the file list's order (the tree's, folders first, when it shows as a tree; a folder row selects its first file's card, and a card under a closed folder selects the folder) and its filter; Folded files groups show as group rows and a closed group's files are not in the scroll. Selecting a file puts its card at the top (opening it); scrolling selects the file under the sticky header. Another commit or comparison reads the cards again from the top. **Collapse all** and **Expand all** (`compare.collapse_all`, `compare.expand_all`, the header menu and the palette, greyed with "Turn on All files" otherwise).
- **Menus and actions:** a card header's right-click is the file's menu (Save as patch…, Restore from a side; none on Message), its lines' the diff menu. The diff actions act on the focused card. Find in file and F7 go across every file of the comparison ([DIFF_VIEW.md](DIFF_VIEW.md#all-files-cards)); a working-copy side's cards load again when their file changes.

## Versions

Two versions of a branch (before and after a rebase, your branch and its rewritten upstream), commit by commit: `git range-diff`, in the same view.

```
[ ⎇ old ▾ ] ⇄ [ ⎇ topic ▾ ]  ↑3 ↓3       [ Changes | Versions ] | (🕘)
| All changes                     | Message      | -+five            |
| 1 kept · 1 edited · 1 dropped · 1 added        | ++FIVE            |
|  Add x                  [Added] | long.txt     |                   |
|  Edit long             [Edited] |              |                   |
|  Add g (dimmed)       [Dropped] |              |                   |
|  Add e                          |              |                   |
```

- **Changes | Versions** in the bar (`compare.versions`, "Compare versions commit by commit") switches modes; Recent keeps the mode, a side picked from the picker and ⇄ keep it. The working copy is not a version: Versions is greyed for it ("The working copy is not a version"). Merge… and the Include pill hide; the side chips' tooltips say Old version / New version and the counts' tooltip counts each version's commits.
- **Pairing:** each version's commits since it left the default branch (`merge-base(side, <default base>)..side`), so a rebase onto a default branch that moved does not list its new commits as added; when a side is on the default branch, the commits only on each side (`merge-base(old, new)..side`); with unrelated histories, all of each side's. `git range-diff --no-color --no-notes --abbrev=40 -s` pairs them; merges are left out, as range-diff does. Over 200 commits on either side (`range_diff::VERSIONS_LIMIT`; pairing compares every commit with every other) the list says "Too many commits to pair (N and M)" and only All changes shows.
- **List:** All changes (the two tips' full difference), then a header counting the pairs ("1 kept · 2 edited · 1 dropped", zeros left out; a click folds it), then one row per pair, newest first in the new version's order, a dropped commit where it was. Edited, dropped and added commits have a chip in the change's colour (`CompareVersions` theme type); a dropped commit's row is dimmed and its chip is not. The row's tooltip says what the chip means.
- **An edited commit** lists what differs between its two patches, one row per file (`git range-diff --creation-factor=999 -U1000000 old^! new^!`, the interdiff with whole-file context, cut into hunks of 3 context lines): **Message** first when the message changed, then each file whose patch changed. The diff is a diff of patches: each line keeps its own `+`/`-`/` ` marker after the interdiff's (`-+five`, `++FIVE`), numbered by patch line. No Restore or Save as patch on them ("Shows how a patch changed"); Message has no file menu. A kept, dropped or added commit shows its own files, as in Changes mode, and cherry-pick and revert work on any commit (a dropped one can come back with Cherry-pick).

## Entry points

All actions, so also in the palette:
- Ref menus (branch list, ref chips, the "+N" popover): Compare ▸ **with current branch** and **with…** (the ref on the right, the other side's picker open).
- History: Ctrl+click a second commit selects two rows (the older one becomes the left side) → **Compare commits** in the commit menu and the details pane. A single commit's menu: Compare ▸ **with working copy** and **with…**.
- **Branch → Compare…** (Ctrl+Shift+C): the current branch on the left, the right picker open. A comparison opened only to pick its other side is replaced by the pick.
- File history's **Compare versions** opens Compare filtered to the file's exact path.
- The merge dialog's **Compare** shows the current branch beside what is merged ([UX.md](UX.md) Merge and rebase).
- The undo strip's **Compare** after a rebase, history edit, Absorb or fold-in made here (`commit.compare_versions`, "Compare before and after"): the branch before (left) and after (right), in Versions.
- **Sync ▾ → Compare versions** (`sync.compare_versions`) while the branch and its upstream diverged, in Versions: when you rewrote pushed commits (amend, rebase), the upstream → the branch; otherwise the branch → the upstream (it was rewritten elsewhere). The item shows only then; its tooltip names the two sides.

## Actions

- File menu: **Restore from <left>** / **Restore from <right>** writes that side's version into the working copy (a file missing on that side is deleted); the left side means its own revision (not the merge base) and, while narrowed, the commit's parent or the commit. Backed up first; the toast offers Undo, as for discard. Disabled for a side that is the working copy.
- **Save as patch…** writes a patch file `git apply` / `git am` read: All changes' menu (`compare.save_patch` with no commit selected) saves the comparison as the Include setting shows it as a plain `git diff --binary` (a working-copy side's untracked files as new files, through intent-to-add entries in a scratch copy of the index; the real index is untouched); the commits' menu saves the selected commits, oldest first, as `git format-patch` mails (author, date and message kept; a merge commit is refused, "Merge commits can't be saved as a patch"); the file menu's (`compare.save_file_patch`) saves the current file as the list shows it (a rename with its old name). History's commit menu has it too (`commit.save_patch`, one commit; with two selected, "Compare the commits to save a patch"). The native save dialog starts in the folder the last patch went to (the app-wide UI state, first beside the repository) with git's names: `0001-<subject>.patch`, `main-vs-topic.patch`, `auth.rs.patch`. The job writes the file from core, so the text never reaches GDScript; the toast offers Show in folder. No Copy as patch.
- Commits: select commits not reachable from HEAD → **Cherry-pick onto <current branch>**, oldest first, through the merge dialog's cherry-pick mode (its check, Commit or Leave in Changes; [UX.md](UX.md) Merge and rebase) and the cherry-pick banner. A multi-commit cherry-pick refuses merge commits (one merge alone keeps the mainline-1 flow), and finishing a conflicted step through gitbello's commit continues the rest of the sequence.
- Commits: select commits HEAD has → **Revert on <current branch>** (`compare.revert`, "Revert selected commits…"), asking "Revert 3 commits on main, newest first?", then `revert --no-edit` newest first so later changes come off before the ones they build on (one commit alone goes through History's Revert flow, a merge against its first parent). A merge commit among several is refused ("Revert a merge commit alone"); a commit HEAD lacks greys it ("“x” is not in main"). Conflicts stop in the revert banner and Continue reverts the rest.
- Either run of several commits is undone whole from the undo strip ("Reverted 3 commits · Undo", "Cherry-picked 3 commits · Undo"), also after it stopped on a conflict and was finished ([UX.md](UX.md) Undo commit strip).

## Core

- `compare.rs` (sides, resolve, merge base, counts, the file list with stats and renames, `filter_files`), `backend/compare.rs` (`git merge-base`, `rev-list --left-right --count`, a left-right log for the two commit sections, `diff -z -M --raw --numstat <base> <right>`; against the working copy `diff <base>` plus untracked files from status), `runtime/compare.rs` (the comparison a worktree shows, its selected commit and diff slot). File diffs between any two sides are `DiffTarget` kinds (tree vs tree, working copy vs a commit). All reads, run as jobs.
- `gitbello-cli compare <repo> <left> <right|--working> [--fork|--exact] [--file <path>]` for headless checks.
- All files: the comparison shown is the `compare` host of `runtime/stream.rs` (its files in `compare.rows()` order, the focused commit's or pair's when narrowed); `gitbello-cli stream <root> <right|working> --compare <left>` drives it headless.
- Versions: `range_diff.rs` (pairs and interdiff parsing; the interdiff's sections as unified diffs; the message at the reserved path `.git/message`), `backend/range_diff.rs` (the ranges, `rev-list --count --no-merges`, `range-diff -s`, the pairs' commits through the side log, the interdiff), `DiffKind::Interdiff` (old and new commit in the target's commit side). `gitbello-cli range-diff <root> <old> <new> [--base <ref>] [--pair N]` prints the pairs, or pair N's interdiff files.
- Save as patch: `patch.rs` (what a patch holds, the file names), `backend/patch.rs` (`diff --binary -M --submodule=short` with fixed prefixes; `rev-list --no-walk --parents` refusing merges, then `format-patch --stdout -1` per commit), `runtime/patch.rs` (`save_compare_patch`, `save_patch`, a `save patch` job); `gitbello-cli patch <root> --out <file> (--commits <oid>… | <base> <right|--working> [--file <path>]…)`.
