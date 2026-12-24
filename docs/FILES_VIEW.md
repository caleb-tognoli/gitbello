# Files view

The files of a worktree as a tree, several of them open as tabs, read-only: of the working copy, or of any branch, tag or commit. Nothing in it writes.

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
- **Memory:** only the current file is kept in full; the ones shown before stay loaded up to 64 MB (`KEPT_BYTES`), oldest dropped first, so going back to a tab or a version shows it at once.
- **Saved state** (`files_state`, "" with nothing to keep: no tab, no version, no open folder): the version, the tabs with their order, preview, last-looked-at order and the view's own text for each (its scroll position), and the open folders. Restoring shows the tabs at once and their files once the version is known.

### An open file is a diff slot

The current tab's file is `DiffSlot::Files` (`"files"`), a `FileDiff` without changes (`DiffKind::File`) whose lines all come from its "old file", shown whole, as Show file does on a rename's card. The diff viewers' calls work on it as they are: rows with syntax colours, Find in file, the minimap, the picture, the Markdown preview with its pictures, Open. It offers one column of text (`unified`), with `preview` for Markdown, or a picture alone (`single`).

Nothing writes from it: picking, staging, discarding and shelving lines, commit groups and typing (`draft_begin`) all refuse the slot, hunks and Whole file don't apply to it, and git is never asked to diff it (`GitBackend::diff` fails).

## The view

`godot/app/files/`, in the view switch after History, on demand by default. It opens from ⋯, View → Files, the palette, Alt+number and the files of the other views ([below](#open-in-files)). Its × (and **Close files**, `files.close`) forgets its tabs, version, filter and open folders, as Compare's and Search's do.

- **Left:** the filter field over the tree. The field's left end is the version (`VersionButton`, as in Search: its icon, accented off the working copy, its name in the tooltip); a click or Alt+Up anywhere in the view opens the picker. Its options hold **Show ignored files**, greyed off the working copy.
- **Tree rows:** a folder's or a file's name; a status icon only on changed files, so the others start where a folder's icon does; a folder's chip counts the changed files in it; ignored files are dimmed. A click on a folder opens or closes it, as in every file tree. The tree goes to the current file's row; while the cursor is elsewhere, that row stays marked.
- **Showing a file:** reaching its row (a click, the arrows) shows it in the preview tab, whose name is in italics; Enter, a double-click on the row or on the tab keeps it. Enter in the filter opens its first match, Down goes to the tree. Right goes from a file's row to its text, Left at the text's left end back.
- **Tabs** (`FileTabs`): one flat row, the current tab joined to the file under an accent line, × on the current and the hovered one; a middle click closes, a drag reorders. Files of one name show the folder that tells them apart. When they don't fit, the wheel scrolls the row, the current tab stays in view and a **▾** at the end lists every open file with its folder. Without a tab the row is hidden and the file area says "No file open". Each tab keeps its scroll and caret until the view closes.
- **Tab keys:** Ctrl+Tab and Ctrl+Shift+Tab go round the files (`files.next_tab`, `files.previous_tab`), Ctrl+W closes the current one (`files.close_tab`), while Files shows with a file open; with one file Ctrl+Tab does nothing. Without a file they are the repository tabs' keys again ([shared keys](MENUS_AND_TOOLTIPS.md#settings--keyboard)).
- **After a restart** the view comes back as it was left, the first time it shows: version, tabs, each with its place, and open folders ([UX.md](UX.md#view-switch)). The filter's text doesn't. Closed with its ×, pinned or not, it saves nothing. A file opened before it has shown again joins the restored tabs.
- **Path bar** (`DiffPanel.make_file`): the status icon, the path (a click on a folder or on the name shows it in the tree: [DIFF_VIEW.md](DIFF_VIEW.md#the-path)), the version's chip off the working copy (a click opens the picker), then Text / Preview for Markdown, Find in file and the options (Show minimap). A picture shows its size there. Text or Preview and Show minimap are the diffs' own saved settings: changing them here changes the diffs too.
- **A link in a Markdown preview** to a file opens it in the preview tab.
- **Cards** in place of what has no text or picture: "Binary · 180.0 KiB" with Open, "Large file · 12.00 MiB" with Load anyway, "Submodule · 1a2b3c4", "Repository", "Deleted", "Not in the working copy", "Not in v2.3".
- **Menus:** a file's and a folder's ([as in every tab](MENUS_AND_TOOLTIPS.md#files-and-folders), with Show changes on a changed file and Collapse all folders on a folder), a tab's (Keep open on the preview, what a file's holds, Close, Close others, Close tabs to the right, Close all) and the text's (Copy, Find definition, Find uses, File history, Line history). They act on the version shown; what needs the file on disk is greyed "Not the working copy" there, and the history of a new or ignored file is greyed with why.
- **Find definition and Line history** open in the panel under the file, reading the commit shown; Find uses and Search in files hand Search the version itself, so it follows a branch.
- **A deleted branch or tag** read by Files and Search is said to be gone in one toast (`LostVersions`), once one of them is on screen.
- The view reads nothing while it is not on screen (`files_set_visible`).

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

- **Line:** with the focus in the text, the caret's; on a removed line the nearest one still there. A Search result opens on its line. From a list the tab is where it was left. A Markdown file opened on a line shows its text there this once, whatever the saved mode; choosing Preview in the tab ends that.
- **A file that version deleted** opens at once when the version Files shows has it. Else "Deleted file" asks, naming the last commit that has it, and **Open that version** opens it there. A file no commit ever had says "Deleted, in no commit" in a toast.
- Without a file the key shows Files; in Files it goes to the tree.
- **Another version:** with files open in one version, a file of another asks first: "Switch version in Files", with both versions and the number of tabs: **Switch**, or **Open in ‹version›** ("Open in the working copy") when the version shown has the file too, which switches nothing. The commit a shown branch is at is the same version: the view stays on the branch. Then the view on screen asks about its unsaved typing or message, as before any switch of views. Cancel on either leaves everything as it was.
- **In code** every way in goes through `WorktreeView.open_in_files(path, spec, line, version_name)`; `files_target()` says what the view on screen would open and `open_files_target()` opens it, deleted or not. Both questions first look in the background (`RepoSession.locate_file`): the view only asks if it is still the one on screen.

## Core

- `files_view/listing.rs`: `Listing`, the files of a version as nodes built once in the job, from `git ls-files -t --stage` and the status (`working_entries`), or `git ls-tree -r`; `Marks`, what the status says of them.
- `files_view/tree.rs`: `FilesTree`, the rows cut from a listing by the open folders and the filter, and what ignored folders hold.
- `files_view/version.rs`: `Version`. `files_view/tabs.rs`: `Tabs`. `files_view/saved.rs`: the saved state as TOML.
- `files_view/open_file.rs`: `Request::read` reads a file with all its viewer needs: syntax, line states, the Markdown document or the picture.
- `backend/files_view.rs`: `index_files`, `commit_files` and `entry_at` (what git has at one path).
- `runtime/files_view.rs`: `FilesView` (`RepoState::files_view`): the version, the lists, their pace. `runtime/files_view/open.rs`: the tabs and the open file. `runtime/locate_file.rs`: whether the version shown has a file, and the last commit that has a deleted one (`GitBackend::last_commit_with`). Its jobs (`read files view`) hand their results over a channel, taken in by `Runtime::poll`; a read nobody waits for any more is cancelled.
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
| `slot_diff_info("files")`, `slot_diff_lines("files", …)`, `set_find("files", …)`… | the open file |
| `Core.files_show_ignored()`, `Core.set_files_show_ignored(on)` | the setting |

Signals: `files_tree_changed`, `files_view_changed` (version or tabs), `files_file_changed` (the open file), `files_version_lost(name)`, `files_version_failed(spec, error)`.

## Limits

- On Linux the watcher skips ignored folders, so changes in an open one show at the next refresh or focus.
- An ignored or untracked link outside a folder read on its own shows as a file until it is opened.
