# Changelog

All notable changes to gitbello. The version is set in `rust/Cargo.toml`
(`workspace.package.version`), `godot/project.godot` (`application/config/version`) and
`godot/export_presets.cfg`, and shown in Help > About.

## Unreleased

### Worktrees
- **Worktree markers keep up by themselves**: edits, commits and merges made in a worktree
  you don't have open show on its chip without a refresh. While its files keep changing it is
  read at most every 30 seconds.
- **Much less work with many worktrees open**: they share one read of the markers and of the
  merged branches instead of each reading them all.

### Land a worktree
- **Land…** in a worktree's menu merges its branch into main, or any other local branch, and
  deletes the worktree in one step, without going to main's worktree first. Merge, squash or
  fast-forward, and pick what goes with it: the folder, the branch, its pushed copy.
- Files you didn't commit are named, and are shelved if you delete the folder.
- With conflicts, or a squash to commit, it shows where the merge stopped and deletes nothing.
- **Undo** puts main back and brings the branch back. The folder doesn't come back.

### Clean up the repository
- **Repository → Clean up…** lists what finished work leaves behind in one window: merged
  branches with their worktree, remote branch and shelves, worktrees unused for two weeks,
  worktrees whose folder is gone, and shelves that are old or whose branch was deleted.
- Each part is a chip you turn on or off. What can't lose anything starts on, and Delete says
  how much disk space the folders free.
- With local changes in a worktree it asks once: shelve them or discard them.
- **Undo** brings back every branch, remote branch and shelf in one step. The folders don't
  come back.
- It replaces Clean up merged worktrees, Prune missing worktrees and Clean up shelves.

### Home
- **Repositories are one grid of cards** instead of Recent and a list of long rows: each
  repository is there once, last opened first. A card shows the branch with its changes and
  commits to push and pull; the path is in the tooltip. The arrow keys move over the cards.
- A card also counts the repository's **linked worktrees**, with how many have conflicts and
  how many have changes, read in the background. Click the line to list them and open one.
- **A failed clone says what is wrong**: the host can't be reached, the sign-in failed, or the
  URL is wrong. **Retry** clones again at once, **Edit…** opens the form filled in.
- **Clean up repositories…**, in the list's **⋯** and the palette, removes the repositories
  whose folder is gone in one step, with Undo. Those on a drive that isn't connected start
  unticked.

### Files
- A new view, **Files**, shows the files of the working copy, or of any branch, tag or commit,
  as a tree with a filter, and opens several of them as tabs: text with syntax colours,
  pictures and Markdown. Open it from the view switch's **⋯** or the palette.
- **Type in any text file of the working copy** there, with Find and Replace, Save (Ctrl+S)
  and undo: the same unsaved text shows in Changes, the conflict resolver and Search. A dot
  marks the files with unsaved edits, and closing their tabs asks first. A lock marks a file
  that can't be typed in, with the reason in its tooltip.
- **Marks beside the lines show what you changed since the last commit**, as you type: added,
  changed and removed. Click a mark, or press Alt+Enter, to see the old lines above the new
  ones; **Discard** puts them back, and Ctrl+Z takes that back.
- F7 and Shift+F7 go from change to change, and **Show changes** in the text's menu opens the
  line in Changes.
- A file you click opens in one preview tab; Enter or a double-click keeps it open.
- **Open in Files** (Ctrl+Shift+E), in every file's menu, opens the file in the version you
  are looking at, a shelf's too, on the line under the caret. On a folder it shows the folder
  in the tree. With files open in another version it asks: switch, or open the file in the
  version already open.
- For a deleted file it offers the last commit that still has it.
- **Enter and double-click in Search, and files picked in the command palette, now open in
  Files.** File history stays on Ctrl+Shift+H; a deleted file picked in the palette still shows
  in Changes.
- While a file is open in Files, Ctrl+Tab, Ctrl+Shift+Tab and Ctrl+W act on the file tabs.
- After a restart each worktree's Files comes back with its version, tabs and open folders.

### Typing in files
- Several files can have unsaved edits at once, and going to another file, view, worktree or
  tab no longer asks about them: they stay as you left them.
- **Save all** (Ctrl+Shift+S, also in the File menu) saves every unsaved file of the worktree,
  as one Edit → Undo step. **Include all moved to Ctrl+Alt+S**; keys you changed stay.
- A dot in the accent colour before a repository tab's or worktree's name says something there
  is unsaved; its card says how many files.
- One question, listing the files, comes before anything that would write over unsaved edits:
  closing tabs, quitting, moving or deleting a worktree, and git operations such as pull,
  switch, merge and rebase. **Save all**, **Discard all** or **Cancel**.
- Ticking a whole file no longer asks to save it, and **Discard** on a file takes its unsaved
  edits along: Undo brings both back.
- A file with only unsaved edits is listed in Changes. An ignored file's diff shows its text,
  with only your unsaved edits marked, instead of every line as added.
- Ctrl+Z still works on a file you typed in and saved when you come back to it from another
  file.
- **Empty files can be typed in.** A new empty file's card in Changes has an **Edit** button.
- The Markdown preview shows unsaved text, with its changes marked in Changes.
- With commit groups, a line joins the group whose view you typed it in, even when you save
  the file from another view; lines typed in Search join a group only right beside its lines.

- **Toggle comment** with Ctrl+K or Ctrl+/ comments the caret's line or the selected lines in
  the file's language, or takes the comments off. Anywhere else Ctrl+K still opens the command
  palette and Ctrl+/ the shortcuts.
- **Carets blink**, in files and in every text field.

### Undo keeps newer edits
- Undoing a discard no longer writes over what you changed in the file since: the old lines
  come back beside the new ones. The same goes for undoing an applied patch, Restore version,
  Restore line endings, Restore BOM and Compare's restore.
- Where both changed the same lines the file is left alone and a toast names it, with
  **Restore anyway**, which you can undo too.

### Long lines, whole
- **A line of any length shows to its end.** Lines used to stop after 2,000 characters with
  "…"; now you scroll sideways to the rest, also in a minified file with one huge line. You
  can type, select, copy and find there, in every view that shows a file.
- **Typing in a very long line is much faster.**

### Open from the terminal
- The **`gitbello`** command opens things in the window already open, or starts gitbello:
  `gitbello` in a repository's folder opens that repository, `gitbello src/main.rs:42` opens
  the file in Files on the line, and `--history <file>`, `--blame <file>:<line>` and
  `--compare main..feature` open those views. `gitbello --help` lists them.
- The Windows installer can add it to your PATH; on Linux `install.sh` already does
  ([docs/COMMAND.md](docs/COMMAND.md) has macOS).
- **Only one gitbello runs at a time.** Starting it again brings the open window to the front
  instead of opening a second one, which used to overwrite the first one's settings and tabs.
- What you ask for while gitbello asks about unsaved edits before quitting opens once you
  answer, and gitbello stays open.

### Open files from SSH hosts in your apps
- **Open** and **Open in ▸** work on files of repositories on SSH hosts: your app gets a copy
  on this computer, and each save goes back to the host by itself.
- When the file changed on the host too, nothing is overwritten: a toast offers **Overwrite**
  or **Discard**, both with Undo. A file deleted there can be recreated.
- With the host away, saves wait and go out once it answers. What was never sent is still
  there after a restart, and gitbello asks before sending it.
- Copies are deleted 7 days after their last use, except those with something unsent.
- An old version of a file (a commit's, a shelf's, the index's) now opens **read-only**, in
  every repository: what was saved there was lost.

### Back and forward
- **Alt+Left** and **Alt+Right**, or the mouse's side buttons, go back and forward through the
  places you jumped from: links, definitions, search results, files, and changes of view or
  worktree. Each comes back as you left it, down to the line. They are in the View menu too.
- **Enter or a double-click on a definition opens it in Files**, with the caret on the name;
  Alt+Left returns to the diff and the panel.
- In the Definitions panel's code, the name already shown is no longer a link to itself.

### Clicks on a diff's path
- **A click on a folder** of the path over a diff lists its changed files; pick one to go to
  it. **A click on the file name** opens the file in Files. It works the same in Changes,
  History, Compare and Shelves, in One file and All files. Before, both opened History.
- In File history a folder shows its commits, in Search it narrows the search to it, and in
  Files it shows in the tree.
- **A right-click** on a folder or the name opens its menu, the same as its row's in the list.

### Smaller things to click
- **The View menu is short:** Back, Forward, Activity, Git log and Command palette. The views
  are in the view switch, on Alt+number and in the palette; their settings are in the options
  popovers and the palette.
- **The worktree row starts with a button** that counts the worktrees without a chip. The
  count is amber when one of them has changes, blue when one has unsaved edits and red when
  one has conflicts.
- **A commit message that doesn't fit** ends in "…" with a **+N lines** chip right after its
  last line. Click the chip for the rest, or scroll.
- **Enter picks the highlighted row** of the list under Search's and History's fields while
  you type a filter (`path:`, `author:`…), or after Up or Down. On plain text it still goes to
  the next match.

### One menu per file and per folder
- The files' and folders' menus have the same items in the same order in every tab: open and
  copy, then Open in Files, File history and **Commit history**, then the tab's own actions.
- **Copy path ▸** copies a file's or folder's path **Relative** to the repository or
  **Absolute**.
- **Commit history** replaces History of ▸, and **Search in files** on a folder replaces
  Search in ▸ (a match's menu in Search keeps it).

### Search on any branch or tag
- Search reads any branch, remote branch or tag as well as a commit: pick the version at the
  left end of its field, or with Alt+Up. It follows a branch as it moves.

### Deleting worktrees
- Deleting a worktree that has changes can **shelve them first**: Delete worktree and Delete
  branch offer **Shelve and delete** beside **Discard and delete**, and the toast's **Show
  shelf** opens the shelf. Untracked files are kept too, ignored ones not.
- A worktree with commits on no branch says so, and the toast after the delete has **Keep as
  branch** instead of a row to fill in before it.
- Edits hidden with **Hide my edits** are shelved whenever their worktree is deleted. Before,
  it looked clean and they were lost.
- **Shelve and delete** stops when the worktree has changes inside a submodule or
  another repository, which git can't shelve, instead of losing them.
- Deleting the worktree on screen brings back the one you were in before, not always the main one.

### Pinned worktrees
- The worktree row shows the worktrees you **pin**, with the main one always first, on as
  many lines as they need. **At first only the main worktree is pinned**, in every
  repository: pin the ones you want to keep.
- Opening a worktree that isn't pinned adds one temporary chip at the end, its name in
  italics; the next one you open takes its place. Double-click it, drag it among the others
  or choose **Pin** in its menu to keep it. **Unpin** takes a chip out.
- The worktree list has the pinned worktrees above a line and the others below it. Drag a
  row, press Alt+Up or Alt+Down, or click the pin a hovered row shows.
- The worktree icon shows a conflict mark or a changes dot when a worktree without a chip has
  conflicts or changed files; its tooltip names them.
- A chip opens its worktree when you release the button, so you can drag chips without
  switching worktree.

### Folders and folded files at a glance
- Selecting a **Folded files** header, or a folder in a list shown as a tree, lists its files
  in place of the diff, with the lines added and removed in each and in total. Click a file to
  go to it. A group's page has a button for **Folded files…**.

### Search puts whole words first
- Files that contain the word you search for now come before files with only part of it
  (`stop` before `stopped`), right after the files with it in their name.
- Files whose name only has the letters scattered through it no longer fill the top of the
  results: they are listed only when nothing else matches.

### Find in Search's preview
- **Ctrl+F** in Search's preview finds in the file shown, without touching the search: its
  text, results and selected match stay. F3 steps through Find's matches while the bar is open.
- A strip beside the preview's scroll bar marks where the search's matches are in the file,
  or Find's while its bar is open. Click or drag it to go there.
- Ctrl+F takes the word at the caret in every find bar when nothing is selected. Right after
  closing the bar it opens with the last search again.

### Closes at once
- On Windows the window goes away as soon as you close it; gitbello finishes in the background.
- Quitting no longer waits for slow reads, such as connecting to an SSH host that does not
  answer (about 10 seconds). A change being written is still stopped cleanly first.

### Worktree setup on SSH hosts
- **Worktree setup…** works for repositories on SSH hosts: a new worktree gets its files
  (`.env`, editor settings) from the main worktree on the host, and the command runs there
  with your login shell's `PATH`, so tools set up by nvm and the like are found.
- When the connection drops, the host stops the command and the toast offers Run again.
- Creating, moving, locking and deleting worktrees works on SSH hosts; git refused the folder
  before.

### Edit files on SSH hosts
- In a repository on an SSH host you can type and save in the diffs, the All files cards,
  Search's preview and the resolver, use Replace, and add or remove ignore rules, as in a
  local one.
- When the host drops, what you typed stays and you can keep typing; Save waits until it is
  back. A replace cut off halfway says so, and Undo takes back what it wrote.
- Ignore rules there are the host's own files, and "My computer" is the host's name.

### Tabs on SSH hosts come back
- Tabs of repositories on SSH hosts are restored when gitbello starts; they were lost.
- When the host can't be reached the tab stays, says it is disconnected and opens the
  repository by itself once the host answers. Before, it had to be closed and opened again.

### Faster refreshes on SSH hosts
- Changes made on an SSH host show within about 2 seconds in the tab on screen (it was 5), and
  within 10 while you work in another window (it was a minute).
- When nothing changed, gitbello no longer reads the open diff, blame or search again on the
  host.

### Find where a name is defined, and what uses it
- Hold **Ctrl** over a diff to underline the name under the mouse; **Ctrl+click** or **F12**
  finds where it is defined, in the version you clicked: a commit, the working copy, or the old
  version for a removed line. It works in every text diff, Blame and Search's preview, for 20
  languages, without an index.
- The matches open in a **Definitions** tab under the diff, beside Line history: the best one
  first, with its whole code. Names in that code can be followed too, with a Back arrow.
- **Find uses** (Shift+F12) opens Search on the whole name, in the version on screen.

### Git log, redone
- **Git log** (Ctrl+Shift+L) is a tab now, across all repositories: one row per action, such
  as "Push main" or "Stage 3 files", beside the git commands it ran and what they printed.
- gitbello's own work (refreshes, checks, auto-fetch) folds into a line between actions, or
  hides. Failures get a row of their own; the same one repeating stays one row with a count.
- Filter by text, also in the commands and their output, by repository, or to failures only.
- Running actions show on top with their time and **Stop**.
- Actions and failures are kept for two weeks, across restarts, without the credentials in
  URLs. **Clear log…** in the tab's menu forgets them.
- An error's **Details** has **Copy** and **Show in Git log**.

### Whose commit it is in History
- In All branches, a commit the current branch doesn't have shows a branch icon at its right
  end, with a count when several branches have it. Hover it for their names, click it to list
  them with their menus, or right-click it for the menu of the only one. A commit only a tag
  reaches shows its tags.

### Drag and drop in History
- Drag the selected commits between two others to move them there, or onto a commit to squash
  them into it: one edit, one Undo. It checks for conflicts first and asks when there are any.
- Drag commits onto a branch's label to cherry-pick them there, or a branch, remote branch or
  tag onto a branch's label to merge it. gitbello switches to that branch, or shows its
  worktree, and opens the dialog.
- With several commits selected, the commit menu and the palette have **Squash 3 commits…**
  and **Cherry-pick 3 commits…**.

### Duplicate and delete lines
- While typing in a diff, **Shift+Alt+Up/Down** copies the caret's line, or the lines the
  selection touches, above or below it, and **Ctrl+Shift+K** deletes them whole without
  touching the clipboard; each is one undo step.

### Amend, Sign off and Commit empty beside Commit
- The commit button's ▾ has three more items, and opens even while the button is greyed:
  - **Amend…** works from Changes (also Ctrl+Shift+A while typing the message, and the Commit
    menu), without going to History first.
  - **Sign off** adds your `Signed-off-by` line to every commit you make in the repository,
    until you turn it off.
  - **Commit empty** makes a commit without changes, once nothing is ticked.

### Files by path in Search
- A `path:` chip without text lists the files it picks, in the working copy or a commit, up
  to 1,000; select one to preview it.
- A bare name in a chip (`path:player.gd`) finds that file or folder in any folder when there
  is none of that name at the top.

### The same keys on every list
- The Menu key and Shift+F10 open the selected row's menu in every list and diff: Changes, a
  commit's files, Compare, File history, Search, Blame, the branch and worktree lists,
  Remotes…, Tags…, the operation log and Home included.
- Delete asks to discard the selected shelf or shelved file, asks to delete a worktree in the
  worktree list, and removes a repository from Home (with Undo).
- On Home, Ctrl+Enter opens the selected repository in a tab behind Home.

### Clone and scan on SSH hosts
- **Clone…** can clone onto an SSH host: choose it in the chip before the folder, or paste
  `user@host:/path`. The host's git does the work with the host's sign-in; **Forward my ssh
  agent** lends it your keys. The folder completes from the host's, and a row says what is
  there before you clone.
- **Scan folder…** finds the repositories on a host the same way. It opens on the folder you
  scanned last; Enter or **Scan** starts it.

### Fixes and polish
- History showing only matches says "No matches" with **Show all** when a search finds nothing,
  instead of "No commits yet".
- Filtering History by a branch or tag that doesn't exist says "No branch or tag x".
- A History search that failed runs again by itself once git works.
- Search's preview shows a file's new text as soon as it changes on disk. It could keep the
  old text until you picked another match.
- **Commit profiles…** shows Use as global, Remove and their Undo at once, without waiting for
  Home's repositories, and keeps what you were typing.
- Shelves without any shelf is one empty page, with **Shelve…** when there are changes,
  instead of empty panes.
- Italics in the Markdown preview slant instead of stepping up along each letter.
- File history's bar shows a file's folder also when its name is as short as `src`.
- A click on a folder opens or closes it, in every file tree.
- A refresh of Changes no longer selects a file when none was selected.
- With several worktrees open, the one on screen loads first: History opens sooner in a
  worktree, and a new commit shows without waiting for the other worktrees' refreshes.
- The command palette lists the command named after your search first ("shelve" finds
  **Shelve all…**), and finds commands by their English names in Italian too.
- "Fetched 3 min ago" on Sync's card and in Push stack's warning survives a restart, is the
  same in every worktree of a repository, and counts fetches made in a terminal. **Remotes…**
  shows how long ago each remote was fetched.
- Middle-click autoscroll shows its direction in the cursor, a dot with triangles, instead
  of a marker on the page, and in All files mode scrolls the whole list of cards from
  anywhere over it: headers, collapsed and short cards too.
- Every folder shown in a diff header's path and in File history's bar takes clicks, also
  when the path is cut to fit or the file was renamed.
- The spinners in the tabs turn from the first moment of a launch.
- Settings → Keyboard: section counts and lines sit level with their titles.
- The row with the view tabs, Branch and Sync has even room above and below it when the
  repository has no linked worktrees.
- Windows: after an update, gitbello opens on its pinned taskbar button instead of a second
  one. The installer updates existing pins; with the zip, unpin and pin it once more.
- **Ignore rules…**, **Tags…** and **Remotes…** stay above the main window until you close
  them, and get the focus back after a form they opened; the main window stays usable.
- **Ignore rules…** opens again with the last rules and counts at once, counts large sets of
  ignored files faster, and no longer loses the focus, the selected line or the scroll when
  it refreshes.
- A diff that can't be shown wraps git's error inside the diff pane instead of running past
  its edge.
- A file you just reverted or committed no longer comes back to the Changes list for a
  moment when two refreshes overlap.
- Changes no longer refreshes in the middle of a file being written when the computer is
  busy.
- **Show in file manager** is back at the top level of file menus, beside Open in ▸, and new
  on a commit's, Compare's and a shelf's files; it is greyed when the file is no longer on
  disk.
- The × of a Compare, File history or Search tab with nothing open closes it.
- A new tree icon, which the Changes tab shows while its files are a tree.
- A folder's menu in the file trees has all its icons and only what acts on that folder;
  Collapse all folders and Expand all folders are in the files header's menu.
- Files moved with `git mv` no longer leave every other change unticked when a repository
  opens: Changes starts with only the staged files ticked when more than moves is staged.
  Edits made to a moved file are ticked with it.
- gitbello no longer keeps the screen on and the computer from sleeping while it is open.
- **Locate…** always opens the worktree it found; on a busy computer it could show the
  previous worktree instead.
- Undoing a conflict choice waits when another program holds the file or git's index for a
  moment; an undo that still fails leaves the file resolved and can be asked for again.
- An undo of a discard, an applied patch, an ignore rule or a replace that fails or is stopped
  stays on Edit → Undo and can be asked for again. Before, a failed one could be lost for good.
- Saving a file, undoing a save and **Replace all** wait up to two seconds when another program
  holds a file for a moment (Windows), instead of failing.
- A worktree's change count no longer goes back to an older one when two refreshes overlap.
- gitbello no longer crashes now and then while closing with the cursor in the search field of
  History or Search.

## 1.4.0

### Repositories on SSH hosts
- **Open on SSH host…** opens a repository on another machine over ssh (`user@host:/path`):
  git runs there, and the tab works as a local one, with diffs, history, shelves, the
  resolver, Search and Blame, polled every few seconds while it is on screen.
- Home lists such repositories with a host chip, says why one can't be read ("Can't reach
  <host>" with Retry, "Unknown host key" with Trust), and a tab whose host drops greys its
  actions and reconnects on its own. Files there are read-only in the diff; Open terminal
  opens ssh in the repository.

### Sign-in and passphrase prompts
- When git or ssh needs a username and password or token, an SSH key's passphrase, an
  SSH password or code, or trust for a new host, gitbello asks in its own dialog instead
  of failing; **Remember** (on) keeps the answer until quit, in your credential helper or
  ssh-agent too. Only actions you start ask; auto-fetch never does, and Sync's card says
  "Sign in to github.com" when it couldn't. ssh older than OpenSSH 8.4 gets no ssh prompts
  (use ssh-agent there): it can't tell a server's text from its own prompts.
- A sign-in that still fails reads "Sign-in to github.com failed" with **Try again**; a
  push the remote rejects for new commits says "The remote has new commits".

### Links in commit messages
- Web addresses, `#123` issue and pull request numbers (`!123` merge requests on GitLab),
  `owner/repo#123` and commit hashes in a commit's summary and message are links: a click
  opens the page or shows the commit in History; right-click copies the link.
- Compare's and File history's commit pickers list Recent commits even before History has
  been opened in that tab.

### Commit groups
- **New commit group** (Ctrl+G) splits the local changes into several commits: chips over
  the Changes list, one per group, each with its own message; **Commit 3 groups to main**
  commits them in order, and one Undo takes the run back.
- Picking a chip shows only that group's files and lines; the check boxes become the
  group's number, which opens **Move to group** (each group, New group, Ungrouped).
- A hook that rejects one group stops the run there with Commit anyway; **Commit this group
  only**, reordering by drag, Delete group with Undo, and groups kept per worktree across
  restarts.

### Remote errors with fixes
- A fetch, pull or push that cannot reach the remote's host says "Can't reach github.com"
  with **Try again**, and Sync's card says it until the remote answers again; auto-fetch
  stays quiet while offline instead of showing an error for each repository.
- A missing remote repository offers **Change URL…**; a failed sign-in offers **Open
  terminal** with the failed command copied.
- A rejected push offers **Pull and merge** / **Pull and rebase** that push again after
  the pull (or **Pull and push**), as Sync does, instead of a bare Pull.

### Pull requests and pushing any branch
- **Create pull request** (Create merge request on GitLab) in a branch's menu, Sync ▾ and
  Compare's bar opens the host's new pull request page: into the branch's stack parent,
  else the default branch, or upstream's default branch for a fork. A branch not pushed
  yet, or with commits to push, is pushed first, with its stack parent when the remote
  lacks it.
- **Push branch** (Publish branch) in every local branch's menu, and **Repository → Push ▸**
  for the branches with commits to push, push branches without switching to them.
- **Self-hosted GitHub Enterprise, GitLab and Gitea / Forgejo** get Open on <host> and
  Create pull request: from the server's name (`gitlab.example.com`), or set in
  Remotes… → Web pages ▸.

### Tab menus
- Right-click a repository tab for **Open in ▸**, **Copy path**, **Close**, **Close others**
  and **Close tabs to the right**; a middle click closes a tab.
- **Reopen closed tab** (Ctrl+Shift+T, in File and in the menu of the empty space after the
  tabs, beside Home and **Close all tabs**) brings back the last close where it was, on the
  worktree it showed; a Close others or Close all tabs comes back whole.
- **Open terminal here** moves from Ctrl+Shift+T to **Ctrl+Alt+T**.
- On Windows' title row the empty space after the tabs drags the window, snaps it and
  maximizes it on a double-click, like the title bar.

### New ways into Search
- **Search in files** on a folder's menu searches only there, keeping the text (a commit's
  folder searches that commit). **Search in ▸** in a match's menu lists its file and the
  folders it is in.
- **Leave out ▸** in a match's menu leaves the file or one of its folders out of the
  results.
- The command palette's last row searches the files for what you typed.
- Search in files… (Ctrl+Shift+F) takes the word at the caret when nothing is selected.

### Network folders and file watching
- Repositories on network shares, mapped drives, `\\wsl$` and network or FUSE mounts
  (NFS, SMB, sshfs) refresh on their own: gitbello checks them every few seconds while
  they are on screen, every minute otherwise, since edits made on another machine send
  no file events. The repository tab's card says "Network folder".
- A share's path shows as `\\server\share\…` (no longer `\\?\UNC\…`), and a
  repository opened through a mapped drive keeps its drive letter.
- When a folder can't be watched, gitbello no longer goes quiet until the window
  regains focus: it checks for changes on a timer, and the tab's card says "File
  watching unavailable".
- Linux: worktrees are watched folder by folder, skipping the folders git ignores
  (`node_modules`, `target`), so large projects no longer use up inotify's watches.
- A burst of changes too big for the system to report (a checkout, `npm install`) gets
  a full refresh once it settles, so nothing it changed is missed on Windows.

### Typing in Search's preview
- In a search of the working copy, **the preview is the file itself**: click in it and
  type, then Save file (Ctrl+S). The file's matches are found again as you type, in the
  preview and in the results, and a dot marks it until it is saved. Picking a match in
  another file, a commit's search or leaving Search asks Save / Discard / Cancel. With
  the replace row open, the replacements show after their matches as text you can't
  edit, and follow the typing.

### Line history
- **Line history** (Ctrl+Alt+H, in the blame's menu and first in a diff's History of ▸)
  lists the commits that changed the selected lines, or the caret's, in a panel under the
  diff, with the selected commit's whole change to them beside it: uncommitted edits first,
  merges and skipped commits left out. It works in place in Changes, Shelves, History,
  Compare, Search and File history, and each view keeps its own.
- Select two rows to see how the lines changed between them. A row's menu has Show changes,
  Blame this version, Open in History, Copy and Open on the remote's host.
- It stays on its lines while you go on, and updates as you edit, commit and switch
  branches. Drag its top edge to resize it; Esc in it closes it.
- Blame uses the same diff algorithm as the diffs (histogram unless `diff.algorithm`
  says otherwise), and a missing or broken `blame.ignoreRevsFile` no longer fails it.
- File history's blame comes back on the same line after a restart.

### Replace in All files mode
- **Ctrl+H** in Changes' All files mode opens the replace row on Find across files:
  Replace edits the current match's card, and Replace all writes every counted match in
  the cards' files as one undo step (conflict blocks and removed lines are left and
  counted on the toast).

### Worktree list
- The worktree list's changed-file counts and push/pull pills follow each row's text,
  and the list is only as wide as its widest row.

### Search and History filters
- Search's Files filter is now **path chips** under the field, as History's: type
  `path:src/` (completed from the tracked files) or pick File or folder from the chips' +.
- **Leave paths out** with `-path:tests/` (a chip reading *not tests/*), in Search and in
  History alike.
- Searching a commit shows its **subject** as the first chip, with × back to the working
  copy; the preview's header names the file alone, without the source.
- Search brings back its last text, path chips and commit after a restart; History brings
  back its text and filter chips.
- Tab no longer turns plain text in History's field into a path chip; it converts typed
  filters only (History of… still takes a path).

### Replace in Search
- **Ctrl+H** in Search (Edit → Replace in files) opens a replace row under the field:
  every match shows struck through with its replacement after it, in the results and the
  preview. Enter replaces the selected match and moves on, a hovered row's button replaces
  its line or its file's matches, and Ctrl+Alt+Enter replaces every listed match. A toast
  says how many with Undo (Edit → Undo too); files edited since or not UTF-8 are left and
  named. Working copy only.
- Search's **Regex** uses Find in file's syntax (`\d`, `\b`, lazy `*?`, named groups),
  so the matches shown are the ones replaced; a bad pattern says why.

### History graph
- Settings → Interface → Graph lanes sets how many lanes History's graph draws (12 by
  default, was a fixed 24). Lanes past it fold into one grey dashed lane instead of
  vanishing, so busy branches stay connected; a commit in a folded lane is a small
  hollow dot on it, and hovering the lane says how many lanes it holds.

### Title row
- On Windows the menus move into the window's title row, beside the minimize, maximize
  and close buttons, giving the content back a row. The row's empty part works as the
  title bar (drag to move and snap, double-click to maximize, right-click for the window
  menu). Settings → Interface → Use the system title bar brings
  back the system's title bar.

### Ignore rules
- Repository → Ignore rules… lists Global setting and My computer before the
  repository's `.gitignore` files and opens on the root `.gitignore`.
- The window draws the files and their lines at once; the counts follow once git has
  checked them, with the loading line meanwhile.
- Every template of github/gitignore (about 240) is bundled. Add ▾, Create repository and
  Initialize folder pick one from a filtered list, with the templates the folder's files
  suggest first; an editor's or a system's template goes to the global file, and a
  template can go to any `.gitignore`.
- The Ignore dialog lists every changed file a pattern hides (and the tracked files it
  matches) and shows what a pattern's parts do.

### Worktrees
- Drag a worktree chip to put it where you want, or press Alt+Left/Right on a focused
  chip. Each repository keeps its order: a new worktree goes last instead of sorting in
  by name, so Ctrl+2…9 stay on the same worktrees. Finished worktrees keep their place.
- **Previous worktree** (Ctrl+`) flips back to the worktree you were just in, and
  **Worktree list…** (Ctrl+Shift+W) opens the worktree list from the keyboard; both are
  in the command palette.

### Startup
- The app opens faster: the window appears at once in the theme's colour with the menu
  titles, the saved tabs and a loading line where the real window has them, instead of
  the icon on a dark splash. The shown tab opens first and the other saved tabs open one
  by one after it, each with its spinner meanwhile; choosing or closing one early works.
- Settings, Activity and the Repository menu's windows load the first time they open,
  and Settings → Keyboard builds its rows only when shown.
- `cargo xtask bench-startup` times launches (exported with `--export`) and
  `--chains` lists the scripts that cost the most to load.

### Diff counts
- The diff header can count words and characters beside lines: a reworded paragraph in
  Markdown reads `+1 −1 lines | +12 −3 words` instead of only `+1 −1`. A paragraph
  re-wrapped around one edit counts that edit, not every line it moved. A `~` marks a
  count estimated on a very large change.
- Settings has a **Diff** category: Code size, Show minimap and the added and removed
  colours moved there from Interface, beside three lists of `.gitignore`-style patterns
  picking the files that count lines (every file), words (Markdown and other prose) and
  characters (none, until you add some).

### Refs of a commit
- A counted ref chip ("+3") opens a plain list of the commit's refs instead of a stack of
  chips: each ref's icon and name, its folder or remote muted, and a remote branch at the
  same commit after it only when its name differs. The row under the mouse and the row
  the keys are on look different (an accent bar marks the keys').
- When History's search matches a ref folded into a counted chip, the chip's count is
  marked as a matching name is, and the list marks it in that ref's name.

### Markdown preview
- Hidden blocks' rows look and click like the text diff's: a band across the preview with
  wide expand buttons at its start, and a row with one button is one button end to end.
- Every changed block has a soft tint behind its mark (changed blocks had none), and a
  removed block reads as gone: faded, its text struck through.

### Find in file
- Find in file has a **Regex** option: patterns match within each line, and one that
  doesn't compile shows why under the field. No match shows a red "0/0", and the
  previous and next buttons sit closer together.
- Find matches a line's real text: a tab is found by a tab (`\t` with Regex), no longer
  by four spaces.
- **Ctrl+H** in the Changes diff (Edit → Replace in file) adds a replace row to the
  find bar: Enter replaces the current match, Ctrl+Alt+Enter replaces every match in the
  file as one undo step and says how many in a toast. With Regex, `$1` and `\n` work in
  the replacement. Replacing is an unsaved edit, like typing.
- Find works in the conflict resolver, in One file and in All files' cards: it searches
  both sides of each block (the base with Show base) and the lines between them, and its
  count follows each choice. Replace writes the lines between the blocks and the chosen
  ones, and Replace all's toast counts the matches it left in the blocks.

### Filters and theme
- Changes' filter chips show what the list shows: New, Modified, Deleted, Included,
  Excluded and Line endings start lit, and turning one off hides those files. Ignored
  files is a chip that starts off and lists the ignored files when lit. Conflicted files
  always show. The options badge counts the chips changed from their default, in the
  accent colour.
- The buttons inside filter fields are as tall as the field.
- The repository tabs' overflow arrows use the app's chevrons.
- Menus, popovers and tooltips keep their rounded corners round instead of black, progress
  bars keep round ends, and Activity's loading line no longer runs over its panel.

### Refreshes
- A file another program keeps writing holds Changes' refresh only when git tracks it,
  and only until it has been quiet for a moment: a log or database written nonstop no
  longer delays every refresh by up to 30 s, and a commit or checkout made elsewhere
  shows in History at once while a tracked file is still being written. Changes says
  which file it waits for in a line under its header.
- A refresh of a repository's branches starts one git process instead of four: its
  remotes and folders are read again only when its config or `.git` file changes.
- A status refresh no longer starts git to ask whether any remote branch exists.

### Commit profiles
- Commit profiles keep the identities you commit as (label, name, email, SSH or GPG
  signing key, folders) in a window of their own (Commit profiles… in the Commit menu,
  the palette and Commit as…). A profile's folders become git `includeIf` rules, so
  repositories under them commit as it in any tool; Use as global, Remove and clearing a
  folder's own identities end with an Undo toast. With no global identity yet, the first
  profile saved becomes it.
- Commit as… lists the saved profiles first (picking one links it to the repository),
  then the identities in use and Commit profiles…; Edit name and email… is gone. The avatar's card names the profile in effect and how it applies.
- A commit that fails to sign offers Commit unsigned, which commits that once without
  signing.

### Remotes window
- Repository → Remotes… is a filtered list in the Tags window's style: each remote with
  its host's logo, its fetch URL, `↑` and the push URL when pushes go elsewhere, and a
  "default" chip. Rows open the remote's menu: Fetch (that remote alone), Change URL…,
  Push URL… (set, or clear when saved empty), Rename…, Open on <host>, Copy URL,
  Remove…; Enter changes the URL and Delete removes it. Add sits after the filter and
  fetches the new remote at once; if that fetch fails the remote stays and the toast
  offers Change URL….
- Renaming the default remote keeps what is known of its tags (pushed, local, differs).

### Tags window
- Repository → Tags… is a filtered list: each tag with its message or commit subject, its
  age and whether origin has it (pushed, local, differs), and the tags only origin has,
  muted, with Fetch tag and Delete on origin…. The filter matches names, messages and
  taggers, with Show: All · Not pushed · Only on remote. Rows open the tag's menu (Show
  in History, Check out, Merge, Compare ▸, Push, Delete…), Enter shows the tag in History
  and Delete deletes it. New and Push sit after the filter; the window has no button row.
- Push all tags (the window's Push with its count, shown while origin lacks a tag, the
  Repository menu and the palette) pushes every
  tag origin lacks in one push after listing them, skipping tags origin has at another
  commit; Push tag is greyed on such a tag with the reason.

### File history
- History of these lines (Ctrl+Alt+H) is gone, with its range mode in File history and
  `gitbello-cli file-history --lines`.
- One File history action (Ctrl+Shift+H) opens a file's history with its blame at the caret's
  line: Blame (Ctrl+Alt+B) and Search's Blame at this line are gone. A shortcut you set for
  Blame moves to File history.
- File history's bar always says where the history is read from: the current branch, muted, or
  "as of" a branch, tag or commit. Click it (or Read history from…) to pick another start, or
  Current branch to follow HEAD again.
- One options button ends File history's bar, with the rows and the blame's options; the filter
  field no longer has its own.

### File lists as a tree
- Changes, a commit's files, Compare's files and a shelf's files can show as a folder tree
  (Show: List / Tree in each list's options popover, or the palette): folders with their
  file counts, single-folder chains on one row, open and close with the arrow, Enter,
  Left and Right. A folder's menu acts on its files (Changes' check box, Shelve…,
  Discard…, Ignore; a shelf's Restore files and Discard files; Compare's Save as patch and
  Restore), with History of ▸, Open in ▸ and Collapse / Expand all folders.
- All files cards follow the tree's order. History's All files button moved into the
  commit files header's new options popover (Diff: One file / All files), which Compare
  and a shelf's files have too.
- The files headers' right-click menus no longer repeat the All files and tree toggles of
  the options popover: they hold Collapse all / Expand all in All files mode and Collapse
  / Expand all folders in a tree, and a one-file list shows none.
- A file or folder picked in a commit's files stays picked when History refreshes (a
  fetch, a new branch, a search) or the commit is clicked again, instead of going back
  to the first file.

### All files in Changes
- Changes has All files mode too: every changed file as a card in one scroll, ticked as
  in the list (a check box on each card and group row, line boxes in the cards), with the
  card menus acting on their file, Find in file and F7 across the cards, and Collapse all
  and Expand all. Turn it on with Diff: All files in the filter's options popover, View →
  Changes ▸ or the palette. Refreshes add and drop cards without moving the view.
- A file selected in the same moment All files turns on keeps its selection.
- Type in Changes' cards as in One file: one card at a time holds unsaved typing, with its
  dot on the card and the row. Moving into another card (a click, the arrows past a card's
  end, F3 or F7), a filter or closed group that would hide it, and turning All files off ask
  Save / Discard / Cancel first. A file reverted outside under unsaved typing keeps its card.
- Resolve conflicts in Changes' cards: a conflicted file's card is its resolver, with the
  block choices, Show base, Show changes and the Undo strip. F8 steps through the blocks
  across the conflicted cards, a card's last choice moves on to the next one, and Open
  resolver stays in All files. Block choices stay with the file when switching between
  One file and All files.
- A block choice made in the card you typed in (Save and proceed) is no longer sometimes
  dropped: the resolver no longer shows a read of the file from before the save. A choice
  that can't be applied says so in a toast instead of doing nothing, and Undo choice
  brings its card into view even when the list reorders it.

### All files in Compare and shelves
- Compare and a shelf's files have History's All files mode: every file as a card in one
  scroll, with Find in file and F7 across the files, Collapse all and Expand all. Turn it
  on with Diff: All files in the list's options popover or the palette; each view keeps
  its own setting.

### Questions
- The small yes/no questions (Force push, Revert, Abort, the history rewrites, Switch with
  local changes, Unsaved edits, Amend pushed commit, Stop tracking, Home's and the
  Reset questions…) look like the delete forms: a row names what they act on, with
  badges for what matters ("1 pushed", "Detached HEAD"), instead of a sentence.
- Every dialog has one button order on every platform: Cancel then the primary button on
  the right, a second answer such as Discard or Leave them apart on the left (Discard in
  red). Primary buttons carry the operation's icon, delete and discard forms included.

### Commit details
- Reword an unpushed commit in place: in History's details, a click on the summary or
  message edits it, Enter (Ctrl+Enter in the message) rewords and Escape cancels. Leaving
  with unsaved edits asks Reword, Discard or Cancel. Pushed commits keep Reword….
- The message shows its trailers (Signed-off-by, Fixes…) in a muted block after the
  text, without the co-authors shown above, with bullets indented.
- When the details are dragged too short for the message, a row shows its first line and
  "+N lines"; a click makes room for it.
- The details' summary is plain bold text again, no longer drawn in a field's box.

### Check boxes
- A partly checked box is drawn as the empty box with a filled square inside, instead of
  a filled box with a dash.

### Status markers
- Worktree chips, the worktree list and Home show one status marker after the name: the
  conflict icon, a dot for changed files, or a muted merge icon for a finished worktree.
  Repository tabs show the same marker, small, before the name (the spinner in its place
  while a job runs) and drop the ahead/behind dot.
- Hovering a repository tab shows a card with its folder and a row per worktree: name and
  marker, branch, then the operation in progress or ↑ahead ↓behind. A linked worktree's
  merge, rebase or cherry-pick in progress now shows on its chip and in the card.
- A worktree whose own commits are merged or squash-merged into the base branch, or whose
  upstream is gone, is marked finished: its chip moves to the end, its menu starts with
  Delete…, and the worktree list's footer reads "2 merged · Clean up…". A branch just
  created from main is no longer offered by Clean up merged worktrees.
- The selected tab is square, with a straight line along its top.
- Repository → Fast-forward ▸ rows show the behind icon beside the count.

### Search by file name
- Search lists the files whose name matches first (`player` finds `src/player.gd`, `plgd`
  too), up to 20, ranked as the command palette ranks files, with the matched letters
  tinted. Each name counts as a match and F3 stops on it; a file that matches only by
  name previews from the top and Enter opens its Blame. Whole word matches a folder or
  the file's name with or without its extension. **File names** in Search's options
  turns it off; it is greyed under Regex.

### Sizes
- Settings → Interface → Interface size scales the whole app (90% to 150%) on top of the
  screen's own scale, applied at once. The scale also follows the window to a screen of
  another DPI.
- Code size (Settings → Interface, 9 to 24 px) sets the text of every diff and the code
  in the Markdown preview. Ctrl+wheel over a diff changes it; Ctrl+= / Ctrl+- / Ctrl+0
  zoom an image or size the code, whichever the diff shows.

### History search
- History's search takes filters: `author:` (authors and co-authors), `since:` and
  `until:` (today, this week, `2w`, `2026-03-01`, …), `on:` a branch or tag (the commits
  it reaches) and `merges:only` / `merges:none`, beside paths and the free text. Filters
  of one kind widen, kinds narrow.
- The list under the field completes keys and their values: people by commits, branches
  and tags, dates, paths. Enter or a paste turns typed `key:value` words into chips.
- Filters and paths are chips in a row under the field, one per filter (the counted
  "3 paths" chip is gone); a click on a chip edits it, its × removes it, and the row's +
  (or Add search filter… in the palette) lists the kinds.
- History's search finds what git resolves: a branch, a tag, `HEAD~3`, `main@{1}`, a hash
  or a commit link from GitHub, GitLab, Bitbucket, Azure DevOps or Gitea, and every commit
  whose branch or tag name contains the text (marked in its chips). A commit only on
  another branch reads "On another branch": Enter shows All branches with it selected.
  File history's filter takes the same text and selects the file's version at it.
- Switching to History from the keyboard (palette, shortcut, Alt+PageUp/PageDown, View →
  History with the keys) puts the cursor in its search field; a click or a mouse pick in
  the menu keeps the commit list focused.

### Branches
- After a merge, squash or fast-forward into the default branch, the undo strip offers
  Delete <branch>, which opens the branch's delete form (with its worktree and remote
  branch). A fast-forward to a pushed branch shows the strip with Delete alone.
- The default branch comes first in the branch list (above the current branch in
  Recent, its remote branch first in Remote) and in New worktree's lists.
- Alt+click in the branch list opens the branch in a new worktree, like Alt+Enter.
- Delete toasts say what goes ("Deleting worktree and branch") and name each thing on a
  row of its own, since a worktree and its branch often share a name.
- A delete toast names the remote branch as git does (`origin/topic`, was "topic on
  origin").
- Deleting a branch with unmerged commits no longer shows a "git failed · bad revision"
  toast after it: the delete form's check of that branch stops when the delete starts.
- Undo of a fast-forward, a rebase, a cherry-pick or revert run, applied patches, Remove
  merge and Discard everything, Restack's moves and their Undo, Absorb's put-back and
  Operation log's Restore move a checked-out branch as a checkout does: what you had
  staged stays staged (it came back unstaged).

### Watching
- Tools that rewrite many tracked files no longer fail partway with "a user-mapped
  section open" (Windows) while gitbello is open: Changes waits until the files stop
  changing (up to 30 s) instead of refreshing every second meanwhile, and the scan for
  files whose only changes are line endings no longer has git open the working files.

### Menus
- Every file and diff menu groups its open items under Open in ▸: Default app, File
  manager and the file's web host ("GitHub"), as the folder menus already did.
- Open in ▸ names the file's default app with its icon ("Notepad"; tooltip "Default for
  .txt files"), then up to five other apps the system lists for the file's type and Other
  app… (Windows' "How do you want to open this file?"; "Open with other app…" in the
  palette), then File manager and the web host. Working-copy files and commit versions alike.
- A branch's, tag's or worktree's menu no longer starts with its name.

### View tabs
- Any view can be pinned to the switch or opened on demand; by default Changes and
  History are pinned and Shelves, Compare, File history and Search open when needed,
  each with a ×. The layout is the same in every repository tab.
- ⋯ at the end of the switch manages the views: drag a row to reorder it or across the
  line to pin it, and the eye shows or hides an on-demand tab. Tabs drag within their
  group in the switch too.
- Shelves stays open when it has no shelves; after its × it comes back with the next shelf.
- Pinned Compare and File history show Compare with… and Choose file… when empty.
- A narrow header shows the tabs as icons, with a × only on the current one.
- After a restart each worktree comes back with its open views and what Compare, File
  history and Search showed, selection included, and on the view you left. A comparison or
  history whose branch or commit is gone comes back empty; Shelves closed by hand stays
  closed. Closing the repository tab or the worktree's chip forgets them.
- The window comes back where it was moved to before it was maximized.

### Cherry-pick
- Cherry-pick opens the merge dialog: it checks the commits first, listing the conflicts
  and where the pick stops, dims the commits the branch already has and leaves them out.
- Leave in Changes brings a commit's changes into Changes without committing, with its
  message ready in the commit box.
- Overlapping local changes go on a shelf first ("Shelve changes and cherry-pick").
- Settings → General → Note the original commit in cherry-picks adds git's
  "cherry picked from commit" line (off by default).
- Commit anyway also finishes a merge, cherry-pick or revert whose commit a hook rejected.
- Commits in the merge dialog are listed by subject, without hashes.
- Hovering a strategy in the merge dialog (Merge, Squash, Fast-forward, Rebase, and
  cherry-pick's Commit and Leave in Changes) shows a card with a small sketch of what it
  makes of the history, drawn with this merge's branch names and commit counts.

### Stacked branches
- Restack… checks the whole stack first: a row per branch with the commits it moves,
  where it stops on a conflict, the pushed commits it rewrites and the worktree that moves
  with it, and what blocks it. A conflict selects the worktree its rebase runs in, the
  banner naming the Restack and what follows after Continue; Continue carries on with the
  branches above.
- After a Restack the stack bar offers Undo, and Delete for a merged branch that left the
  stack.
- Push stack asks first when it would force-push, listing every push, with a ▾ to push
  without the force pushes.
- Rebasing the bottom branch of a stack onto its base offers Move branches above (N), on by
  default.

### Command palette
- The palette finds files: type part of a name or path and the best matches are listed
  with everything else. A changed file opens in Changes with its row selected (clearing a
  filter or opening a Folded files group that hides it); any other file opens its File
  history.
- With nothing typed, your last picks (commands, branches, worktrees, repositories, files)
  come first, above a line; while you type they rank a little higher. A branch, worktree
  or file shows only in its repository, and only while it still exists.
- "discard" and "shelve" list the counted Discard and Shelve ("Discard 3 files…") first
  again.

### Window
- The app opens at the size and place it had when you last closed it, maximized if it
  was. A window left on a screen that is gone opens centred on the main screen at its
  saved size (shrunk to fit).

### Worktree strip
- A repository with no linked worktrees no longer spends a row on the worktree strip: it
  shows once the first worktree exists. Until then a worktree icon before the branch
  button opens New worktree… (Ctrl+T).

### Chip rows that wrap
- The worktree strip's chips wrap onto a second line instead of scrolling sideways
  behind ‹ › buttons; past two lines the strip scrolls vertically with a thin scroll
  bar. Only the worktree icon stays at the start of the first line.
- The main worktree's chip shows a home icon and its branch instead of the folder (the
  tab's name already says it), and leads the chips without a line after it.
- Ignore rules' file chips wrap onto up to three lines, and a branch's shelves in the
  Shelves band wrap under its name (the band shows four lines of chips). Up and Down
  in the band move between lines.

### Worktree folders
- **Move…** on a worktree's menu moves its folder, named after its branch by default (or
  anywhere you type or pick), keeping its view, settings and commit draft. Undo in the
  toast or Edit → Undo moves it back. On its own folder the form says "Already here".
- History's **New worktree here…** shows From as the branch or tag at the commit, else
  its subject, instead of a bare hash.
- A worktree whose folder was moved by hand gets **Locate…**: pick where it went and
  gitbello links it again (`git worktree repair`). Choosing its chip shows Locate… and
  Delete…; Delete… on a missing worktree forgets it and can still delete its branch.
- Prune missing worktrees moved to the Repository menu. Home's Change location now
  repairs the moved repository's linked worktrees.

### Apply patch
- **Repository → Apply patch…** applies `.patch`, `.diff`, `.mbox` and `.eml` files, or
  patch files dropped on a repository tab: a plain diff to the working copy, a mailbox
  as commits (with their authors and messages) or as changes only. The form lists the
  files and commits and says what doesn't fit; a patch made against older lines can be
  applied with a 3-way merge, leaving conflicts to resolve.
- Applied changes undo from the toast, Edit → Undo or the palette's "Undo apply patch"
  (the staged state too); several commits undo from the strip ("Applied 3 patches"). A
  `git am` stopped on a conflict shows in the banner with its step, subject, Skip,
  Continue and Abort.
- The files in Apply patch's form and in the Discard forms show their status icons in
  the file lists' colours.

### Commit and push
- **Commit and push** (Ctrl+Shift+Enter, the commit button's ▾, the Commit menu and the
  palette) commits, then pushes or publishes the branch. It is greyed while amending a
  pushed commit.
- The palette and Repository → Shelve… say what Shelve and Discard take ("Discard 3
  files…"), and the palette no longer shows Delete beside Discard.
- The discard form marks a file in a closed Folded files group as new when it is, and a
  renamed file as renamed.

### Search results
- Search's file rows draw like the file lists: the status icon of a file with local
  changes (modified, new, renamed as `old → new`…), the folder muted, then the name.
- A working-copy search always includes untracked files; the Include untracked option is
  gone.
- **Search context lines** (Settings → Interface, 0 to 10) shows lines above and below
  each match, muted, with a dashed line between groups. Up and Down still walk the
  matches; a click on a context line selects its match, and Copy results includes them.

### Diffs
- Diffs use git's **histogram** algorithm unless the repository sets `diff.algorithm`, so a
  function added between two others shows as one added block instead of a jumble of matched
  braces and blank lines. A set `diff.algorithm` now applies to History's diffs too.
- Moved code reads as moved: a block of three or more lines removed in one place and added
  unchanged elsewhere in the file (indentation aside) shows at both ends in a violet tint
  instead of red and green, with a changed indentation tinted stronger. An arrow on its first
  line says where the other end is and jumps there on a click; Ctrl+F7 (Go to moved lines)
  does the same from the caret. The minimap and its strip mark moves too.

### History
- **All files:** a toggle at the end of a commit's files header shows every changed file as
  a card in one scroll: sticky file headers, collapsible cards (Collapse all, Expand all),
  Folded files groups, images and Markdown previews, the list following the scroll and the
  scroll following the list. Find (Ctrl+F, F3) and F7 go across every file, and a strip
  beside the cards marks where each file starts, its changes and the matches. It is
  remembered; one file stays the default.

### Shelves band
- Shelves drops its sidebar for a band of branch rows: each branch's shelves are chips
  (name, a short age, a mark on automatic ones) and the selected shelf's files and diff
  take the full width below. The current branch comes first, a deleted branch is struck
  through and stashes made without a branch get a **No branch** row. A chip's card shows
  the branch, date, hash and file count.
- One filter matches shelf and branch names (the branch picker is gone); Restore, Discard
  and ⋯ sit beside it. Arrows move between chips and rows, Enter goes to the files and F2
  or a double-click renames in the chip.
- **Move to branch ▸** in a shelf's menu lists the current and recently checked-out
  branches, then Other branch… (a filterable branch list, also the palette's Move shelf to
  branch…). Dragging a chip onto another branch's row moves it too, the band scrolling near
  its edges. The toast offers Undo.
- **Clean up shelves…** (⋯, the palette, a deleted branch's row) lists the shelves of deleted
  branches, old ones and merged ones with check boxes, ticks the deleted branches' and the old
  automatic ones, discards them in one step and offers Undo.
- **Restore in new worktree…** (Restore's ▾, a shelf's menu, the palette) opens New worktree
  named after the shelf and based where it was made; the shelf is restored there before the
  setup runs, and Undo puts it back and removes the worktree.
- The filter row's buttons sit on the field's background instead of a darker strip.

### Compare versions
- Compare's **Changes | Versions** switch compares two versions of a branch commit by
  commit: each commit is kept, edited, dropped or added, and an edited commit shows how
  its message and each file's patch changed. The undo strip's **Compare** opens the branch
  before and after a rebase or history edit, and **Sync ▾ → Compare versions** the branch
  beside its upstream when they diverged.
- Compare's bar is restyled: bordered side chips with a ▾ and the counts at the left, the
  mode switch, Merge… and Recent at the right.

### Blame
- **Skip this commit** (the blame's and a version's menu) hides a reformat or a bulk rename:
  its lines go to the commits before it, in every blame of the repository and every
  worktree. Skipped versions stay in the list, greyed, with **Don't skip this commit**;
  lines no earlier commit has stay on it, muted. Skips are saved inside `.git`.
- The repository's `.git-blame-ignore-revs` (and `blame.ignoreRevsFile`) counts as skipped.
  Blame's options show how many commits are skipped, with **Clear** back to the file's.
- **Follow lines: Off | In file | Across files** replaces Detect moved lines: Across files
  follows lines moved or copied from other files (`-C`), and their tooltip says where from.

### Sync
- **Repository → Fast-forward ▸** moves the local branches that are only behind their
  upstream to it without switching (all of them, or one from its row), so `main` is current
  when you next branch from it.
  Branches checked out in a worktree are fast-forwarded there, so their files follow; one
  with changes in the way, or in the middle of a merge or rebase, is skipped and the toast
  says why. Undo puts them all back.
- The menu bar's Pull and Push moved to **Worktree → Sync ▸**, one flat list with Pull's
  merge, rebase and fast-forward-only variants.

### Diff options
- The diff header's ¶ toggle is now a **diff options** button with **Show whitespace changes**
  and **Show minimap**; its badge shows while whitespace changes are hidden. Where hiding
  them doesn't apply (Changes, the resolver, added files) the chip is greyed and says why.
  View → Diff's item is now **Show whitespace changes**, checked while they show.
- The minimap toggle left the diff, resolver, blame and line-history context menus; it stays
  in View → Diff, and Blame's options have **Show minimap**.
- An image whose pixels didn't change (re-exported, optimised, metadata edited) says
  **Same pixels** after its sizes.
- Find in file: side by side, an unchanged line's matches are tinted once, on the right, as
  the count has them; a bar opened in another view takes the last find's options, on and off.

### Shelve and Discard
- Changes has one **Shelve…** and one **Discard…** instead of six: a file's menu and Delete
  act on that file, the list header's menu and the palette on the checked files (every
  listed file when none is checked), and the header's menu says how many ("Shelve 3
  files…", "Discard all…"). "Include or leave out the selection" is gone (click the box or
  press Space); "Include all" and "Leave out all" keep Ctrl+Shift+S and Ctrl+Shift+U.
- Discarding asks with the same narrow form as Delete branch: a shelf shows its file count,
  branch, age and "auto"; a shelved file its shelf; changed files one row each (a new file
  marked, since it leaves the disk) with "Discard 3 files"; diff lines their count. While
  amending it says the files go back to the commit being amended.

### Shelves follow a renamed branch
- Renaming a branch in gitbello moves its shelves (stashes made elsewhere too) to the new
  name, keeping their dates and automatic flag, so they no longer sit under a name that is
  gone. The rename's toast offers Undo, which moves them back too.

### Search
- **Include ignored** in Search's options also searches the files `.gitignore` hides
  (build output, dependencies, local config).
- **Copy results** and **Copy file paths** in a match's menu and the palette copy every
  result as `path:line: text` lines, or each matching file once, for pasting into an issue
  or a chat.
- Search keeps its options (but not the Files filter) across restarts, and each repository
  reopens Search with the text last searched in it.

### Operation log
- **Edit → Operation log…** lists what moved your branches, tags and checkouts, newest
  first: gitbello's commits, checkouts, merges, rebases, resets and branch changes, and
  changes made outside gitbello. Restore puts every branch, tag and checkout back as it was
  before an entry, in every worktree, after a confirmation that lists what moves, what is
  recreated or deleted and what a worktree keeps, and warns when a branch was pushed since.
  Local changes stay, and the toast offers Undo.
- Tags a fetch brings in get a **Fetch** entry, and Restore keeps them (under Kept) rather
  than deleting what the next fetch brings back.
- Restore greys out with "Untracked files in … would be overwritten" when its checkout
  would overwrite untracked files, instead of stopping halfway.

### Encodings
- A file whose only change is a UTF-8 byte order mark added or removed shows a card ("Byte
  order mark added") with Show diff and, in Changes, **Restore BOM**, which puts the mark
  back as the index had it (Edit → Undo takes it back). When other lines changed too, a row
  above the diff says so.
- UTF-16 files (with their byte order mark) diff as text instead of "Binary file changed",
  everywhere a diff shows. They are read-only: tick the whole file in the list. A file saved
  in another encoding gets an "Encoding: UTF-8 → UTF-16 LE" row, or the card when its text
  is the same.

### Activity
- The side panel stays readable with long names: events sit under one heading per branch
  and per repository, each row is its icon, its text and its time (always shown), and the
  rest (what happened, the branch, the repository, the hash) is in the row's hover card.
  The panel takes the room the grid leaves on wide windows, and repository names trim with
  an ellipsis, two repositories with the same name showing their folders.
- Activity shows its shape while it reads: a placeholder row per repository not read yet,
  the loading line along the top, and "Reading…" instead of "No activity". Each week's
  commits come first, the slower loose ends after, and paging to another week keeps the
  last one, faded, until the new one is in, rereading only its commits.
- A past week's Left lists only the loose ends last touched that week (this week still
  lists everything open), and branches never pushed count whatever their age.
- The missing-folders notice and the idle repositories count are gone.

### Folded files
- Files you rarely read, such as lockfiles or generated code, can fold under a closed header
  at the end of Changes, a commit's files and Compare, with their count. They still commit
  like any other change; the header's checkbox checks them all. Add groups of patterns in
  **Repository → Folded files…**, for one repository or every one, from templates (lockfiles,
  Godot metadata, generated and minified, Unity meta files), or from a file's **Fold file…**.
- Files a repository marks `linguist-generated` in its `.gitattributes` fold on their own
  under **Generated**, with no setup. Folded files lists its patterns (they're edited in
  `.gitattributes`, which its ⋯ menu opens); its check box or the header's **Stop folding
  here** switches it off in that repository.

### History filter
- History's funnel button is now the first row of the search field's options: Show All
  highlights the matches among every commit, Show Matches lists only them. The options
  button shows a badge while a search lists only matches, and clearing the search keeps
  your choice. View → History has Show all commits and Show only matching commits.
- Folder history no longer switches to Show Matches: it searches the folder the way Show
  is set.
- Folder history is now **History of**: its submenu lists the file itself before its
  folders, and the file name in a diff's header or File history's path is a link too.
  **History of…** in the palette says "File or folder…" in the empty field.
- While a search runs, History shows the loading line along the list's top instead of
  "Searching…" in the field.
- The commit hash in the commit details, a shelf's details and the merge dialog is muted
  like the date beside it instead of link-coloured, and its tooltip shows the full hash.
- History's search and File history's filter find a commit by the first 1–3 characters
  of its hash when nothing else matches them (`a1f`), while `add` or `bad` still find
  subjects.
- All branches no longer shows commits gitbello keeps for itself (shelf backups and
  renamed shelves), as it already left out the operation log's.

### Repositories
- A repository git refuses because another account owns its folder says **Not trusted**
  in its tab and on Home, with **Trust this folder**, which adds it to git's global
  `safe.directory` and opens it.

### Commit box
- Your avatar at the start of the summary field shows who you commit as, with where that email is
  set. A click lists the identities used in your Home repositories to commit as one of them
  in this repository, or edits the name and email here or globally.
- Without a name and email, the commit button reads **Set name and email…** instead of
  failing with git's "Please tell me who you are".

### Syntax highlighting
- A regex with a quote inside a template's `${…}` (JavaScript, TypeScript) or a string's
  `#{…}` (Ruby), as in `` `"${a.replace(/"/g, '\\"')}"` ``, no longer turns the rest of
  the file into a string.
- Visual Studio's XML solution files (`.slnx`) are highlighted as XML.
- Files saved with a byte order mark (C# and SQL from Visual Studio) colour their first
  line's first word in full, and Find in file and Search mark the right characters there.
- A comment or string opened before an over-long line's cut and closed after it no longer
  colours every line below as a comment.
- SQL knows PostgreSQL and PL/pgSQL: `ON CONFLICT`, `LATERAL`, `RAISE`, `PERFORM`, trigger
  `NEW`/`OLD`, range and network types, and common functions such as `coalesce` even with a
  space before `(`; a table alias with columns (`AS u(a, b)`) is no longer a function.
- C# generic attributes (`[Validator<int>]`, `[Range<decimal>(1, 10), Obsolete]`) are
  coloured as attributes.
- C# raw-string interpolations and attributes whose arguments wrap go on across lines.
- In PHP files, HTML goes on inside its tag or attribute value after a PHP island that
  spans lines.
- Razor: `@( … )` and `@onclick="…"`-style values go on across lines, `@Render<Item>(x)`
  is read as a generic call, and a text line starting with "while" after a block stays
  text.
- Fixed: highlighting a Razor file crashed on a tag in a code block whose `>` starts
  the next line.
- LaTeX (`.tex`, `.sty`, `.cls`, `.ltx`, `.dtx`) and BibTeX (`.bib`) are highlighted, also in
  Markdown fences (`latex`, `tex`, `bibtex`, `bib`). Math is tinted as code across lines, and
  `minted` and `lstlisting` blocks are coloured in their language.

### Fixes
- A save in the conflict resolver no longer marks the file resolved, with its markers
  still in it, when a background check read it half written.
- With `diff.algorithm=histogram`, a diff you type in matches git 2.54 and later, which
  re-diff changes that moved.
- Open in History on a commit of another branch selects that commit, not HEAD.
- On Linux and macOS, the app no longer closes without a word when git exits before
  reading what gitbello sends it.

## 1.3.0

### History filter
- History's search matches whole commit messages, not only subjects; the commit's details
  mark the match in the message.
- Search History by path: Tab turns what you type, or the tracked folder or file offered
  under the field, into a chip; several paths share one counted chip. Backspace removes
  the last path, Escape clears the text, then the paths.
- The funnel beside History's options lists only the matching commits, still drawn as a
  connected graph: an edge that skips hidden commits is dotted. It is remembered.
- Folder history: History of a folder, from Folder history ▸ in the file menus, a click on
  a folder in a diff's header or File history's path, or "Folder history…" in the palette.

### Commit box
- When a pre-commit or commit-msg hook rejects a commit, **Commit anyway** under its output
  commits again without hooks (`--no-verify`), for a commit or an amend.
- An empty commit box starts with the repository's `commit.template`, without its comment
  lines, and gets it back after each commit; Commit waits until the summary is your own.
- The message you are writing is kept per worktree when you close its tab or quit, and comes
  back when you open it again.

### Auto-fetch
- Auto-fetch waits while the connection is metered (a phone hotspot, a capped plan, as
  Windows or NetworkManager reports it) and says so on the Sync button's tooltip. Settings →
  General → Auto-fetch on metered connections turns it back on.
- Open worktrees of one repository share one auto-fetch instead of each fetching it, and a
  fetch, tag push or tag delete in one updates the others' knowledge of the remote's tags.

### Activity
- Home has a Views section above the filter, with a tile per view of the app (Activity).
- The Activity tab (View → Activity, or its tile on Home) shows a week of your work across
  every repository as a grid of repositories by day, shaded by how much you did: your
  commits on every branch, branches created, rebases, fast-forwards and shelves. Pick a
  cell, a repository, a day or its Left column to see the events in the side panel, along
  with the work left behind (uncommitted worktrees, commits to push, recent branches never
  pushed, shelves). Page through weeks, filter, copy what the panel shows, and click a row
  to open it.

### Tabs
- The Home tab can be dragged anywhere among the tabs and is restored at launch with the
  others; it goes back to filling the window only when it is the last tab left.

### Editing in the diff
- Type straight into the Changes diff to edit the file: click a line (unified, or the right
  side by side) and the usual editor keys work, from Enter keeping the indent to Tab on
  selected lines, Alt+Up/Down to move lines, Ctrl+C/Ctrl+V of a whole line, Ctrl+Z and
  Ctrl+S to save. The diff updates as you type, exactly as git will show it, and hidden lines
  open as the caret walks into them. Escape gives Enter and Space back to picking lines.
- A dot on the diff's header and the file's row marks unsaved edits. Ticking, committing,
  shelving or discarding the file asks to save first (or saves without asking: Settings →
  General); leaving the file, view, tab or gitbello asks Save / Discard / Cancel; Edit →
  Undo takes a save back. A file changed on disk while you edit gets a strip with Reload
  and Overwrite.
- The conflict resolver takes typing too: edit the lines around the conflicts and the lines
  a choice wrote, while the conflicts themselves stay as git wrote them until you choose.
  A choice on a file with unsaved edits saves them first.

### Ignore whitespace
- History's, Compare's and a shelf's diffs can hide changes that only touch whitespace (a
  re-indent, trailing spaces, tabs for spaces, line endings): the toggle next to Whole file
  in the diff's header, or View → Diff → Ignore whitespace. It is saved. A file whose only
  changes are whitespace says "Only whitespace changed", with Show changes. The Changes diff
  always shows every change.

### History of these lines
- History of these lines (Ctrl+Alt+H, in every diff's menu, the blame's menu and the palette)
  lists the commits that changed the selected lines (or the caret's) in File history, each
  with its change to them; git follows the lines through edits around them and renames. A
  "Lines 40–44 ×" chip on the bar goes back to the whole file. The uncommitted changes show
  only while they edit the lines, and the lines follow HEAD as it moves.

### Find in file
- Ctrl+F in a diff or the Blame opens a find bar at its top right: the matches of the whole
  file counted as you type (lines in collapsed gaps too, which open when you step onto one),
  tinted and marked on the minimap, F3 / Shift+F3 to step, Match case and Whole word. It
  stays open across files; Escape leaves the caret at the match. Also Edit → Find in file.

### Search
- Search in files (Ctrl+Shift+F, Edit menu) searches the text of every file of the
  worktree as you type, in a closable Search tab: results grouped by file with every match
  tinted, the selected match's file beside them, F3 / Shift+F3 to step, Match case, Regex,
  Whole word, Include untracked and a Files filter. History's commit menu has Search in this
  commit…. Blame at this line opens the file's blame at the match. Results follow your
  edits. Fetch moved to Ctrl+Shift+R.

### Menus and the resolver
- The menu bar's Worktree menu now sits right after Repository: File · Edit · View ·
  Repository · Worktree · Branch · Commit · Help.
- The resolver names a cherry-picked commit by its subject (“Fix the login retry…”) and a
  reverted one as Revert “…”, instead of a short hash (or "parent" for a revert); the
  legend's tooltip has the hash and the whole subject.

### Image diffs
- Large changed images show sooner: both sides are read while git compares the file, so
  a 4096×4096 PNG appears in under 200 ms instead of 360 ms, and an image shown again
  appears in 50–150 ms instead of 230–420 ms.
- A new file too large to show is marked as added in the diff header, not as modified.
- A large file's Load anyway button is now Load, with an icon.

### Syntax highlighting
- C# colours PascalCase words as types only where a type stands, so properties, constants
  and enum members read as plain code. Kotlin constructor calls read as types.
- CSS `color:red` without a space and values that go on over several lines read as
  declarations; LESS `.@{name}-icon` and SCSS `.icon-#{$size}-x` read as one class.
- Postgres `$$` function bodies, `<!DOCTYPE html>`, Ruby's `a ? b :c` and PowerShell's
  `$env:NAME` inside strings are coloured correctly.
- DevExpress report layouts (`.repx`) are highlighted as XML.
- C# `using` directives and `namespace` names read as plain names all the way through,
  instead of colouring only their first part as a type.
- C# interpolated raw strings (`$"""…"""`, `$$"""…"""`) and raw strings with four or
  more quotes no longer turn the rest of the file into a string.
- C# attributes colour their arguments (strings, numbers, `typeof(…)`) like other code;
  attributes on parameters and before a declaration on the same line are recognised too.
- Razor closing tags keep their tag colour in markup nested inside several `@if` and
  `@foreach` blocks, and `@<tag>` templates in C# are coloured as markup.
- Razor component attribute values that are text or a name (`@bind:event="oninput"`,
  `@bind:format="yyyy-MM-dd"`, `@ref="counter"`) are coloured as strings.

### Ignore rules
- Hide my edits, in the Changes files' Ignore ▸ menu, keeps a modified file tracked but
  stops showing your local edits (git skip-worktree), for local settings files. Repository →
  Ignore rules… lists those files under an Edits hidden chip with Show edits again, and
  "Show ignored files" shows them too. When they block a pull or a switch, the error says
  so and offers Show edits again.

### Open on <host>
- Open on GitHub (and the other hosts) is hidden for a commit or a tag the remote doesn't
  have, so it no longer opens a missing page. Push tag is hidden (greyed in Tags…) for a
  tag the remote already has. Tags are checked after each fetch and remembered across
  restarts, and a commit that only a pushed tag holds counts as on the remote.

### Shelves
- Shelve selected… takes what is ticked: a partly ticked file is shelved by its ticked
  lines only. Shelve lines… in the Changes diff's menu shelves the selected lines.
- Restore and Restore file put a shelf back onto local edits in its files when its lines
  apply cleanly, instead of refusing.

### Command palette
- Every greyed command says why, in the palette, menus and tooltips: "Switch to Shelves",
  "Select a tag", "No rebase in progress", "Worktree folder is missing" and so on, instead
  of "Unavailable here". Check out, Cherry-pick and Merge commit ask for a branch or commit
  when none is selected rather than saying it is already checked out.

### Compare
- The merge dialog has Compare: it opens the current branch beside what is merged, and
  Compare's new Merge… (shown while the current branch is on the left) opens the dialog
  again with the strategy you picked.
- Save as patch…: All changes, the selected commits or a file in Compare, and a commit in
  History, saved as a patch file (`git apply`, or `git am` for commits, which keeps their
  author and message). Untracked and binary files are included; merge commits are refused.

### Blame
- File history always shows the blame: the selected version's file with who last changed
  each line, its commit's details above until a line's commit is focused. The Blame switch
  and the version's diff are gone; Show changes opens the line's commit in History with the
  file selected, and Blame (Ctrl+Alt+B) opens File history at the caret's line. The strip
  over the blame is gone: its counts and options button sit at the end of the path bar.
- Blame keeps the blamed version's changes marked: the lines its commit added or changed
  (the uncommitted ones on the working copy) keep the diff's green and `+`, on the minimap
  too, and F7 steps through them when no commit is focused.
- A focused commit's lines are tinted like a selected row, and its version is marked in the
  list with an outline and the Blame icon instead of a thin bar.
- A new Blame icon: a person beside lines.
- Selecting a version in File history no longer loads its diff in the background: Open
  version opens the selected commit's file directly. A version picked after another now
  shows its full commit message above the blame, not only its subject.

### History editing
- History's commit menu has Rewrite ▸: Reword…, Squash down… (into the commit below),
  Move up and Move down (Ctrl+Alt+Up / Ctrl+Alt+Down) and Drop… for a commit of the current
  branch. Each runs at once as a rebase with no editor, keeping local changes; one that
  cannot run is greyed with why (a merge commit follows, it is on the default branch, ...).
- Rewriting pushed commits, or more than 50, asks first and says a force push follows.
- Conflicts stop in the banner ("Editing history of topic") with Continue, Skip and Abort;
  a clean edit can be undone from the undo strip ("Dropped “x” · Undo").
- Ctrl+Enter in a dialog's text field submits the dialog.
- Absorb changes… (Ctrl+Alt+Enter, in the Commit menu and the Changes list's menu) puts
  each ticked change into the commit that last touched its lines, in one rebase that cannot
  conflict, with no `fixup!` commits left. A preview shows where each change goes and why the
  rest stays, with each file's lines in its hover card; pushed commits are listed unticked,
  and a commit or one of its files can be left out with its check box. Every file
  stays as it was, and the undo strip takes it back ("Absorbed 5 changes into 2 commits").
- Rewrite ▸ gains Absorb… (split a commit into the older commits its changes belong to) and
  Fold in changes (put the ticked changes into the chosen commit). Fold in checks for
  conflicts first and names the later commits it would conflict with before it rewrites.
- In a repository without remote branches, no commit counts as pushed, so history edits no
  longer ask about a force push there.
- Right after a repository opens or HEAD moves, history edits are greyed with "History still
  loading" until the branch's commits are read, instead of "No branch checked out".

### Revert and Reset to here
- History's commit menu has Revert…: it asks, then commits git's revert at once; conflicts
  stop in the revert banner and Undo last commit takes the revert back.
- Reset to here… moves the current branch to any commit: Keep changes staged, Keep changes
  or Discard everything (local changes go on a shelf first). The dialog says how many
  commits the branch leaves or gains and warns when pushed ones would need a force push;
  the undo strip takes the reset back ("Reset main to “subject” · Undo").
- Compare's Commits tab has Revert selected commits…: it reverts the commits HEAD has,
  newest first, in one run.
- Several commits cherry-picked or reverted from Compare are undone together from the undo
  strip ("Reverted 3 commits · Undo"), even after a conflict stopped the run.
- Questions, progress toasts, the operation banner, the undo strip and the reset's shelf
  name commits by subject instead of a short hash.

### Icons
- An operation shows the same icon everywhere: Clone, Open repository, New worktree,
  New branch, Tag and the Copy ▸ items now match between menus, buttons and empty states.

### Fixes and polish
- History's All branches no longer shows git notes, the commits `git maintenance` prefetches,
  filter-branch backups or replace refs as unlabelled commits and stray histories.
- On Linux and macOS, Changes catches up by itself when a burst of file changes (an
  `npm install`, a big checkout) overflows the system's file events, instead of staying
  stale until the window is focused again.
- Pull names the branch's upstream, so a branch whose config lists several merge refs
  pulls the one shown instead of failing with "Cannot fast-forward to multiple branches".
- Middle-click a repository on Home to open it in a new tab while you stay on Home.
- The filter fields' options button has a clearer icon (two toggles instead of three
  crowded sliders) that stays legible at 100% scale.

## 1.2.0

### Markdown diffs
- Markdown files get a Preview mode beside Unified and Side by side: the rendered file
  with each block marked added, removed or changed, its pictures and links read from the
  repository, and the changes marked in its scroll strip.
- Preview shows each changed block with a block of context on each side and its
  section's heading; other unchanged blocks fold into gaps that open five blocks a click.
  Whole file and F7/Shift+F7 work there too, and a heading link inside a gap opens it.

### Syntax highlighting
- Hand-written lexers for 39 language families replace the generic tokenizer: C, C++, C#,
  Java, Kotlin, Swift and shaders apart, plus HTML, XML, CSS/SCSS/LESS, SQL, CSV/TSV (one
  colour per column), .env, ignore files, Lua, Ruby, PHP, Batch and more.
- Functions, constants, builtin types, escapes and doc comments get their own colours;
  string interpolation, HTML's scripts and styles, and Dockerfile and Makefile shell lines
  are coloured as the language they hold.
- Files without a known name or extension are recognised by their shebang. Highlighting
  shows everywhere code is drawn: diffs, the blame, the conflict resolver and the minimap.

### Profile pictures
- Avatars show the person's profile picture, looked up through GitHub (noreply addresses,
  then their pushed commits), GitLab, Gravatar and Libravatar, in the background and
  cached for 30 days. Requests carry only the email. Initials show meanwhile, offline or
  with pictures off.
- Settings → Interface: Show profile pictures, and which sources to ask.

### File history
- File history (Ctrl+Shift+H, or a file's menu in Changes, History, Compare and
  Shelves) opens a File history view: every commit that changed the file, each with the
  lines it added and removed and its diff of that file.
- Renames are followed across branches: commits made under an old name on a branch merged
  after the rename are listed too. A chip marks the commit that added, renamed or deleted
  the file.
- The file's uncommitted changes come first while there are any, with their lines added
  and removed. A history opened from a commit or a comparison is read from there, so a
  file deleted since still has one.
- The field over the versions filters them by message, author or hash (Ctrl+F), counts
  the matches and holds Compact rows.
- File history has its own icon, a page with a clock.
- A version can be restored into the working copy (with Undo), opened, or shown in
  History; two Ctrl+clicked versions open in Compare, filtered to the file.

### Blame
- File history's bar has a Blame switch (Ctrl+Alt+B): on, the selected version's diff
  gives way to the file's lines, each run with the avatar and name of who last changed it
  and when, and a bar that is stronger the newer the commit. Off, the diff is back.
  Ctrl+Alt+B on a file anywhere else opens its history with Blame on, at the line under
  the diff's caret.
- The version selected in the list is the one blamed: the working copy (uncommitted lines
  say so) or the file as any commit left it, under the name it had there.
- Clicking a line's gutter focuses its commit: its details show over the file, its lines
  are tinted and marked in the minimap, its row is marked in the versions, and Next and
  Previous change step through its lines.
- Blame before this commit blames the file as it was before the line's commit, across
  renames; Show changes turns Blame off on that commit's diff of the file.
- Blame options: Ignore whitespace and Detect moved lines, both remembered.
- The text shows at once and the gutter fills as git reports the lines.

### Compare
- The "Show full difference" line is gone: "Only on <left>" has an Include pill instead.
  Off, All changes is since the fork and the left side's commits are dimmed; on, it is the
  full difference.
- A path in double quotes in the files' filter shows only the file at exactly that path.
  File history's Compare versions uses it, so files whose path merely contains the file's
  no longer show.

### Views
- Alt+1 to Alt+5 show the first to fifth view of the switch as it is shown, so the number
  matches the screen when Shelves, Compare or File history come and go. Tooltips and the
  View menu show a view's current number.
- Alt+PageDown and Alt+PageUp go to the next and previous view (were Ctrl+PageDown and
  Ctrl+PageUp).
- Ctrl+F focuses the filter in Compare.
- Compare commits is the shorter name of Compare these commits.
- Pane sizes (the left column, the shelf files, the commit details' height and files
  width) are the same in every tab and worktree, so switching does not move a divider;
  a resize applies everywhere at once. The first sizes come from the most recently opened
  repository's.

### History
- Rows show the current branch by name and fold the other branches and tags into one chip
  per kind with a count; the refs popover lists a chip's refs with their full names, and
  stays open while a ref's menu is shown. The details list every ref up to six.
- Short hashes always show 7 characters.

### Branch list
- The branch list (Ctrl+B) is one flat list with a filter: Recent (the current branch and
  the last ones checked out in any worktree), then Local and Remote, each branch once with
  its ahead/behind pills. A short list drops the headers.

### New worktree
- One New worktree dialog (Ctrl+T) for every case: the branch field searches local and
  remote branches or offers + Create <name>, with From, the folder and Run setup.
- Open in new worktree, on a branch's menu (or Alt+Enter in the branch list), makes the
  worktree at once in the template folder, with an Undo toast; offline it falls back to
  the last fetch and says so. History's commit menu has New worktree here….
- Worktree setup… keeps commands to run in a new worktree; a failed setup says so in a
  toast.
- The worktree strip scrolls with ‹ › buttons when its chips don't fit, and the worktree
  list works like the branch list.

### Sync and force push
- A branch rewritten by your own amend, rebase or reset shows Force push ↑M ↓N with a
  warning icon instead of Sync, confirmed in words for the rewrite; shared branch names
  (main, develop, release/*…) keep Sync.
- Force pushes use a lease pinned to where the last fetch saw the remote branch, so a
  background fetch cannot let one overwrite commits nobody looked at.
- Sync's ▾ offers Fetch, Pull and merge, Pull and rebase, Push and Force push…, each with
  its icon and shortcut.

### Merge and rebase
- The merge dialog is restyled, with icons for each strategy, folding Conflicts and
  Commits sections, and Rebase beside Merge, Squash and Fast-forward: a check shows the
  commits it would replay first, and an undo strip takes it back.

### Menus and tooltips
- One menu per object and an eight-menu bar; every item has its own icon. Edit → Undo
  takes back the newest file change, Copy ▸ gathers what can be copied, and Open on
  <host> opens commits, branches and files on the remote's website.
- A worktree's menu has a Branch submenu.
- Tooltips are cards with the shortcut as key caps, and disabled items say why in a
  short fragment.

### Filters
- Filter options open from a sliders button beside each filter field, with a count of
  the options on and Clear: Changes (included, excluded, new, modified, deleted, line
  endings only, ignored), History (branches, rows, graph), File history, Blame and the
  shelves' branches.

### Commit button
- The commit button reads "Commit to main" when the commit takes every file, and counts
  files only when that says something new: "Commit 2 of 5 files to main" when some are
  left out, "(1 partly)" when some take only part of their lines and "(3 hidden)" when
  the filter hides picked files. Save amended commit counts the same way. A label too
  long for the button drops "to main" first.
- A Changes filter that matches every file no longer reads "5 of 5 changed files".

### Loading and empty states
- A panel loading for the first time shows one smooth spinner in the accent colour in the
  middle with a short caption, with no seconds counter. One reloading shows a thin accent
  line sliding along its top edge, in every panel.
- Empty panels show an icon and a short title: "No file selected", "No commits yet",
  "No differences", "No changed files". A filter that matches nothing says "No matches"
  with a Clear filter button (Changes, Shelves, Compare, File history and Home).
  Their buttons have icons.
- History of a repository without commits says so in the commit list, not the details.
- Empty states wait for the load: a panel stays blank until it knows it has nothing.

### Renamed and moved files
- File lists show a moved file under its new path; a file renamed in its folder still
  reads `docs/old.md → new.md`. The tooltip says where it came from.
- The diff header shows both full paths, `src/util.rs → lib/core/util.rs`, cutting the
  old path's folders first when narrow, then the new path's, never the new file name.
- A file moved without `git mv` shows in Changes as one renamed file instead of a deleted
  and an untracked one, with its diff against the old path. Committing, discarding (and
  its Undo) and shelving take both paths. Skipped above 500 deleted or untracked files.
- Amending a commit that moved a file shows the rename, and so does a move made while
  amending.
- Shelving a staged rename takes its old path along.

### Cards
- A file renamed or copied without changes, or whose mode alone changed, shows a card
  with Show file: the whole file, until the whole-file toggle is turned off. The choice is
  kept for that file until gitbello closes.
- A conflict where one side deleted the file the other changed, or where only one side
  has it, offers Show changes: the changed side's diff against the merge base (or the
  only side's whole file), read-only, under a slim bar with the same choices.

### Deleting worktrees
- Delete dialogs open at once; whether the branch is merged fills in when the check
  finishes (the loading spinner and "Checking…" meanwhile, or "could not check").
- What a row loses shows as small tinted badges with icons, like the merge dialog's
  ("2 not in main", "1 not pushed", "1 changed file", "rebasing"), merged branches in
  green; hover one for the details.
- A branch squash-merged into main counts as merged ("squash-merged"), and one whose
  commits were rebased or picked into main as "merged", in Delete worktree, Delete branch
  and Clean up merged worktrees.
- Delete worktree ticks the branch (and its remote branch) only once it is found merged.
- A worktree in the middle of a rebase or bisect offers the branch it started from, and
  says the operation goes with it.
- A detached worktree with commits on no branch offers "Keep as" a new branch, ticked,
  with a green count of the commits it keeps; click the name to rename it. Unticked, the
  folder says how many commits on no branch go with it.
- Clicking right on a row's check box toggles it (it used to toggle twice); Space toggles
  a focused row.

### Fixes and polish
- The commit summary shows its length past 50 characters, amber past 72.
- A toast's Undo closes once its change is taken back elsewhere.
- K scrolls the focused list back to its selected row.
- Scrolling closes tooltip cards until the mouse rests; middle-click autoscroll works on
  whatever scrolls under the mouse, in every window.
- The taskbar flashes when a job over about 3 seconds ends while gitbello is in the
  background.
- Create and Initialize fill in Initial branch from git's init.defaultBranch.
- A clone writes a commit-graph in the background, so its history loads faster.
- Context menus no longer open empty when a right-click brings gitbello to the front.

## 1.1.0

### Compare
- Compare any two branches, remote branches, tags or commits, or one of them with the
  working copy, Since fork (like a pull request) or Exact. Files and Commits tabs, with
  the commits only on each side and an All changes row.
- Open it from Branch > Compare… (Ctrl+Shift+C), a ref's menu (Compare with current
  branch, Compare with…), or two commits Ctrl+clicked in History; recent comparisons are
  kept.
- Restore a file from either side (with Undo) and cherry-pick commits onto the current
  branch.

### Views
- The Changes, History, Shelves or Compare view you pick stays when you switch worktree
  or repository tab.
- Alt+1 to Alt+4 show Changes, History, Shelves and Compare (Ctrl+Shift+G and
  Ctrl+Shift+H are gone); Ctrl+PageDown and Ctrl+PageUp go to the next and previous view.

### History
- Two-line rows with the author's avatar, relative dates and ref chips: one branch (a
  local branch and its remote branch merged) and one tag, with "+N" for the rest.
  Compact rows and the graph can be turned off from the search field's menu.
- Co-authors from `Co-authored-by:` trailers show in the rows and the details, and the
  search finds them.
- The header row is gone: the search field counts matches ("3/41").
- Commits on a branch that isn't published yet count as outgoing (Sync's Publish count,
  chips and Home).

### Ignore rules
- Ignore changed files from the Changes list's menu: the file, its name, its extension or
  a folder, with a preview of what the rule hides, in the repository's `.gitignore`,
  `info/exclude` or your global excludes file. A tracked file can stop being tracked.
- Repository > Ignore rules… lists every rule file, what each line hides, unused rules
  and tracked files that match, and adds rules from templates.
- "Show ignored files" in Changes, with the rule behind each file and Stop ignoring.
- A folder that fills Changes (build output) offers to be ignored.

### Deleting branches
- Deleting a branch says what it would lose (commits not in the main branch, commits not
  pushed, its worktree) and deletes it in one step, merged or not.
- It offers to delete the branch on its remote too, ticked unless the branch has commits
  the main branch lacks. Worktree deletes and Clean up merged worktrees offer the same.
- Delete dialogs list what goes as compact rows: an icon, the name and what it would
  lose, warnings in amber and merged branches in green.
- The checked-out branch can be deleted: gitbello switches to the main branch first, or,
  in a linked worktree, deletes the worktree with it and shows the main one.
- Undo on the toast brings the branch back, and pushes its remote branch back.
- Remote branches can be deleted from their menu, Delete deletes the selected branch in
  the branch list, and deleting a tag can delete it on the remote too.

### Diffs
- An image viewer for PNG, JPG, WebP, BMP, TGA and SVG: split, onion skin, swipe and
  difference, with zoom and pan. Image conflicts preview both sides.
- The diff header picks the mode (unified or side by side, or the image modes);
  Ctrl+Shift+D cycles them. The mode is saved per viewer.
- Line endings: a row says when a file's endings changed and when it has no final
  newline; a file that changed only its endings shows a card instead. Restore line
  endings puts them back (with Undo), and Changes marks these files `EOL` and can show
  only them.
- Open opens a file, or the version a diff shows, in its default app. It replaces Open
  in editor and the editor setting.

### Worktrees
- The worktree icon's list has a filter, the chip's menu on right-click and a footer
  with New worktree…, From branch…, Clean up and Prune.
- A worktree deleted outside gitbello closes quietly.

### Changes
- The checkboxes are the only multi-file selection: clicking a row shows its diff.

### Keyboard
- Shortcuts live in Settings > Keyboard (Ctrl+/): filter by name or by pressing keys,
  see what you changed, reassign on a conflict and reset all.

### Speed
- Clicks and selections run before background refreshes, stale jobs are dropped,
  unchanged refreshes are skipped and History loads only new commits. Lists, diffs and
  commit details show when they are loading.

### Fixes and polish
- A new logo, restyled filter fields, a scrolling commit list in the merge dialog.
- The Windows process shows as just "gitbello" in Task Manager.

## 1.0.0

The first release. gitbello is a Git GUI for people who keep many repositories and
worktrees open at once: every repository has a tab, its worktrees sit in a strip of chips
inside it, and live status shows everywhere. It runs on Windows, macOS and Linux, on top
of the git you already have (2.40 or newer).

### Repositories and worktrees
- Home lists every repository you've added, with recent ones first, pinning, grouping by
  folder and a filter, and shows each one's branch, changes and ahead/behind counts.
- Add repositories by cloning, creating, initializing a folder, adding an existing folder
  or scanning a folder for all the repositories inside it.
- One tab per repository. Its worktrees are chips with their branch, changes, conflicts
  and lock state; Ctrl+1…9 switch between them.
- New task makes a branch and its worktree in one step, in `.worktrees/<branch>` by
  default (editable in Settings). Clean up merged worktrees lists those whose branch is
  merged or gone, with their branches.
- Add, remove, lock, unlock and prune worktrees; a worktree whose folder is gone is marked
  instead of failing. On Windows, deleting a worktree that a program is running from
  names the program.

### Changes and commits
- Tick files, hunks or single lines to commit: the commit is built from your selection
  in a temporary index, so whatever was staged elsewhere stays as it was.
- Amend, see the output of a failing hook, and discard files, hunks or lines with Undo.
- Undo the last commit when it isn't pushed yet: its changes and message come back.

### Diffs
- Unified and side-by-side diffs with syntax highlighting and changed words highlighted
  inside lines.
- A minimap of the whole diff beside it, with next and previous change.
- Choose the added and removed colours in Settings.

### History
- A fast commit graph for the current branch or all branches, with commit details and
  the commits not pushed yet marked.
- Search by subject, author or hash, with the matches marked along the scroll bar.
- Cherry-pick a commit from the graph.

### Shelves
- Shelves are stashes tied to a branch: shelve files (untracked ones too), then restore,
  rename or discard them, whole or a file at a time, with Undo.
- Switching branch with local changes asks whether to bring them along or leave them on
  a shelf, and offers them back when you return.

### Sync, branches and tags
- Fetch, pull and push with progress and cancel. Errors come with a fix, like pulling
  when a push is rejected.
- Auto-fetch keeps ahead/behind counts current.
- Create, check out, rename and delete branches and set their upstream; create, delete
  and push tags; manage remotes.

### Merging and conflicts
- Merge shows before it starts whether there will be conflicts, and offers to
  fast-forward, create a merge commit or squash.
- A conflict resolver in the diff pane, unified or side by side, with the base on demand
  and cards for conflicts that aren't text.
- Continue, skip or abort merges, cherry-picks and rebases from the banner.

### Everywhere
- A command palette, menus and rebindable shortcuts for every action.
- Light and dark themes that follow the system, with your accent colour.
- English and Italian.
- Open a repository in your editor or a terminal, see every git command gitbello ran,
  and middle-click to autoscroll any list.
