extends Node
## The Files view (docs/FILES_VIEW.md) in numbered shots, dark then light,
## each of a part with a 2x crop of it: nothing open (status icons on changed
## files, folders' counts, ignored files dimmed); a file in the preview tab,
## kept, with others beside it (two of one name), another tab hovered, a tab
## dragged; a folder selected with the file shown still marked; the menus of a
## changed file, a folder, a tab and the text (drawn in, items printed); the
## filter and no match; the options; Find in file; Definitions and Line history
## under the text; a Markdown file's Preview and Text; a picture; the cards
## (binary, large, submodule, repository, deleted, an empty file, not in the
## version);
## the version picker, a branch, a tag and a commit shown; many tabs with the
## ▾ list; the views popover; a deleted branch's toast; then at the minimum
## window width: nothing open, many tabs under a long branch's chip and the
## ▾ list; last a folder of Changes' tree closed and opened by a click. Each
## shot prints the tabs, the version and what the file area says. It builds
## its repository in `<work>` (an empty folder), deletes a branch there and
## saves the Markdown mode: launch with `GITBELLO_CONFIG` set to a scratch file.
## Run: godot --path godot res://tests/visual/files_view_screenshots.tscn -- --work=<dir> --out=<dir>

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const WAIT_MS: int = 30_000
const WIDE: Vector2i = Vector2i(1280, 760)
const NARROW: Vector2i = Vector2i(960, 600)
const LONG: String = "feature/checkout-redesign-with-saved-payment-methods-and-address-book"

var _out: String = ""
var _step: int = 0
var _theme: String = "dark"
var _repo: String = ""
var _main: Main = null
var _view: WorktreeView = null
var _files: FilesView = null
@onready var root: Window = get_tree().root


func _ready() -> void:
	DisplayServer.window_set_position(Vector2i(-10000, -10000))
	OS.low_processor_usage_mode = false
	_run.call_deferred()


func _run() -> void:
	var work: String = ""
	for arg: String in OS.get_cmdline_user_args():
		if arg.begins_with("--work="):
			work = arg.trim_prefix("--work=")
		elif arg.begins_with("--out="):
			_out = arg.trim_prefix("--out=")
	if work.is_empty() or _out.is_empty() or OS.get_environment("GITBELLO_CONFIG").is_empty():
		printerr("files_view_screenshots: pass --work=<empty dir> --out=<dir>, with GITBELLO_CONFIG set")
		get_tree().quit(2)
		return
	DirAccess.make_dir_recursive_absolute(_out)
	_repo = work.path_join("shop")
	_build_repo(work)
	root.gui_embed_subwindows = true
	_main = MAIN.instantiate() as Main
	root.add_child(_main)
	root.content_scale_factor = 1.0
	root.size = WIDE
	var page: RepoTab = _main.open_repo(_repo)
	_view = page.active_view()
	_files = _view.files_view()
	if not await _wait(func() -> bool: return _view.session.is_ready() and _view.session.change_count() > 0):
		get_tree().quit(3)
		return
	for theme_name: String in ["dark", "light"]:
		_theme = theme_name
		Actions.run_action(StringName("view.theme_" + theme_name))
		await _tree_shots()
		await _text_shots()
		await _card_shots()
		await _version_shots()
		await _many_tabs_shots()
		await _narrow_shots()
		await _changes_shots(page)
	Core.set_diff_mode("markdown", "unified")
	get_tree().quit(0)


# --- The walk ------------------------------------------------------------------

func _tree_shots() -> void:
	root.size = WIDE
	Actions.run_action(&"view.files")
	var list: FilesTreeList = _files.list()
	await _wait(func() -> bool: return list.shown_row_of("README.md") >= 0 and list.shown_row_of("build") >= 0)
	list.grab_focus()
	await _shot("empty")
	_crop("empty", _list_rect(), 2)
	_crop("empty-switch", Rect2i(_view.files_button().get_parent_control().get_global_rect()), 2)

	_view.session.files_tree_reveal("src/ui/main.gd")
	_view.session.files_tree_reveal("src/checkout/payment.gd")
	await _frames(6)
	list.select_only(list.shown_row_of("src/checkout/payment.gd"))
	await _shows("src/checkout/payment.gd")
	await _shot("preview-tab")
	_crop("preview-tab", _top_rect(), 2)
	_crop("preview-tab-tree", _list_rect(), 2)

	# Kept, then more files beside it.
	list.row_activated.emit(list.cursor)
	_files.open_file("src/main.gd", true)
	await _shows("src/main.gd")
	_files.open_file("src/ui/main.gd", true)
	await _shows("src/ui/main.gd")
	_files.open_file("notes.txt", false)
	await _shows("notes.txt")
	_files.select_tab(int(_files.tabs().shown_tabs()[1]["id"]))
	await _shows("src/main.gd")
	await _shot("kept-tabs")
	_crop("kept-tabs", _top_rect(), 2)
	_move(_files.tabs().get_global_rect().position + _files.tabs().close_rect(2).get_center())
	await _shot("hovered-tab")
	_crop("hovered-tab", _top_rect(), 2)
	# The first tab dragged past the third.
	var from: Vector2 = _files.tabs().get_global_rect().position + _files.tabs().tab_rect(1).get_center()
	var to: Vector2 = _files.tabs().get_global_rect().position + _files.tabs().tab_rect(3).get_center()
	_button(from, true)
	_move(from + Vector2(20.0, 0.0), MOUSE_BUTTON_MASK_LEFT)
	_move(to, MOUSE_BUTTON_MASK_LEFT)
	await _shot("dragged-tab")
	_crop("dragged-tab", _top_rect(), 2)
	_button(to, false)
	await _shot("dropped-tab")
	_crop("dropped-tab", _top_rect(), 2)
	_move(Vector2(700.0, 500.0))

	# A folder selected: the file shown stays marked.
	list.grab_focus()
	list.select_only(list.shown_row_of("src/ui"))
	await _shot("folder-selected")
	_crop("folder-selected", _list_rect(), 2)
	await _row_menu("folder-menu", list.cursor)
	list.select_only(list.shown_row_of("src/checkout/payment.gd"))
	await _shows("src/checkout/payment.gd")
	await _row_menu("changed-file-menu", list.cursor)
	list.select_only(list.shown_row_of("notes.txt"))
	await _shows("notes.txt")
	await _row_menu("new-file-menu", list.cursor)
	_files.open_file("README.md", false)
	await _shows("README.md")
	_files.tabs().menu_requested.emit(int(_files.current_tab()["id"]), _files.tabs().tab_rect(1).get_center())
	await _menu_shot("tab-menu")

	_files.field().set_text("main")
	await _wait(func() -> bool: return int(_view.session.files_tree_info()["matches"]) == 2)
	await _shot("filter")
	_crop("filter", _list_rect(), 2)
	_files.field().set_text("no such file")
	await _wait(func() -> bool: return _files.empty_state().visible)
	await _shot("filter-no-match")
	_files.field().set_text("")
	await _wait(func() -> bool: return list.shown_row_of("README.md") >= 0)
	_files.field().open_options()
	await _shot("options")
	_crop("options", _list_rect().merge(Rect2i(_files.options_popover().position, _files.options_popover().size)), 2)
	_files.options_popover().hide()


func _text_shots() -> void:
	var text: DiffView = _files.panel().view()
	_files.open_file("src/checkout/payment.gd", false)
	await _shows("src/checkout/payment.gd")
	text.grab_focus()
	_right_click(text, 9, "round_total")
	await _menu_shot("text-menu")
	Actions.run_action(&"diff.find")
	text.find.field().set_text("order")
	await _wait(func() -> bool: return text.find.match_count() > 0)
	await _shot("find-in-file")
	text.find.close()
	_files.panel().options_button().pressed.emit()
	await _shot("file-options")
	_files.panel().options_popover().hide()

	_view.find_definition({"name": "round_total", "path": "src/checkout/payment.gd", "source": "", "line": 1, "column": 1})
	await _wait(func() -> bool: return not _view.definition_row().is_empty())
	await _shot("definitions")
	text.grab_focus()
	text.select_only(8)
	Actions.run_action(&"line_history.open")
	await _wait(func() -> bool:
		return _view.line_history_tab() != null and int(_view.line_history_tab().info().get("count", 0)) > 0)
	await _shot("line-history")
	for content: StringName in _view.panel_of(WorktreeView.View.FILES).open_contents():
		_view.panel_of(WorktreeView.View.FILES).close_content(content)

	Core.set_diff_mode("markdown", "preview")
	get_tree().call_group(DiffPanel.GROUP, &"diff_mode_changed", "markdown")
	_files.open_file("README.md", false)
	await _shows("README.md")
	await _shot("markdown-preview")
	_crop("markdown-preview", _top_rect(), 2)
	Actions.run_action(&"diff.cycle_mode")
	await _shot("markdown-text")
	_crop("markdown-text", _top_rect(), 2)
	_files.open_file("art/logo.png", false)
	await _shows("art/logo.png")
	await _shot("picture")
	_crop("picture", _top_rect(), 2)


func _card_shots() -> void:
	for entry: Array in [["art/font.bin", "card-binary"], ["data/orders.csv", "card-large"], ["vendor/kit", "card-submodule"],
			["tools/scratch", "card-repository"], ["src/removed.gd", "card-deleted"], ["src/empty.gd", "card-empty-file"]]:
		_files.open_file(String(entry[0]), false)
		await _wait(func() -> bool:
			return _files.current_path() == String(entry[0]) and not String(_files.info()["kind"]).is_empty())
		await _shot(String(entry[1]))
		_crop(String(entry[1]), _top_rect(), 2)


func _version_shots() -> void:
	_files.close_tabs("all")
	_files.open_file("src/checkout/payment.gd", true)
	_files.open_file("notes.txt", true)
	await _shows("notes.txt")
	Actions.run_action(&"view.version")
	var picker: ComparePicker = _files.version_button().picker()
	await _wait(func() -> bool: return picker.row_labels().has("Add the shop"))
	await _shot("version-picker")
	picker.hide()
	for entry: Array in [["refs/heads/release/2.4", "release/2.4", "branch"], ["refs/tags/v2.3", "v2.3", "tag"],
			[_git_out(["rev-parse", "main~1"]), "", "commit"]]:
		_files.set_version(String(entry[0]))
		await _wait(func() -> bool: return _files.version() == String(entry[0]))
		_files.open_file("src/checkout/payment.gd", false)
		await _shows("src/checkout/payment.gd")
		await _shot("version-" + String(entry[2]))
		_crop("version-" + String(entry[2]), _top_rect().merge(Rect2i(_files.field().get_global_rect())), 2)
	_files.open_file("notes.txt", false)
	await _wait(func() -> bool: return String(_files.info()["kind"]) == "missing")
	await _shot("card-not-in-version")
	_files.list().select_only(_files.list().shown_row_of("src/ui"))
	await _row_menu("version-folder-menu", _files.list().cursor)
	_files.list().select_only(_files.list().shown_row_of("README.md"))
	await _shows("README.md")
	await _row_menu("version-file-menu", _files.list().cursor)
	_files.field().open_options()
	await _shot("version-options")
	_files.options_popover().hide()

	# The branch shown is deleted.
	_git(["branch", "short-lived", "main~1"])
	_view.session.refresh()
	await _wait(func() -> bool: return _view.session.branch_refs().any(func(ref: Dictionary) -> bool:
		return String(ref["short_name"]) == "short-lived"))
	_files.set_version("refs/heads/short-lived")
	await _wait(func() -> bool: return _files.version() == "refs/heads/short-lived")
	_git(["branch", "-D", "short-lived"])
	_view.session.refresh()
	await _wait(func() -> bool: return _files.is_working())
	await _shot("branch-gone")
	_main.toasts().close_all()


func _many_tabs_shots() -> void:
	for index: int in 14:
		_files.open_file("src/products/product_%02d.gd" % index, true)
	await _shows("src/products/product_13.gd")
	await _shot("many-tabs")
	_crop("many-tabs", _top_rect(), 2)
	_files.tabs().open_list()
	await _shot("open-files-list")
	_crop("open-files-list", Rect2i(_files.tabs().popover().position, _files.tabs().popover().size), 2)
	_files.tabs().popover().hide()
	_files.select_tab(int(_files.tabs().shown_tabs()[0]["id"]))
	await _shot("many-tabs-first")
	Actions.run_action(&"view.manage")
	await _shot("views-popover")
	_view.views_popover().hide()


func _narrow_shots() -> void:
	root.size = NARROW
	_files.open_file("src/checkout/payment.gd", true)
	_files.set_version("refs/heads/" + LONG)
	await _wait(func() -> bool: return _files.version() == "refs/heads/" + LONG)
	await _shows("src/checkout/payment.gd")
	await _shot("narrow-long-branch")
	_crop("narrow-long-branch", _top_rect(), 2)
	_files.tabs().open_list()
	await _shot("narrow-open-files-list")
	_files.tabs().popover().hide()
	_files.set_version("")
	await _wait(func() -> bool: return _files.is_working())
	_files.open_file("README.md", false)
	await _shows("README.md")
	await _shot("narrow-markdown")
	_files.close_tabs("all")
	_files.list().grab_focus()
	await _shot("narrow-empty")
	Actions.run_action(&"files.close")
	root.size = WIDE


## A click on a folder of Changes' tree closes it, another opens it.
func _changes_shots(page: RepoTab) -> void:
	Core.set_list_tree("changes", true)
	page.show_view(WorktreeView.View.CHANGES)
	var list: ChangeList = page.changes().list()
	await _wait(func() -> bool: return list.row_count() > 0 and list.is_folder_row(0))
	list.set_folders_open(true)
	for name_text: String in ["changes-folder-clicked-closed", "changes-folder-clicked-open"]:
		var at: Vector2 = list.get_global_rect().position + Vector2(90.0, list.row_top(0) + list.row_height() / 2.0)
		_button(at, true)
		_button(at, false)
		await _shot(name_text)
		_crop(name_text, Rect2i(list.get_global_rect().intersection(Rect2(0.0, 0.0, 400.0, 420.0))), 2)
	Core.set_list_tree("changes", false)


# --- Shots -----------------------------------------------------------------------

func _shot(name_text: String) -> void:
	await _frames(14)
	await RenderingServer.frame_post_draw
	_step += 1
	var path: String = _out.path_join("%02d-%s-%s.png" % [_step, _theme, name_text])
	print("SHOT ", path, " ", root.get_texture().get_image().save_png(path))
	var tabs: PackedStringArray = PackedStringArray()
	for tab: Dictionary in _files.tabs().shown_tabs():
		tabs.append("%s%s%s%s" % [">" if tab["current"] else "", "~" if tab["preview"] else "",
				String(tab["path"]).get_file(), " (%s)" % tab["folder"] if not String(tab["folder"]).is_empty() else ""])
	print("  tabs %s | version '%s' %s | says '%s'" % [", ".join(tabs), _files.version_subject(), _files.version(),
			_files.panel().message_text()])


## Part of the last shot, `scale` times larger.
func _crop(name_text: String, rect: Rect2i, scale: int) -> void:
	var image: Image = root.get_texture().get_image()
	var clip: Rect2i = rect.intersection(Rect2i(Vector2i.ZERO, image.get_size()))
	if clip.size.x <= 0 or clip.size.y <= 0:
		return
	var crop: Image = image.get_region(clip)
	crop.resize(clip.size.x * scale, clip.size.y * scale, Image.INTERPOLATE_NEAREST)
	crop.save_png(_out.path_join("%02d-%s-%s-%dx.png" % [_step, _theme, name_text, scale]))


func _row_menu(name_text: String, index: int) -> void:
	var list: FilesTreeList = _files.list()
	list.context_menu_requested.emit(index, Vector2(90.0, list.row_top(index) - list.scroll_offset() + 14.0))
	await _menu_shot(name_text)


func _menu_shot(name_text: String) -> void:
	await _shot(name_text)
	var menu: ActionMenu = _files.menu()
	_crop(name_text, Rect2i(menu.position, menu.size), 2)
	print("  items: ", menu.labels(true))
	for index: int in menu.item_count:
		if menu.is_item_disabled(index) and not menu.is_item_separator(index):
			print("    greyed %s: %s" % [menu.get_item_text(index), menu.get_item_tooltip(index)])
	menu.hide()
	await _frames(3)


## The filter field and the tree's rows.
func _list_rect() -> Rect2i:
	var list: FilesTreeList = _files.list()
	var rect: Rect2 = list.get_global_rect()
	rect.size.y = minf(rect.size.y, list.row_height() * float(list.row_count() + 1))
	return Rect2i(rect.merge(_files.field().get_global_rect()))


## The tabs, the path bar and the first lines.
func _top_rect() -> Rect2i:
	var rect: Rect2 = _files.panel().get_global_rect()
	if _files.tabs().visible:
		rect = rect.merge(_files.tabs().get_global_rect())
	rect.size.y = 150.0
	return Rect2i(rect)


func _move(at: Vector2, mask: int = 0) -> void:
	var motion: InputEventMouseMotion = InputEventMouseMotion.new()
	motion.position = at
	motion.global_position = at
	motion.button_mask = mask
	root.push_input(motion, true)


func _button(at: Vector2, pressed: bool) -> void:
	_move(at, 0 if pressed else MOUSE_BUTTON_MASK_LEFT)
	var event: InputEventMouseButton = InputEventMouseButton.new()
	event.button_index = MOUSE_BUTTON_LEFT
	event.position = at
	event.global_position = at
	event.pressed = pressed
	event.button_mask = MOUSE_BUTTON_MASK_LEFT if pressed else 0
	root.push_input(event, true)


## Waits until the file at `path` is read and shown.
func _shows(path: String) -> bool:
	return await _wait(func() -> bool:
		return _files.current_path() == path and not String(_files.info()["kind"]).is_empty())


func _right_click(text: DiffView, row: int, word: String) -> void:
	var press: InputEventMouseButton = InputEventMouseButton.new()
	press.button_index = MOUSE_BUTTON_RIGHT
	press.pressed = true
	press.position = text.text_position(row, text.line_text(row).find(word) + 1)
	text._gui_input(press)


func _frames(count: int) -> void:
	for frame: int in count:
		await get_tree().process_frame


func _wait(predicate: Callable) -> bool:
	var deadline: int = Time.get_ticks_msec() + WAIT_MS
	while not predicate.call():
		if Time.get_ticks_msec() > deadline:
			printerr("files_view_screenshots: timed out after shot %d (%s)" % [_step, _theme])
			return false
		await get_tree().process_frame
	return true


# --- The repository -----------------------------------------------------------------

func _build_repo(work: String) -> void:
	DirAccess.make_dir_recursive_absolute(_repo)
	_git(["init", "-q", "-b", "main"])
	_write(".gitignore", "build/\n*.log\n")
	_write("README.md", "# Shop\n\nA small shop.\n")
	_write("src/checkout/payment.gd", _payment(10))
	_write("src/checkout/totals.gd", "class_name Totals\n\n\n## Rounds a total to whole cents.\nstatic func round_total(value: float) -> float:\n\treturn roundf(value * 100.0) / 100.0\n")
	_write("src/main.gd", "extends Node\n\n\nfunc _ready() -> void:\n\tprint(\"Shop\")\n")
	_write("src/ui/main.gd", "extends Control\n\n\nfunc _ready() -> void:\n\tgrab_focus()\n")
	_write("src/ui/cart.gd", "extends Control\n")
	_write("src/removed.gd", "extends Node\n")
	_write("src/empty.gd", "")
	for index: int in 14:
		_write("src/products/product_%02d.gd" % index, "const ID: int = %d\n" % index)
	_bytes("art/font.bin", PackedByteArray([0, 1, 2, 0]), 180_000)
	var logo: Image = Image.create_empty(256, 256, false, Image.FORMAT_RGBA8)
	for y: int in 256:
		for x: int in 256:
			var inside: bool = Vector2(x - 128, y - 128).length() < 110.0
			logo.set_pixel(x, y, Color.from_hsv(float(x) / 256.0, 0.6, 0.9) if inside else Color.TRANSPARENT)
	logo.save_png(_repo.path_join("art/logo.png"))
	_git(["add", "-A"])
	_git(["commit", "-q", "-m", "Add the shop"])
	_git(["tag", "v2.3"])
	_write("src/checkout/payment.gd", _payment(20))
	_git(["commit", "-q", "-a", "-m", "Raise the payment timeout for slow banks"])
	_git(["branch", "release/2.4"])
	_git(["branch", LONG])
	_write("README.md", "# Shop\n\nA small shop, with a [checkout](src/checkout/payment.gd).\n\n![Logo](art/logo.png)\n\n"
			+ "## Settings\n\n| Name | Default |\n| --- | --- |\n| Timeout | 20 |\n| Retries | 2 |\n\n- [x] Payments\n- [ ] Refunds\n")
	_git(["commit", "-q", "-a", "-m", "Describe the settings"])
	# A submodule, and a repository inside that is not one.
	var kit: String = work.path_join("kit")
	DirAccess.make_dir_recursive_absolute(kit)
	_git(["init", "-q", "-b", "main"], kit)
	_git(["commit", "-q", "--allow-empty", "-m", "Kit"], kit)
	_git(["-c", "protocol.file.allow=always", "submodule", "add", "-q", kit, "vendor/kit"])
	_git(["commit", "-q", "-m", "Add the kit"])
	var scratch: String = _repo.path_join("tools/scratch")
	DirAccess.make_dir_recursive_absolute(scratch)
	_git(["init", "-q", "-b", "main"], scratch)
	_git(["commit", "-q", "--allow-empty", "-m", "Scratch"], scratch)
	# Local changes.
	_write("src/checkout/payment.gd", _payment(30))
	_write("notes.txt", "Ask the bank about its limits.\n")
	_write("src/ui/theme.gd", "extends Node\n")
	_git(["add", "src/ui/theme.gd"])
	DirAccess.remove_absolute(_repo.path_join("src/removed.gd"))
	_write("build/shop.log", "built\n")
	_write("debug.log", "started\n")
	_bytes("data/orders.csv", "1042,2026-12-01,19.90\n".to_utf8_buffer(), 9_500_000)


func _payment(timeout: int) -> String:
	return ("class_name Payment\nextends RefCounted\n## Sends orders to the bank.\n\nconst RETRIES: int = 2\nconst TIMEOUT: int = %d\n\n"
			+ "\nfunc pay(order: Dictionary) -> bool:\n\tvar total: float = Totals.round_total(order[\"total\"])\n"
			+ "\tfor attempt: int in RETRIES:\n\t\tif send(order, total):\n\t\t\treturn true\n\treturn false\n\n"
			+ "\nfunc send(order: Dictionary, total: float) -> bool:\n\treturn total > 0.0 and not order.is_empty()\n") % timeout


func _write(path: String, text: String) -> void:
	DirAccess.make_dir_recursive_absolute(_repo.path_join(path).get_base_dir())
	var file: FileAccess = FileAccess.open(_repo.path_join(path), FileAccess.WRITE)
	file.store_string(text)
	file.close()


## `part` over and over, up to `size` bytes.
func _bytes(path: String, part: PackedByteArray, size: int) -> void:
	DirAccess.make_dir_recursive_absolute(_repo.path_join(path).get_base_dir())
	var data: PackedByteArray = part.duplicate()
	while data.size() < size:
		data.append_array(data.duplicate())
	var file: FileAccess = FileAccess.open(_repo.path_join(path), FileAccess.WRITE)
	file.store_buffer(data.slice(0, size))
	file.close()


func _git(args: Array, at: String = "") -> void:
	_git_out(args, at)


func _git_out(args: Array, at: String = "") -> String:
	var full: PackedStringArray = PackedStringArray(["-C", at if not at.is_empty() else _repo, "-c", "user.name=Ada Rossi",
			"-c", "user.email=ada@example.com", "-c", "core.autocrlf=false"])
	full.append_array(PackedStringArray(args))
	var output: Array = []
	if OS.execute("git", full, output, true) != 0:
		printerr("files_view_screenshots: git %s failed: %s" % [" ".join(PackedStringArray(args)), output])
	return String(output[0]).strip_edges() if not output.is_empty() else ""
