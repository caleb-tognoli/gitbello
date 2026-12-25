extends Node
## Typing in the Files view (docs/FILES_VIEW.md, Typing) in numbered shots,
## dark then light, most with a 2x crop: the caret Right puts in a preview
## tab, the first key keeping it (3x crops of the dots on the tab, the tree's
## row and the path), two unsaved tabs, the ▾ list's dots; the same text in
## Changes' diff, its All files card and Search's preview, then typed on in
## Changes and back in Files; a save and Ctrl+Z past it; Ctrl+H's row and
## Replace all's toast; the changed-on-disk strip and a file deleted on disk
## under its typing; the questions before a tab, several and the view close,
## and the one about what a save left; another version without dots; the
## conflicted file with its markers, the resolver after a marker line was
## typed away in Files, and the file staged once saved without any; an empty
## file in Files and in Search, a new one's card with Edit in Changes, what
## Edit opens and the card in All files; the lock after a file over 4 MB and a
## UTF-16 one (its tooltip drawn in); the Markdown preview of unsaved text in
## Files and in Changes; and a worktree chip's card with its changed files.
## Each shot prints the view, the tabs with their dots, the caret and the
## unsaved files. Pass --dir=<dir built by tests/visual/files_editing_prep.sh>
## --out=<dir>, with GITBELLO_CONFIG set to a scratch file. It types, saves
## and deletes there: throwaway repositories only.

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const WAIT_MS: int = 20_000
const WIDE: Vector2i = Vector2i(1280, 760)

var _out: String = ""
var _step: int = 0
var _theme: String = "dark"
var _repo: String = ""
var _failed: bool = false
var _main: Main = null
var _page: RepoTab = null
var _view: WorktreeView = null
var _files: FilesView = null
var _session: RepoSession = null
var _text: DiffView = null
var _unsaved: UnsavedEdits = null
@onready var root: Window = get_tree().root


func _ready() -> void:
	DisplayServer.window_set_position(Vector2i(-10000, -10000))
	OS.low_processor_usage_mode = false
	_run.call_deferred()


func _run() -> void:
	var dir: String = ""
	for arg: String in OS.get_cmdline_user_args():
		if arg.begins_with("--dir="):
			dir = arg.trim_prefix("--dir=")
		elif arg.begins_with("--out="):
			_out = arg.trim_prefix("--out=")
	if dir.is_empty() or _out.is_empty() or OS.get_environment("GITBELLO_CONFIG").is_empty():
		printerr("files_editing_screenshots: pass --dir=<files_editing_prep.sh dir> --out=<dir>, with GITBELLO_CONFIG set")
		get_tree().quit(2)
		return
	DirAccess.make_dir_recursive_absolute(_out)
	root.gui_embed_subwindows = true
	_main = MAIN.instantiate() as Main
	root.add_child(_main)
	root.content_scale_factor = 1.0
	root.size = WIDE
	for theme_name: String in ["dark", "light"]:
		_theme = theme_name
		_repo = dir.path_join(theme_name).path_join("shop")
		Actions.run_action(StringName("view.theme_" + theme_name))
		Core.set_changes_all_files(false)
		_page = _main.open_repo(_repo)
		_view = _page.active_view()
		_files = _view.files_view()
		_session = _view.session
		_text = _files.panel().view()
		_unsaved = _view.changes().unsaved()
		if not await _wait(func() -> bool: return _session.is_ready() and _session.change_count() == 4):
			break
		await _typing_shots()
		await _save_shots()
		await _disk_shots()
		await _question_shots()
		await _conflict_shots()
		await _empty_shots()
		await _read_only_shots()
		await _markdown_shots()
		await _chip_shot()
		_session.discard_drafts(_unsaved.paths())
		_main.close_tab(0)
	get_tree().quit(1 if _failed else 0)


# --- The walk ------------------------------------------------------------------

func _typing_shots() -> void:
	Actions.run_action(&"view.files")
	var list: FilesTreeList = _files.list()
	await _wait(func() -> bool: return list.shown_row_of("src") >= 0)
	_session.files_tree_reveal("src/player.gd")
	await _wait(func() -> bool: return list.shown_row_of("src/player.gd") >= 0)
	await _frames(6)
	list.grab_focus()
	list.select_only(list.shown_row_of("src/player.gd"))
	await _shows("src/player.gd")
	_press("Right")
	await _wait(func() -> bool: return _text.is_editing())
	_text.editor.place(Vector2i(6, 18))
	await _shot("caret-in-the-preview-tab")
	_crop("caret-in-the-preview-tab-top", _top_rect(), 2)
	_type("0")
	await _dots(1)
	await _shot("first-key-keeps-the-tab")
	_dot_crops("first-key-keeps-the-tab")

	_files.open_file("src/shop.gd", true)
	await _shows("src/shop.gd")
	await _type_in("src/shop.gd", Vector2i(3, _text.line_text(3).length() - 1), ", \"shield\": 30")
	await _shot("two-unsaved-tabs")
	_dot_crops("two-unsaved-tabs")
	_files.open_file("docs/guide.md", true)
	await _shows("docs/guide.md")
	_files.open_file("src/config.gd", true)
	await _shows("src/config.gd")
	_files.open_file("src/player.gd", true)
	await _shows("src/player.gd")
	_files.tabs().open_list()
	await _shot("open-files-list-with-dots")
	_crop("open-files-list-with-dots-list", Rect2i(_files.tabs().popover().position, _files.tabs().popover().size), 3)
	_files.tabs().popover().hide()

	# The same text in Changes' diff, its card and Search's preview.
	await _select_change("src/player.gd")
	await _wait(func() -> bool: return _row_with(_view.changes().diff_view(), "var coins: int = 00") >= 0)
	await _shot("same-text-in-the-changes-diff")
	_dot_crops("same-text-in-the-changes-diff")
	await _all_files(true, "src/shop.gd")
	await _shot("same-text-in-its-card")
	await _all_files(false, "")
	_view.open_search("var prices", {})
	await _wait(func() -> bool: return String(_session.repo_search_preview_info().get("path", "")) == "src/shop.gd")
	await _shot("same-text-in-search")
	# Typed on in Changes, back in Files.
	await _select_change("src/shop.gd")
	var diff: DiffView = _view.changes().diff_view()
	await _begin_in(diff, Vector2i(1, 0))
	_type("# ")
	await _shot("typed-on-in-changes")
	Actions.run_action(&"view.files")
	_files.open_file("src/shop.gd", true)
	await _shows("src/shop.gd")
	await _wait(func() -> bool: return _text.line_text(1).begins_with("# "))
	await _shot("and-back-in-files")


func _save_shots() -> void:
	await _begin_in(_text, Vector2i(3, 0))
	_press("Ctrl+S")
	await _wait(func() -> bool: return not _unsaved.is_unsaved("src/shop.gd"))
	await _shot("saved-no-dot")
	_press("Ctrl+Z")
	await _wait(func() -> bool: return _unsaved.is_unsaved("src/shop.gd"))
	await _shot("ctrl-z-goes-past-the-save")
	Actions.run_action(&"diff.replace")
	_text.find.field().set_text("coins")
	_text.find.replace_field().set_text("money")
	await _wait(func() -> bool: return _text.find.match_count() > 0)
	await _shot("replace-row")
	_crop("replace-row-top", _top_rect(200.0), 2)
	Actions.run_action(&"diff.replace_all")
	await _wait(func() -> bool: return not _main.toasts().toast_texts().is_empty())
	await _shot("replaced-all")
	print("  toast ", _main.toasts().toast_texts())
	_main.toasts().close_all()
	_text.find.close()


func _disk_shots() -> void:
	var path: String = _repo.path_join("src/shop.gd")
	_write("src/shop.gd", FileAccess.get_file_as_string(path).replace("\"potion\": 5", "\"potion\": 7"))
	_session.refresh()
	await _wait(func() -> bool: return not _files.panel().disk_bar_text().is_empty())
	await _shot("changed-on-disk")
	_crop("changed-on-disk-top", _top_rect(200.0), 2)
	DirAccess.remove_absolute(path)
	_session.refresh()
	await _wait(func() -> bool: return _session.change_index("src/shop.gd") >= 0)
	await _frames(30)
	await _shot("deleted-on-disk-typing-kept")
	_files.panel().disk_action.emit("overwrite")
	await _wait(func() -> bool:
		return not _unsaved.is_unsaved("src/shop.gd") \
				and String(_session.change_codes(PackedStringArray(["src/shop.gd"]))[0]["code"]) == "M")


func _question_shots() -> void:
	await _type_in("src/shop.gd", Vector2i(0, 0), "@tool\n")
	_press("Ctrl+W")
	await _question("question-closing-a-tab")
	_unsaved.answer("cancel")
	Actions.run_action(&"files.close")
	await _question("question-closing-files")
	_unsaved.answer("cancel")
	# Changed on disk since: what the save left is asked about.
	_write("src/player.gd", "extends Node2D\n")
	_session.refresh()
	await _wait(func() -> bool:
		return bool(_session.unsaved_files().any(func(file: Dictionary) -> bool: return bool(file["changed_on_disk"]))))
	Actions.run_action(&"files.close")
	_unsaved.answer("ok")
	await _wait(func() -> bool:
		return _unsaved.open_dialog() != null and _unsaved.open_dialog().title == "Changed on disk")
	await _question("question-what-the-save-left")
	_unsaved.answer("cancel")
	# Another version: no dots, no question.
	await _type_in("src/shop.gd", Vector2i(0, 0), "#")
	_files.set_version("refs/heads/release")
	await _wait(func() -> bool: return _files.version() == "refs/heads/release" and _text.row_count() > 0)
	await _shot("another-version-no-dots")
	_files.set_version("")
	await _wait(func() -> bool: return _files.is_working())
	await _shot("back-on-the-working-copy")
	_session.discard_drafts(_unsaved.paths())


func _conflict_shots() -> void:
	_files.open_file("src/config.gd", true)
	await _shows("src/config.gd")
	await _wait(func() -> bool: return _row_with(_text, "<<<<<<<") >= 0)
	await _begin_in(_text, Vector2i(2, 0))
	await _shot("conflicted-file-with-its-markers")
	# Below the block, then the resolver.
	var after: int = _row_with(_text, "const LANGUAGE")
	await _begin_in(_text, Vector2i(after, 0))
	_type("# Two letters\n")
	await _wait(func() -> bool: return _unsaved.is_unsaved("src/config.gd"))
	await _select_change("src/config.gd")
	await _wait(func() -> bool: return _row_with(_view.changes().diff_view(), "Two letters") >= 0)
	await _shot("the-resolver-shows-it")
	Actions.run_action(&"view.files")
	_files.open_file("src/config.gd", true)
	await _shows("src/config.gd")
	await _begin_in(_text, Vector2i(_row_with(_text, "<<<<<<<"), 0))
	_press("Ctrl+Shift+K")
	await _wait(func() -> bool: return _row_with(_text, "<<<<<<<") < 0)
	await _begin_in(_text, Vector2i(_row_with(_text, "======="), 0))
	for line: int in 3:
		_press("Ctrl+Shift+K")
	await _wait(func() -> bool: return _row_with(_text, ">>>>>>>") < 0)
	await _shot("markers-typed-away")
	await _select_change("src/config.gd")
	await _shot("the-resolver-without-blocks")
	Actions.run_action(&"view.files")
	await _begin_in(_text, Vector2i(0, 0))
	_press("Ctrl+S")
	await _wait(func() -> bool: return not _unsaved.is_unsaved("src/config.gd"))
	await _wait(func() -> bool:
		var info: Dictionary = _session.operation_info()
		return int(info.get("conflicts", 0)) == 0 and int(info.get("resolved", 0)) == 1)
	await _frames(40)
	await _shot("saved-without-markers-staged")


func _empty_shots() -> void:
	_files.open_file("src/empty.gd", true)
	await _shows("src/empty.gd")
	await _begin_in(_text, Vector2i(0, 0))
	await _shot("empty-file-line-one")
	_view.open_search("empty.gd", {})
	await _wait(func() -> bool: return String(_session.repo_search_preview_info().get("path", "")) == "src/empty.gd")
	await _shot("empty-file-in-search")
	await _select_change("src/new_item.gd")
	var panel: DiffPanel = _view.changes().diff_panel()
	await _wait(func() -> bool: return panel.card_buttons().has("Edit"))
	await _shot("new-empty-file-card")
	panel.card_action.emit("edit_empty")
	await _wait(func() -> bool: return _view.changes().diff_view().is_editing())
	await _shot("edit-opens-line-one")
	_type("class_name NewItem")
	await _wait(func() -> bool: return _unsaved.is_unsaved("src/new_item.gd"))
	await _shot("typed-in-the-new-file")
	_session.discard_drafts(PackedStringArray(["src/new_item.gd"]))
	await _all_files(true, "src/new_item.gd")
	await _shot("new-empty-file-card-in-all-files")
	await _all_files(false, "")
	Actions.run_action(&"view.files")


func _read_only_shots() -> void:
	for path: String in ["data/level.txt", "data/strings.txt"]:
		_files.open_file(path, true)
		await _shows(path)
		var stem: String = "lock-over-4-mb" if path.ends_with("level.txt") else "lock-utf-16"
		await _shot(stem)
		print("  lock: ", _files.panel().read_only_reason())
		_crop(stem + "-path", _top_rect(80.0), 3)


func _markdown_shots() -> void:
	Core.set_diff_mode("markdown", "unified")
	await _type_in("docs/guide.md", Vector2i(2, 0), "**Unsaved:** ")
	Core.set_diff_mode("markdown", "preview")
	await _frames(40)
	await _shot("markdown-preview-unsaved-text")
	await _select_change("docs/guide.md")
	await _frames(40)
	await _shot("markdown-preview-in-changes")
	Core.set_diff_mode("markdown", "unified")


## The login worktree's chip card ("2 changed files"), drawn in.
func _chip_shot() -> void:
	for wt: Dictionary in _page.worktrees():
		if String(wt["path"]).ends_with("shop-login"):
			_page.strip().set_pinned(String(wt["path"]), true)
	await _frames(20)
	for node: Node in _page.find_children("*", "WorktreeChip", true, false):
		var chip: WorktreeChip = node as WorktreeChip
		if not chip.path().ends_with("shop-login"):
			continue
		var card: PanelContainer = PanelContainer.new()
		card.theme_type_variation = &"TooltipPanel"
		card.add_child(chip._make_custom_tooltip(""))
		_main.add_child(card)
		card.top_level = true
		card.position = Vector2(300.0, 200.0)
		await _shot("worktree-chip-card")
		_crop("worktree-chip-card-card", Rect2i(card.get_global_rect().grow(8.0)), 3)
		card.queue_free()
		return
	printerr("files_editing_screenshots: no chip for shop-login")


# --- Helpers -----------------------------------------------------------------------

func _type_in(path: String, at: Vector2i, text: String) -> void:
	_files.open_file(path, true)
	await _shows(path)
	await _begin_in(_text, at)
	_type(text)
	await _wait(func() -> bool: return _unsaved.is_unsaved(path))


## Focuses `view` with a typing caret at `at`.
func _begin_in(view: DiffView, at: Vector2i) -> void:
	await _wait(func() -> bool: return view.row_count() > 0)
	view.grab_focus()
	view.editor.claim(func() -> void: view.editor.place(at))
	await _wait(func() -> bool: return view.is_editing() and view.editor.caret().x == at.x)


## Turns Changes' All files on, with `path`'s card on screen, or off.
func _all_files(on: bool, path: String) -> void:
	Core.set_changes_all_files(on)
	_view.changes().set_changes_all_files(on)
	await _wait(func() -> bool: return _view.changes().changes_all_files() == on)
	await _frames(30)
	if not path.is_empty():
		_view.changes().reveal_path(path)
		await _frames(30)


func _select_change(path: String) -> void:
	_page.show_view(WorktreeView.View.CHANGES)
	_view.changes().reveal_path(path)
	await _wait(func() -> bool: return String(_session.diff_info().get("path", "")) == path)


func _row_with(view: DiffView, text: String) -> int:
	for row: int in view.row_count():
		if view.line_text(row).contains(text):
			return row
	return -1


func _dots(count: int) -> void:
	await _wait(func() -> bool: return _files.tabs().unsaved_paths().size() == count)


## Waits until the file at `path` is read and shown.
func _shows(path: String) -> void:
	await _wait(func() -> bool:
		return _files.current_path() == path and not String(_files.info()["kind"]).is_empty() \
				and _files.panel().shown_path() == path)


func _write(path: String, text: String) -> void:
	var file: FileAccess = FileAccess.open(_repo.path_join(path), FileAccess.WRITE)
	file.store_string(text)
	file.close()


func _press(shortcut: String) -> void:
	var event: InputEventKey = Shortcuts.parse(shortcut)
	event.physical_keycode = event.keycode
	root.push_input(event)
	var release: InputEventKey = event.duplicate() as InputEventKey
	release.pressed = false
	root.push_input(release)


func _type(text: String) -> void:
	for ch: String in text:
		if ch == "\n":
			_press("Enter")
			continue
		var event: InputEventKey = InputEventKey.new()
		event.pressed = true
		event.unicode = ch.unicode_at(0)
		event.keycode = OS.find_keycode_from_string(ch.to_upper()) if ch != " " else KEY_SPACE
		root.push_input(event)


func _frames(count: int) -> void:
	for frame: int in count:
		await get_tree().process_frame


func _wait(predicate: Callable) -> bool:
	# After a failure the rest is only worth a quick look.
	var deadline: int = Time.get_ticks_msec() + (3_000 if _failed else WAIT_MS)
	while not bool(predicate.call()):
		if Time.get_ticks_msec() > deadline:
			printerr("files_editing_screenshots: timed out after shot %d (%s)" % [_step, _theme])
			print_stack()
			_failed = true
			return false
		await get_tree().process_frame
	return true


func _shot(name_text: String) -> void:
	await _frames(30)
	await RenderingServer.frame_post_draw
	_step += 1
	var path: String = _out.path_join("%02d-%s-%s.png" % [_step, name_text, _theme])
	print("SHOT ", path, " ", root.get_texture().get_image().save_png(path))
	var tabs: PackedStringArray = PackedStringArray()
	for tab: Dictionary in _files.tabs().shown_tabs():
		tabs.append("%s%s%s%s" % [">" if tab["current"] else "", "~" if tab["preview"] else "",
				"•" if bool(tab.get("unsaved", false)) else "", String(tab["path"]).get_file()])
	print("  view %d | tabs %s | version '%s' | caret %s | unsaved %s | strip '%s' | says '%s'" % [_view.view,
			", ".join(tabs), _files.version(), str(_text.editor.caret()) if _text.is_editing() else "-",
			", ".join(_unsaved.paths()), _files.panel().disk_bar_text(), _files.panel().message_text()])


## The question open now, with a 2x crop; its buttons and files printed.
func _question(name_text: String) -> void:
	await _frames(4)
	var dialog: FormDialog = _unsaved.open_dialog()
	if dialog == null:
		printerr("files_editing_screenshots: no question for %s" % name_text)
		_failed = true
		return
	await _shot(name_text)
	_crop(name_text + "-dialog", Rect2i(dialog.position, dialog.size).grow(8).grow_side(SIDE_TOP, 32), 2)
	print("  %s · %s %s · [%s]" % [dialog.title, dialog.question_text(), dialog.item_texts(), ", ".join(dialog.button_texts())])


## Part of the last shot, `scale` times larger.
func _crop(name_text: String, rect: Rect2i, scale: int) -> void:
	var image: Image = root.get_texture().get_image()
	var clip: Rect2i = rect.intersection(Rect2i(Vector2i.ZERO, image.get_size()))
	if clip.size.x <= 0 or clip.size.y <= 0:
		return
	var crop: Image = image.get_region(clip)
	crop.resize(clip.size.x * scale, clip.size.y * scale, Image.INTERPOLATE_NEAREST)
	crop.save_png(_out.path_join("%02d-%s-%s.png" % [_step, name_text, _theme]))


## The dots: the tabs with the path under them, and the tree's rows.
func _dot_crops(name_text: String) -> void:
	if _view.view != WorktreeView.View.FILES:
		return
	_crop(name_text + "-tabs", _top_rect(70.0), 3)
	var list: FilesTreeList = _files.list()
	var rect: Rect2 = list.get_global_rect()
	rect.size.y = minf(rect.size.y, list.row_height() * float(list.row_count() + 1))
	_crop(name_text + "-tree", Rect2i(rect), 3)


## The tabs, the path bar and the first lines.
func _top_rect(height: float = 150.0) -> Rect2i:
	var rect: Rect2 = _files.panel().get_global_rect().merge(_files.tabs().get_global_rect())
	rect.size = Vector2(minf(rect.size.x, 640.0), height)
	return Rect2i(rect)
