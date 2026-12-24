class_name FolderTarget
extends RefCounted
## The folder a folder's menu acts on, set while the menu is filled and while
## its choice runs (`ActionMenu.open_in_scope`). It may have no row (a list
## not shown as a tree) or not be the selected one: a menu opens from a file
## list's folder row and from the path over a diff alike.

## The folder from the top of the worktree, ending in `/` (`src/app/`); ""
## for none.
static var path: String = ""
## Its files the menu's actions take: the changed ones its list holds.
static var files: PackedStringArray = PackedStringArray()


static func is_set() -> bool:
	return not path.is_empty()


## Runs `body` with folder `folder` (with or without its last `/`) and
## `folder_files` as the target. Returns what `body` returns.
static func within(folder: String, folder_files: PackedStringArray, body: Callable) -> Variant:
	var before_path: String = path
	var before_files: PackedStringArray = files
	path = folder.trim_suffix("/") + "/"
	files = folder_files
	var result: Variant = body.call()
	path = before_path
	files = before_files
	return result


## `within` as a menu's scope (`ActionMenu.scope`).
static func scope(folder: String, folder_files: PackedStringArray = PackedStringArray()) -> Callable:
	return func(body: Callable) -> Variant: return within(folder, folder_files, body)
