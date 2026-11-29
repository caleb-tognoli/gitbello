class_name FolderHistory
extends RefCounted
## Folder history: History listing only the commits that touched a folder
## (`HistoryView.show_folder`). Menus, the diff header's path and File
## history's bar open it through `request`; the main window sets `opener`.

## `func(folder: String) -> void`: shows `folder`'s history in the current
## tab. Set by the main window.
static var opener: Callable = Callable()

## `func() -> String`: the file whose folders Folder history ▸ lists (the
## file a file menu acts on), or "". Set by the main window.
static var file_source: Callable = Callable()


## Shows `folder`'s history (`src/app/`, from the top of the worktree).
static func request(folder: String) -> void:
	if opener.is_valid() and not folder.is_empty():
		opener.call(folder)


## The folders `path` is in, innermost first, each ending in `/`:
## `src/app/main.gd` -> `src/app/`, `src/`.
static func parents(path: String) -> PackedStringArray:
	var out: PackedStringArray = PackedStringArray()
	var folder: String = path.trim_suffix("/").get_base_dir()
	while not folder.is_empty() and folder != "." and folder != "/":
		out.append(folder + "/")
		folder = folder.get_base_dir()
	return out


## Folder history ▸ for a file's menu: one item per folder of the file the
## menu acts on (`file_source`), greyed when it has none.
static func submenu() -> Dictionary:
	return ActionMenu.dynamic(TranslationServer.translate("Folder history"), func() -> Array:
		var out: Array = []
		var path: String = String(file_source.call()) if file_source.is_valid() else ""
		for folder: String in FolderHistory.parents(path):
			out.append({"label": folder, "run": FolderHistory.request.bind(folder), "icon": &"Folder"})
		return out, &"Folder")
