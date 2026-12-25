extends Node
## The worktree row and list (docs/UX.md, Worktree strip) in numbered shots,
## dark then light, each with a 3x crop of the row (or a 2x crop of the
## list): the row with only the main worktree pinned, the worktree button's
## count and tooltip (dark: its count amber, then neutral;
## then blue for unsaved edits in one of them), a temporary chip, its menu, the chip dragged between
## pinned ones (in flight with its drop bar, then dropped), a pinned chip's
## tooltip card; the list with its two sections, a hovered row's pin, a row
## dragged across the line (in flight, then dropped), filtered, matching
## nothing and a hovered footer action; then every worktree pinned at the
## minimum window width (all their lines, no scroll bar). Each shot prints the
## chips (`~`: temporary) and the list's rows (`*`: pinned).
## Usage: godot --path godot res://tests/visual/worktree_row_screenshots.tscn --
##        --work=<empty dir> --out=<dir>
## Builds a repository with twelve worktrees in <work>, one with changes and
## one in a conflicted merge. Launch with GITBELLO_CONFIG set to a scratch
## file (it saves the pins there).

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const IDENTITY: PackedStringArray = ["-c", "user.name=Ada", "-c", "user.email=ada@example.com"]
const NAMES: PackedStringArray = ["login", "checkout-redesign", "docs-refresh", "payment-retries", "search-filters",
	"api-v2", "cart-performance", "gift-cards", "mobile-layout", "tax-rules", "order-history", "returns-portal"]
const CONFLICTED: String = "checkout-redesign"
const CHANGED: PackedStringArray = ["login", "api-v2", "gift-cards"]
const WAIT_MS: int = 30_000

var _out: String = ""
var _step: int = 0
var _theme: String = "dark"
var _work: String = ""
var _page: RepoTab = null
@onready var root: Window = get_tree().root


func _ready() -> void:
	DisplayServer.window_set_position(Vector2i(-10000, -10000))
	OS.low_processor_usage_mode = false
	_run.call_deferred()


func _run() -> void:
	for arg: String in OS.get_cmdline_user_args():
		if arg.begins_with("--work="):
			_work = arg.trim_prefix("--work=")
		elif arg.begins_with("--out="):
			_out = arg.trim_prefix("--out=")
	if _work.is_empty() or _out.is_empty() or OS.get_environment("GITBELLO_CONFIG").is_empty():
		printerr("worktree_row_screenshots: pass --work=<empty dir> --out=<dir>, with GITBELLO_CONFIG set")
		get_tree().quit(2)
		return
	DirAccess.make_dir_recursive_absolute(_out)
	_build(_work.path_join("shop"))
	root.gui_embed_subwindows = true
	var main: Main = MAIN.instantiate() as Main
	root.add_child(main)
	root.content_scale_factor = 1.0
	_page = main.open_repo(_work.path_join("shop"))
	if not await _wait(func() -> bool:
		return _page.worktrees().size() == NAMES.size() + 1 and _page.worktrees().all(
				func(wt: Dictionary) -> bool: return int(wt["changed"]) >= 0)):
		return
	# The off-screen window never has the OS mouse over it: say it has, so
	# pushed motion finds what is under it.
	root.notify_mouse_entered()
	for theme: String in ["dark", "light"]:
		_theme = theme
		Actions.run_action(StringName("view.theme_" + theme))
		await _walk()
	get_tree().quit(0)


func _walk() -> void:
	root.size = Vector2i(1280, 760)
	var strip: WorktreeStrip = _page.strip()
	for name_text: String in NAMES:
		strip.set_pinned(_path(name_text), false)
	_move_mouse(Vector2(640, 600))
	if _theme == "dark":
		await _shot_row("only-main-pinned")
	await _hover(strip.list_button())
	await _shot_row("button-tooltip")
	if _theme == "dark":
		# The count wears what the worktrees without a chip have, the worst first.
		_move_mouse(Vector2(640, 600))
		strip.set_pinned(_path(CONFLICTED), true)
		await _shot_row("count-changes")
		for name_text: String in CHANGED:
			strip.set_pinned(_path(name_text), true)
		await _shot_row("count-quiet")
		for name_text: String in CHANGED + PackedStringArray([CONFLICTED]):
			strip.set_pinned(_path(name_text), false)

	# One of them typed in, not saved: the count in the accent colour.
	strip.set_pinned(_path(CONFLICTED), true)
	_page.show_worktree(_path("login"))
	_page.show_view(WorktreeView.View.CHANGES)
	var session: RepoSession = _page.active_view().session
	if not await _wait(func() -> bool: return session.change_index("README.md") >= 0):
		return
	_page.changes().reveal_path("README.md")
	if not await _wait(func() -> bool: return bool(session.draft_status().get("ready", false))):
		return
	session.draft_replace(Vector2i(0, 0), Vector2i(0, 0), "x", "type")
	_page.show_worktree(_path("docs-refresh"))
	if not await _wait(func() -> bool: return strip.list_button().get_meta(&"marker") == String(StatusMarker.UNSAVED)):
		return
	await _hover(strip.list_button())
	await _shot_row("count-unsaved")
	session.discard_drafts(PackedStringArray(["README.md"]))
	_page.show_worktree(_work.path_join("shop"))
	strip.set_pinned(_path(CONFLICTED), false)

	# A worktree that isn't pinned: its temporary chip, last.
	strip.set_pinned(_path("login"), true)
	strip.set_pinned(_path("docs-refresh"), true)
	_page.show_worktree(_path("payment-retries"))
	await _wait(func() -> bool: return _page.session.is_ready())
	_move_mouse(Vector2(640, 600))
	await _shot_row("temporary-chip")
	var chip: WorktreeChip = strip.chips()[3]
	strip.worktree_menu_requested.emit(chip.worktree, chip.get_global_rect().position + Vector2(0, chip.size.y))
	await _shot_row("temporary-chip-menu", Vector2(420, 340))
	print("  menu: ", ", ".join(_page.menu_labels()))
	_page.close_menu()
	await _drag_chip(chip, strip.chips()[2])
	await _hover(strip.chips()[1])
	await _shot_row("chip-card", Vector2(420, 260))
	_move_mouse(Vector2(640, 600))

	var list: WorktreeListPopover = strip.all_list()
	_open_list(strip)
	await _shot_list("list")
	await _hover_row(list, 6)
	await _shot_list("list-hovered-pin")
	await _drag_row(list, 7, 2)
	_move_mouse(Vector2(900, 700))
	list.set_filter("re")
	await _shot_list("list-filtered")
	if _theme == "dark":
		list.set_filter("no such worktree")
		await _shot_list("list-no-match")
		list.set_filter("")
		await _settle()
		_move_mouse(Vector2(list.position) + list.footer_button(&"task.new").get_global_rect().get_center())
		await _rest()
		await _shot_list("list-hover-new")
	list.hide()

	for name_text: String in NAMES:
		strip.set_pinned(_path(name_text), true)
	_move_mouse(Vector2(640, 600))
	await _shot_row("all-pinned")
	root.size = root.min_size
	await _shot_row("all-pinned-minimum-width")
	_page.show_worktree(_work.path_join("shop"))
	await _settle()


## Drags `chip` onto the left quarter of `target`: a shot in flight (the drop
## bar) and one once dropped.
func _drag_chip(chip: WorktreeChip, target: WorktreeChip) -> void:
	var strip: WorktreeStrip = _page.strip()
	var from: Vector2 = chip.get_global_rect().get_center()
	var to: Vector2 = target.get_global_rect().position + target.size * Vector2(0.25, 0.5)
	_move_mouse(from)
	_mouse_button(from, true)
	await _settle()
	for i: int in range(1, 13):
		_move_mouse(from.lerp(to, float(i) / 12.0), true, (to - from) / 12.0)
		await get_tree().process_frame
	var data: Variant = root.gui_get_drag_data()
	print("  dragging: ", root.gui_is_dragging(), ", shown: ", _page.active_view().worktree_path().get_file())
	# Drop targets get the OS cursor's place, far from this off-screen window:
	# hover and drop where the pointer is drawn, in the chips' coordinates.
	var local: Vector2 = target.position + target.size * Vector2(0.25, 0.5)
	strip._can_drop_on_flow(local, data)
	await _shot_row("chip-dragged")
	strip._drop_on_flow(local, data)
	# Ends the real drag over nothing.
	_move_mouse(Vector2(640, 600), true)
	_mouse_button(Vector2(640, 600), false)
	await get_tree().process_frame
	_move_mouse(Vector2(640, 600))
	await _shot_row("chip-dropped")


## Drags the list's row `index` to the top of row `to`.
func _drag_row(list: WorktreeListPopover, index: int, to: int) -> void:
	var rows: Array[Button] = list._shown_rows()
	var from: Vector2 = Vector2(list.position) + rows[index].get_global_rect().position + Vector2(16, 12)
	var target: Vector2 = Vector2(list.position) + rows[to].get_global_rect().position + Vector2(16, 3)
	_move_mouse(from)
	_mouse_button(from, true)
	for i: int in range(1, 9):
		_move_mouse(from.lerp(target, float(i) / 8.0), true, (target - from) / 8.0)
		await get_tree().process_frame
	await _shot_list("list-row-dragged")
	_mouse_button(target, false)
	await _shot_list("list-row-dropped")


func _hover_row(list: WorktreeListPopover, index: int) -> void:
	var row: Rect2 = list._shown_rows()[index].get_global_rect()
	_move_mouse(Vector2(list.position) + Vector2(row.end.x - 60.0, row.get_center().y))
	await _settle()


## Opens the worktree list under the button (embedded here, so in viewport
## coordinates).
func _open_list(strip: WorktreeStrip) -> void:
	strip.list_button().pressed.emit()
	var under: Rect2 = strip.list_button().get_global_rect()
	strip.all_list().position = Vector2i(under.position + Vector2(0.0, under.size.y))


## A shot with a 3x crop of the row (as large as `room` from its corner, for
## what opens under it), printing the chips.
func _shot_row(name_text: String, room: Vector2 = Vector2.ZERO) -> void:
	var image: Image = await _shot(name_text)
	var strip: WorktreeStrip = _page.strip()
	var rect: Rect2 = strip.get_global_rect()
	if room != Vector2.ZERO:
		rect.size = room
	else:
		rect.size.x = minf(rect.size.x, 640.0)
		if name_text in ["button-tooltip", "count-unsaved"]:
			rect.size.y += 70.0
	_crop(image, name_text, rect, 2 if room != Vector2.ZERO or rect.size.y > 60.0 else 3)
	var names: PackedStringArray = PackedStringArray()
	for chip: WorktreeChip in strip.chips():
		names.append(String(chip.texts()["name"]) + ("~" if chip.temporary else ""))
	print("  row: ", " | ".join(names), "; lines ", strip.flow().line_count(), ", scroll bar ",
			strip.flow().get_v_scroll_bar().visible, "; count ", strip.list_count().count, ", button ", strip.list_button().tooltip_text.replace("\n", " / "))


func _shot_list(name_text: String) -> void:
	var image: Image = await _shot(name_text)
	var list: WorktreeListPopover = _page.strip().all_list()
	_crop(image, name_text, Rect2(Vector2(list.position), Vector2(list.size)).grow(6.0), 2)
	var names: PackedStringArray = PackedStringArray()
	for row: Dictionary in list.rows():
		names.append(String(row["name"]) + ("*" if bool(row["pinned"]) else ""))
	print("  list: ", " | ".join(names), " ", list.empty_text().replace("\n", " / "))


func _shot(name_text: String) -> Image:
	await _settle()
	_step += 1
	var image: Image = root.get_texture().get_image()
	var path: String = _out.path_join("%02d-%s-%s.png" % [_step, _theme, name_text])
	image.save_png(path)
	print("SHOT ", path)
	return image


func _crop(image: Image, name_text: String, area: Rect2, scale: int) -> void:
	var rect: Rect2i = Rect2i(area).intersection(Rect2i(Vector2i.ZERO, image.get_size()))
	var crop: Image = image.get_region(rect)
	crop.resize(rect.size.x * scale, rect.size.y * scale, Image.INTERPOLATE_NEAREST)
	crop.save_png(_out.path_join("%02d-%s-%s-%dx.png" % [_step, _theme, name_text, scale]))


func _path(name_text: String) -> String:
	for wt: Dictionary in _page.worktrees():
		if String(wt["path"]).get_file() == "shop-" + name_text:
			return String(wt["path"])
	return ""


func _hover(control: Control) -> void:
	_move_mouse(Vector2(640, 600))
	await _settle()
	_move_mouse(control.get_global_rect().get_center())
	await _rest()


## Long enough for a tooltip.
func _rest() -> void:
	var until: int = Time.get_ticks_msec() + 1500
	while Time.get_ticks_msec() < until:
		await get_tree().process_frame


func _move_mouse(at: Vector2, held: bool = false, relative: Vector2 = Vector2.ZERO) -> void:
	var motion: InputEventMouseMotion = InputEventMouseMotion.new()
	motion.relative = relative
	if held:
		motion.button_mask = MOUSE_BUTTON_MASK_LEFT
	motion.position = at
	motion.global_position = at
	root.push_input(motion, true)


func _mouse_button(at: Vector2, pressed: bool) -> void:
	var click: InputEventMouseButton = InputEventMouseButton.new()
	click.button_index = MOUSE_BUTTON_LEFT
	click.pressed = pressed
	if pressed:
		click.button_mask = MOUSE_BUTTON_MASK_LEFT
	click.position = at
	click.global_position = at
	root.push_input(click, true)


func _settle() -> void:
	for i: int in 30:
		await get_tree().process_frame


func _wait(done: Callable) -> bool:
	var deadline: int = Time.get_ticks_msec() + WAIT_MS
	while Time.get_ticks_msec() < deadline:
		if bool(done.call()):
			return true
		await get_tree().process_frame
	printerr("worktree_row_screenshots: timed out after shot %d" % _step)
	get_tree().quit(1)
	return false


func _build(repo: String) -> void:
	DirAccess.make_dir_recursive_absolute(repo)
	_git(repo, ["init", "-q", "-b", "main"])
	_git(repo, ["config", "commit.gpgsign", "false"])
	_write(repo.path_join("README.md"), "# Shop\n")
	_write(repo.path_join("price.txt"), "10\n")
	_git(repo, ["add", "-A"])
	_git(repo, IDENTITY + PackedStringArray(["commit", "-q", "-m", "Start the shop"]))
	for name_text: String in NAMES:
		_git(repo, ["worktree", "add", "-q", "-b", name_text, "../shop-" + name_text])
	_write(repo.path_join("price.txt"), "12\n")
	_git(repo, IDENTITY + PackedStringArray(["commit", "-q", "-am", "Raise the price"]))
	var clash: String = _work.path_join("shop-" + CONFLICTED)
	_write(clash.path_join("price.txt"), "9\n")
	_git(clash, IDENTITY + PackedStringArray(["commit", "-q", "-am", "Lower the price"]))
	_git(clash, IDENTITY + PackedStringArray(["merge", "-q", "main"]))
	for name_text: String in CHANGED:
		_write(_work.path_join("shop-" + name_text).path_join("README.md"), "# Shop\n\nNotes on %s.\n" % name_text)


static func _write(path: String, text: String) -> void:
	var file: FileAccess = FileAccess.open(path, FileAccess.WRITE)
	file.store_string(text)
	file.close()


static func _git(dir: String, args: PackedStringArray) -> void:
	var output: Array = []
	OS.execute("git", PackedStringArray(["-C", dir]) + args, output, true)
