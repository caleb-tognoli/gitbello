class_name OpenWith
extends RefCounted
## Open in ▸'s apps (docs/MENUS_AND_TOOLTIPS.md): the default app named with
## its icon, gitbello's own items, the other apps the OS lists for the file's
## type and Other app…. The core looks the apps up per extension and keeps
## them for the session (`Core.request_apps`, `Core.apps`); this builds the
## submenu from what it has when the menu opens and opens the file with the
## app chosen.

## The size app icons are drawn at in menus (the grey icons' size).
const ICON_SIDE: int = 16
## The action Other app… runs.
const OTHER_APP: StringName = &"file.open_with_other"

## `func() -> String`: the file the open menus act on (absolute), or "".
## Set by the main window.
static var target: Callable = Callable()
## `func(open_id: StringName, how: Dictionary) -> void`: opens the file the
## open action `open_id` opens, with `how` = `{id}` (an app) or `{other:
## true}` (Other app…). Set by the main window.
static var launcher: Callable = Callable()
## `func(url: String, how: Dictionary) -> void`: opens a file on an SSH
## host (its `ssh://` URL) through a copy on this computer. Set by the main
## window.
static var host_opener: Callable = Callable()
## `func(start_dir: String, picked: Callable)`: asks for an app for Other
## app… where the OS has no dialog of its own, calling `picked(app_path)`.
## Empty uses the native file dialog; tests replace it.
static var app_picker: Callable = Callable()

## Icon file -> texture, at the scale it was made for.
static var _icons: Dictionary[String, Texture2D] = {}
static var _icon_scale: float = 0.0


## Starts looking up the apps of `path`'s type (a file was selected): an
## absolute path (an extensionless file's content can decide its type).
static func prefetch(path: String) -> void:
	if not path.is_empty() and not path.ends_with("/"):
		Core.request_apps(path)


## `path` (worktree-relative) in the worktree `node` is shown in, or `path`
## itself outside one.
static func absolute(node: Node, path: String) -> String:
	var view: WorktreeView = _view_of(node)
	if view == null or view.session == null or path.is_empty() or path.is_absolute_path():
		return path
	return view.session.toplevel().path_join(path)


## Open in ▸'s entries for an `ActionMenu.family`: the apps as one list (the
## default app, `open`, named after the app once its type is looked up,
## "Default app" before, left out when the type has none; the other apps;
## Other app…), a divider, then the file's web host (`web`, &"" for none).
## Without a file to open (`open` greyed) only `open` and `web`. Returns
## `{entries, labels, icons, tooltips}`. `file` (absolute) stands in for
## `target`'s.
static func family_parts(open: StringName, web: StringName, file: String = "") -> Dictionary:
	var labels: Dictionary = {open: _t("Default app"), OTHER_APP: _t("Other app…")}
	var icons: Dictionary = {}
	var tooltips: Dictionary = {}
	var mine: Array = []
	if web != &"":
		mine.append(web)
	var path: String = file
	if path.is_empty() and target.is_valid():
		path = String(target.call())
	var action: ActionRegistry.Action = Actions.get_action(open)
	if path.is_empty() or action == null or not action.is_enabled():
		var plain: Array = [open]
		plain.append_array(mine)
		return {"entries": plain, "labels": labels, "icons": icons, "tooltips": tooltips}
	prefetch(path)
	var apps: Dictionary = Core.apps(path)
	var entries: Array = []
	var default_app: Dictionary = apps.get("default", {})
	if not bool(apps.get("loaded", false)):
		entries.append(open)
	elif not default_app.is_empty():
		entries.append(open)
		labels[open] = String(default_app["name"])
		icons[open] = app_icon(default_app)
		tooltips[open] = default_tooltip(String(apps.get("extension", "")))
	for each: Variant in apps.get("others", []) as Array:
		var app: Dictionary = each as Dictionary
		entries.append(ActionMenu.item(String(app["name"]),
				launch.bind(open, {"id": String(app["id"])}), app_icon(app)))
	entries.append(OTHER_APP)
	if not mine.is_empty():
		entries.append(&"")
		entries.append_array(mine)
	return {"entries": entries, "labels": labels, "icons": icons, "tooltips": tooltips}


## "Default for .txt files".
static func default_tooltip(extension: String) -> String:
	if extension.is_empty():
		return _t("Default for files without an extension")
	return _t("Default for %s files") % ("." + extension)


## Opens the file of the open action `open` with `how` (see `launcher`).
static func launch(open: StringName, how: Dictionary) -> void:
	if launcher.is_valid():
		launcher.call(open, how)


static func _view_of(node: Node) -> WorktreeView:
	var at: Node = node
	while at != null and not at is WorktreeView:
		at = at.get_parent()
	return at as WorktreeView


## Opens `path` (absolute; an `ssh://` URL goes through a copy) with `how`:
## `{}` its default app, `{id}` an app, `{other: true}` Other app…. Returns
## what the OS said of the default app.
static func open_path(path: String, how: Dictionary = {}) -> Error:
	if path.begins_with("ssh://"):
		if host_opener.is_valid():
			host_opener.call(path, how)
	elif how.has("id"):
		Core.open_with_app(path, String(how["id"]))
	elif bool(how.get("other", false)):
		open_with_other(path)
	else:
		return RepoOps.opener.call(path)
	return OK


## Opens `side` (`shown`, `old` or `new`) of the file the diff `slot` shows,
## in the worktree `node` is shown in.
static func open_side(node: Node, slot: String, side: String) -> void:
	var view: WorktreeView = _view_of(node)
	if view != null:
		view.ops().open_version_with(slot, {}, side)


## Other app…: the OS's dialog over the main window (Windows), else an app
## picked in a file dialog in the folder the OS keeps them in.
static func open_with_other(path: String) -> void:
	var how: Dictionary = Core.other_app()
	if String(how.get("kind", "")) == "dialog":
		Core.open_with_other(path, DisplayServer.window_get_native_handle(DisplayServer.WINDOW_HANDLE))
		return
	var picked: Callable = func(app: String) -> void: Core.open_with_picked(path, app)
	var start: String = String(how.get("start_dir", ""))
	if app_picker.is_valid():
		app_picker.call(start, picked)
		return
	var tree: SceneTree = Engine.get_main_loop() as SceneTree
	if tree == null:
		return
	var dialog: FileDialog = FileDialog.new()
	dialog.use_native_dialog = true
	dialog.access = FileDialog.ACCESS_FILESYSTEM
	dialog.file_mode = FileDialog.FILE_MODE_OPEN_FILE
	dialog.title = _t("Choose an app")
	dialog.current_dir = start
	dialog.file_selected.connect(picked)
	dialog.visibility_changed.connect(func() -> void:
		if not dialog.visible:
			dialog.queue_free())
	tree.root.add_child(dialog)
	dialog.popup_centered_ratio(0.6)


## An app's icon for a menu (`{icon16, icon32}`: PNG or SVG files of about
## that size), drawn `ICON_SIDE` wide at the window's scale in its own
## colours; the generic app icon when it has none or it cannot be read.
static func app_icon(app: Dictionary) -> Texture2D:
	var scale: float = _scale()
	if scale != _icon_scale:
		_icons.clear()
		_icon_scale = scale
	var side: int = roundi(ICON_SIDE * scale)
	var file: String = String(app.get("icon16", "")) if side <= ICON_SIDE else String(app.get("icon32", ""))
	if file.is_empty():
		file = String(app.get("icon16", ""))
	if file.is_empty():
		return AppTheme.icon(&"App")
	if not _icons.has(file):
		_icons[file] = _load_icon(file, side)
	return _icons[file] if _icons[file] != null else AppTheme.icon(&"App")


static func _load_icon(file: String, side: int) -> Texture2D:
	var image: Image = Image.load_from_file(file)
	if image == null or image.is_empty():
		return null
	image.convert(Image.FORMAT_RGBA8)
	if image.get_width() != side or image.get_height() != side:
		image.resize(side, side, Image.INTERPOLATE_LANCZOS)
	return ImageTexture.create_from_image(image)


static func _scale() -> float:
	var tree: SceneTree = Engine.get_main_loop() as SceneTree
	return maxf(tree.root.content_scale_factor, 1.0) if tree != null else 1.0


static func _t(text: String) -> String:
	return String(TranslationServer.translate(text))
