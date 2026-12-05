# Folded files

Named groups of gitignore-style patterns whose matching files the file lists fold under one header: lockfiles, generated code, engine metadata. Folded files are still changes like any other (committed, shelved, discarded and counted as before); they only stop crowding the list. Nothing is folded until you add a group, and nothing is written into the repository.

## 1. In the lists

Three lists fold: Changes, a History commit's files and Compare's files. Shelves' file lists, File history and Search don't.

- **Where groups go.** After the other files, each group a header row followed by its files while it is open, with a line above each header that follows other rows. In Changes they come after the conflicted and other files and before ignored ones ("Show ignored files"). Groups follow the window's order: this repository's first, then every repository's.
- **The header.** An arrow (▸ closed, ▾ open), the group's name and its file count in a chip right after it; its tooltip reads "Folded files: <group>". In Changes it also has a checkbox: all, none or some of its files checked, and a click (or Space) checks or clears every file it holds. The files under an open header are indented one column.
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

## 3. Fold file…

In the files' menus of Changes, a commit's files and Compare, beside Ignore ▸: **Fold file…** (**Fold N files…** for several highlighted files of a commit). A form asks for:

- **Fold:** the patterns Ignore offers for the files (this file, files with that name in any folder, the extension, a folder) or Custom pattern, with the pattern itself editable; under it, how many changed files it folds now.
- **Where:** This repository or Every repository.
- **Group:** one of that place's groups or New group (with a Name). A pattern added to a global group that is off here switches it back on here.

## 4. Patterns

Gitignore syntax, matched by gitbello's own matcher (`gitbello_core::folded`) against repository-relative paths:

- `*` and `?` stay within a folder, `[abc]`, `[a-z]` and `[!a]` match one character, `**/` any folders, `/**` everything below.
- A pattern without a slash (or only a trailing one) matches a name at any depth: `yarn.lock` folds `web/yarn.lock`. One with a slash elsewhere is anchored at the root; a leading `/` anchors it too.
- A trailing `/` matches folders only, so a file below one matches through its folder: `.godot/` folds `.godot/editor/cache.cfg`.
- `!pattern` takes files back out; the last pattern of a group that matches decides.
- A file goes to the first group with a matching pattern. A group that is off, or has no patterns, folds nothing.

## 5. Storage

- **Every repository's groups:** `folded_files` in `config.toml`, a list of `{name, patterns, off}`.
- **A repository's groups:** `folded` on its entry in the library (`library.toml`), keyed by the main repository so every worktree shares them, with `folded_global_off`, the global groups switched off there. Editing them adds the repository to the library when it isn't in it.

## 6. Interface

- **Core:** `folded::{FoldGroup, FoldRules, FoldedRows, ListRow}`. `ChangeList::fold` and `CompareState::set_fold` build each list's rows (`ListRow::Item` or `ListRow::Group`) from its items; `RepoState::commit_rows` holds a commit's. `Runtime::{folded_settings, set_repo_folded, set_global_folded, fold_off_here, set_fold_open}`; a change to the rules rebuilds every open repository whose rules changed and reports `RuntimeEvent::FoldedChanged`.
- **gdext:** `change_row_count`, `commit_row_count`, `compare_row_count` and the rows (`{kind: "group", name, count, open}` for a header, `folded` on the files under one); `set_folded_open`, `folded_group_paths`, `folded_group_row`, `shown_change_paths`; `folded_settings`, `set_repo_folded`, `set_global_folded`, `fold_off_here`, `folded_preview`, `folded_templates`; the `folded_changed` signal.
- **UI:** `FoldingFileList` (the three lists' base: rows in slices, headers, keys), `FileRowPainter` (headers and indents), `FoldedFilesDialog` with `FoldedGroupRow`, `FoldFileForm`, `SplitButton` (New and Ignore rules' Add); actions `repo.folded_files`, `folded.fold_file`, `folded.off_here`.
