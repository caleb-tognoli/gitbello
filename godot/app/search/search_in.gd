class_name SearchIn
extends RefCounted
## Search in ▸ and Leave out ▸: submenus that list a file and the folders it
## is in (as History of ▸ does) and open Search on one of them, or leave one
## out of Search's results (docs/SEARCH.md). The main window sets the
## callables.

## `func(paths: PackedStringArray, scope: Variant) -> void`: opens Search in
## the current tab on `paths` (the path chips searched), with `scope` as
## `WorktreeView.open_search` takes it. Set by the main window.
static var opener: Callable = Callable()

## `func() -> String`: the file Search in ▸ lists with its folders (the file
## a file menu acts on), or "". Set by the main window.
static var file_source: Callable = Callable()

## `func() -> Variant`: what Search in ▸ searches, for the list its menu
## belongs to: `{oid, subject}` for a commit, `{}` for the working copy, null
## to keep Search's own. Set by the main window.
static var scope_source: Callable = Callable()

## `func(path: String) -> void`: leaves `path` out of Search's results (a
## `-path:` chip). Set by the main window.
static var leaver: Callable = Callable()


## Opens Search on `path` (a file, or a folder ending in `/`, from the top of
## the worktree) in place of its path chips, keeping its text.
static func request(path: String) -> void:
	if opener.is_valid() and not path.is_empty():
		var scope: Variant = scope_source.call() if scope_source.is_valid() else null
		opener.call(PackedStringArray([path]), scope)


## Leaves `path` (a file, or a folder ending in `/`) out of Search's results.
static func leave_out(path: String) -> void:
	if leaver.is_valid() and not path.is_empty():
		leaver.call(path)


## The path filter token for `path` (`path:"src/app/"`, `-path:"…"` with
## `exclude`): quoted, so a path with spaces stays one value.
static func token(path: String, exclude: bool = false) -> String:
	return ("-" if exclude else "") + "path:\"" + path + "\""


## Search in ▸ for a file's menu: the file the menu acts on (`file_source`),
## then its folders innermost first; greyed without a file.
static func submenu() -> Dictionary:
	return ActionMenu.dynamic(TranslationServer.translate("Search in"), func() -> Array:
		return _file_rows(SearchIn.request), &"Search")


## Search in ▸ for a folder row's menu: the folder `folder` (from the top of
## the worktree, with or without its last `/`), then the folders it is in.
static func folder_submenu(folder: String) -> Dictionary:
	var path: String = folder.trim_suffix("/") + "/"
	return ActionMenu.dynamic(TranslationServer.translate("Search in"), func() -> Array:
		var out: Array = []
		if path == "/":
			return out
		out.append({"label": path, "run": SearchIn.request.bind(path), "icon": &"Folder"})
		for parent: String in FolderHistory.parents(path):
			out.append({"label": parent, "run": SearchIn.request.bind(parent), "icon": &"Folder"})
		return out, &"Search")


## Leave out ▸ for Search's match menu: the file the menu acts on, then its
## folders innermost first; greyed without a file.
static func leave_out_submenu() -> Dictionary:
	return ActionMenu.dynamic(TranslationServer.translate("Leave out"), func() -> Array:
		return _file_rows(SearchIn.leave_out), &"Filter")


## The rows of a file's submenu: the file, then its folders, each running
## `run` with its path.
static func _file_rows(run: Callable) -> Array:
	var out: Array = []
	var path: String = String(file_source.call()) if file_source.is_valid() else ""
	if path.is_empty() or path.ends_with("/"):
		return out
	out.append({"label": path.get_file(), "run": run.bind(path), "icon": &"TextFile"})
	for folder: String in FolderHistory.parents(path):
		out.append({"label": folder, "run": run.bind(folder), "icon": &"Folder"})
	return out
