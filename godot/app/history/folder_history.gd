class_name FolderHistory
extends RefCounted
## History of a file or folder: History listing only the commits that
## touched it (`HistoryView.show_folder`). Menus, the diff header's path and
## File history's bar open it through `request`; the main window sets `opener`.

## `func(path: String) -> void`: shows `path`'s history in the current tab.
## Set by the main window.
static var opener: Callable = Callable()

## `func() -> String`: the file History of ▸ lists with its folders (the
## file a file menu acts on), or "". Set by the main window.
static var file_source: Callable = Callable()


## Shows the history of `path`, a file (`src/app/main.gd`) or a folder
## (`src/app/`), from the top of the worktree.
static func request(path: String) -> void:
	if opener.is_valid() and not path.is_empty():
		opener.call(path)


## The folders `path` is in, innermost first, each ending in `/`:
## `src/app/main.gd` -> `src/app/`, `src/`.
static func parents(path: String) -> PackedStringArray:
	var out: PackedStringArray = PackedStringArray()
	var folder: String = path.trim_suffix("/").get_base_dir()
	while not folder.is_empty() and folder != "." and folder != "/":
		out.append(folder + "/")
		folder = folder.get_base_dir()
	return out


## History of ▸ for a file's menu: the file the menu acts on
## (`file_source`), then its folders innermost first; greyed without a file.
static func submenu() -> Dictionary:
	return ActionMenu.dynamic(TranslationServer.translate("History of"), func() -> Array:
		var out: Array = []
		var path: String = String(file_source.call()) if file_source.is_valid() else ""
		if path.is_empty() or path.ends_with("/"):
			return out
		out.append({"label": path.get_file(), "run": FolderHistory.request.bind(path), "icon": &"TextFile"})
		for folder: String in FolderHistory.parents(path):
			out.append({"label": folder, "run": FolderHistory.request.bind(folder), "icon": &"Folder"})
		return out, &"History")


## History of ▸ for a folder row's menu: the folder `folder` (from the top
## of the worktree, with or without its last `/`), then the folders it is in.
static func folder_submenu(folder: String) -> Dictionary:
	var path: String = folder.trim_suffix("/") + "/"
	return ActionMenu.dynamic(TranslationServer.translate("History of"), func() -> Array:
		var out: Array = []
		if path == "/":
			return out
		out.append({"label": path, "run": FolderHistory.request.bind(path), "icon": &"Folder"})
		for parent: String in FolderHistory.parents(path):
			out.append({"label": parent, "run": FolderHistory.request.bind(parent), "icon": &"Folder"})
		return out, &"History")
