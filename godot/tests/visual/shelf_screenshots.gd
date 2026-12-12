extends Node
## The Shelves band in numbered shots, each with a 2x crop of the band:
## the band with the current branch's newest shelf selected over its files
## and diff, a hovered chip with its card and a gone branch's row with its
## card (drawn in), the band scrolled to its last rows (main's chips wrap
## under its name), a chip picked from the keyboard (focus ring), a filter matching
## a branch, no match with Clear filter, a chip renamed in place, the ⋯ menu
## and a chip's menu (drawn in, items printed), the minimum window width;
## then the actions: a chip's menu with Move to branch ▸ open, the move pick
## list (Other branch…, then filtered), a chip dragged over another row
## (tinted), Clean up shelves…, Restore's ▾ and New worktree prefilled by
## Restore in new worktree… (From main's tip, shown as main, then an older
## commit, shown by its subject); then the band, the hovered card, renaming,
## no match, the Move submenu, a drag, Clean up shelves… and both New
## worktrees in the light theme; All files mode on a four-file shelf after
## each theme's actions: the files header's menu (drawn in), the cards,
## Find across them and Collapse all. Each shot prints the rows with their chips, and the menus'
## items or the form's rows.
## Builds its own repository with a remote in `--work` (shelves on main
## around two later commits, two branches, a branch deleted, a branch only on the remote, an automatic
## shelf and a stash made on a detached HEAD, dated over weeks): an empty
## throwaway folder only, with `GITBELLO_CONFIG` set to a scratch file.
## Nothing is renamed, moved, discarded or restored (every form is
## cancelled, the drag dropped on nothing).
## `-- --work=<empty dir> --out=<dir>`

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const NOW: int = 1_790_000_000
const MINUTE: int = 60
const HOUR: int = 3600
const DAY: int = 86400

var _main: Main
var _page: RepoTab
var _out: String = ""
var _step: int = 0
## Where the next menu or card opens, in window coordinates.
var _anchor: Vector2 = Vector2.ZERO
@onready var root: Window = get_tree().root


func _ready() -> void:
	DisplayServer.window_set_position(Vector2i(-10000, -10000))
	OS.low_processor_usage_mode = false
	_run.call_deferred()


func _run() -> void:
	var work: String = ""
	for arg: String in OS.get_cmdline_user_args():
		if arg.begins_with("--out="):
			_out = arg.trim_prefix("--out=")
		elif arg.begins_with("--work="):
			work = arg.trim_prefix("--work=")
	if _out.is_empty() or work.is_empty():
		get_tree().quit(2)
		return
	DirAccess.make_dir_recursive_absolute(_out)
	var repo: String = work.path_join("app")
	_build_repo(work, repo)
	_main = MAIN.instantiate() as Main
	root.add_child(_main)
	root.content_scale_factor = 1.0
	root.size = Vector2i(1280, 760)
	Actions.run_action(&"view.theme_dark")
	_page = _main.open_repo(repo)
	var session: RepoSession = _page.session
	await _until(func() -> bool: return session.is_ready() and session.shelves().size() == 17)
	_page.show_view(WorktreeView.View.SHELVES)
	var view: ChangesView = _page.changes()
	var band: ShelfBand = view.shelf_band()
	band.now = NOW
	view.reload_shelves()
	await _until(func() -> bool: return band.row_branches().size() == 6 and view.diff_view().row_count() > 0)
	band.focus_band()
	await _shot("band", null)

	# A hovered chip and a gone row's card.
	var hovered: ShelfChip = band.chips("main")[1]
	await _hover_card(hovered, "chip-card", "\n".join(hovered.tooltip_lines()))
	await _hover_card(band.row_control("spike/old-idea").get_child(0) as Control, "gone-row-card",
			(band.row_control("spike/old-idea").get_child(0) as Control).tooltip_text)
	_move_mouse(Vector2(4, 4))

	# The band scrolled to its last rows.
	await _wheel(band.chips("main")[0].get_global_rect().get_center(), MOUSE_BUTTON_WHEEL_DOWN, false, 6)
	await _shot("band-scrolled", null)

	# The keyboard: Down twice from main's second chip.
	band.select_shelf(String(band.chips("main")[1].oid()))
	band.focus_band()
	band.step(Vector2i.DOWN)
	band.step(Vector2i.DOWN)
	await _loaded(view)
	await _shot("keyboard-focus", null)

	# The filter: a branch, then nothing.
	band.filter_field().set_text("feature")
	await _loaded(view)
	await _shot("filter-branch", null)
	band.filter_field().set_text("no such shelf")
	await _shot("no-match", null)
	band.filter_field().set_text("")

	# Renaming in place (cancelled: nothing is written).
	band.select_shelf(String(band.chips("main")[0].oid()))
	await _loaded(view)
	band.edit_selected()
	band.editing_chip().name_field().text = "Parser: keep comments"
	band.editing_chip().name_field().caret_column = 21
	await _shot("rename", null)
	band.editing_chip().edit_name()
	band.editing_chip()._finish(false)

	# The menus.
	_anchor = band.more_button().get_global_rect().position + Vector2(0, band.more_button().size.y)
	band.more_button().pressed.emit()
	await _shot("more-menu", view.context_menu())
	view.context_menu().hide()
	var chip: ShelfChip = band.chips("main")[0]
	_anchor = chip.get_global_rect().get_center()
	chip.clicked.emit(MOUSE_BUTTON_RIGHT, _anchor, false)
	await _shot("chip-menu", view.context_menu())
	view.context_menu().hide()

	await _actions(view, band, "")
	await _all_files(view, band, "")

	# The minimum window width.
	root.size = Vector2i(root.min_size.x if root.min_size.x > 0 else 960, 680)
	await _shot("narrow", null)
	root.size = Vector2i(1280, 760)

	# The light theme.
	Actions.run_action(&"view.theme_light")
	await _frames(4)
	band.focus_band()
	await _shot("band-light", null)
	hovered = band.chips("main")[1]
	await _hover_card(hovered, "chip-card-light", "\n".join(hovered.tooltip_lines()))
	_move_mouse(Vector2(4, 4))
	band.edit_selected()
	await _shot("rename-light", null)
	band.editing_chip()._finish(false)
	band.filter_field().set_text("no such shelf")
	await _shot("no-match-light", null)
	band.filter_field().set_text("")
	await _actions(view, band, "-light")
	await _all_files(view, band, "-light")
	_quit()


## The shelf actions' shots, named with `suffix`: Move to branch ▸, the move
## pick list, a drag over another row, Clean up shelves…, Restore's ▾ and
## New worktree from Restore in new worktree… (all cancelled).
func _actions(view: ChangesView, band: ShelfBand, suffix: String) -> void:
	var light: bool = not suffix.is_empty()
	band.select_shelf(String(band.chips("main")[0].oid()))
	await _loaded(view)
	var chip: ShelfChip = band.chips("main")[0]
	_anchor = chip.get_global_rect().get_center()
	chip.clicked.emit(MOUSE_BUTTON_RIGHT, _anchor, false)
	var menu: ActionMenu = view.context_menu()
	await _frames(2)
	var move: ActionMenu = menu.submenu("Move to branch")
	if move != null:
		var row: int = 0
		for i: int in menu.item_count:
			if menu.get_item_text(i) == "Move to branch":
				row = i
		var at: Vector2 = _anchor + Vector2(menu.size.x - 4, float(menu.size.y) * row / maxi(1, menu.item_count))
		move.position = Vector2i(at)
		move.reset_size()
		move.popup()
		await _shot("move-menu" + suffix, menu, move, at)
		move.hide()
	else:
		printerr("shelf_screenshots: no Move to branch submenu")
	menu.hide()

	if not light:
		var picked: Rect2 = band.chips("main")[0].get_global_rect()
		_anchor = picked.position + Vector2(0, picked.size.y + 2)
		Actions.run_action(&"shelf.move_other")
		var popover: BranchPopover = view.move_popover()
		await _until(func() -> bool: return popover != null and popover.visible, 5.0)
		await _shot("move-picker", popover)
		popover.set_filter("fix")
		await _shot("move-picker-filtered", popover)
		popover.hide()

	# A chip dragged over feature/login's row name: tinted, the chip following
	# the pointer; dropped on nothing.
	var from: Vector2 = band.chips("main")[0].get_global_rect().get_center()
	var to: Vector2 = (band.row_control("feature/login").get_child(0) as Control).get_global_rect().get_center()
	await _drag_over(from, to)
	if band.drop_row() == null:
		# The off-screen window's hover follows the OS cursor, so its drag may
		# find no target (shelves_smoke drives the real one): mark the row the
		# drop would go to.
		band.call(&"_set_drop_row", band.row_control("feature/login"))
		print("  drag%s: no target found off screen, row marked by hand" % suffix)
	print("  drag%s: over %s" % [suffix, "feature/login" if band.drop_row() == band.row_control("feature/login")
			else "no row"])
	await _shot("drag" + suffix, null)
	_release(Vector2(4, 4))
	await _frames(4)

	var form: FormDialog = _page.ops().form()
	Actions.run_action(&"shelf.cleanup")
	await _until(func() -> bool: return form.visible, 10.0)
	await _shot("cleanup" + suffix, form)
	form.hide()

	if not light:
		var split: SplitButton = band.restore_button() as SplitButton
		_anchor = split.get_global_rect().position + Vector2(0, split.size.y)
		split.menu_requested.emit()
		await _shot("restore-menu", view.context_menu())
		view.context_menu().hide()

	# From the newest shelf's commit, main's tip (shown as main), then from an
	# older one's, which no branch points at (its subject, the hash muted).
	for at: Array in [[0, ""], [2, "-commit"]]:
		band.select_shelf(String(band.chips("main")[int(at[0])].oid()))
		await _loaded(view)
		Actions.run_action(&"shelf.restore_new_worktree")
		await _until(func() -> bool: return form.visible, 10.0)
		print("  From: %s" % _page.ops().base_text())
		await _shot("restore-new-worktree" + String(at[1]) + suffix, form)
		form.hide()


## Presses at `from` and moves to `to` in steps, without releasing.
## All files mode on "WIP parser comments" (four files), named with
## `suffix`: the files header's menu, the cards, Find and Collapse all; off
## again.
func _all_files(view: ChangesView, band: ShelfBand, suffix: String) -> void:
	var oid: String = ""
	for shelf: Dictionary in _page.session.shelves():
		if String(shelf.get("name", "")) == "WIP parser comments":
			oid = String(shelf["oid"])
	band.select_shelf(oid)
	await _until(func() -> bool: return view.shelf_files().row_count() == 4)
	Actions.run_action(&"shelf.all_files")
	var stream: DiffStream = view.shelf_stream()
	await _until(func() -> bool:
		return stream.entry_count() == 4 and String(stream.entry(0).get("state", "")) == "ready" \
				and String(stream.entry(3).get("state", "")) == "ready")
	var header: ListHeader = view.shelf_files_header()
	_anchor = header.get_global_rect().get_center()
	header.context_menu_requested.emit(_anchor)
	await _shot("all-files-menu" + suffix, view.shelf_files_header_menu())
	view.shelf_files_header_menu().hide()
	_print_stream(stream)
	await _shot("all-files" + suffix, null)
	stream.panel_of_entry(0).view().grab_focus()
	var bar: StreamFind = stream.find_bar()
	bar.open()
	bar.field().set_text("changed")
	await _until(func() -> bool: return bar.count_text().begins_with("1/") and not bar.count_text().ends_with("+"))
	print("  find: %s" % bar.count_text())
	await _shot("all-files-find" + suffix, null)
	bar.close()
	Actions.run_action(&"shelf.collapse_all")
	await _until(func() -> bool: return bool(stream.entry(3).get("collapsed", false)))
	await _shot("all-files-collapsed" + suffix, null)
	Actions.run_action(&"shelf.expand_all")
	Actions.run_action(&"shelf.all_files")
	band.select_shelf(String(band.chips("main")[0].oid()))
	await _loaded(view)


## The stream's cards: path, collapsed, state.
func _print_stream(stream: DiffStream) -> void:
	for index: int in stream.entry_count():
		var entry: Dictionary = stream.entry(index)
		print("  card %d: %s%s %s" % [index, entry.get("path", entry.get("name", "")),
				" (collapsed)" if bool(entry.get("collapsed", false)) else "", entry.get("state", "")])


func _drag_over(from: Vector2, to: Vector2) -> void:
	# The off-screen window never has the OS mouse over it: say it has, so
	# pushed motion finds the controls under it (the drop targets).
	root.notify_mouse_entered()
	_move_mouse(from)
	var click: InputEventMouseButton = InputEventMouseButton.new()
	click.button_index = MOUSE_BUTTON_LEFT
	click.pressed = true
	click.position = from
	click.global_position = from
	root.push_input(click, true)
	for i: int in range(1, 13):
		var motion: InputEventMouseMotion = InputEventMouseMotion.new()
		motion.button_mask = MOUSE_BUTTON_MASK_LEFT
		motion.position = from.lerp(to, float(i) / 12.0)
		motion.global_position = motion.position
		motion.relative = (to - from) / 12.0
		root.push_input(motion, true)
		await _frames(1)


## Ends a drag at `at` (over nothing, so nothing moves).
func _release(at: Vector2) -> void:
	var motion: InputEventMouseMotion = InputEventMouseMotion.new()
	motion.button_mask = MOUSE_BUTTON_MASK_LEFT
	motion.position = at
	motion.global_position = at
	root.push_input(motion, true)
	var release: InputEventMouseButton = InputEventMouseButton.new()
	release.button_index = MOUSE_BUTTON_LEFT
	release.position = at
	release.global_position = at
	root.push_input(release, true)


func _quit() -> void:
	while _main.tab_count() > 0:
		_main.close_tab(0)
	get_tree().quit(0)


# --- The repository -----------------------------------------------------------------

func _build_repo(work: String, repo: String) -> void:
	var remote: String = work.path_join("origin.git")
	DirAccess.make_dir_recursive_absolute(repo)
	_git(work, ["init", "-q", "--bare", "-b", "main", remote])
	_git(repo, ["init", "-q", "-b", "main"])
	_git(repo, ["config", "user.name", "Ada"])
	_git(repo, ["config", "user.email", "ada@example.com"])
	_git(repo, ["remote", "add", "origin", remote])
	for file: String in ["parser.rs", "lexer.rs", "README.md", "app.gd", "theme.gd"]:
		_write(repo, file, "%s\nline 2\nline 3\n" % file)
	_date(NOW - 60 * DAY)
	_git(repo, ["add", "."])
	_git(repo, ["commit", "-q", "-m", "base"])
	for branch: String in ["feature/login", "fix/readme-typo", "spike/old-idea", "release/2.4"]:
		_git(repo, ["branch", branch])
	_git(repo, ["push", "-q", "origin", "main", "release/2.4"])
	# Recently checked out, for Move to branch ▸.
	for branch: String in ["fix/readme-typo", "feature/login", "main"]:
		_git(repo, ["checkout", "-q", branch])
	# Oldest first: each stash goes on top.
	var stashes: Array[Array] = [
		["spike/old-idea", "Try a trie for keywords", 40 * DAY, ["lexer.rs"]],
		["release/2.4", "Changelog wording", 25 * DAY, ["README.md"]],
		["spike/old-idea", "Benchmark notes", 21 * DAY, ["notes.md", "lexer.rs"]],
		["main", "Old theme experiment", 18 * DAY, ["theme.gd"]],
		["feature/login", "Remember me checkbox", 9 * DAY, ["app.gd", "login.gd"]],
		["", "Quick test on a detached HEAD", 6 * DAY, ["parser.rs"]],
		["fix/readme-typo", "Typos in the install section", 4 * DAY, ["README.md"]],
		["main", "Lexer: numbers with underscores", 3 * DAY, ["lexer.rs"]],
		["main", "Debug prints", 2 * DAY, ["parser.rs", "lexer.rs", "app.gd"]],
		["feature/login", "Error message copy", 30 * HOUR, ["app.gd"]],
		["main", "Half-done refactor of the token stream", 20 * HOUR, ["parser.rs", "lexer.rs"]],
		["main", "README screenshots", 9 * HOUR, ["README.md", "shot.txt"]],
		["main@auto", "Left when switching to feature/login", 5 * HOUR, ["theme.gd", "app.gd"]],
		["main", "Colour tweaks", 3 * HOUR, ["theme.gd"]],
		["main+", "Lexer: hex literals", 2 * HOUR, ["hex.rs"]],
		["main", "Try a faster scanner", 70 * MINUTE, ["lexer.rs"]],
		["main", "WIP parser comments", 25 * MINUTE, ["parser.rs", "lexer.rs", "README.md", "app.gd"]],
		["main+", "Parser: keep doc comments", 10 * MINUTE, ["docs.rs"]],
		["main", "Typo fix", 40, ["README.md"]],
	]
	for entry: Array in stashes:
		var branch: String = String(entry[0])
		if branch == "main+":
			# A commit on main, so later shelves start from another commit.
			_date(NOW - int(entry[2]))
			for file: String in entry[3]:
				_write(repo, file, "%s\n" % file)
			_git(repo, ["add", "."])
			_git(repo, ["commit", "-q", "-m", String(entry[1])])
			continue
		var auto: bool = branch.ends_with("@auto")
		branch = branch.trim_suffix("@auto")
		for file: String in entry[3]:
			_write(repo, file, "%s\nchanged for %s\nline 3\n" % [file, entry[1]])
		_date(NOW - int(entry[2]))
		if branch.is_empty():
			_git(repo, ["checkout", "-q", "--detach"])
			_git(repo, ["stash", "push", "-q", "-u", "-m", String(entry[1])])
			_git(repo, ["checkout", "-q", "main"])
		else:
			var prefix: String = "gitbello-shelf (auto): " if auto else "gitbello-shelf: "
			_git(repo, ["stash", "push", "-q", "-u", "-m", "%s%s: %s" % [prefix, branch, entry[1]]])
	_git(repo, ["branch", "-q", "-D", "spike/old-idea", "release/2.4"])
	_git(repo, ["fetch", "-q", "origin"])
	OS.set_environment("GIT_COMMITTER_DATE", "")
	OS.set_environment("GIT_AUTHOR_DATE", "")
	_write(repo, "app.gd", "app.gd\nan uncommitted edit\nline 3\n")


static func _date(when: int) -> void:
	OS.set_environment("GIT_COMMITTER_DATE", "@%d +0000" % when)
	OS.set_environment("GIT_AUTHOR_DATE", "@%d +0000" % when)


func _write(repo: String, file: String, text: String) -> void:
	var handle: FileAccess = FileAccess.open(repo.path_join(file), FileAccess.WRITE)
	handle.store_string(text)
	handle.close()


static func _git(repo: String, args: PackedStringArray) -> void:
	var output: Array = []
	var code: int = OS.execute("git", PackedStringArray(["-C", repo]) + args, output, true)
	if code != 0:
		printerr("git %s: %s" % [" ".join(args), output])


# --- Input --------------------------------------------------------------------------

func _move_mouse(at: Vector2) -> void:
	var motion: InputEventMouseMotion = InputEventMouseMotion.new()
	motion.position = at
	motion.global_position = at
	root.push_input(motion, true)


func _wheel(at: Vector2, button: MouseButton, shift: bool, times: int) -> void:
	_move_mouse(at)
	for i: int in times:
		var wheel: InputEventMouseButton = InputEventMouseButton.new()
		wheel.button_index = button
		wheel.pressed = true
		wheel.factor = 1.0
		wheel.shift_pressed = shift
		wheel.position = at
		wheel.global_position = at
		root.push_input(wheel, true)
		var release: InputEventMouseButton = wheel.duplicate() as InputEventMouseButton
		release.pressed = false
		root.push_input(release, true)
	await _frames(2)


## Hovers `control` and shoots its tooltip card drawn in below it (an
## off-screen window shows no tooltips).
func _hover_card(control: Control, step: String, text: String) -> void:
	_move_mouse(control.get_global_rect().get_center())
	var panel: PanelContainer = PanelContainer.new()
	panel.theme_type_variation = &"TooltipPanel"
	var card: Control = control.call(&"_make_custom_tooltip", text) as Control \
			if control is ShelfChip else null
	if card == null:
		var label: Label = Label.new()
		label.theme_type_variation = &"TooltipLabel"
		label.text = text
		card = label
	panel.add_child(card)
	_page.add_child(panel)
	panel.top_level = true
	panel.position = control.get_global_rect().position + Vector2(8, control.size.y + 6)
	print("  %s: %s" % [step, text.replace("\n", " | ")])
	await _shot(step, null)
	panel.queue_free()


# --- Shots --------------------------------------------------------------------------

## The window, with `popup` (and `extra` at `extra_at`) drawn in where it
## opened and its items printed, then a 2x crop of the band.
func _shot(step: String, popup: Window, extra: Window = null, extra_at: Vector2 = Vector2.ZERO) -> void:
	await _frames(20)
	await RenderingServer.frame_post_draw
	var image: Image = root.get_texture().get_image()
	var drawn: Rect2i = Rect2i()
	if popup != null and popup.visible:
		# Menus and the pick list open at `_anchor`; a form is centred.
		var where: Vector2i = Vector2i(_anchor) if popup is PopupMenu or popup is BranchPopover \
				else Vector2i(Vector2(image.get_size() - popup.size) / 2.0)
		drawn = _draw_in(image, popup, where)
		_print_window(step, popup)
		if extra != null and extra.visible:
			drawn = drawn.merge(_draw_in(image, extra, Vector2i(extra_at)))
			_print_window(step + " ▸", extra)
	elif popup != null:
		printerr("shelf_screenshots: %s: the window did not open" % step)
	_step += 1
	var path: String = _out.path_join("%02d-%s.png" % [_step, step])
	image.save_png(path)
	var band: ShelfBand = _page.changes().shelf_band()
	var area: Rect2i = Rect2i(band.get_global_rect()).intersection(Rect2i(Vector2i.ZERO, image.get_size()))
	if drawn.has_area():
		area = area.merge(drawn).intersection(Rect2i(Vector2i.ZERO, image.get_size()))
	area.size.y = mini(area.size.y + 120, image.get_height() - area.position.y)
	var crop: Image = image.get_region(area)
	crop.resize(crop.get_width() * 2, crop.get_height() * 2, Image.INTERPOLATE_NEAREST)
	crop.save_png(_out.path_join("%02d-%s-2x.png" % [_step, step]))
	print("SHOT ", path)
	for branch: String in band.row_branches():
		var names: PackedStringArray = PackedStringArray()
		for item: ShelfChip in band.chips(branch):
			var texts: Dictionary = item.texts()
			names.append("%s%s %s%s" % ["[" if item.selected else "", texts["name"], texts["age"],
					"]" if item.selected else ""])
		print("  %s%s: %s" % [branch if not branch.is_empty() else "No branch",
				" (struck)" if band.row_label(branch).struck else "", ", ".join(names)])


## Draws window `window`'s picture into `image` at `where` (kept inside);
## returns where it went.
func _draw_in(image: Image, window: Window, where: Vector2i) -> Rect2i:
	var picture: Image = window.get_texture().get_image()
	picture.convert(image.get_format())
	where.x = clampi(where.x, 0, maxi(0, image.get_width() - picture.get_width()))
	where.y = clampi(where.y, 0, maxi(0, image.get_height() - picture.get_height()))
	image.blit_rect(picture, Rect2i(Vector2i.ZERO, picture.get_size()), where)
	return Rect2i(where, picture.get_size())


## Prints a menu's items, the move pick list's header and rows, or a form's
## title, rows and button.
func _print_window(step: String, window: Window) -> void:
	if window is PopupMenu:
		var popup: PopupMenu = window as PopupMenu
		for i: int in popup.item_count:
			if popup.is_item_separator(i):
				continue
			var line: String = popup.get_item_text(i)
			if popup.is_item_disabled(i):
				line += "  (disabled: %s)" % popup.get_item_tooltip(i)
			print("  %s: %s" % [step, line])
	elif window is BranchPopover:
		var popover: BranchPopover = window as BranchPopover
		print("  %s: %s | %s" % [step, popover.header_text(), ", ".join(popover.row_labels())])
	elif window is FormDialog:
		var form: FormDialog = window as FormDialog
		print("  %s: %s" % [step, form.title])
		var values: Dictionary = form.values()
		var texts: PackedStringArray = form.item_texts()
		for i: int in texts.size():
			var key: String = "shelf%d" % i
			print("  %s: [%s] %s  %s" % [step, "x" if bool(values.get(key, true)) else " ", texts[i],
					" · ".join(form.item_facts(key))])
		for key: String in values:
			if not key.begins_with("shelf"):
				print("  %s: %s = %s" % [step, key, values[key]])
		print("  %s: [%s]" % [step, form.get_ok_button().text])


func _until(condition: Callable, seconds: float = 30.0) -> void:
	var deadline: int = Time.get_ticks_msec() + int(seconds * 1000.0)
	while not bool(condition.call()) and Time.get_ticks_msec() < deadline:
		await get_tree().process_frame
	if not bool(condition.call()):
		printerr("shelf_screenshots: timed out at shot %d" % _step)


## Waits for the selected shelf's files and its first file's diff.
func _loaded(view: ChangesView) -> void:
	await _until(func() -> bool: return view.shelf_files().row_count() > 0 and view.diff_view().row_count() > 0, 10.0)


func _frames(count: int) -> void:
	for frame: int in count:
		await get_tree().process_frame
