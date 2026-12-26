# Files view

The files of a worktree as a tree, several of them open as tabs: of the working copy, whose text is [typed in](#typing) here, or read-only of any branch, tag or commit.

## Version

- One version for the whole view: the working copy, a ref (a branch, a remote branch or a tag, by its full or short name), a commit (anything git resolves to one: `GitBackend::find_commit`), named by its subject, or a shelf (`shelf:<oid>`), named as in Shelves. Switching it switches the tree and every open tab.
- **A ref is followed:** when it moves, the files shown stay until the new commit's are read. When it is deleted the view goes back to the working copy and says which name is gone (`files_version_lost`), also when that happened between launches: a saved `refs/…` name is never looked for under another name.
- **A shelf** is the whole tree with the shelf on it, its new files included. The picker doesn't list shelves: Open in Files in Shelves is the way in. A shelf restored or discarded since keeps showing for as long as git has its commit.
- A version git can't find is reported (`files_version_failed`) and changes nothing.
- **Version and file in one step:** `files_open_at` reads the file only in the version asked for, never in the one before, and opens nothing when the version isn't there. Any file opened while a version is being resolved waits for it.

## Tree

- **Working copy:** the index's files that are on disk, the untracked ones and, with **Show ignored files** (`files_show_ignored` in the config, on by default, one setting for every repository), the ignored ones. A tracked file deleted on disk is left out, as is one a sparse checkout leaves out (hidden edits, `skip-worktree` with the file there, stay). A conflicted file shows once. `.git` never shows.
- **A commit:** the files of its tree.
- Each file has its status code (`M`, `A`, `?`, `R` with where it came from, `U`…), each folder the number of changed files under it, deleted ones included. A commit's files have none.
- **Folders** come before files, both by name ignoring case, start closed, and one that holds just another folder is joined with it (`a/b`). The open ones are kept by path, across versions and restarts.
- **Submodules** and repositories inside the worktree are one row that never opens.
- **Links** are listed, never followed.
- **An ignored folder** is a closed box: git lists it as one entry, and its contents are read one level at a time when it is opened. A link or junction in it is a row, not a folder. The open ones are read again after each status refresh (the watcher doesn't see most changes in them; a refresh on focus does).
- **The filter** matches the text anywhere in the path, ignoring case, and shows the matches with their folders open; clearing it brings back the folders as they were. It doesn't look inside ignored folders never opened.

### Refreshing

While the view shows, each status refresh lists the working copy again: `git ls-files` with the status just read. The ignored files are a list of their own, since git walks every folder for them, and never hold the rest back: the tree shows without them first, one list runs at a time, and after each it rests twice as long as it took, so a repository with a slow one spends at most a third of the time on it. Reads of open ignored folders rest the same way. Nothing runs while the view doesn't show; it catches up when it does. A list that finds the same rows changes nothing on screen.

## Open files

- **Tabs:** at most one is the **preview tab**, whose place the next file opened takes unless it is kept (`keep`, or `files_keep_tab`). A new tab goes right after the current one; a file already open goes to its tab. Closing the current tab shows the last one looked at before it. Tabs move and have no limit.
- **A file missing** in the version keeps its tab and says so (`missing`); it is back when the version is, or when the file is on disk again.
- **What a path opens as** (`kind` in `files_info`):
  - `text`: also UTF-16, decoded. A **link** is a text with where it points, as git stores it, on every version (`link`).
  - `image`: a format the image viewer shows, by name and content. A file named as one with other content (a Git LFS pointer) opens as text.
  - `binary`, with its size.
  - `too_large`: text over 8 MB (`LARGE_BLAME_BYTES`) and images over 20 MB (`MAX_IMAGE_BYTES`) are only read when asked for (`files_load_anyway`).
  - `missing`, `submodule` (with its commit) and `repo`.
- **On disk:** the current file is checked after each status refresh by its size and time, and read again when they differ; the same content again changes nothing. The other tabs are checked when they are shown. A path behind a link to a folder is `missing`, unless git lists it (on Windows it looks into junctions that are not ignored).
- **What can't be typed in** says why (`read_only` in `files_info`: `too_large`, over 4 MB, `utf16`, `not_utf8`, `link`), for a text of the working copy only.
- **Memory:** only the current file is kept in full; the ones shown before stay loaded up to 64 MB (`KEPT_BYTES`), oldest dropped first, so going back to a tab or a version shows it at once.
- **Saved state** (`files_state`, "" with nothing to keep: no tab, no version, no open folder): the version, the tabs with their order, preview, last-looked-at order and the view's own text for each (its scroll position), and the open folders. Restoring shows the tabs at once and their files once the version is known.

### An open file is a diff slot

The current tab's file is `DiffSlot::Files` (`"files"`), a `FileDiff` without hunks (`DiffKind::File`) whose lines all come from its "old file", shown whole, as Show file does on a rename's card; what the text changed since the last commit is kept beside it ([Change marks](#change-marks)). The diff viewers' calls work on it as they are: rows with syntax colours, Find in file, the minimap, the picture, the Markdown preview with its pictures, Open. It offers one column of text (`unified`), with `preview` for Markdown, or a picture alone (`single`).

Typing, and Discard change, which types the old lines back, are all that writes from it: picking, staging, discarding and shelving lines and commit groups refuse the slot, hunks and Whole file don't apply to it, and git is never asked to diff it (`GitBackend::diff` fails).

While a draft of the file is held (typed in here, or with unsaved edits from another view) the slot draws the draft's text (`OpenFiles::show_draft`, `runtime/draft/files_slot.rs`): nothing reads the file for it, and its line states and Markdown document come from that text. A file with unsaved edits is never kept a second time among the files shown before (`KEPT_BYTES`): coming back to it draws the draft again.

## The view

`godot/app/files/`, in the view switch after History, on demand by default. It opens from ⋯, the palette, Alt+number and the files of the other views ([below](#open-in-files)). Its × (and **Close files**, `files.close`) forgets its tabs, version, filter and open folders, as Compare's and Search's do.

- **Left:** the filter field over the tree. The field's left end is the version (`VersionButton`, as in Search: its icon, accented off the working copy, its name in the tooltip); a click or Alt+Up anywhere in the view opens the picker. Its options hold **Show ignored files**, greyed off the working copy.
- **Tree rows:** a folder's or a file's name; a status icon only on changed files, so the others start where a folder's icon does; a folder's chip counts the changed files in it; ignored files are dimmed. A click on a folder opens or closes it, as in every file tree. The tree goes to the current file's row; while the cursor is elsewhere, that row stays marked.
- **Showing a file:** reaching its row (a click, the arrows) shows it in the preview tab, whose name is in italics; Enter, a double-click on the row or on the tab keeps it. Enter in the filter opens its first match, Down goes to the tree. Right goes from a file's row to its text, with a typing caret where the tab was left; Escape, then Left, goes back. In a text that can't be typed in Right selects a line and Left goes back at once.
- **Tabs** (`FileTabs`): one flat row, the current tab joined to the file under an accent line, × on the current and the hovered one; a middle click closes, a drag reorders. Files of one name show the folder that tells them apart. When they don't fit, the wheel scrolls the row, the current tab stays in view and a **▾** at the end lists every open file with its folder. Without a tab the row is hidden and the file area says "No file open". Each tab keeps its scroll and caret until the view closes.
- **Tab keys:** Ctrl+Tab and Ctrl+Shift+Tab go round the files (`files.next_tab`, `files.previous_tab`), Ctrl+W closes the current one (`files.close_tab`), while Files shows with a file open; with one file Ctrl+Tab does nothing. Without a file they are the repository tabs' keys again ([shared keys](MENUS_AND_TOOLTIPS.md#settings--keyboard)).
- **After a restart** the view comes back as it was left, the first time it shows: version, tabs, each with its place, and open folders ([UX.md](UX.md#view-switch)). The filter's text doesn't. Closed with its ×, pinned or not, it saves nothing. A file opened before it has shown again joins the restored tabs.
- **Path bar** (`DiffPanel.make_file`): the status icon, the path (a click on a folder or on the name shows it in the tree: [DIFF_VIEW.md](DIFF_VIEW.md#the-path)), the version's chip off the working copy (a click opens the picker), then Text / Preview for Markdown, Find in file and the options (Show minimap). A picture shows its size there. Text or Preview and Show minimap are the diffs' own saved settings: changing them here changes the diffs too.
- **A link in a Markdown preview** to a file opens it in the preview tab.
- **Cards** in place of what has no text or picture: "Binary · 180.0 KiB" with Open, "Large file · 12.00 MiB" with Load anyway, "Submodule · 1a2b3c4", "Repository", "Deleted", "Not in the working copy", "Not in v2.3".
- **Menus:** a file's and a folder's ([as in every tab](MENUS_AND_TOOLTIPS.md#files-and-folders), with Show changes on a changed file and Collapse all folders on a folder), a tab's (Keep open on the preview, what a file's holds, Close, Close others, Close tabs to the right, Close all) and the text's (Copy, on a change Open change, Discard change and Show changes, Find definition, Find uses, File history, Line history). They act on the version shown; what needs the file on disk is greyed "Not the working copy" there, and the history of a new or ignored file is greyed with why.
- **Find definition and Line history** open in the panel under the file, reading the commit shown; Find uses and Search in files hand Search the version itself, so it follows a branch.
- **A deleted branch or tag** read by Files and Search is said to be gone in one toast (`LostVersions`), once one of them is on screen.
- The view reads nothing while it is not on screen (`files_set_visible`).

### Typing

A text file of the working copy is typed in as the Changes diff is ([DIFF_VIEW.md](DIFF_VIEW.md#typing-in-the-diff): the caret, the keys, Ctrl+Z past a save, the changed-on-disk strip), with Find and Replace (Ctrl+H) over it. It is the worktree's one unsaved text of that file: what is typed here shows in Changes' diff, its All files card, the resolver and Search's preview, and the other way round.

- **The caret:** a click, Right from the tree, and a line opened from a search result, a diff or a definition put one in. Escape selects its line; then Left or Ctrl+Shift+E goes to the tree.
- **The first edit keeps the preview tab**; a caret alone doesn't.
- **The unsaved dot** leads the name on the file's tab and in the ▾ list, follows the path in the path bar and ends the file's row in the tree. Folders have none, and neither have the tabs of another version. A conflict has no mark on a tab.
- **Save file** (Ctrl+S) and **Save all** (Ctrl+Shift+S) work here as everywhere.
- **Closing** a tab (×, middle click, Ctrl+W), several (Close others, to the right, all) or the view asks once about the unsaved files among them ([Unsaved edits](DIFF_VIEW.md#unsaved-edits)): Save, Discard or Cancel, which closes nothing. Discard drops the text in every view. Switching tab, version or view asks nothing, nor does closing while another version shows: the text stays, listed in Changes.
- **A conflicted file** is plain text here, its markers included. The resolver redraws its blocks from what is typed; saving with no marker left stages the file.
- **An empty file** shows line 1 to type on.
- **Changed on disk** under unsaved edits: the text stays, with the strip (Reload, Overwrite), also when the file is deleted, or is missing in a version looked at meanwhile.
- **On an SSH host** out of reach typing goes on, and Save says why it can't ([SSH.md](SSH.md)).
- **What can't be typed in** (over 4 MB, UTF-16 or another encoding than UTF-8, a link) has a **lock** after its path, whose tooltip says why: "Read-only: over 4 MB". Another version has no lock: its chip says enough.
- **The Markdown preview** shows the unsaved text; keys don't type in it.
- **In code:** `FilesView` sets a `DiffEditing` on its panel's view (slot `files`); `UnsavedEdits.leave_files` asks before tabs close.

### Change marks

A text of the working copy marks what it changed since the last commit, unsaved typing included: what the Changes view would list for the file, staged or not. During a merge that is everything the merge brought in.

- **The marks** are in a lane at the gutter's left edge: a bar beside lines that were added (the added colour) or changed (amber), a triangle between the lines where some were removed (the removed colour), above the first line or under the last one too. The strip at the right edge has the same three; Find's matches draw over them. The lane is there in every text, so a text never shifts when marks come or go. The mark under the mouse is wider, and a click on it opens or closes its change; the line numbers beside it still select lines.
- **A change open:** a row with **Discard** and **×**, then the last commit's lines on the removed tint without numbers, above the new lines on the added one, with the changed words marked. The clicked line keeps its place on screen. One change is open at a time; it follows the typing and closes when its last difference goes, with another tab or version, in the Markdown preview and after a restart. Another view and back leaves it open.
- **Old lines** can be selected and copied, not typed in. The arrow keys, Find in file, Ctrl+A and a selection begun in the file's text leave them out; one begun in them stays in them. Their menu is Copy (all of them without a selection), Discard change and Close change.
- **Alt+Enter** (`files.toggle_change`, "Open change" or "Close change") opens or closes the change the caret is on; removed lines belong to the line after them.
- **F7 / Shift+F7** (and Ctrl+Down / Ctrl+Up while typing) go to the next or previous change and wrap: the caret goes to its first line, and an open change moves along. Without a caret they only scroll, and Alt+Enter opens the change they went to.
- **Escape** closes the find bar, then the change, then leaves the text.
- **Discard change** (`files.discard_change`) types the last commit's lines back: one undo step, saved like any other typing. The caret goes to the first of them, so Ctrl+Z takes back exactly that; the change stays closed.
- **Show changes** in the text's menu (`files.show_change`) goes to that line in Changes (in All files mode, in its card), in the commit group's view that holds it, else Ungrouped's. If Changes can't show the line in time it stays on the file. Back returns to the line in Files.
- **No marks,** with the reason on the greyed actions: another version ("Only in the working copy"), a new file ("New file"), a conflicted one ("Resolve conflicts first"), a file that can't be typed in ("Read-only"), the Markdown preview ("Switch to Text"), else "No changes in this file". While the last commit's file is read it is "Reading the last commit", on an SSH host out of reach "Disconnected from ‹host›"; the marks shown stay meanwhile.
- **In code:** `files_view/changes.rs` (`TextChanges`) compares the text with the last commit's with the draft's own diff (`draft/xdiff.rs`), again only around the lines a key touched. `runtime/files_view/marks.rs` says what a file is compared with (`compared`, from the status) and reads it in a job, the first comparison included; an unchanged file reads nothing, its marks start from the text on disk. The open change's rows are layout rows (`LayoutRow::ChangeBar`, kind 6 in GDScript, and `LayoutRow::OldLine`); `DiffChanges` (`godot/ui/diff_view/diff_changes.gd`, `DiffView.changes`, null in every other view) goes between rows and lines, draws the lane and handles the open change. A tab's place is saved in lines, not rows.

### Open in Files

**Open in Files** (`files.open`, Ctrl+Shift+E) opens the file in focus in the preview tab, or shows the folder of a folder's menu in the tree, opened. It is in every file's and folder's menu (the Definitions rows': `definition.open_in_files`) and above Open in ▸ in the menus of text (a diff, the blame, Search's preview). A click on the file name over a diff, Enter or a double-click on a result in Search or on a definition and a file picked in the palette open here too. [Back](UX.md#back-and-forward) (Alt+Left) returns to where it was opened from; clicks in the tree, changes of tab and Markdown links are steps of their own.

| From | Version |
|---|---|
| Changes, the palette | the working copy |
| History | the commit shown, HEAD's too |
| Compare | the commit it is narrowed to, else its right side, a branch as the branch |
| Shelves | the shelf |
| File history | the version shown |
| Search | the version searched |
| Definitions | the version it was found in |

- **Line:** (with a typing caret where the file takes one) with the focus in the text, the caret's; on a removed line the nearest one still there. A Search result opens on its line. From a list the tab is where it was left. A Markdown file opened on a line shows its text there this once, whatever the saved mode; choosing Preview in the tab ends that.
- **A file that version deleted** opens at once when the version Files shows has it. Else "Deleted file" asks, naming the last commit that has it, and **Open that version** opens it there. A file no commit ever had says "Deleted, in no commit" in a toast.
- Without a file the key shows Files; in Files it goes to the tree.
- **Another version:** with files open in one version, a file of another asks first: "Switch version in Files", with both versions and the number of tabs: **Switch**, or **Open in ‹version›** ("Open in the working copy") when the version shown has the file too, which switches nothing. The commit a shown branch is at is the same version: the view stays on the branch. Then History asks about its unsaved message, as before any switch of views. Cancel on either leaves everything as it was.
- **In code** every way in goes through `WorktreeView.open_in_files(path, spec, line, version_name)`; `files_target()` says what the view on screen would open and `open_files_target()` opens it, deleted or not. Both questions first look in the background (`RepoSession.locate_file`): the view only asks if it is still the one on screen.

## Core

- `files_view/listing.rs`: `Listing`, the files of a version as nodes built once in the job, from `git ls-files -t --stage` and the status (`working_entries`), or `git ls-tree -r`; `Marks`, what the status says of them.
- `files_view/tree.rs`: `FilesTree`, the rows cut from a listing by the open folders and the filter, and what ignored folders hold.
- `files_view/version.rs`: `Version`. `files_view/tabs.rs`: `Tabs`. `files_view/saved.rs`: the saved state as TOML.
- `files_view/open_file.rs`: `Request::read` reads a file with all its viewer needs: syntax, line states, the Markdown document or the picture.
- `files_view/changes.rs`: `TextChanges`, what a text changed since the last commit, and the open change.
- `backend/files_view.rs`: `index_files`, `commit_files` and `entry_at` (what git has at one path).
- `runtime/files_view.rs`: `FilesView` (`RepoState::files_view`): the version, the lists, their pace. `runtime/files_view/open.rs`: the tabs and the open file. `runtime/files_view/marks.rs`: what its marks compare with. `runtime/locate_file.rs`: whether the version shown has a file, and the last commit that has a deleted one (`GitBackend::last_commit_with`). Its jobs (`read files view`) hand their results over a channel, taken in by `Runtime::poll`; a read nobody waits for any more is cancelled.
- Every file is read through `gitbello_core::files`, so repositories on SSH hosts show the same. There a file's time is to the second, and files a sparse checkout leaves out are not looked for.
- `gitbello-cli files <root>` prints the tree, or a file as the view opens it (`--show`), with `--time`.

## gdext

On `RepoSession`; each call's comment says what it returns.

| Calls | |
|---|---|
| `files_set_visible(on)`, `files_close()` | the view shows or not; forget everything |
| `files_info()` | the version, and the current tab's file (`ignored` whatever rows show) |
| `files_set_version(spec)`, `files_shows(spec)` | switch; whether it is the one shown (or, after a restore, about to be) |
| `files_open(path, keep)`, `files_open_at(spec, path, keep)` | open a file, here or in another version |
| `files_tabs()`, `files_select_tab(id)`, `files_step_tab(forward)`, `files_keep_tab(id)`, `files_close_tab(id)`, `files_move_tab(id, to)`, `files_set_tab_view(id, view)` | the tabs |
| `locate_file(path, revs)` | look for a file in the version shown and in the commits before `revs`; `file_located` follows |
| `files_load_anyway()` | read a `too_large` file |
| `files_state()`, `files_restore(state)` | save and restore |
| `files_tree_info()`, `files_tree_rows(start, count)`, `files_tree_row_of(path)`, `files_tree_row_showing(path)`, `files_tree_parent(row)` | the rows (`row_showing`: also the joined row a folder is on) |
| `files_tree_set_open(path, open)`, `files_tree_collapse_all()`, `files_tree_reveal(path)`, `files_set_filter(text)` | open, close, filter |
| `files_changes()`, `files_change_at(line)`, `files_change_line(index)`, `files_open_change(index)`, `files_step_change(from, forward)`, `files_old_text()`, `files_discard_change(index, caret)` | the [change marks](#change-marks) |
| `slot_diff_info("files")`, `slot_diff_lines("files", …)`, `set_find("files", …)`… | the open file |
| `Core.files_show_ignored()`, `Core.set_files_show_ignored(on)` | the setting |

Signals: `files_tree_changed`, `files_view_changed` (version or tabs), `files_file_changed` (the open file), `files_version_lost(name)`, `files_version_failed(spec, error)`.

## Limits

- Without marks, as if nothing changed: an ignored file, one with hidden edits, one whose type changed (a link that is now a file) and one git converts (`ident`, a filter such as Git LFS).
- On Linux the watcher skips ignored folders, so changes in an open one show at the next refresh or focus.
- An ignored or untracked link outside a folder read on its own shows as a file until it is opened.
