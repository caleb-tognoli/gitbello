class_name Menus
extends RefCounted
## One menu per object: a branch, remote branch, tag, worktree,
## commit, file and diff have one definition, used wherever their menu opens.
## Entries are `ActionMenu.fill` entries; actions that do not apply where the
## menu opens hide themselves (`Action.visible`).
##
## Order: the primary action, then what creates something, then the families
## (Compare ▸, Copy ▸, Open in ▸), then what removes or overwrites, last.
##
## Built when a menu opens, so family labels follow the language.


## The menu of `ref`, by its type ("branch", "remote", "tag", "worktree").
static func ref(type: String) -> Array:
	match type:
		"branch":
			return [&"branch.checkout", &"branch.new_worktree", &"branch.merge", &"", &"branch.push", &"branch.create_pr", &"",
				&"branch.new", &"tag.new", &"", compare_ref(), stack(), &"branch.copy_name", &"branch.open_web", &"",
				&"branch.rename", &"branch.set_upstream", &"", &"branch.delete"]
		"remote":
			return [&"branch.checkout", &"branch.new_worktree", &"branch.merge", &"", &"branch.create_pr", &"",
				&"branch.new", &"tag.new", &"", compare_ref(), &"branch.copy_name", &"branch.open_web", &"",
				&"branch.delete_remote"]
		"tag":
			return [&"commit.checkout", &"branch.merge", &"", &"branch.new", &"", compare_ref(), &"branch.copy_name",
				&"branch.open_web", &"", &"tag.push", &"", &"tag.delete"]
		"worktree":
			return worktree()
	return []


## A row's menu in Repository → Tags…: a local tag's menu with Show in
## History first and Push all tags… beside Push tag, or the few items of a
## tag only the remote has (`remote_only`).
static func tag_window(remote_only: bool) -> Array:
	if remote_only:
		return [&"tag.fetch", &"", &"branch.copy_name", &"branch.open_web", &"", &"tag.delete_remote"]
	return [&"tag.show_in_history", &"", &"commit.checkout", &"branch.merge", &"", &"branch.new", &"", compare_ref(),
		&"branch.copy_name", &"branch.open_web", &"", &"tag.push", &"", &"tag.delete"]


## A remote's menu in Repository → Remotes…, with Web pages ▸ (which kind
## of host it is on) beside Open on <host>.
static func remote_window() -> Array:
	return [&"remote.fetch", &"", &"remote.change_url", &"remote.push_url", &"remote.rename", &"",
		&"remote.open_web", web_pages(), &"remote.copy_url", &"", &"remote.remove"]


## Web pages ▸ for a remote: Automatic (its name decides), then each kind.
static func web_pages() -> Dictionary:
	return ActionMenu.family(_t("Web pages"), [&"remote.web_host_auto", &"", &"remote.web_host_github",
		&"remote.web_host_gitlab", &"remote.web_host_gitea", &"", &"remote.web_host_none"], {
		&"remote.web_host_auto": _t("Automatic"), &"remote.web_host_github": "GitHub",
		&"remote.web_host_gitlab": "GitLab", &"remote.web_host_gitea": "Gitea / Forgejo",
		&"remote.web_host_none": _t("None")}, &"ExternalLink")


## A worktree's menu: its own items, then Branch ▸ (the menu of the branch
## checked out there, with `branch_scope`: see `ActionMenu.scope`) and Land…, Pin (Unpin
## while it is pinned; the main one always is), then Move…
## (Locate… while its folder is missing), Lock beside Delete (a lock keeps the
## worktree from being moved or deleted). A `finished` worktree (its
## branch merged or gone) has Delete… first.
static func worktree(branch_scope: Callable = Callable(), finished: bool = false) -> Array:
	var out: Array = [&"worktree.remove", &""] if finished else []
	out.append_array([_open(&"worktree.open_terminal", &"worktree.show_in_file_manager"), &"worktree.copy_path", &""])
	if branch_scope.is_valid():
		out.append(ActionMenu.scoped(_t("Branch"), ref("branch"), branch_scope, &"GitBranch"))
	out.append_array([&"worktree.land", &"", &"worktree.pin", &"worktree.unpin", &"", &"worktree.move", &"worktree.locate", &"worktree.lock",
		&"worktree.unlock"])
	if not finished:
		out.append(&"worktree.remove")
	return out


## A commit's menu in History: what works on several selected commits first.
static func commit() -> Array:
	return [&"history.compare_selected", &"commit.squash_selected", &"commit.cherry_pick_selected", &"", &"commit.checkout", &"commit.cherry_pick", &"commit.revert",
		&"commit.merge", &"commit.reset", &"commit.amend", rewrite_commit(), &"", &"branch.new", &"tag.new", &"commit.new_worktree", &"", &"commit.search", compare_commit(), copy_commit(), &"commit.save_patch", &"commit.open_web"]


# A file's and a folder's menu (docs/MENUS_AND_TOOLTIPS.md, "Files and
# folders") read the same in every tab: opening and copying it, then the
# places it opens in, what hides it from the list, and what a tab does to it
# last. The same menu opens from the list's row and from the path over a diff.

## A changed file's menu in Changes (`ignore` is the Ignore ▸ submenu, or
## &"" when the files cannot be ignored; `groups` what moves it to a commit
## group).
static func changed_file(ignore: Variant, groups: Array = []) -> Array:
	return joined([_file_top(&"changes.show_file"), _file_places(), [&"conflict.file_ours", &"conflict.file_theirs",
		&"conflict.reopen"], [ignore, &"folded.fold_file"], groups, [&"changes.shelve", &"changes.discard",
		&"changes.undo_discard"], [&"changes.restore_line_endings", &"changes.restore_bom"]])


## An ignored file's menu ("Ignored files"): open it or bring it back.
static func ignored_file() -> Array:
	return joined([_file_top(&"changes.show_file"), [&"files.open"], [&"changes.stop_ignoring", &"changes.undo_ignore"]])


## The menu of a file whose edits are hidden ("Ignored files"): open it
## or show its edits again.
static func hidden_edits_file() -> Array:
	return joined([_file_top(&"changes.show_file"), [&"files.open"], [&"changes.show_edits", &"changes.undo_ignore"]])


## A file of a commit, a comparison or a shelf, then `extra` (what restores
## or removes it).
static func file_at_commit(extra: Array = []) -> Array:
	return joined([_file_top(), _file_places(), extra])


## What every file's menu starts with: Open in ▸, Show in file manager and
## Copy path ▸.
static func _file_top(show: StringName = &"diff.show_file") -> Array:
	return [open_file(), show, copy_path()]


## Where a file opens in the app.
static func _file_places() -> Array:
	return [&"files.open", &"file_history.open", &"history.of_path"]


## Copy path ▸: from the top of the worktree (as filters match it), or the
## full one.
static func copy_path() -> Dictionary:
	return ActionMenu.family(_t("Copy path"), [&"diff.copy_path", &"diff.copy_full_path"], {
		&"diff.copy_path": _t("Relative"), &"diff.copy_full_path": _t("Absolute")}, &"ActionCopy")


## The commit files header's menu: the cards' Collapse all / Expand all in
## All files mode, then the folders' while the list shows as a tree; empty
## (no menu) in one-file mode as a list. The view toggles live in the
## header's options popover and the palette.
static func commit_files_header() -> Array:
	return files_header(Core.history_all_files(), &"history", "commit")


## Compare's files header menu (as `commit_files_header`).
static func compare_files_header() -> Array:
	return files_header(Core.compare_all_files(), &"compare", "compare")


## Changes' files header menu: New commit group and Absorb, Shelve… and
## Discard… (on the checked files), the cards' Collapse all and Expand all
## in All files mode, then the tree's folder items.
static func changes_files_header() -> Array:
	var cards: Array = [&"changes.collapse_all", &"changes.expand_all"] if Core.changes_all_files() else []
	return joined([[&"changes.new_group", &"changes.absorb"], [&"changes.shelve", &"changes.discard"], cards,
		tree_items("changes")])


## A shelf's files header menu (as `commit_files_header`).
static func shelf_files_header() -> Array:
	return files_header(Core.shelf_all_files(), &"shelf", "shelf")


## A files header's menu: `prefix`.collapse_all / expand_all when `all_files`,
## then `list`'s folder items; a separator only between parts that hold items.
static func files_header(all_files: bool, prefix: StringName, list: String) -> Array:
	var cards: Array = [StringName(prefix + ".collapse_all"), StringName(prefix + ".expand_all")] \
			if all_files else []
	return joined([cards, tree_items(list)])


## Collapse all folders and Expand all folders while `list` shows as a tree,
## else nothing.
static func tree_items(list: String) -> Array:
	return [&"tree.collapse_folders", &"tree.expand_folders"] if Core.list_tree(list) else []


## `parts` one after the other, with a separator between parts that hold
## items (none first, last or doubled).
static func joined(parts: Array) -> Array:
	var out: Array = []
	for part: Variant in parts:
		var items: Array = part as Array
		if items.is_empty():
			continue
		if not out.is_empty():
			out.append(&"")
		out.append_array(items)
	return out


## A menu title counting `count` files ("1 file", "3 files").
static func files_title(count: int) -> Dictionary:
	return ActionMenu.title((TranslationServer.translate("%d file") if count == 1
			else TranslationServer.translate("%d files")) % count)


## A folder's menu, on the folder `FolderTarget` names: a folder row's in a
## file list shown as a tree, or one of the path over a diff. `extra` is what
## acts on its files (Ignore ▸ first, then what a tab does to them) and
## `fold` adds Fold folder…. What acts on the whole list (Collapse all
## folders, …) is in the files header's menu.
static func folder(extra: Array = [], fold: bool = true, ignore: Variant = &"") -> Array:
	return joined([[_open(&"tree.open_terminal", &"tree.show_folder"), copy_path()],
		[&"files.open", &"history.of_path", &"search.in_folder"],
		[ignore, &"folded.fold_file"] if fold else [ignore], extra])


## A Folded files group header's menu (docs/FOLDED_FILES.md).
static func folded_group() -> Array:
	return [&"folded.off_here", &"", &"repo.folded_files"]


## A diff's menu: copy, open, view, then `extra` (what changes the file).
static func diff(extra: Array = [], file_history: bool = true) -> Array:
	var out: Array = [&"diff.copy", &"diff.select_all", &"diff.go_to_moved", &"", &"definition.open", &"definition.uses", &"",
		&"files.open", open_file(), &"diff.show_file"]
	if file_history:
		out.append_array([&"file_history.open", FolderHistory.submenu(true)])
	out.append(&"")
	out.append_array(extra)
	return out


## The resolver's menu on a conflict block.
static func conflict_block() -> Array:
	return [&"conflict.use_ours", &"conflict.use_theirs", &"conflict.use_both", &"conflict.use_both_reversed",
		&"", &"conflict.undo", &"", &"diff.copy", &"diff.select_all", &"", &"files.open", open_file(),
		&"changes.show_file", &"file_history.open"]


## A match's menu in Search.
static func search_match() -> Array:
	return joined([_search_top(), _file_places(), [SearchIn.submenu(), SearchIn.leave_out_submenu()],
		[&"search.copy_results", &"search.copy_paths"], [&"search.collapse_all", &"search.expand_all"]])


## The menu of the file name over Search's preview.
static func search_file() -> Array:
	return joined([_search_top(), _file_places()])


static func _search_top() -> Array:
	return [open_file(&"search.open_file", &""), &"search.show_file", copy_path()]


## Search's preview menu.
static func search_preview() -> Array:
	return [&"diff.copy", &"diff.select_all", &"", &"definition.open", &"definition.uses", &"", &"files.open",
		&"file_history.open", &"line_history.open", open_file(&"search.open_file", &""), &"search.show_file"]


## A file's menu in the Files view: its row in the tree, or its name over
## the text.
static func files_file() -> Array:
	return joined([_file_top(), [&"file_history.open", &"history.of_path"], [&"files.show_changes"]])


## A folder's menu there. It has no files header, so Collapse all folders is
## here.
static func files_folder() -> Array:
	return joined([[_open(&"tree.open_terminal", &"tree.show_folder"), copy_path()],
		[&"history.of_path", &"search.in_folder"], [&"tree.collapse_folders"]])


## The menu of the file name over File history's versions.
static func file_history_file() -> Array:
	return joined([[&"file_history.open_version", copy_path()], [&"files.open", &"history.of_path"]])


## A tab's menu there.
static func files_tab() -> Array:
	return [&"files.keep_tab", &"", open_file(), &"diff.show_file", copy_path(), &"", &"file_history.open",
		&"history.of_path", &"",
		&"files.close_tab", &"files.close_others", &"files.close_right", &"files.close_all"]


## The menu of its file's text; the change's items only show on one.
static func files_text() -> Array:
	return [&"diff.copy", &"diff.select_all", &"", &"files.toggle_change", &"files.discard_change",
		&"files.show_change", &"", &"definition.open", &"definition.uses", &"", &"file_history.open",
		&"line_history.open", FolderHistory.submenu(), &"", open_file(), &"diff.show_file"]


## The menu of an open change's old lines there.
static func files_old_lines() -> Array:
	return [&"diff.copy", &"", &"files.discard_change", &"files.toggle_change"]


## Open in ▸ for a file (`OpenWith`): the default app (`open`, named after
## the app), the other apps and Other app…, then the file on its web host
## (`web`, named after the host, hidden off a known host; &"" for none).
## `path` is the file when it is not the current view's (absolute).
## The menus show Show in file manager beside it.
static func open_file(open: StringName = &"diff.open_file", web: StringName = &"diff.open_web",
		path: String = "") -> Dictionary:
	var parts: Dictionary = OpenWith.family_parts(open, web, path)
	var out: Dictionary = ActionMenu.family(_t("Open in"), parts["entries"] as Array, parts["labels"] as Dictionary,
			&"ExternalLink")
	out["icons"] = parts["icons"]
	out["tooltips"] = parts["tooltips"]
	return out


## A Home card's menu.
static func home_row() -> Array:
	return [&"home.row_open", &"home.row_pin", &"home.row_unpin", &"home.row_rename", &"home.row_relocate",
		&"home.row_worktrees", &"",
		_open(&"home.row_terminal", &"home.row_show"), &"home.row_copy_path", &"home.row_forward_agent", &"",
		&"home.row_remove"]


## A tab's menu (a page's shows the close items alone).
static func repo_tab() -> Array:
	return [_open(&"tab.open_terminal", &"tab.show_in_file_manager"), &"tab.copy_path", &"",
		&"tab.close", &"tab.close_others", &"tab.close_right"]


## The Git log tab's menu.
static func git_log_tab() -> Array:
	return [&"git_log.clear", &"", &"tab.close", &"tab.close_others", &"tab.close_right"]


## The menu of the empty space after the tabs.
static func tab_row() -> Array:
	return [&"home.open", &"tab.reopen_closed", &"", &"tab.close_all"]


## Compare ▸ for a branch or tag.
static func compare_ref() -> Dictionary:
	return ActionMenu.family(_t("Compare"), [&"compare.with_current", &"compare.with"], {
		&"compare.with_current": _t("With current branch"), &"compare.with": _t("With…")}, &"GitCompare")


## Stack ▸ for a local branch (docs/STACKS.md):
## a branch outside a stack only shows Stack on…, listed flat.
static func stack() -> Dictionary:
	return ActionMenu.family(_t("Stack"), stack_items(), {&"stack.restack": _t("Restack…"),
		&"stack.push": _t("Push stack"), &"stack.set_parent": _t("Stack on…"),
		&"stack.remove": _t("Remove from stack")}, &"GitStack")


## The Stack actions, for Stack ▸ and the stack bar's ⋯.
static func stack_items() -> Array:
	return [&"stack.restack", &"stack.push", &"", &"stack.set_parent", &"stack.remove"]


## Compare ▸ for a commit.
static func compare_commit() -> Dictionary:
	return ActionMenu.family(_t("Compare"), [&"commit.compare_working", &"commit.compare_with"], {
		&"commit.compare_working": _t("With working copy"), &"commit.compare_with": _t("With…")}, &"GitCompare")


## Rewrite ▸ for a commit of the current branch (history editing).
static func rewrite_commit() -> Dictionary:
	return ActionMenu.family(_t("Rewrite"), [&"commit.reword", &"commit.squash", &"commit.move_up",
		&"commit.move_down", &"", &"commit.absorb", &"commit.fold_in", &"", &"commit.drop"], {
		&"commit.reword": _t("Reword…"), &"commit.squash": _t("Squash down…"),
		&"commit.absorb": _t("Absorb…"), &"commit.fold_in": _t("Fold in changes"),
		&"commit.move_up": _t("Move up"), &"commit.move_down": _t("Move down"), &"commit.drop": _t("Drop…")},
		&"GitRebase")


## Copy ▸ for a commit.
static func copy_commit() -> Dictionary:
	return ActionMenu.family(_t("Copy"), [&"commit.copy_hash", &"commit.copy_short_hash", &"commit.copy_subject",
		&"commit.copy_message"], {&"commit.copy_hash": _t("Hash"), &"commit.copy_short_hash": _t("Short hash"),
		&"commit.copy_subject": _t("Subject"), &"commit.copy_message": _t("Message")}, &"ActionCopy")


## A Line history row's menu.
static func line_history_row() -> Array:
	return [&"line_history.show_changes", &"line_history.blame", &"line_history.show_in_history", &"",
		ActionMenu.family(_t("Copy"), [&"line_history.copy_hash", &"line_history.copy_short_hash",
			&"line_history.copy_subject", &"line_history.copy_message"], {&"line_history.copy_hash": _t("Hash"),
			&"line_history.copy_short_hash": _t("Short hash"), &"line_history.copy_subject": _t("Subject"),
			&"line_history.copy_message": _t("Message")}, &"ActionCopy"), &"line_history.open_web"]


## A definition's menu in the Definitions tab; `path` is its file (absolute).
static func definition_row(path: String) -> Array:
	return [open_file(&"definition.open_file", &"", path), &"definition.show_file", &"definition.copy_path", &"",
		&"definition.open_in_files", &"definition.file_history"]


## The menu of the code beside the definitions.
static func definition_code() -> Array:
	return [&"diff.copy", &"diff.select_all", &"", &"definition.open", &"definition.uses"]


## Repository → Open in ▸ in the menu bar.
static func open_repository() -> Dictionary:
	return _open(&"repo.open_terminal", &"repo.show_in_file_manager")


## Worktree → Open in ▸ in the menu bar.
static func open_worktree() -> Dictionary:
	return _open(&"worktree.open_terminal", &"worktree.show_in_file_manager")


static func _open(terminal: StringName, file_manager: StringName) -> Dictionary:
	return ActionMenu.family(_t("Open in"), [terminal, file_manager], {
		terminal: _t("Terminal"), file_manager: _t("File manager")}, &"ExternalLink")


static func _t(text: String) -> String:
	return String(TranslationServer.translate(text))
