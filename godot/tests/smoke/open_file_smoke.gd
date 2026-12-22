extends SmokeTest
## Open and Open in ▸ on the `images` fixtures (read-only here), one window
## for both checks, each named after the file it was. Skipped without
## `--fixtures`.
##
## `_check_open_file`: Open hands a file to its default app. Changes opens the working
## copy (a deleted file, its last version), History the commit's version,
## an image side its own version, all from the file lists', the diff's and
## the image viewer's context menus. Open in editor is gone. The default app
## is replaced by a recorder.
##
## `_check_open_with_apps`: Open in ▸ lists the apps (docs/MENUS_AND_TOOLTIPS.md): the default app
## named with its icon and tooltip, the other apps and Other app…;
## Show in file manager is beside it, greyed on a deleted file; "Default app" while the type is looked up; no
## default row for a type without one; choosing an app opens the working copy
## or the commit's version with that app; Other app… asks the OS's dialog
## (Windows) or an app picked in a file dialog elsewhere; focus-in keeps the
## apps shown and looks again; a failed launch is reported. The apps are a
## scripted source (`Core.use_fake_apps`): no real app is opened.

const MAIN: PackedScene = preload("res://app/main/main.tscn")

var _opened: PackedStringArray = PackedStringArray()


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("open_file_smoke: no --fixtures, skipped")
		return
	var opener: Callable = RepoOps.opener
	RepoOps.opener = func(path: String) -> Error:
		_opened.append(path)
		return OK
	expect(Actions.get_action(&"repo.open_in_editor") == null, "Open in editor is gone")

	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	expect(Actions.get_action(&"repo.open_in_editor") == null and Actions.get_action(&"worktree.open_in_editor") == null,
			"no Open in editor action")
	var repo: String = fixtures.path_join("images")
	var page: RepoTab = main.open_repo(repo)
	var session: RepoSession = page.session
	page.show_view(WorktreeView.View.CHANGES)
	var changes: ChangesView = page.changes()
	expect(await wait_until(func() -> bool: return session.change_count() == 8), "eight changed images")
	await _check_open_file(main, page, session, changes, repo)
	page.show_view(WorktreeView.View.CHANGES)
	await _check_open_with_apps(main, page, session, changes, repo)

	Core.use_fake_apps(SmokeTest.FAKE_APPS)
	RepoOps.opener = opener
	while main.tab_count() > 0:
		main.close_tab(0)
	main.queue_free()
	await get_tree().process_frame


func _check_open_file(_main: Main, page: RepoTab, session: RepoSession, changes: ChangesView, repo: String) -> void:

	# The working copy, from the list's menu.
	expect(await _select(changes, session, "logo.png"), "logo.png's diff loads")
	changes.list().context_menu_requested.emit(changes.list().cursor, Vector2(10, 10))
	expect("Open in" in changes.context_menu().labels() and "Default app" in changes.context_menu().labels()
			and _beside_open_in(changes.context_menu(), false),
			"the list's menu has Open in ▸, then Show in file manager: %s" % changes.context_menu().labels())
	expect(await _open(&"diff.open_file"), "Open opens a file")
	expect(_same(_last(), repo.path_join("logo.png")), "Changes opens the working copy: %s" % _last())
	_close_popups(changes)

	# The diff's menu has Open in ▸ too.
	changes.diff_panel().view().context_menu_requested.emit(0, Vector2(10, 10))
	expect("Open in" in changes.context_menu().labels() and "Default app" in changes.context_menu().labels()
			and _beside_open_in(changes.context_menu(), false),
			"the diff's menu has both too: %s" % changes.context_menu().labels())
	_close_popups(changes)

	# An image side opens its own version: the old logo from HEAD.
	var images: ImageDiffView = changes.diff_panel().image_view()
	expect(await wait_until(func() -> bool:
		return images.texture(ImageDiffView.OLD) != null and images.texture(ImageDiffView.NEW) != null), "both logos decode")
	var right: InputEventMouseButton = InputEventMouseButton.new()
	right.button_index = MOUSE_BUTTON_RIGHT
	right.pressed = true
	right.position = images.side_rect(ImageDiffView.OLD).get_center()
	images._gui_input(right)
	var image_menu: PopupMenu = changes.diff_panel().image_menu()
	expect(image_menu.visible and image_menu.item_count == 1 and image_menu.get_item_text(0) == "Open",
			"a right-click on an image side offers Open")
	var before: int = _opened.size()
	image_menu.id_pressed.emit(0)
	expect(await wait_until(func() -> bool: return _opened.size() > before), "the old side opens")
	expect(_last().get_file() == "logo.png" and not _same(_last(), repo.path_join("logo.png"))
			and _last().replace("\\", "/").contains("/cache/versions/"), "as a version in the cache: %s" % _last())
	expect_eq(FileAccess.get_file_as_bytes(_last()).size(), int((session.diff_info()["image"]["old"] as Dictionary)["size"]),
			"with the old side's bytes")
	image_menu.hide()

	# A deleted file opens its last version.
	expect(await _select(changes, session, "old.png"), "old.png's diff loads")
	expect(await _open(&"diff.open_file"), "Open opens the deleted file")
	expect(_last().get_file() == "old.png" and FileAccess.file_exists(_last()) and not _same(_last(), repo.path_join("old.png")),
			"from HEAD: %s" % _last())
	changes.list().context_menu_requested.emit(changes.list().cursor, Vector2(10, 10))
	expect(_beside_open_in(changes.context_menu(), true), "Show in file manager is greyed on it")
	expect_eq(Actions.disabled_reason(&"changes.show_file"), "The file isn't in the working copy", "saying why")
	_close_popups(changes)

	# History: the commit's version, from the file list's menu.
	page.show_view(WorktreeView.View.HISTORY)
	var details: CommitDetails = page.history().details()
	var commits: CommitList = page.history().commit_list()
	expect(await wait_until(func() -> bool: return commits.row_count() >= 2), "the commits load")
	commits.select_only(0)
	expect(await wait_until(func() -> bool: return details.files().row_count() > 0), "the commit's files load")
	details.files().select_only(0)
	expect(await wait_until(func() -> bool:
		return String(session.commit_diff_info().get("path", "")) == details.files().path_at(0)), "its diff loads")
	details.files().context_menu_requested.emit(0, Vector2(10, 10))
	var open_in: ActionMenu = details.file_menu().submenu("Open in")
	expect(details.file_menu().visible and open_in != null and open_in.get_item_text(0) == "Default app"
			and not open_in.is_item_disabled(0), "the commit's file list offers Open in ▸ Default app")
	var there: bool = FileAccess.file_exists(repo.path_join(details.files().path_at(0)))
	expect(_beside_open_in(details.file_menu(), not there), "and Show in file manager, on while the working copy has the file")
	details.file_menu().hide()
	expect(await _open(&"diff.open_file"), "Open opens the commit's file")
	expect(_last().get_file() == details.files().path_at(0).get_file() and _last().replace("\\", "/").contains("/cache/versions/"),
			"as the commit's version: %s" % _last())
	_open_diff_menu(details)
	expect(_beside_open_in(details.diff_menu(), not there), "the commit diff's menu has both")
	details.diff_menu().hide()


func _check_open_with_apps(main: Main, page: RepoTab, session: RepoSession, changes: ChangesView, repo: String) -> void:
	var icons: Dictionary = _write_icons()
	var spec: Dictionary = {"apps": {
		"png": {"default": {"id": "photos", "name": "Photos", "icon16": icons["16"], "icon32": icons["32"]},
			"others": [{"id": "paint.exe", "name": "Paint", "icon16": icons["16"], "icon32": icons["32"]},
				{"id": "krita.exe", "name": "Krita"}]},
		"svg": {"default": {}, "others": [{"id": "inkscape.exe", "name": "Inkscape"}, {"id": "paint.exe", "name": "Paint"}]},
		"*": {"default": {"id": "editor.exe", "name": "Editor"}, "others": [{"id": "paint.exe", "name": "Paint"}]},
	}}
	expect(await _select(changes, session, "logo.png"), "logo.png's diff loads")

	# A fresh source: the menu opened before the lookup lands says "Default app".
	Core.use_fake_apps(spec)
	var other: ActionRegistry.Action = Actions.get_action(OpenWith.OTHER_APP)
	expect(other != null and other.label == "Open with other app…", "Open with other app… is an action")
	expect_eq(_open_in(changes), PackedStringArray(["Default app", "Other app…"]),
			"before the lookup: Default app, Other app…")
	_close_popups(changes)
	expect(await wait_until(func() -> bool: return bool(Core.apps("logo.png").get("loaded", false))),
			"the selection's type is looked up")
	expect_eq(Core.fake_app_lookups(), PackedStringArray(["png"]), "once")

	# Looked up: the default app with its icon and tooltip, ours, the others.
	expect_eq(_open_in(changes), PackedStringArray(["Photos", "Paint", "Krita", "Other app…"]),
			"the default app, the other apps, then Other app…")
	var sub: ActionMenu = changes.context_menu().submenu("Open in")
	expect(sub != null and sub.get_item_tooltip(0) == "Default for .png files", "the default's tooltip names the type")
	expect(sub != null and sub.get_item_icon(0) != AppTheme.icon(&"App") and sub.get_item_icon(0) is ImageTexture,
			"the default app shows its own icon")
	var krita: int = _index(sub, "Krita")
	expect(krita >= 0 and sub.get_item_icon(krita) == AppTheme.icon(&"App"), "an app without an icon gets the generic one")
	expect(sub != null and sub.get_item_icon(_index(sub, "Other app…")) == AppTheme.icon(&"OtherApp"),
			"Other app… has its icon")
	expect(sub != null and sub.get_item_icon_max_width(0) == OpenWith.ICON_SIDE, "app icons are drawn 16 px wide")

	# The default row is Open: the default app.
	var before: int = _opened.size()
	expect(changes.context_menu().press("Photos"), "the default row can be chosen")
	expect(await wait_until(func() -> bool: return _opened.size() > before), "it opens with the default app")
	expect(_same(_last(), repo.path_join("logo.png")), "the working copy: %s" % _last())

	# Another app: the working copy with that app's id.
	_open_in(changes)
	expect(changes.context_menu().press("Paint"), "an app row can be chosen")
	expect(await wait_until(func() -> bool: return Core.fake_app_launches().size() == 1), "it launches")
	var launch: Dictionary = _launch(0)
	expect(String(launch.get("kind", "")) == "app" and String(launch.get("id", "")) == "paint.exe"
			and _same(String(launch.get("path", "")), repo.path_join("logo.png")),
			"with the app's id and the working copy: %s" % launch)

	# Other app… on Windows: the OS's dialog over the main window.
	_open_in(changes)
	expect(changes.context_menu().press("Other app…"), "Other app… can be chosen")
	expect(await wait_until(func() -> bool: return Core.fake_app_launches().size() == 2), "it asks the OS")
	launch = _launch(1)
	expect(String(launch.get("kind", "")) == "other" and _same(String(launch.get("path", "")), repo.path_join("logo.png")),
			"the OS's dialog for the working copy: %s" % launch)

	# A type without a default app: no default row, Other app… stays.
	expect(await _select(changes, session, "icon.svg"), "icon.svg's diff loads")
	expect(await wait_until(func() -> bool: return bool(Core.apps("icon.svg").get("loaded", false))), "svg is looked up")
	expect_eq(_open_in(changes), PackedStringArray(["Inkscape", "Paint", "Other app…"]),
			"no default row for a type without one")
	_close_popups(changes)

	# Focus-in: the apps stay shown; the next menu looks again.
	main.notification(Node.NOTIFICATION_APPLICATION_FOCUS_IN)
	expect(bool(Core.apps("icon.svg").get("loaded", false)), "the stale apps stay")
	expect_eq(_open_in(changes), PackedStringArray(["Inkscape", "Paint", "Other app…"]), "and still show")
	_close_popups(changes)
	expect(await wait_until(func() -> bool: return Core.fake_app_lookups().count("svg") == 2), "the menu looked again")

	# A failed launch is reported.
	var failed: Array[String] = []
	var on_failed: Callable = func(error: String) -> void: failed.append(error)
	Core.open_with_failed.connect(on_failed)
	Core.open_with_app(repo.path_join("logo.png"), "gone.exe")
	expect(await wait_until(func() -> bool: return not failed.is_empty()), "a failed launch is reported")
	expect(not failed.is_empty() and failed[0].contains("gone.exe"), "naming the app: %s" % [failed])
	Core.open_with_failed.disconnect(on_failed)

	# Elsewhere Other app… picks an app in a file dialog, then opens with it.
	var picker: Callable = OpenWith.app_picker
	var asked: Array[String] = []
	OpenWith.app_picker = func(start_dir: String, picked: Callable) -> void:
		asked.append(start_dir)
		picked.call("apps/editor")
	var picking: Dictionary = spec.duplicate(true)
	picking["pick_dir"] = "apps"
	Core.use_fake_apps(picking)
	expect(Actions.run_action(OpenWith.OTHER_APP), "Open with other app… runs from the palette")
	expect(await wait_until(func() -> bool: return Core.fake_app_launches().size() == 1), "an app is picked")
	launch = _launch(0)
	expect(asked == ["apps"] and String(launch.get("kind", "")) == "picked" and String(launch.get("app", "")) == "apps/editor"
			and _same(String(launch.get("path", "")), repo.path_join("icon.svg")),
			"starting in the apps folder, the picked app opens the file: %s %s" % [asked, launch])
	OpenWith.app_picker = picker

	# History: the commit's version, with the app chosen.
	Core.use_fake_apps(spec)
	page.show_view(WorktreeView.View.HISTORY)
	var details: CommitDetails = page.history().details()
	var commits: CommitList = page.history().commit_list()
	expect(await wait_until(func() -> bool: return commits.row_count() >= 2), "the commits load")
	# `_check_open_file` left the newest commit's file selected: another commit
	# first, so the file is selected (and looked up) anew.
	var newest: String = details.commit_oid()
	commits.select_only(1)
	await wait_until(func() -> bool: return details.commit_oid() != newest and details.files().row_count() > 0)
	commits.select_only(0)
	expect(await wait_until(func() -> bool: return details.commit_oid() == newest and details.files().row_count() > 0),
			"the commit's files load")
	details.files().select_only(0)
	var file: String = details.files().path_at(0)
	expect(await wait_until(func() -> bool: return bool(Core.apps(file).get("loaded", false))),
			"a commit file's type is looked up on selection")
	details.files().context_menu_requested.emit(0, Vector2(10, 10))
	var menu: ActionMenu = details.file_menu() as ActionMenu
	expect(menu != null and menu.submenu("Open in") != null, "the commit's file has Open in ▸")
	expect(menu != null and menu.press("Paint"), "an app row on a commit's file")
	expect(await wait_until(func() -> bool: return Core.fake_app_launches().size() == 1), "it launches")
	launch = _launch(0)
	expect(String(launch.get("id", "")) == "paint.exe" and String(launch.get("path", "")).get_file() == file.get_file()
			and String(launch.get("path", "")).replace("\\", "/").contains("/cache/versions/"),
			"the commit's version from the cache: %s" % launch)


## Runs `id` and waits for a file to open.
func _open(id: StringName) -> bool:
	var before: int = _opened.size()
	if not Actions.run_action(id):
		return false
	return await wait_until(func() -> bool: return _opened.size() > before)


func _last() -> String:
	return _opened[_opened.size() - 1] if not _opened.is_empty() else ""


func _same(a: String, b: String) -> bool:
	return a.replace("\\", "/").to_lower() == b.replace("\\", "/").to_lower()


func _close_popups(changes: ChangesView) -> void:
	for child: Node in changes.get_children():
		if child is PopupMenu:
			(child as PopupMenu).hide()


func _open_diff_menu(details: CommitDetails) -> void:
	details.diff_panel().view().context_menu_requested.emit(0, Vector2(10, 10))


func _menu_has(menu: PopupMenu, label: String) -> bool:
	for i: int in menu.item_count:
		if menu.get_item_text(i) == label:
			return true
	return false


## Highlights `path` in Changes and waits for its diff.
func _select(changes: ChangesView, session: RepoSession, path: String) -> bool:
	var index: int = -1
	for row: int in changes.list().row_count():
		if changes.list().path_at(row) == path:
			index = row
	if index < 0:
		return false
	changes.list().select_only(index)
	return await wait_until(func() -> bool:
		var info: Dictionary = session.diff_info()
		return String(info.get("path", "")) == path and String(info.get("state", "")) == "ready")


## Opens the list's menu on its cursor and returns Open in ▸'s rows, "|"
## for a divider.
## Whether `menu` has Show in file manager right after Open in ▸, greyed or not.
func _beside_open_in(menu: ActionMenu, greyed: bool) -> bool:
	var at: int = _index(menu, "Show in file manager")
	return at > 0 and at == _index(menu, "Open in") + 1 and menu.is_item_disabled(at) == greyed


func _open_in(changes: ChangesView) -> PackedStringArray:
	changes.list().context_menu_requested.emit(changes.list().cursor, Vector2(10, 10))
	var sub: ActionMenu = changes.context_menu().submenu("Open in")
	var out: PackedStringArray = PackedStringArray()
	if sub == null:
		return out
	for i: int in sub.item_count:
		out.append("|" if sub.is_item_separator(i) else sub.get_item_text(i))
	return out


func _index(menu: ActionMenu, label: String) -> int:
	if menu == null:
		return -1
	for i: int in menu.item_count:
		if menu.get_item_text(i) == label:
			return i
	return -1


func _launch(index: int) -> Dictionary:
	var launches: Array[Dictionary] = Core.fake_app_launches()
	return launches[index] if index < launches.size() else {}


## A 16 and a 32 px PNG app icon in the user folder.
func _write_icons() -> Dictionary:
	var out: Dictionary = {}
	for side: int in [16, 32]:
		var image: Image = Image.create_empty(side, side, false, Image.FORMAT_RGBA8)
		image.fill(Color(0.2, 0.5, 0.9))
		var path: String = ProjectSettings.globalize_path("user://open_with_icon_%d.png" % side)
		image.save_png(path)
		out[str(side)] = path
	return out
