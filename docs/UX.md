# gitbello UX

How the main workflows look and behave. Architecture is in [ARCHITECTURE.md](ARCHITECTURE.md); diffs, history, Compare, syntax colours and menus have their own docs (linked below).

## Window layout

```
File  Edit  View  Repository  Branch  Commit  Worktree  Help
[• gitbello  x] [spritesheetbelli  x] [⌂ Home]               <- repo tabs
[⎇] ( main  2 ↑1 ) | ( login  1 ) ( docs-pass )            <- worktree strip
[ Branch: main          v ]  [ Push ↑1        v ]  ( Changes 3 | History | Shelves )
[ Merging feature/login into main · 2 conflicts   Continue  Abort ]  <- only during an operation
+---------------------------+---------------------------------------+
| file list / commit graph  | diff of the selected file, or         |
|                           | commit details + files + diff         |
|  commit box (Changes)     |                                       |
+---------------------------+---------------------------------------+
```

## Menu bar

Built from the action registry with `ActionMenu` (see [MENUS_AND_TOOLTIPS.md](MENUS_AND_TOOLTIPS.md)): disabled items are greyed with the reason as their tooltip, and every item shows its shortcut. The top row uses compact 13 px text; dropdowns stay at 14 px. F10 opens File on Windows/Linux, and Alt plus the localized menu's initial opens a menu (unique letters per language); native macOS menus keep platform behaviour. The menus are File · Edit · View · Repository · Worktree · Branch · Commit · Help.

## Repo tabs

One tab per repo, never per worktree; the title is the repo name. Besides repositories a tab can hold one of the app's own pages (Home, Activity: docs/ACTIVITY.md), each open at most once, with its icon and name.
- An attention dot shows the most important state across the repo's worktrees: conflict or operation in progress (error colour), then changed files (modified colour), then ahead/behind (accent). Its tooltip lists each worktree with its state.
- A small spinner shows while any job of the repo runs.
- The tab-strip **+** opens Home in a Home tab.
- Every tab can be dragged anywhere; a new repository tab opens last, or before a Home tab that sits last. Open tabs (pages included) are saved in their order with the selected one and restored at launch; Ctrl+W, Ctrl+Tab and Ctrl+Shift+Tab work on every tab.
- Opening a linked worktree's path (open dialog, recent list, command line, drag and drop, restored tabs) focuses its repo's tab and selects that worktree's chip.
- In code a page kind is a `TabPage` (kind, title, icon, node) registered with `Main.add_page_kind` and opened with `Main.open_page(kind)`; the config's `open_tabs` saves it as `page:<kind>`.

## Untrusted folders

git refuses a repository whose folder another account owns (other drives, network shares, `\\wsl$`, folders copied from another machine) until it is listed in `safe.directory`. gitbello says so instead of a generic failure:
- The repository's tab shows **Not trusted**, why, and **Trust this folder** (also in the palette while it applies); Home's row shows **Not trusted** with **Trust**.
- Trusting adds the folder git names to `safe.directory` in the global git config (`git config --global --add`, the click is the consent), then opens again every tab and reads again every Home row git refused. Each worktree folder is trusted on its own, when it is opened.

## Home

One page for finding, opening and adding repositories, and for the app's own views: a Views section above the filter holds a tile (icon and name) per page kind that asks for one (`TabPage.tile`; Activity, docs/ACTIVITY.md); the filter finds repositories only, so Views stay while it has text. It fills the window when no tab of any kind is open and opens as a Home tab from the tab-strip **+** or Ctrl+N. There is at most one Home tab; **+** opens it last, or focuses it where it was dragged. Choosing a repository turns the Home tab into that repository's tab (in its place), or focuses its tab and closes Home when it is already open. Middle-clicking a row or card opens it in a new tab and stays on Home (Home filling the window becomes the Home tab); an already open repository is left as it is. The Home tab is saved and restored with the other tabs; when it is the only tab left (the others closed, or nothing else came back at launch) Home fills the window again.

```
Views
 +------------+
 | o Activity |
 +------------+

[ Filter repositories…                          ]       [ + Add v ]

Recent
 +-----------+ +-----------+ +-----------+ +-----------+
 | gitbello  | | api       | | site      | | godot-x   |
 | main  •   | | dev  ↑2   | | main      | | ! missing |
 | 2 min ago | | yesterday | | 3 days ago| | Locate…   |
 +-----------+ +-----------+ +-----------+ +-----------+

All repositories (34)                     Sort: Name v   Group: Folder v
 * gitbello   C:/caleb/dev/gitbello   main •    open
   api        C:/work/api             dev ↑2                         ...
   > C:/caleb/oss (12)
   cloning tokio  [#######---] 64%                              Cancel
```

- **Filter field**, empty and focused each time Home shows: matches names and paths in any case. Enter opens the first match; ↑ ↓ move through the list (rows scroll into view; Up on the first row goes back to the filter).
- **Recent:** the 8 most recently opened repositories as cards, in equal columns clear of the scroll bar: name (or display name), current branch, attention dot (the tab dot's rules), ↑↓ from the last fetch, and when it was last opened. Repositories with the same folder name are told apart by parent folders (`Paths.short_labels`), here and in File → Open recent.
- **All repositories:** the whole library, sortable by name, last opened or path, flat or grouped by parent folder (collapsible). Pinned repositories come first. Rows show name, path (dim), branch, dot and ↑↓, and "open" when the repository has a tab.
- **Row actions** (the ⋯ button and right-click; registered `home.row_*` actions, hidden from the palette): Open, Pin / Unpin, Rename… (display name only; the folder is not touched), Change location…, Show in file manager, Open terminal, Copy path, Remove from list. Remove never touches files and its toast offers Undo; for a repository with an open tab it asks first ("Remove and close tab").
- **Change location** takes a folder that must be a git repository (a worktree or subfolder resolves to its repository as everywhere else). A different root commit gets a warning ("This looks like a different repository") with Use anyway. The display name, pin and per-repo UI state move with it, and `git worktree repair` runs there so its linked worktrees find it again.
- **Missing folders:** the row says so, with Locate… (Change location) and Remove, instead of failing on open. Whether a folder is missing comes with the summary, so the main thread never touches a slow or gone drive.
- **Untrusted folders:** a repository git refuses because another account owns its folder (`safe.directory`) says **Not trusted** with **Trust**; see Untrusted folders.
- **Status** is read lazily for visible rows and cards only, as low-priority reads with `--no-optional-locks`, at most two at a time: branch, dirty, and ↑↓ against the upstream as last fetched. Home never fetches and never watches repositories without a tab.
- **Drag and drop:** a repository folder is added (and opened); a folder that is not a repository but contains some offers Scan.
- Opening a repository any other way (Ctrl+O, the command line, drop, palette, restored tabs) adds it to the library (`library_root`: a linked worktree or subfolder lists its main repository) and updates its last-opened time. File → Open recent and the palette read the library.

**Add ▾** (a menu button on Home; each entry is also an action, in File and the palette):

| Entry | Flow |
|---|---|
| **Clone…** | Repository URL, filled from the clipboard when it holds a git URL. Destination = the default clone folder (Settings) plus a folder name taken from the URL, editable. Options: branch (empty for the remote's default), with submodules. Runs in the background as a progress row on Home with Cancel and an inline error (a failed clone keeps a row with Retry and Dismiss); several clones can run at once. When done the repository joins the library; a toast offers Open, and the Home tab that started it opens it if nothing else was chosen there meanwhile. Then a background job writes its commit-graph (`git commit-graph write --reachable --changed-paths`) so History, File history and Blame load fast; it is silent unless it fails. |
| **Add existing folder…** (Ctrl+O) | The native folder dialog. A subfolder resolves to its repository root, and a linked worktree to its main repository with that worktree's chip selected. A folder that is not a repository offers **Initialize here** or **Scan inside**. |
| **Scan folder…** | Pick a root and a depth (default 3). A background job walks the folders without following links, skipping `node_modules` and the inside of `.git`, and stops descending at a repository (submodules are not listed). Linked worktrees fold into their main repository. Results come into a checklist: repositories already in the library are shown checked and disabled, bare ones start unchecked, the rest are checked; **Add selected**. |
| **Create…** | Name, location, initial branch (git's global `init.defaultBranch`, else `main`), an optional `.gitignore` template (bundled: Godot, Rust, Node, Python, Unity, Visual Studio; from github/gitignore, CC0) and an optional README. With either option it makes a first commit. No license picker. |
| **Initialize folder…** | `git init` in an existing folder with files, initial branch (as in Create), optional `.gitignore` template, optional first commit of everything. |

Dialogs of these flows put Cancel then OK on the right, like forms (`FormDialog.align_right`).

## Worktree strip

One row: a worktree icon (it opens the worktree list), then the chips: the main worktree's first, then the linked ones by folder name.
- A chip is borderless text (the shown one filled): the folder name without the repository's name in front (`shop-login` → `login`; core's `worktrees::short_name`), or for the main worktree a home icon and the branch checked out there (its short hash when detached; the folder is the tab's name), capped in width with "…", then one marker: a missing-folder, conflict/operation (in the conflict colour) or lock icon, else a dot when it has changed files. Its tooltip card has the folder, branch (or detached commit), path, changed and conflicted files, ↑ahead ↓behind, the operation and the lock reason. Middle-click shows its folder in the file manager.
- Selecting a chip switches the whole tab content. Each worktree keeps its own view, selection and scroll positions. Ctrl+1…9 select chips 1–9.
- Chip menu: Open in ▸ (terminal, file manager), Copy path | Branch ▸ (the branch menu of the branch checked out there, acting on that branch; none for a detached worktree) | Move… (Locate… while its folder is missing), Lock… / Unlock, Delete…. Delete is also offered for the shown worktree, which moves to the main one; it offers to delete its branch too, on by default, saying what it would lose, and its remote branch (see **Deleting branches**). Move…, Lock and Delete are not offered on the main worktree.
- **Move…** moves a linked worktree's folder (`git worktree move`). Its form is New worktree's folder row: the folder the worktree template gives its branch, ✎ to type one, the folder button, `-2`… when taken. When the folder already has that name, or the worktree is detached, the row starts as the field on its current folder and Move waits for a change ("Already here"). Greyed on a locked worktree ("Locked: unlock it first"); Locate… takes its place while the folder is missing. The worktree's own view closes first (unsaved diff edits are asked about) and the move runs from another worktree; a shown worktree shows again at its new folder, with its view, settings and commit draft. A program running from the folder stops it before anything moves, with the in-use toast's Try again. The toast "Moved login → auth-rework" has Undo, and Edit → Undo ("Undo move worktree", from any worktree of the repository) moves it back unless the old folder is taken again.
- **A missing folder.** Choosing a chip whose folder is gone shows "<path> This worktree's folder no longer exists." with **Locate…** and **Delete…** in place of a view (the menu bar's Worktree items act on it). Locate… (also on its menu) opens the folder dialog at the old folder's parent; the picked folder must be that worktree (its `.git` file names this repository's record of it), else it is refused ("wrong folder") with what it is (not a worktree, a repository, another worktree, another repository's), and `git worktree repair` links it again: the chip and view come back at the new folder. Delete… on a missing worktree only removes git's record ("Folder already gone") and still offers its branch. **Prune missing worktrees** (all of them, without asking) is in the Repository menu.
- The worktree list works like the branch popover: a filter (folder or branch; Enter chooses the first match, else the shown worktree; Enter on a filter that matches nothing opens New worktree named after the text, and the empty line says "No match · Enter: new worktree"), a scrolling list of every worktree with its marker, branch, changed files and ↑↓ (the shown one highlighted; right-click opens the chip's menu), and a footer: **New worktree…** (Ctrl+T), then an icon for Clean up merged worktrees….
- When the chips don't fit, they wrap onto a second line (`ChipFlow`); the worktree icon stays at the start of the first, and wrapped lines start beside it. Past two lines the strip scrolls vertically (the main worktree's chip too: Ctrl+1 and the worktree list still reach it), with a thin scroll bar while there is more; the worktree icon still lists all worktrees. Selection and chip-layout changes reveal the selected chip with minimal scrolling; unchanged refreshes keep manual scrolling.

## Branch button and popover

The big button shows the active worktree's branch ("Detached at abc1234" when detached) and opens a popover (Ctrl+B):
- A filter field, then one flat list where each branch appears once, each row with ↑↓, under plain section headers (nothing folds): Recent, then Local, then Remote. Recent is the current branch followed by the branches last checked out in any worktree (from the HEAD reflogs), five rows in all; Local is the other local branches A–Z. With five local branches or fewer, or no other branch checked out, there is no Recent and no Local header: the current branch comes first, then A–Z. Remote lists, A–Z, only the remote branches no local branch tracks. Names are shown in full with their prefix muted (`feature/`, `origin/`); a name too wide loses its prefix first. Each branch row has a branch icon, except the current branch uses a checkmark instead.
- The list opens with the current branch selected (nothing when it is not listed); while filtering, the sections keep their headers (empty ones are dropped) and the first match is selected. An unmatched search shows a quiet "No matching branches" message. Enter or a single click checks out; Alt+Enter opens the highlighted branch in a new worktree.
- In merge mode the current branch is left out, Recent holds five other branches and the current branch's upstream comes first in Remote.
- A branch checked out in another worktree has a worktree icon instead (its tooltip names the folder); choosing it selects that worktree's chip instead of checking out.
- A New branch button. Row menus are the branch menu ([MENUS_AND_TOOLTIPS.md](MENUS_AND_TOOLTIPS.md)); Delete on a row deletes it, like the menu. A new branch made from the current commit takes local changes along without asking.
- **Remotes and tags:** Repository → Remotes… and Tags… open management dialogs (add, rename, re-point, remove; create light or annotated, delete, push tags).

## Sync button

One big button whose action follows the active branch's state:

| State | Label | Click |
|---|---|---|
| No upstream | Publish branch (with the count of commits on no remote branch) | push and set upstream |
| Behind | Pull ↓N | pull with the configured mode |
| Ahead | Push ↑N | push |
| Diverged | Sync ↑M ↓N | pull with the configured mode, then push if the pull succeeded |
| Rewritten (diverged only by your own amend/rebase/reset) | Force push ↑M ↓N (warning icon) | the Force push confirmation, worded for the rewrite |
| Up to date | Fetch | fetch |

- The counts are pills (an arrow icon and the number): commits to push in the accent, commits to pull in amber. The same pills show ahead/behind everywhere: worktree chips and their tooltips, the branch list, Home and the "No local changes" suggestion. Without an upstream (or with a gone one), outgoing commits are those on no remote branch (`rev-list HEAD --not --remotes`); without any remote branch nothing counts.
- Its tooltip is a card: the action and its shortcut (Ctrl+Shift+Y), "1 commit to origin/main", "Fetched 3 min ago", and "Auto-fetch paused · metered connection" while auto-fetch waits for a metered connection to end (Settings → General → Auto-fetch on metered connections turns that off).
- While a job runs the button keeps its width and says one short verb ("Pushing…") with a progress line; what runs and git's progress text are in its tooltip. The ▾ part then offers Cancel.
- With the default pull mode `ff-only`, a diverged pull cannot succeed, so a click shows the fix toast (Pull and merge / Pull and rebase) straight away and the push follows the chosen pull.
- **Rewritten:** the branch once pointed at its upstream's commit (its reflog) and every upstream commit HEAD lacks is yours (`git var GIT_AUTHOR_IDENT`), so merging or rebasing would bring the old versions back. On the remote's default branch or a shared-looking name (`main`, `master`, `develop`, `development`, `trunk`, `release/*`) the button stays Sync and its toast (shown whatever the pull mode) adds Force push… to Merge and Rebase. Anyone else's commit up there, or one the branch never pointed at, keeps it Diverged.
- Force pushes pin the lease to where the last fetch saw the remote branch when the user was asked (`--force-with-lease=<ref>:<oid>`), so a background fetch meanwhile cannot let it overwrite commits nobody looked at.
- The ▾ part offers Fetch, Pull and merge, Pull and rebase, Push, and Force push… (with lease, confirmed), each with its own icon and shortcut; while the branch and its upstream diverged, also **Compare versions**, which opens Compare's Versions mode (Rewritten: the upstream → the branch; otherwise the branch → the upstream; [COMPARE.md](COMPARE.md#versions)).
- **Repository → Fast-forward ▸** (not Sync ▾, which is about the current branch; the menu bar's Pull and Push are under Worktree → Sync ▸ for the same reason) moves the local branches that are only behind their upstream (nothing of its own, the upstream still there) to the upstream as last fetched, without switching. The submenu starts with All N branches (when there are several), then a row per branch, A–Z, with how far behind it is (`release ↓2`, the upstream in its tooltip; the first 15, All covers the rest); a row moves only that branch. Greyed with "No branch is only behind its upstream" when there is none. The palette's Fast-forward branches moves them all; its label counts them ("Fast-forward main", "Fast-forward 3 branches"). Branches checked out nowhere move in one guarded `update-ref --stdin` (each only while it is still where the refs showed it); a branch checked out in a worktree, this one included, is fast-forwarded there (`merge --ff-only`), so its files follow. A worktree in the middle of an operation, or whose changes the incoming commits would overwrite, keeps its branch; the rest still move. The toast names what moved and each branch skipped with why, and Undo puts every branch back while it is still where the fast-forward left it (`reset --keep` in its worktree when checked out), naming any that moved since.
- Fetch is repo-wide, so it refreshes the ahead/behind of every chip. Pulls run with `--autostash` and explicit flags that win over the user's `pull.rebase` / `pull.ff` config, and name the upstream shown (`git pull … -- <remote> <branch>`), so a branch whose config lists several merge refs pulls that one instead of failing.

## Main panes

The panes switch between **Changes**, **History**, **Shelves**, **Compare**, **File history** and **Search** with a segmented switch that shows counts, in the header row after the Branch and Sync buttons (which cut long captions short so the switch stays visible). Shelves appears only when at least one shelf exists anywhere in the repository; Compare, File history and Search only while one is open, each with a close × on its tab (`ClosableViewTab`). Alt+1 … Alt+6 pick the switch's buttons by place; Alt+PageDown / Alt+PageUp go round them.
- **Changes:** the file list and commit box on the left, the selected file's diff on the right.
- **History:** the graph list on the left; on the right, the selected commit's details above its file list, which sits beside the diff of the selected file. See [HISTORY.md](HISTORY.md).
- **Shelves:** see **Shelves** below.
- **Compare:** see [COMPARE.md](COMPARE.md). **File history:** see [HISTORY.md](HISTORY.md#file-history). **Search:** see [SEARCH.md](SEARCH.md).
- All views share one saved sidebar width, so switching views does not move the divider. It is app-wide, so switching tabs or worktrees does not move it either. History also remembers the details' height and the file list's width, app-wide as well (Compare and File history follow them).
- Empty and loading states use `EmptyState` and `LoadingIndicator` ([ARCHITECTURE.md](ARCHITECTURE.md) §3.7).

## Operation banner

While a merge, rebase or cherry-pick is in progress, a full-width banner sits under the Branch/Sync row: "Merging feature/login into main · 2 of 3 conflicts left" (cherry-pick: "Cherry-picking 'subject'", the subject dimmed; rebase: "Rebasing fix onto main · commit 2 of 5"; an interactive rebase, which history edits run as: "Editing history of fix"). It is the only red element in the UI, and the chip shows a marker too. Buttons:
- **Continue**, disabled until no conflict is left. Merge and cherry-pick: the same as the commit box's button. Rebase: `rebase --continue` with no editor.
- **Skip** (rebase and `git am`: "Skip this commit").
- **Abort**, always confirmed; the confirmation says how many resolved files go back.
- **Open resolver**: selects the first unresolved file in Changes.

## Feedback

- **In place:** the control that started a job (a big button, a chip, a row) shows its progress and is disabled until the job ends. Cancellable jobs cancel from the control's ▾ or with Esc.
- **No origin** (palette, shortcut, menu): a progress toast that shows the job and closes when it ends, or turns into its success toast when it has one. One that ran over 3 s and ends (done or failed) while the app is in the background flashes the taskbar button (`window_request_attention`). Auto-fetch stays silent unless it fails (one report per failure streak).
- **When a success toasts:** only when it offers an action (Undo, Open) or nothing on screen shows the result. Results the UI already shows get no toast: commit and amend (the undo strip), sync, pull and push (the Sync button and counts), checkout (the branch button), merge, continue, skip, abort, resolve and undo commit (the banner, resolver, history or Changes), cherry-pick, worktree changes (the chips), shelf restore and rename, tags and remotes (the list acted on), and Home's add and relocate (the cards). Toasts stay for discards (Undo), removing a repository (Undo), a finished clone (Open), copying a hash, shelving (the files leave the list), moving a shelf and cleaning up shelves (Undo), pushing a tag, new worktrees (Undo), deletes (Undo), branch create and upstream changes made from the closed branch popover, and branch renames (Undo).
- **Toasts** are compact cards stacked at the bottom right of the content area: an icon for the kind (a green check, a red warning, a spinner), the text, inline action buttons in the accent colour and a close button; successes have a thin line showing their time left and fade in and out. The stack is bounded to one-third of the content's height (at most 280 theme units) with scrolling and an overflow count. Capacity never evicts errors, Undo or progress; hidden actionable notifications pause their remaining lifetime until exposed. Successes are short ("Copied 1a2b3c4") and hide after 6 s, or 12 s when they offer Undo. Their remaining lifetime pauses while hovered or while keyboard focus is anywhere inside that toast. Errors stay until dismissed and offer the classified fixes and Details (a dialog with the command and its output). Undo appears only where undo really exists, and a toast's Undo closes once Edit → Undo (or any other path) took the same change back.
- **Blocking overlay:** dims only the affected worktree's panes; the chips and other tabs stay usable. It is for writes that change that worktree's files and must finish before more input makes sense (checkout, pull, merge, rebase, cherry-pick, shelve, restore). It appears after 300 ms, shows what runs and its progress, and offers Cancel where git allows. The main thread never blocks: the overlay only blocks input.

## Changes view

One list of changed files with checkboxes: [x] included in the commit, [ ] left out, [-] partly included (some hunks or lines). The selection is gitbello's own (D10, [ARCHITECTURE.md](ARCHITECTURE.md) §3.10).
- The header reads "N changed files" with a check-all box. The checkboxes are the only multi-file selection: one row is highlighted at a time (it drives the diff and the files' menu), and clicking a checkbox highlights its row. Space toggles the highlighted row's checkbox; **Include all** (Ctrl+Shift+S) and **Leave out all** (Ctrl+Shift+U) set every box.
- **Shelve… and Discard…** are one action each, and where they run decides what they take: from a file's menu or a shortcut (Delete), the highlighted file (Discard from the diff, or Delete while the diff has focus, its selected lines); from the changed-file header's menu, the palette and Repository → Shelve…, the checked files the list shows (`RepoSession.shown_picked_paths`), or every shown file when none is checked; hidden files are untouched when filtering. Where they take the checked files they say so: "Shelve all…" / "Discard all…" when every shown file is checked or none is, else "Shelve 3 files…" / "Discard 3 files…", in the header's menu, the palette (without Delete's hint, which takes the highlighted file) and Repository → Shelve…. The files' menu acts on its file: Open, Show in file manager, Copy path, File history; the conflict choices; Ignore ▸, Restore line endings; Shelve…, Discard…. Shelving asks for a name.
- **Discarding asks first** with a narrow delete form, like Delete branch: a row per file (its change icon and path, read whether or not a closed Folded files group hides its row; an untracked file is marked "new file", as it leaves the disk, and a renamed one "renamed", with its old path in the tooltip), scrolling past ten files and listing at most a hundred ("and 40 more"), and a red **Discard** ("Discard 3 files"). Lines of the diff get one row with "4 lines". While amending it reads "Discard working edits" with one line above the rows: the files go back to the commit being amended. Every discard's toast offers Undo.
- A filter above the header (Ctrl+F): a text box matching paths in any case, and an options popover (the sliders button, Alt+Down) with chips for files included in or excluded from the commit, new, modified or deleted files, line-endings-only files and Show ignored files ([MENUS_AND_TOOLTIPS.md](MENUS_AND_TOOLTIPS.md#options-popovers)). While it hides some files the header reads "2 of N changed files" (a filter matching every file leaves "N changed files") and the check-all box covers the files shown. Escape clears only the text. The filter lives in core (`ChangeFilter`), so rows stay in Rust.
- Rows carry an `EOL` chip when only line endings changed ([DIFF_VIEW.md](DIFF_VIEW.md#line-endings)). A folder of build output that fills the list gets a one-button hint above it ("Ignore node_modules/", [IGNORE_RULES.md](IGNORE_RULES.md)).
- Files matching a Folded files group (lockfiles, generated code; none until you add one) fold under a closed header after the other files, in Changes, a commit's files and Compare; the header's checkbox checks its files, and Repository → Folded files… and the files' Fold file… edit the groups ([FOLDED_FILES.md](FOLDED_FILES.md)).
- The diff gutter has hunk and line checkboxes.
- The diff of a working-copy file can be typed in ([DIFF_VIEW.md](DIFF_VIEW.md#typing-in-the-diff)): Ctrl+S saves, a dot on the header and the row marks unsaved edits, actions on the file ask "Save and proceed / Cancel" (Settings → General → Save edits without asking skips it), leaving the file, view, tab or app asks "Save / Discard / Cancel", and a file changed on disk under the edits gets a strip with Reload and Overwrite.
- The commit box sits under the list: summary, description, and the commit button (Ctrl+Enter) with a ▾ joined to its right edge whose menu, opening above it, holds **Commit and push** (`changes.commit_push`, Ctrl+Shift+Enter, also in the Commit menu and the palette): it commits, then pushes as Sync's Push does (publishing a branch without an upstream) once the commit succeeds; a rejected push shows Push's usual toast with Pull. It is greyed without a remote, on a detached HEAD and while amending a pushed commit (that needs a force push). It reads "Commit to main" when the commit takes every file whole, and counts only what the check boxes in view do not say: "Commit 2 of 5 files to main" when files are left out, "Commit 5 files (1 partly) to main" when some take only part of their lines, "Commit 5 files (3 hidden) to main" when the filter hides picked files, combined as "Commit 2 of 9 files (1 partly, 3 hidden) to main". Amend follows the same rules ("Save amended commit (2 of 5 files)"). When the text does not fit, "to main" goes first (the tooltip keeps the whole text), then the end is trimmed. The counts come from `RepoSession.pick_summary()`. The button is disabled with a tooltip reason when nothing is included or the summary is empty. Past 50 characters the summary shows its length in small muted digits at its right edge, amber past 72; it never blocks the commit. Hook output shows on failure; when a pre-commit or commit-msg hook rejected the commit (one is installed, honouring `core.hooksPath`, and git gave no reason of its own such as a missing identity or a locked ref), **Commit anyway** under the output commits again with `--no-verify` (tooltip "Skips pre-commit and commit-msg hooks"), for a commit or an amend; there is no standing option to skip hooks.
- **Template and drafts.** With `commit.template` set (a path relative to the worktree when not absolute, at most 64 KiB), an empty box starts with that file as `git commit` shows it: lines starting with `core.commentChar` (`#` by default) left out, trailing spaces and extra blank lines dropped, the first line the summary and the rest the description. It is read when the repository opens and comes back after each commit. An untouched template counts as an empty box: Commit stays disabled ("Write a summary") until the summary differs from the template's, and a merge or cherry-pick message, an undone commit's message or a saved draft replaces it. The unsent message is kept per worktree in `repos.toml` (`commit_draft`, ARCHITECTURE §3.8): saved a second after typing stops, when the tab closes or the app quits, removed after a successful commit or when the box is empty or holds the untouched template, and put back when the worktree opens again. While amending, the draft is the message set aside before the amend; a merge or cherry-pick's message is never saved.
- **Commit identity.** At the summary field's left edge, before a divider, a button with your avatar shows who you commit as: its tooltip card gives the name, the email and where the email is set ("Global setting", "This repository", an included file's name, "System setting" or "Environment"). It is what `git var GIT_AUTHOR_IDENT` says (per-repository `includeIf` and `GIT_AUTHOR_*` included), read when the worktree opens, when the window regains focus and after a change. A click (or **Commit as…** in the palette and the Commit menu) opens a list of the identities in use: the global one and the one in effect in each Home repository, once each, the current one ticked; picking one sets it for this repository (`user.name` and `user.email` in its config), and picking the global one removes this repository's own setting instead of copying it. **Edit name and email…** at its end opens a form (Name, Email, Save to This repository or Global setting). Without a name and email, the avatar button shows a warning icon and the commit button reads **Set name and email…** and opens the list instead of committing; git's own refusal ("Please tell me who you are") is classified the same way.
- **Amend** is entered from the HEAD commit's History menu ("Amend…", Ctrl+Shift+A), not a persistent checkbox. It opens the full proposed commit against its first parent (the empty tree for a root commit), loads its message, and temporarily shows "Amending “<commit summary>”", Cancel, and "Save amended commit". Original changes start included; existing working selections, including partial and overlapping changes, are preserved through a temporary-index tree snapshot. HEAD, the real index and working files are not changed by entering or cancelling amend. Unchecked files/lines remain in the working tree but are omitted from the replacement commit; unchecking everything can create an empty replacement commit. Cancel restores the ordinary draft and selection without undoing file edits; success restores the draft and returns to ordinary Changes. Discard explicitly restores working content to the original HEAD, not the amend baseline; line discard is unavailable in the parent-relative diff. Known pushed commits show a persistent force-push warning and require confirmation on Save. Saving uses `--amend`, preserving authorship and merge parents; a stale HEAD is rejected.
- **Empty state:** "No local changes" with big suggested actions for what makes sense now: Push ↑N or Pull ↓N when relevant, Open terminal, New worktree.

## Undo commit strip

Under the commit button: "<subject> · committed 3 min ago · Undo" for HEAD while it is unpushed (not on its upstream; with no upstream, not on any remote branch). It is hidden during an operation.
- **Undo:** `reset --mixed <first parent>` after checking that HEAD is still that commit. The commit's changes join the local changes and its message fills an empty commit box. The next unpushed commit then shows, so several commits can be undone in a row into one set of changes. The first commit of a branch makes the branch unborn again (`update-ref -d`).
- **Undoing a merge commit** asks first: **Undo, keep changes** (everything merged becomes local changes and the merge is lost) or **Remove merge** (`reset --keep <first parent>`: the merged changes are not brought back, since they are still on the other branch; local changes are kept).
- **Undoing a history edit:** after a clean edit made here (see History editing), the strip says what it did ("Reworded “Fix it”", "Squashed “x”", "Dropped “x”", "Moved “x” up", "Absorbed 5 changes into 2 commits", "Absorbed “x” into 2 commits", "Folded changes into “x”") and Undo moves the branch back the same way. After an absorb or fold-in of local changes, Undo keeps every file as it is: the changes that went into commits become local changes again (`reset --soft`, then the index of those paths). It shows while HEAD is the edit's result and the upstream has not moved since (dropping HEAD can leave a pushed commit at HEAD).
- **Undoing a reset:** after Reset to here (see below), while HEAD is still where the reset put it and the upstream has not moved, the strip reads "Reset main to “subject”" ("HEAD" when detached) and Undo takes it back the way it came: `reset --soft <before>` after Keep changes staged, `reset --mixed <before>` after Keep changes (local edits stay), and after Discard everything `reset --keep <before>` and then the shelf it left is restored.
- **Undoing a run:** after several commits were cherry-picked or reverted here in one go (Compare's Commits tab), while HEAD is the run's last commit and unpushed, the strip reads "Cherry-picked 3 commits" or "Reverted 3 commits" and Undo moves the branch back to before the run (`reset --keep <before>`, after checking HEAD); local changes are kept. A run that stopped on a conflict counts once Continue (or the commit box) finishes it: git's `sequencer/head` says where it started.
- **Undoing a rebase:** after a clean rebase made here, while HEAD is still its result and unpushed, the strip reads "Rebased topic onto main" and Undo moves the branch back (`reset --keep <before>`, after checking HEAD); local changes are kept.
- **Compare:** after a rebase or a history edit (Absorb and fold-in included), the strip also has **Compare** (`commit.compare_versions`), which opens Compare's Versions mode on the branch before and after, commit by commit ([COMPARE.md](COMPARE.md#versions)). Not after a reset or a run.
- Fast-forwarded commits show as ordinary commits.

## New worktree

```
New worktree
┌──────────────────────────────┐
│ feature/login▏               │   one searchable branch field
├──────────────────────────────┤
│ + Create feature/login       │
│ ⎇ feature/login-old   local  │
│ ☁ origin/feature/login       │
└──────────────────────────────┘
From    origin/main ▾              searchable: branches, remote branches, tags, a commit
Folder  .worktrees/feature-login   ✎ 📁
☑ Run setup: copy .env*, npm ci
                      [Create]
```

- **One dialog** (Ctrl+T, `RepoOps.new_worktree`) for every case. The branch field searches like the branch popover (`WorktreeBranchList`, a fixed-height list the field keeps the focus over: Up/Down/Page move its selection, the selected row is the choice): an exact local branch, else an exact remote one then **+ Create <name>** (from the From base), then the other local and untracked remote branches containing the text. An existing local branch is checked out, a remote one as a local branch tracking it, and the From row hides. A branch checked out in a worktree is muted with that folder and cannot be chosen.
- **Name input:** the branch prefix is prefilled (typing goes after it); a space becomes `-` as you type; other invalid names show the inline error.
- **From** defaults to the remote's default branch (`default_base`) and opens `BasePopover` (Local, Remote, Tags; text naming none of them is offered as "Use <text>" under Revision). History's commit menu fills in a commit (shown short).
- **Fetch:** a remote base fetches only that branch first (`git fetch <remote> <branch>`). If it fails or takes over ~5 s, the worktree is made from the last known ref and the toast says so ("Based on origin/main from 2 h ago"); a remote branch never fetched still fails.
- **Folder:** a muted preview line from the worktree template, with ✎ (turns it into the folder field) and the folder button (a picked empty folder is the worktree's, another holds it). A taken folder gets `-2`, `-3`… (`Core.free_worktree_path`) and the line says so ("<name> is taken") instead of blocking Create.
- **Setup:** a per-repository setting in the library (`[repo.setup]`, never a committed file), edited in Worktree → Setup… (`worktree.setup`): "Copy files" (glob patterns of ignored files copied from the **main** worktree, one per line) and "Then run" (a command run in the new worktree through `cmd /C` or `sh -c` with `CI=1`, keeping the last 16 KB of output; cancel kills the process tree). The dialog shows a ticked "Run setup: …" check box when the repository has one. Setup runs after the create job, as a read job outside its rollback: a failed command keeps the worktree and shows an error toast with its exit code, the output as details, Run again and Open terminal.
- **One click:** "Open in new worktree" on a branch's menu (branch list, History ref chips) and Alt+Enter on the branch list's highlighted branch skip the dialog: the worktree is made at the template folder with setup, and the dialog opens only when that cannot be done. History's commit menu has "New worktree here…" (the dialog, From filled in).
- **After create:** the new worktree's chip is selected; nothing opens outside the app. Every create shows a toast "New worktree <branch>" with **Undo** (`undo_new_worktree`), which cancels a running setup, force-removes the worktree (setup's ignored output included) and deletes the branch if this create made it; it refuses once there are tracked changes or new commits there.
- Creating runs as one job (`create_worktree`, core `NewWorktree { branch, start: NewBranch { base } | Existing | Remote { upstream }, path }`) with rollback if any git step fails.

## Cleanup merged worktrees

Lists worktrees whose branch is merged into the base branch, or whose upstream is gone ("probably merged", which covers squash merges), with what each would lose (dirty, unpushed). One row per worktree with two toggles, Branches and On origin; Delete counts the ticked rows, removes them (`git worktree remove`) and deletes their branches here and on the remote through the branch delete job. The toast says "Deleted x here and on origin".

## Deleting branches

One dialog, which first reads what the branch would lose (`load_branch_delete_info`: commits the base lacks, commits not pushed, its remote branch, its worktree), so an unmerged branch is deleted in one step with the loss shown, not refused and asked again:
- The dialog lists what goes as rows (`FormDialog.add_item`): a check box, an icon (branch, worktree folder, remote, tag), the name in a chip and short facts at the end, warnings amber ("2 commits not in main · 1 not pushed") and "merged into main" green. What the dialog is about is a fixed, ticked row; the others can be unticked. No "Delete X?" sentence: the title says it. Delete dialogs are narrow (`narrow_width`).
- The remote branch's row shows while the remote still has the branch: ticked, unless the branch has commits the base lacks (deleting both would lose them). Not remembered.
- The branch checked out here can always go: in the main worktree it switches to the base's local branch first (the usual switch, asking about local changes); in a linked worktree it deletes the worktree with it and the main one shows. A branch checked out in another linked worktree goes with that worktree. It cannot go while it is the base's branch checked out here, or checked out in the main worktree; the action says why.
- One job (`delete_branch_with`, `runtime/branch_delete.rs`): the worktree, then the remote branch (a failure keeps the local branch; a remote that lost it already is fine), then the local branch. The toast offers Undo: the local branch at its commit, the remote branch pushed back with a plain push (never over commits pushed since), the upstream. A worktree's folder does not come back.
- Delete remote branch… on remote branches ("gone for everyone"), offering the local branch that tracks it (ticked when it has nothing the remote lacks). Delete tag offers its remote, off.
- Deleting a worktree checks its branch in the background first (a spinner while checking) and keeps a detached worktree's commits as a renamed branch unless unticked. On Windows, a worktree a program runs from or a terminal sits in gets an in-use toast (`gitbello-cli in-use <dir>` lists the programs) with Try again.

## Merge and rebase

- **Scope:** merge into the current branch, or rebase the current branch onto the other one (the active worktree's branch).
- **Entry points:** one action for both, **Merge / Rebase…** (`branch.merge`, Ctrl+Shift+B; `commit.merge` is Merge / Rebase commit…): the branch menu, the Branch menu and the palette (the branch list in merge mode), and the graph menu of a commit or ref label, shown only when that commit is not in HEAD (`in_head`). The dialog's strategy picks merge or rebase.
- **Preview** (a read job, nothing touched): `merge-tree --write-tree --name-only -z --messages HEAD <ref>` (exit 1 means conflicts), `rev-list --count` and the first 50 commits of `HEAD..<ref>`, `merge-base --is-ancestor` for fast-forward, HEAD's own commits, merges and pushed commits, and the merged files intersected with the local changes. Remote-tracking refs are used as of the last fetch.
- **Dialog** (`app/merge/merge_dialog.gd`): titled "Merge into main" ("Rebase main" with Rebase picked). Rows:
  1. `[⎇ topic ▾] → [⎇ main]` followed by the badges, one row that wraps when long names or many badges do not fit. The source chip opens the branch list in merge mode; another branch checks again in place and the strategy goes back to that case's default. Badges (`SummaryBadge`: tinted pills, icon and text): `✓ No conflicts` green, `⚠ Conflicts` red or `Fast-forward` accent; `12 files`; `⚠ 2 shelved` amber (files in its tooltip); for Rebase also `⚠ Rewrites 2 pushed` amber and `2 merges flattened`. While checking: a turning icon and "Checking…" in their place. A final state (up to date, failed) puts its line under the branches.
  2. The strategy, joined buttons with icons: **Merge | Squash | Fast-forward | Rebase**; one that cannot run is disabled with the reason as its tooltip. It opens on Fast-forward when possible, else Merge, and is not remembered.
  3. The merge commit's message (Merge only), one line that grows.
  4. **Conflicts · N**, then **Commits · N** (History's compact rows: avatar, subject, author · age, short hash; the first 50, then "and N more"); for Rebase **To replay · N** (HEAD's own commits) and **Incoming · N** (folded). Each section (`MergeSection`) folds and scrolls after six rows; Commits starts folded when there are conflicts.

  The primary button says what will happen: Create merge commit, Squash 3 commits, Fast-forward main, Rebase main, Merge / Squash / Rebase and resolve…, or Shelve changes and merge (squash, fast-forward, rebase). Nothing to merge or a failed preview leaves the chips, one line ("main already has everything in topic", or why) and Close.

  **Compare**, at the footer's left once there is something to merge, closes the dialog and opens Compare with the current branch on the left and the source on the right (since the fork: what the merge brings in). Compare's **Merge…** opens the dialog again on that source with the strategy that was picked ([COMPARE.md](COMPARE.md)).
- **Rebase:** offered when HEAD is on a branch with commits of its own and the other side has new ones (otherwise it is a fast-forward). Picking it runs a check (`load_rebase_check`, a read job): the commits `rebase` would pick (`rev-list --reverse --no-merges --right-only --cherry-pick <ref>...HEAD`) replayed one by one with `merge-tree --write-tree --merge-base=<commit>^` on the result so far (an unreachable `commit-tree` each), up to 100; it stops at the first conflict ("Stops at abc1234 subject", its files under Conflicts), and past 100 says "Checked the first 100". `rebase` refuses local changes, so all of them go on a shelf first. Commits already on the upstream are counted (a force push follows through Sync's Rewritten flow, which asks); merges are flattened (no `--rebase-merges`).
- **Local changes:** when they overlap the merged files, the dialog warns and the primary becomes "Shelve changes and merge" (an automatic shelf, the merge, then a restore after a clean merge; after a conflicting merge the shelf stays and the Changes view offers it back once the merge is committed or aborted). Changes that don't overlap stay put and are not part of the merge commit.
- **Running:** `merge` with `--no-ff` (Merge) / `--squash` / `--ff-only`, the message without an editor, or `rebase <ref>`, each with `-c merge.conflictStyle=zdiff3` so the base is in the markers. Merges pass git the ref's short name when it is unique, so markers and messages read `topic`. It blocks the worktree (overlay). Conflicts open Changes with the first conflicted file in the resolver.
- **Finishing a merge or cherry-pick in Changes.** The commit box is prefilled from `MERGE_MSG` (a cherry-pick keeps the original author) and reads "Commit merge into main" / "Commit cherry-pick". The checkboxes are locked: the commit takes the index (git's result plus resolved files), so local changes that were there before the merge stay out. During a rebase the commit box is disabled ("Use Continue in the banner"). A squash merge is not an operation: its staged result is committed like any other change, with a message built from the squashed commits' subjects prefilled.
- **Cherry-pick** from the graph's commit menu (a merge against its first parent), asking "Apply “subject” on top of main?", or several commits from Compare ([COMPARE.md](COMPARE.md)).
- **Commits are named by subject** in quotes in questions, progress toasts, the operation banner, the Abort question, the undo strip and the reset's shelf ("Check out “Fix it”?", "Reverting “Fix it”"), cut at 50 characters with "…"; the short hash only stands in for a commit without one. Copy hash's toast shows the hash it copied.
- **Revert…** (`commit.revert`) from History's commit menu, under Cherry-pick…: asks "Revert “x”? A new commit on main undoes it.", then `revert --no-edit` (a merge against its first parent, `--mainline 1`) commits at once with git's message. Only commits HEAD has ("Not in main" otherwise); greyed during an operation. Conflicts stop in the revert banner ("Reverting 'subject'", Commit revert in the commit box); the new commit is undone with the undo commit strip. Several commits are reverted from Compare ([COMPARE.md](COMPARE.md)).

## Reset to here

**Reset to here…** (`commit.reset`) in History's commit menu, under Merge / Rebase…, moves the current branch (a detached HEAD too) to the commit (`app/repo_tab/repo_ops.gd` `reset_to`, core `runtime/reset.rs`). Any commit but HEAD ("Already here"), greyed during an operation.
- **The dialog** asks "Reset main to “subject”?" (commits by subject, no hashes) and says what moves once a read job counted it (`load_reset_check`, `rev-list --count`): "main leaves 3 commits", "main moves forward 2 commits", or "main leaves 3 commits and gains 1 commit" for another line of history. When left commits are on the upstream it warns "⚠ 2 are pushed; needs a force push" (Sync then offers it, Rewritten). Its rows wait for the check.
- **No button row:** the rows are the buttons; Escape or the title bar's × cancels (Undo merge's dialog too).
- **Three rows**, in plain words with git's flag in their tooltips: **Keep changes staged** (`--soft`), **Keep changes** (`--mixed`, focused) and **Discard everything** (`--hard`, a red bin), each with a one-line hint ("Their changes stay staged", …). Discard everything first puts every local change, untracked files included, on a shelf "Before reset to “subject”", so nothing is lost.
- **Undo:** the undo commit strip (see above). No toast.

## Operation log

**Edit → Operation log…** lists what moved the repository's branches, tags and checkouts (gitbello's writes and changes made outside it), newest first, and restores them to before any entry, with a confirmation and Undo. See [OPERATION_LOG.md](OPERATION_LOG.md).

## Apply patch

**Repository → Apply patch…** (or patch files dropped on a repository tab) checks the files, then shows a form: a plain diff's files, or a mailbox's commits (As commits) or files (Changes only), with what does not fit and whether a 3-way merge is needed. Changes get a toast with Undo; several commits undo from the strip ("Applied 3 patches"); a `git am` stopped on a conflict shows in the operation banner. See [APPLY_PATCH.md](APPLY_PATCH.md).

## History editing

One-shot edits of a commit of the current branch, each run at once as an interactive rebase whose todo gitbello writes (`app/repo_tab/repo_ops.gd` `rewrite_commit`, core `history_edit.rs`). A planner view for several steps at once is not built.
- **Entry points:** **Rewrite ▸** in History's commit menu (`Menus.rewrite_commit`): Reword… (`commit.reword`), Squash down… (`commit.squash`: into the commit below), Move up (`commit.move_up`, Ctrl+Alt+Up), Move down (`commit.move_down`, Ctrl+Alt+Down), Absorb… and Fold in changes (below) and Drop… (`commit.drop`); also the palette. Up is newer, as History lists them. Reword has no default shortcut (F2 is Rename branch…).
- **What can be edited** (`HeadInfo::rewritable`, read with HEAD's info): the current branch's commits from HEAD back along first parents, up to the first merge commit, the root, 1,000 commits, or the default branch (`origin/HEAD`, else `main`/`master`: its remote and local branch). On the default branch itself every commit of HEAD counts. Each item is greyed with its reason otherwise: "Not on main" (another branch's commit), "A merge commit follows; edit after it", "Already on the default branch", "Too far back to edit", "The commit below cannot be edited" (squash down and move down need it), "Already the newest commit" (move up on HEAD), "No branch checked out", "History still loading" (the branch's commits are read again after the repository opens or HEAD moves), "Finish the operation in progress first".
- **Messages:** Reword and Squash open a dialog with Summary and Description, prefilled with the commit's message (Squash down: the summary of the commit below, then its description and the squashed commit's message); an empty summary cannot be saved and Ctrl+Enter saves.
- **Confirmation:** only when the edit rewrites a pushed commit (not on the upstream; with none, on no remote branch; a repository without remote branches has none pushed) or more than 50 commits: "Rewrites 3 commits (2 pushed); you will need to force push." Sync then offers the force push (Rewritten). Otherwise the edit runs at once.
- **Running:** `rebase -i --autostash --no-autosquash --no-update-refs <parent of the oldest commit it touches>` (`--root` from the root) with `-c merge.conflictStyle=zdiff3`, `GIT_SEQUENCE_EDITOR` copying the prepared todo (`<git dir>/gitbello-rewrite/todo`: `pick`, `fixup` and `drop` lines). A new message is set by an `exec git commit --amend --allow-empty --no-verify -q -F <file>` line after the commit's `pick` (reword) or `fixup` (squash down). Local changes are stashed around it and come back; untracked files stay. It blocks the worktree (overlay).
- **Conflicts:** the rebase stops for the banner ("Editing history of topic", Continue, Skip, Abort) and Changes opens on the resolver.
- **Undo:** the undo commit strip (see above).

### Absorb and Fold in changes

Absorb puts each change into the commit that last touched its lines, as one history edit, with no `fixup!` commits left (core `absorb.rs`, `backend/absorb.rs`; `app/merge/absorb_dialog.gd`).
- **Entry points:** Absorb changes… (`changes.absorb`, Ctrl+Alt+Enter, also in text fields) in the menu bar's Commit menu after Amend, the Changes list header's menu and the palette: the ticked changes, exactly what Commit would commit (ticked lines included). In History's Rewrite ▸: Absorb… (`commit.absorb`: the commit's changes go into older commits; what no older commit owns stays in it, and it is dropped if nothing is left) and Fold in changes (`commit.fold_in`: the ticked changes go into that commit, with no matching).
- **Greyed** with the reason: "Nothing included", "History still loading", "Finish or cancel amend first", "Resolve conflicts first", "Finish the operation in progress first", "No branch checked out", "Wait for the running operation", or the Rewrite ▸ reasons above (Absorb… needs a commit below).
- **Matching:** a change (a `-U0` hunk) walks back through the editable commits along first parents and stops at the newest one whose changed lines it overlaps or touches; past the others it shifts by their added and removed lines. Renames are followed. Such a change commutes with every commit above its owner, so the rebase cannot conflict. New, deleted and binary files, mode changes and changes no commit owns stay where they are.
- **Preview:** "Absorb changes" (or "Absorb “x”") opens once the check arrives, or after 200 ms with a spinner ("Matching changes…"), so a fast check opens on the filled preview. On top, while a ticked commit is pushed, "2 pushed commits · needs a force push" with the warning colour. Then a section per commit that takes changes: its check box, History's outgoing icon when it is not pushed yet (a remote's when it is), its subject with the fold chevron after it, and "2 changes" at the end; under it its files, indented as a tree (a line from the commit's check box to the frame), each with a check box and its change count: an unticked file's changes, or a whole commit's, stay where they are (core `Absorption::without`). Pushed commits are listed unticked, so their changes stay unless ticked. Then Stays, its header laid out the same ("2 files" at the end), each file with why (no commit owns these lines, new or deleted file, binary file, file mode change; folded when long); for a commit absorbed, its header says what the commit keeps ("“Polish” keeps 1 change", unticked changes included) or "“Polish” is removed". Each file row's hover card shows its path (and why it stays), then its `-U0` lines with their `@@` line numbers, tinted and syntax-coloured as in the diff, at most 12 ("+3 more lines"). The button says "Absorb 3 changes", counting what is ticked. Nothing to move or nothing ticked: the text says why ("No commit owns these lines", "Nothing selected") and Absorb is greyed.
- **Reading:** the selection's tree against HEAD (`diff -U0`), one `log -z --name-status` of the editable commits and one `log -p -U0` limited to every name the files had. About 0.6 s for a 200-commit branch (debug build).
- **Running:** a fixup commit per owner (`commit-tree` of that commit's tree with the changes moved to its line numbers, `apply --cached --unidiff-zero`), placed after its owner in the todo. Local changes are kept exactly: they go on an automatic shelf ("Kept while absorbing changes"), the working copy is reset, the rebase runs, then every file comes back from the shelf as it was (worktree and index), and the shelf is dropped. If the result is not what was expected, the branch is put back.
- **Fold in changes** first checks for conflicts in memory (a read job: a throwaway fixup commit merged onto the chosen commit with `merge-tree --write-tree --merge-base=HEAD`, as the rebase's pick of it would be; the commits after it that change a conflicted file are named). With conflicts it asks, "Conflicts with “Tune parser”." (two named, more counted, plus the force-push line for pushed commits) with **Fold in anyway**; otherwise it runs at once like Squash down, asking only under the Confirmation rule above. Folded in anyway, the rebase stops for the banner and the local changes wait on the automatic shelf. Absorb needs no such check: its matching leaves no later commit touching a moved change's lines.

## Conflict resolver

It lives in the Changes view: conflicted files are listed first, and selecting one shows the resolver in the diff pane. Unified or Side by side follows the diff's text mode.
- **Unified:** the file with each conflict as a block: a header "Conflict 1 of 3 · [Ours] [Theirs] [Both ▾]" (Both: ours then theirs, or theirs then ours), then the ours lines and the theirs lines labelled with their branch.
- **Side names** (the header's legend, the block buttons and tags): the branches of a merge or rebase; a cherry-pick's commit by its subject cut to 22 characters (“Fix the login retry…”), a revert's as Revert “…” (that side is the code before the reverted commit); the legend's tooltip has the short hash and the whole subject.
- **Side by side:** ours on the left and theirs on the right, aligned per block, with Take ours · Both ▾ · Take theirs in the block header.
- **Show base:** a toggle that adds the base lines to each block (full-width rows side by side). It needs zdiff3 markers. For a conflict made outside gitbello without them, it offers "Recreate conflicts with base" (`checkout --conflict=zdiff3`, confirmed if the file was edited).
- **Choices** rewrite that block in the working file (line endings kept); Ctrl+Z (Edit → Undo) undoes block choices, even after they resolved the file (the conflict comes back from the resolve-undo record). Hand edits: type on the lines outside the blocks (those a choice wrote included) and Ctrl+S ([DIFF_VIEW.md](DIFF_VIEW.md#typing-in-the-resolver)), or Open in the default app (the file reloads through the watcher); a choice on a file with unsaved edits asks to save them first. Chosen blocks are marked green in the preview and the minimap strip ([DIFF_VIEW.md](DIFF_VIEW.md#minimap)).
- **Resolving:** a file is staged (`git add`) as soon as no markers are left, whether that came from choices or from an outside edit (a conflict scan after each status). The file list shows the progress ("2 of 3 resolved"); a resolved file's menu offers Reopen conflicts (`update-index --unresolve`, so modify/delete conflicts reopen too; confirmed).
- **Non-text conflicts** show a card instead of blocks (with Show changes over the changed side where one side has the file):
  - Modify/delete: Keep the file (the modified side) or Delete it.
  - Binary: Use ours or Use theirs, with sizes; an image shows ours | theirs previews.
  - Add/add: blocks when both sides are text, otherwise pick a side.
  - Renames: pick a side.
- Conflicts are read from `ls-files -u -z` and the working file's markers; stage blobs come from `cat-file blob :1:<path>`, `:2:` and `:3:`.
- Keys: Alt+O / Alt+T / Alt+B / Alt+Shift+B use ours, theirs, both, both reversed for the conflict at the cursor; F8 / Shift+F8 next / previous conflict.

## Shelves

Shelves replace the classic stash workflow (D11).
- A shelf is a git stash (untracked files included) whose message is `gitbello-shelf: <branch>: <name>` (automatic ones `gitbello-shelf (auto): <branch>: <name>`). It is identified by its commit, never by `stash@{n}`, because the stash stack is shared by every worktree and its indices shift. Every write looks the stash index up by commit right before it runs.
- A shelf belongs to its branch and shows in any worktree that has that branch checked out. Stashes made elsewhere are listed too, with the branch read from git's `WIP on <branch>:` / `On <branch>:` message.
- **Shelve:** right-click a file → Shelve… and name it; Shelve… from the changed-file header's menu or the palette shelves the checked files (every listed file when none is checked) and takes what is ticked: a partly ticked file only its ticked lines, its other lines staying unticked. **Shelve lines…** in the Changes diff's menu (and the palette; no default key) shelves the lines the selection touches, or the caret's line; the file's other lines keep their ticks. Lines go on a shelf only from files the last commit has and the working copy still has: a new or deleted file, a rename, a file staged as it is ("as staged") and anything while amending are shelved whole, and Shelve lines… is greyed for them. A shelf of lines is built by hand (`git stash push -p` is interactive): a stash whose base is HEAD, whose index side holds the whole files' staged state and whose working side adds the lines to HEAD's version, stored with `stash store`, after which the lines are reverse-applied to the working copy and that file's index entry goes back to HEAD. A file's Shelve…, Shelve… with nothing checked and the automatic shelves take whole files.
- **Shelves view:** a band across the top holds a row per branch that has shelves: the current branch first, then by newest shelf, and **No branch** (stashes made on a detached HEAD or without a branch in their message) last. The branch names line up in a column (as wide as the widest, at most 180 px, cut with an ellipsis); a branch without a local branch of its name is muted and struck through, its tooltip saying "Branch deleted" or "Only on origin". A row's shelves are chips, newest first by the shelf's time (a shelf stored again keeps its place): the name (cut at about 220 px), a mark on an automatic shelf and a short age ("now", "25m", "5h", "3d", "2w", "4mo", "1y"); a chip's card adds the branch, the exact date, the short hash, the file count and "Shelved automatically". A row's chips wrap onto as many lines as they need under its name, which lines up with the first. The band shows four lines of chips and scrolls past them. Above the rows one filter ("Filter shelves and branches") matches shelf names and branch names, with No matches and Clear filter; Restore (a split button: its ▾ has Restore in new worktree…), Discard and ⋯ (Rename, Clean up…, Undo shelf discard) for the selected shelf sit at its right end, on the field's background. The selected shelf's files and read-only diff take the full width below. The band holds the keyboard focus: Left and Right move along a row, Up and Down to the nearest chip on the line above or below (in the same row or the next), Enter or Down from the last line go to the files (Up from the first file or Escape come back), K brings the selection into view, Menu or Shift+F10 and right-click open a chip's menu (Restore, Restore in new worktree…, Rename, Move to branch ▸, Discard…); right-click on a deleted branch's row name offers Clean up these shelves…. F2, a double-click or Rename edits the name in the chip: Enter or leaving the field saves, Escape cancels, an empty name keeps the original. Filtering away every shelf hides the files and diff. The preview works with a clean working copy and has no commit checkboxes. The stash list read also counts each shelf's files (one `git log --no-walk` over the stashes and their index and untracked parents, off the main thread) and marks the shelves whose branch is gone from the refs. The view's button counts shelves across the repository and hides at zero, returning to Changes if Shelves was active; Undo or the first new shelf reveals it without switching views.
- **Restore** applies then drops on success (`stash apply --index <oid>`, without `--index` when the staged part does not apply; conflicts keep the shelf). When local edits stop `stash apply` (it will not merge into a changed file), the shelf's changes go on as a patch (`git apply`, checked first), so shelved lines come back beside the lines left in the file; if any line does not apply cleanly nothing changes, the shelf stays and the error names the files. What was staged comes back unstaged that way. **Discard** asks with the delete form (the shelf with its file count, branch, age and "auto" for an automatic shelf; a shelved file with its shelf) and its toast offers Undo (`stash store` of the remembered commit, for the session). **Rename** is `stash store -m <new> <oid>` then a drop of the older entry; renaming the newest shelf protects its commit under `refs/gitbello/rename-shelf/<oid>` while replacing the top entry, with rollback.
- **File actions:** right-click a shelved file to Restore file or Discard file; see [SHELF_FILE_ACTIONS.md](SHELF_FILE_ACTIONS.md).
- **Move to branch ▸** lists the current branch and up to eight branches checked out most recently (Branch list's Recent, from the HEAD reflogs), the shelf's own left out, then **Other branch…**, which opens the branch list in a move mode ("Move “name” to", local branches only, filterable); the palette's **Move shelf to branch…** opens the same list. A chip can also be dragged onto another branch's row: the row under it is tinted, the band scrolls while the pointer is near its top or bottom edge, and No branch, a deleted branch's row and the chip's own row take no drop. Each move toasts "Moved “name” to <branch>" with Undo.
- **Clean up shelves…** (⋯, the palette, or a deleted branch's row for that branch only) checks the shelves, then opens the narrow delete form with a tickable row per candidate: its branch, age (a warning past three months), file count, "auto" and "gone" or "merged". Deleted branches' shelves are ticked, old ones only when automatic, merged ones not; the button counts them ("Discard 3"). Discard drops them in one step and the toast offers Undo; with nothing to clean a toast says "No shelves to clean up".
- **Restore in new worktree…** (Restore's ▾, a chip's menu, the palette) opens New worktree with the branch named after the shelf (the branch prefix, then the name made a branch name, `-2`… when taken) and From the commit the shelf was made on, shown by name: the shelf's branch (or another branch or tag) whose tip it is, else its subject with the short hash muted. After Create the shelf is restored there and dropped, then the setup runs (whatever the restore did); a failed restore keeps the worktree and the shelf. The toast reads "New worktree <folder> · restored “name”" and its Undo stores the shelf back, then removes the worktree and its branch, refused once the worktree no longer holds exactly what the restore put there.
- **Renaming a branch** in gitbello moves its shelves to the new name (their dates and automatic flag kept); see [SHELF_OPERATIONS.md](SHELF_OPERATIONS.md), which also covers moving a shelf and cleaning up shelves.
- **Switching branch with changes** asks: **Bring them to feature** (stash, switch and re-apply) or **Leave them on main** (an automatic shelf, then the switch; the changes come back if the switch fails). When a worktree is on a branch that has automatic shelves, the Changes view offers them back: "3 changes were left on main · Restore" (the newest automatic shelf).
- Shelf jobs refresh the stash list of every open worktree of the repository; shelve and restore block the worktree.

## Command palette

`Ctrl/Cmd+K` (and `Ctrl/Cmd+Shift+P`) opens a fuzzy search over all actions, branches (to check out), repos and their worktrees (to switch), and files (to open their diff). With no search text, it lists only available commands. A search also reveals unavailable commands, dimmed with a compact hint and the full disabled reason in a tooltip. Hints wrap rather than being truncated. Unavailable rows cannot be selected or executed, and keyboard navigation skips them.

## Forms and dialogs

Labels in a left column, fields on the right, hint text under a field, the primary button in the accent colour (as in spritesheetbelli's export dialog). `FormDialog` provides this layout for every form.

## Keyboard

Every shortcut is rebindable in Settings → Keyboard ([MENUS_AND_TOOLTIPS.md](MENUS_AND_TOOLTIPS.md#settings--keyboard)). Highlights:

| Keys | Action |
|---|---|
| Ctrl+K / Ctrl+Shift+P | command palette |
| Ctrl+Tab / Ctrl+Shift+Tab | next / previous repo tab |
| Ctrl+1 … Ctrl+9 | select worktree chip 1–9 |
| Ctrl+B | branch popover |
| Alt+1 … Alt+6 | the first … sixth view of the switch as it shows |
| Alt+PageDown / Alt+PageUp | next / previous view |
| Ctrl+T | new worktree |
| Ctrl+N | Home tab |
| Ctrl+O | add existing folder |
| Ctrl+, | Settings |
| Ctrl+/ | Settings → Keyboard |
| Ctrl+F | find: in the focused diff or Blame, Find in file; else the current view's filter or search field |
| Ctrl+Shift+F | Search in files (the selected text, else the last search) |
| Alt+Down | the focused field's options popover |
| Ctrl+Enter | commit |
| Ctrl+Shift+Enter | commit and push |
| Ctrl+Shift+A | amend |
| Ctrl+Alt+Up / Ctrl+Alt+Down | move the History commit up / down (history editing) |
| Ctrl+Z | Edit → Undo (the newest file-level undo) |
| Ctrl+Shift+Y | Sync |
| Ctrl+Shift+R | Fetch |
| Ctrl+Shift+B | Merge / Rebase… |
| Ctrl+Shift+C | Compare… |
| Ctrl+Shift+D | next diff mode |
| Ctrl+Shift+H | File history of the file in focus |
| Ctrl+Alt+B | Blame: File history of the file in focus, at the caret's line |
| F7 / Shift+F7 | next / previous change in the diff |
| F8 / Shift+F8 | resolver: next / previous conflict |
| Alt+O / Alt+T / Alt+B | resolver: ours / theirs / both |
| F | History: go to the current commit |
| K | the focused list (History, Changes, File history, Compare, Shelves): scroll back to the selected row |
| F3 / Shift+F3 | History and Search: next / previous match; with Find in file open, its next / previous match |
