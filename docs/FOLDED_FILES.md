# Folded files

Named groups of gitignore-style patterns whose matching files the file lists fold under one header: lockfiles, generated code, engine metadata. Folded files are still changes like any other (committed, shelved, discarded and counted as before); they only stop crowding the list. Nothing is folded until you add a group, except the files the repository itself marks generated (§5), and nothing is written into the repository.

## 1. In the lists

Three lists fold: Changes, a History commit's files and Compare's files. Shelves' file lists, File history and Search don't.

- **Where groups go.** After the other files, each group a header row followed by its files while it is open, with a line above each header that follows other rows. In Changes they come after the conflicted and other files and before ignored ones (the filter's Ignored files chip). Groups follow the window's order: this repository's first, then every repository's.
- **The header.** An arrow (▸ closed, ▾ open), the group's name and its file count in a chip right after it; its tooltip reads "Folded files: <group>". In Changes it also has a checkbox: all, none or some of its files checked, and a click (or Space) checks or clears every file it holds. The files under an open header are indented one column.
- **Selecting the header** shows the group's files in place of the diff (`FilesPage`): the group's name, its file count, its added and removed lines and a **Folded files…** button, then a row per file with its status icon, path and line counts. A click on a file opens the group in the list and selects it. In Changes, unsaved typing asks Save, Discard or Cancel first, as another file does. In All files mode the cards scroll to the group's row instead. A renamed file git doesn't know as one (moved without `git mv`) has no line counts.
- **Opening and closing.** Groups start closed. A click on the arrow, a double-click on the header, Enter, Right and Left open and close one; Right on an open header goes to its first file, Left on a folded file to its header. A closed group's files are not rows, so Up and Down step over them. Each list remembers which groups are open for the session (nothing is saved).
- **Filters.** While Changes' text filter or a popover filter, or Compare's filter, is on, the groups holding matches open and show the matching files; when it clears they go back to how they were.
- **What doesn't change.** Conflicted and resolved files never fold. Counts (the Changes header, a commit's "N changed files", Compare's) include folded files, and so does what Shelve… and Discard… act on from the list header.
- **The header's menu:** Stop folding here (switches the group off in this repository: its own group, or a global one only here) and Folded files….

## 2. Folded files…

Repository → Folded files… (and the palette) opens a window with two sections:

- **The repository's own groups**, titled with its name (the main repository's, for every worktree of it).
- **Every repository**, the global groups.

Each section has **New**, one button with a ▾ part: New adds an empty group with its name ready to type over; the ▾ (or Alt+Down) lists the templates (greyed when a group of that name is already there):

| Template | Patterns |
| --- | --- |
| Lockfiles | `Cargo.lock`, `package-lock.json`, `yarn.lock`, `pnpm-lock.yaml`, `poetry.lock`, `go.sum`, `composer.lock`, `Gemfile.lock`, `packages.lock.json` |
| Godot metadata | `*.import`, `*.uid`, `.godot/` |
| Generated and minified | `*.min.js`, `*.min.css`, `*.map`, `*.g.cs`, `*.designer.cs`, `*.pb.go`, `*_pb2.py` |
| Unity meta files | `*.meta` |

Each group is a row: a check box (folds here or not), the name (click it and type over it; Enter or leaving the field renames, Escape keeps it) with how many changed files it folds here in a badge under it, its patterns as chips with ×, a **+** the size of a chip (a field; Enter adds and keeps it open for the next one, Escape stops) and a ⋯ menu (Rename, which puts the cursor in the name, and Delete). A global group's check box folds it in this repository or not; nothing turns a group off in every repository but deleting it (a group stored as off everywhere shows unchecked, and checking it turns it on). Every edit saves at once. Groups with the same name don't merge: the first one wins.

The repository's section ends with the **Generated** row when its attributes mark files (§5): its check box, name and count like the others, but its name can't be typed over, its patterns are chips without × and without a +, a muted line under them says "From .gitattributes (linguist-generated)", and its ⋯ menu has **Open <file>** for each file they come from (`.gitattributes`, `src/.gitattributes`, `info/attributes`).

## 3. Fold file…

In the files' menus of Changes, a commit's files and Compare, beside Ignore ▸: **Fold file…** (**Fold N files…** for several highlighted files of a commit; **Fold folder…** on a folder row when the list shows as a tree, taking the folder's files). A form asks for:

- **Fold:** the patterns Ignore offers for the files (this file, files with that name in any folder, the extension, a folder) or Custom pattern, with the pattern itself editable; under it, how many changed files it folds now.
- **Where:** This repository or Every repository.
- **Group:** one of that place's groups or New group (with a Name). A pattern added to a global group that is off here switches it back on here. Generated isn't offered: its patterns come from `.gitattributes`.

## 4. Patterns

Gitignore syntax, matched by gitbello's own matcher (`gitbello_core::folded`) against repository-relative paths:

- `*` and `?` stay within a folder, `[abc]`, `[a-z]` and `[!a]` match one character, `**/` any folders, `/**` everything below.
- A pattern without a slash (or only a trailing one) matches a name at any depth: `yarn.lock` folds `web/yarn.lock`. One with a slash elsewhere is anchored at the root; a leading `/` anchors it too.
- A trailing `/` matches folders only, so a file below one matches through its folder: `.godot/` folds `.godot/editor/cache.cfg`.
- `!pattern` takes files back out; the last pattern of a group that matches decides.
- A file goes to the first group with a matching pattern. A group that is off, or has no patterns, folds nothing.
- The diff header's count lists (Settings → Diff, [DIFF_VIEW.md](DIFF_VIEW.md#counts)) use the same matcher (`folded::PatternList`) and the same chips (`PatternChips`).

## 5. Generated

Files the repository marks `linguist-generated` in its attributes fold under a group named **Generated** with no setup, as GitHub collapses them in pull requests (`linguist-vendored` doesn't fold).

- **Where it comes from:** the working copy's `.gitattributes` (the root one, then nested ones, shallower first) and `info/attributes` in the common git dir, which weigh in that order, the last matching line winning, as in git. Every list uses them, a History commit's and Compare's included (not the attributes as they were in that commit). They are read when the repository opens, and again after a status refresh once HEAD moved or one of those files changed (a background job, `read generated attributes`).
- **Lines:** a line that sets `linguist-generated` (or sets it to `true`) adds its pattern; one that unsets it (`-linguist-generated`), sets it to another value (`=false`) or leaves it unspecified (`!linguist-generated`) adds `!pattern`, taking the files back. A nested file's patterns are anchored under its folder: one without a slash matches a name anywhere below it (`dir/**/name`), one with a slash from that folder (`dir/pattern`). Patterns are matched as attributes are: the file itself, never through a folder it is in (`gen` folds a file named `gen`, `gen/**` the files under a folder). Comments, `[attr]` macros (and attributes set through them), negative patterns and folder patterns (`build/`) add nothing; C-style quoted patterns are unquoted. Marks taken back before anything is marked are dropped, and with no pattern there's no group.
- **Order:** after the repository's own groups, before the global ones; a repository group named Generated wins over it.
- **Off here:** its check box in Folded files, or Stop folding here on its header, switches it off in this repository (`folded_generated_off` on the library entry); checking the box turns it back on.

## 6. Storage

- **Every repository's groups:** `folded_files` in `config.toml`, a list of `{name, patterns, off}`.
- **A repository's groups:** `folded` on its entry in the library (`library.toml`), keyed by the main repository so every worktree shares them, with `folded_global_off`, the global groups switched off there, and `folded_generated_off` when Generated is. Editing them adds the repository to the library when it isn't in it.

## 7. Interface

- **Core:** `folded::{FoldGroup, FoldRules, FoldedRows, ListRow}`; Generated: `folded::{Generated, GeneratedSource, GENERATED_GROUP}` (`Generated::build` from the attribute files, `FoldRules::with_generated`), `GitBackend::attribute_files`, `RepoState::{generated, generated_count}`, `Runtime::set_generated_folded`, `FoldedSettings::{generated, generated_on}`. `ChangeList::fold` and `CompareState::set_fold` build each list's rows (`ListRow::Item` or `ListRow::Group`) from its items; `RepoState::commit_rows` holds a commit's. `Runtime::{folded_settings, set_repo_folded, set_global_folded, fold_off_here, set_fold_open}`; a change to the rules rebuilds every open repository whose rules changed and reports `RuntimeEvent::FoldedChanged`.
- **gdext:** `change_row_count`, `commit_row_count`, `compare_row_count` and the rows (`{kind: "group", name, count, open}` for a header, `folded` on the files under one); `set_folded_open`, `folded_group_paths`, `folded_group_row`, `shown_change_paths`; `folded_settings` (with `generated`: `{name, patterns, on, count, sources}`), `set_repo_folded`, `set_global_folded`, `set_generated_folded`, `fold_off_here`, `folded_preview`, `folded_templates`; the `folded_changed` signal.
- **UI:** `FoldingFileList` (the three lists' base: rows in slices, headers, keys), `FileRowPainter` (headers and indents), `FoldedFilesDialog` with `FoldedGroupRow` (fixed for Generated), `FoldFileForm`, `SplitButton` (New and Ignore rules' Add); actions `repo.folded_files`, `folded.fold_file`, `folded.off_here`.
