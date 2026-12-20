extends Node
## Commit groups in numbered shots, dark then light, each with a 2x crop of
## the chip row and the commit box (and the list or the diff's gutter where
## they matter): a new group's empty view, group 1's view (its number
## buttons on the list, the header and a file split with group 2, whose
## lines read as plain), a list row's and a diff line's number button menus
## (Move to group), group 2's view of the same file, the Ungrouped chip
## picked (dashes, the box greyed), an empty group with Show ungrouped, a
## chip's card (drawn in under it), a chip's menu, the ▾ menu with Commit
## this group only, Move to group… from the palette, the last chip dragged
## between the first two (in flight, its drop bar) and dropped, the undo
## strip after a run, a run stopped by a commit-msg hook on group 2 (the
## warning chip, the hook's output, Commit anyway), the strip once it goes
## on; then, dark only, the groups back after the tab reopens, the chips
## hidden while amending and back after Cancel, and the groups back in a new
## process (the script starts itself again with `--reopen`). Menus are drawn
## in with their items printed; each shot prints the chips, the box's
## summary, its button and strip, and the list's and diff's number buttons.
## Builds a repository per theme in `--work` and commits and undoes there:
## an empty throwaway folder only, with `GITBELLO_CONFIG` set to a scratch
## file.
## `-- --work=<empty dir> --out=<dir>`

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const FILES: PackedStringArray = ["parser.gd", "lexer.gd", "parser_test.gd", "README.md", "notes.txt"]
## parser.gd's lines: two changes far apart, so they can go to two groups.
const PARSER: PackedStringArray = ["# parser.gd", "func parse(text: String) -> Array:", "\tvar tokens: Array = []",
	"\tfor word: String in text.split(\" \"):", "\t\ttokens.append(word)", "\treturn tokens", "", "",
	"func peek(tokens: Array) -> String:", "\treturn tokens[0]", "", "", "func skip(tokens: Array) -> void:",
	"\ttokens.pop_front()"]

var _main: Main
var _page: RepoTab
var _out: String = ""
var _step: int = 0
## Where the next menu opens, in window coordinates (an off-screen window's
## popups are moved onto the screen, so they are drawn in here).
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
	_main = MAIN.instantiate() as Main
	root.add_child(_main)
	root.content_scale_factor = 1.0
	root.size = Vector2i(1280, 760)
	var reopen: String = ""
	for arg: String in OS.get_cmdline_user_args():
		if arg.begins_with("--reopen="):
			reopen = arg.trim_prefix("--reopen=")
		elif arg.begins_with("--first-step="):
			_step = int(arg.trim_prefix("--first-step="))
	if not reopen.is_empty():
		await _reopened(reopen)
		get_tree().quit(0)
		return
	for theme_name: String in ["dark", "light"]:
		Actions.run_action(&"view.theme_%s" % theme_name)
		var repo: String = work.path_join(theme_name)
		_build_repo(repo)
		await _walk(repo, "" if theme_name == "dark" else "-light")
		if theme_name == "dark":
			# Kept for the new process below.
			_page.changes().group_chips().save_now()
		else:
			Core.forget_commit_groups(repo)
		while _main.tab_count() > 0:
			_main.close_tab(0)
		await _frames(4)
	# The dark repository's groups in a new process (a restart).
	Actions.run_action(&"view.theme_dark")
	await _frames(4)
	var dark: String = work.path_join("dark")
	var output: Array = []
	var log_file: String = _out.path_join("reopen.log")
	var code: int = OS.execute(OS.get_executable_path(), PackedStringArray(["--log-file", log_file, "--path",
			ProjectSettings.globalize_path("res://"), "res://tests/visual/commit_groups_screenshots.tscn", "--",
			"--work=" + work, "--out=" + _out, "--reopen=" + dark, "--first-step=%d" % _step]), output, true)
	print("  restarted process: exit %d" % code)
	print(FileAccess.get_file_as_string(log_file).strip_edges())
	Core.forget_commit_groups(dark)
	get_tree().quit(0)


## The groups saved by the first process, back in this one.
func _reopened(repo: String) -> void:
	_page = _main.open_repo(repo)
	var session: RepoSession = _page.session
	await _until(func() -> bool: return session.is_ready() and session.change_count() == FILES.size(), "opened")
	_page.show_view(WorktreeView.View.CHANGES)
	var chips: CommitGroupChips = _page.changes().group_chips()
	await _until(func() -> bool: return chips.chips().size() == 4, "restored after a restart")
	await _shot("restarted", null, _page.changes().commit_box(), _page.changes().list())


func _walk(repo: String, suffix: String) -> void:
	_page = _main.open_repo(repo)
	var session: RepoSession = _page.session
	await _until(func() -> bool: return session.is_ready() and session.change_count() == FILES.size())
	_page.show_view(WorktreeView.View.CHANGES)
	var view: ChangesView = _page.changes()
	var box: CommitBox = view.commit_box()
	var chips: CommitGroupChips = view.group_chips()
	var ops: CommitGroupOps = view.groups()

	# Group 1 takes everything; group 2 starts empty.
	_message(view, "Add the parser")
	Actions.run_action(&"changes.new_group")
	await _until(func() -> bool: return chips.chips().size() == 2)
	_message(view, "Fix the tests")
	await _until(func() -> bool: return view.no_match_state().visible, "the empty view")
	await _shot("empty-group" + suffix, null, box, view.list())

	# Group 1's view: parser_test.gd to group 2, README.md and notes.txt to
	# new groups (the fourth then deleted: notes.txt is Ungrouped), and
	# parser.gd's second change to group 2.
	chips.pick(int(chips.groups()[0]["id"]))
	await _until(func() -> bool: return session.shown_change_count() == FILES.size(), "group 1's files")
	await _highlight(view, session, "parser_test.gd")
	ops.move_to_group(int(chips.groups()[1]["id"]))
	for pair: Array in [["README.md", "Update the README"], ["notes.txt", "Scratch notes"]]:
		var count: int = chips.groups().size()
		await _until(func() -> bool: return session.change_index(pair[0]) >= 0, pair[0])
		await _highlight(view, session, pair[0])
		ops.move_to_group(CommitGroupOps.NEW_GROUP)
		await _until(func() -> bool: return chips.groups().size() == count + 1, "a new group")
		chips.pick(int(chips.groups()[-1]["id"]))
		await _until(func() -> bool: return box.summary().is_empty())
		_message(view, pair[1])
		chips.pick(int(chips.groups()[0]["id"]))
	chips.pick(int(chips.groups()[3]["id"]))
	Actions.run_action(&"changes.delete_group")
	await _until(func() -> bool: return chips.groups().size() == 3 and chips.chips().size() == 4)
	chips.pick(int(chips.groups()[0]["id"]))
	await _until(func() -> bool: return session.shown_change_count() == 2, "group 1 lists parser.gd and lexer.gd")
	await _highlight(view, session, "parser.gd")
	await _until(_diff_settled, "parser.gd's diff")
	var moved: PackedInt32Array = _diff_indices(session, "pop_front", "is_empty")
	print("  moving parser.gd's lines: ", moved)
	session.move_lines_to_group("changes", int(chips.groups()[1]["id"]), moved)
	await _until(func() -> bool: return _diff_indices(session, "pop_front", "is_empty").is_empty(), "the second change left")
	await _shot("group-view" + suffix, null, box, view.list(), _gutter(view))

	# A list row's number button, then a diff line's.
	await _highlight(view, session, "lexer.gd")
	view.list().toggle_selection()
	await _until(func() -> bool: return ops.chip_menu().visible, "the row's menu")
	_anchor = _under_cursor(view.list())
	await _shot("row-button-menu" + suffix, ops.chip_menu(), box, view.list())
	ops.chip_menu().hide()
	await _highlight(view, session, "parser.gd")
	await _until(_diff_settled, "parser.gd's diff")
	var first: PackedInt32Array = _diff_indices(session, "split(")
	if not first.is_empty():
		view.diff_view().select_only(_diff_row(session, first[0]))
	view.diff_view().grab_focus()
	view.toggle_diff_lines()
	await _until(func() -> bool: return ops.chip_menu().visible, "the line's menu")
	_anchor = _under_cursor(view.diff_view())
	await _shot("line-button-menu" + suffix, ops.chip_menu(), box, null, _gutter(view))
	ops.chip_menu().hide()

	# Group 2's view of parser.gd: its own change, group 1's as plain lines.
	chips.pick(int(chips.groups()[1]["id"]))
	await _until(func() -> bool: return box.summary() == "Fix the tests" and session.shown_change_count() == 2)
	await _highlight(view, session, "parser.gd")
	await _shot("group-2-view" + suffix, null, box, view.list(), _gutter(view))

	chips.pick(-1)
	await _until(func() -> bool: return session.shown_change_count() == 1, "Ungrouped's files")
	await _highlight(view, session, "notes.txt")
	await _shot("ungrouped-picked" + suffix, null, box, view.list(), _gutter(view))

	# A new group is empty: Show ungrouped.
	chips.pick(int(chips.groups()[1]["id"]))
	Actions.run_action(&"changes.new_group")
	await _until(func() -> bool: return chips.groups().size() == 4 and view.no_match_state().visible, "a fourth group")
	print("  empty state: %s · %s" % [view.no_match_state().title(), ", ".join(view.no_match_state().button_labels())])
	await _shot("empty-group-ungrouped" + suffix, null, box, view.list())
	Actions.run_action(&"changes.delete_group")
	await _until(func() -> bool: return chips.groups().size() == 3)
	chips.pick(int(chips.groups()[1]["id"]))
	await _until(func() -> bool: return box.summary() == "Fix the tests")

	# The card, the chip's menu, the ▾ menu, Move to group….
	await _hover_card(chips.chips()[0], "card" + suffix)
	var chip: CommitGroupChip = chips.chips()[1]
	_anchor = chip.get_global_rect().position + Vector2(0.0, chip.size.y + 2.0)
	ops.open_menu(chip.group, chip.get_screen_position() + Vector2(0.0, chip.size.y + 2.0))
	await _shot("chip-menu" + suffix, ops.chip_menu(), box)
	ops.chip_menu().hide()
	box.open_more_menu()
	await _frames(2)
	var more: Button = box.more_button()
	_anchor = more.get_global_rect().position + Vector2(more.size.x - float(box.more_menu().size.x),
			-float(box.more_menu().size.y))
	await _shot("more-menu" + suffix, box.more_menu(), box)
	box.more_menu().hide()
	chips.pick(int(chips.groups()[0]["id"]))
	await _until(func() -> bool: return session.change_index("lexer.gd") >= 0, "lexer.gd listed")
	await _highlight(view, session, "lexer.gd")
	ops.open_move_menu()
	_anchor = chips.get_global_rect().position + Vector2(0.0, chips.size.y)
	await _shot("move-to-group" + suffix, ops.chip_menu(), box)
	ops.chip_menu().hide()

	# Dragging the last group between the first two: pushed mouse events,
	# so the dragged copy follows the pointer.
	var dragged: CommitGroupChip = chips.chips()[2]
	var from: Vector2 = dragged.get_global_rect().get_center()
	var second: CommitGroupChip = chips.chips()[1]
	var to: Vector2 = Vector2(second.get_global_rect().position.x + 4.0, second.get_global_rect().get_center().y)
	# The off-screen window never has the OS mouse over it: say it has.
	root.notify_mouse_entered()
	_move_mouse(from)
	_mouse_button(from, true)
	await _frames(4)
	for i: int in range(1, 13):
		_move_mouse(from.lerp(to, float(i) / 12.0), true, (to - from) / 12.0)
		await get_tree().process_frame
	var data: Variant = get_viewport().gui_get_drag_data()
	print("  dragging: ", get_viewport().gui_is_dragging())
	# Drop targets get the OS cursor's place, far from this off-screen
	# window: hover and drop where the pointer is drawn.
	var local: Vector2 = second.get_rect().position + second.size * Vector2(0.1, 0.5)
	chips._can_drop_on_flow(local, data)
	await _shot("drag" + suffix, null, box)
	print("  drop bar: ", chips.drop_bar())
	chips._drop_on_flow(local, data)
	_move_mouse(Vector2(900, 600), true)
	_mouse_button(Vector2(900, 600), false)
	await _frames(2)
	_move_mouse(Vector2(900, 600))
	await _until(func() -> bool: return String(chips.groups()[1]["summary"]) == "Update the README", "dropped")
	await _shot("dropped" + suffix, null, box)
	chips.pick(int(chips.groups()[1]["id"]))
	Actions.run_action(&"changes.group_right")
	await _until(func() -> bool: return String(chips.groups()[2]["summary"]) == "Update the README",
			"the order back")
	chips.pick(int(chips.groups()[0]["id"]))

	# A run, its strip and Undo.
	await _until(func() -> bool: return box.can_commit())
	box.commit()
	await _until(func() -> bool: return not box.is_busy() and box.undo_text() == "Committed 3 groups")
	await _shot("run-strip" + suffix, null, box)
	print("  log: ", _git(repo, ["log", "-4", "--format=%s"]).replace("\n", " | "))
	Actions.run_action(&"commit.undo")
	await _until(func() -> bool: return _git(repo, ["log", "-1", "--format=%s"]) == "base" \
			and chips.groups().size() == 3, "undone")

	# A hook stops the run on group 2.
	var hook_path: String = repo.path_join(".git/hooks/commit-msg")
	_write(hook_path, "#!/bin/sh\nif grep -q 'Fix the tests' \"$1\"; then\n" \
			+ "  echo 'commit-msg: test commits need a ticket number' >&2\n  exit 1\nfi\n")
	chips.pick(int(chips.groups()[0]["id"]))
	await _until(func() -> bool: return box.can_commit())
	box.commit()
	await _until(func() -> bool: return not box.is_busy() and box.can_commit_anyway() \
			and box.undo_text() == "Committed 1 of 3 groups", "stopped")
	await _shot("run-stopped" + suffix, null, box)
	await _until(func() -> bool: return box.can_commit(), "ready for Commit anyway")
	print("  commit anyway: ", box.commit_anyway())
	await _until(func() -> bool: return not box.is_busy() and box.undo_text() == "Committed 3 groups")
	await _shot("run-went-on" + suffix, null, box)
	DirAccess.remove_absolute(hook_path)
	Actions.run_action(&"commit.undo")
	await _until(func() -> bool: return _git(repo, ["log", "-1", "--format=%s"]) == "base" \
			and chips.groups().size() == 3, "undone")
	if not suffix.is_empty():
		return

	# Saved, then back after the tab reopens.
	chips.save_now()
	print("  saved: ", Core.has_saved_commit_groups(repo))
	_main.close_tab(0)
	await _frames(4)
	_page = _main.open_repo(repo)
	session = _page.session
	await _until(func() -> bool: return session.is_ready() and session.change_count() == FILES.size())
	_page.show_view(WorktreeView.View.CHANGES)
	view = _page.changes()
	box = view.commit_box()
	chips = view.group_chips()
	await _until(func() -> bool: return chips.chips().size() == 4, "restored")
	await _shot("reopened", null, box, view.list())

	# Amending hides the chips; Cancel brings them back.
	view.begin_amend({"hash": String(session.status().get("oid", ""))})
	await _until(func() -> bool: return box.is_amend() and not chips.visible)
	await _shot("amending", null, box)
	box.cancel_amend()
	await _until(func() -> bool: return chips.visible)
	await _shot("amend-cancelled", null, box)


## Puts `summary` in the box and into the selected group.
func _message(view: ChangesView, summary: String) -> void:
	view.commit_box().set_message(summary, "")
	view.commit_box().store_group_message()
	view.group_chips().refresh()


func _highlight(view: ChangesView, session: RepoSession, path: String) -> void:
	await _until(func() -> bool: return _list_current(view, session), "the list")
	view.list().select_only(session.change_index(path))


## Whether the list shows the files core lists now, with the view's number
## buttons (it reloads when the session's selection signal arrives).
static func _list_current(view: ChangesView, session: RepoSession) -> bool:
	var paths: PackedStringArray = session.change_paths(0, session.shown_change_count())
	var list: ChangeList = view.list()
	if list.row_count() != paths.size():
		return false
	for row: int in paths.size():
		if list.path_at(row) != paths[row]:
			return false
	var shown: Dictionary = session.commit_group_view()
	var label: String = "" if shown.is_empty() \
			else (PickPainter.UNGROUPED if bool(shown["ungrouped"]) else str(int(shown["number"])))
	return list.group_label == label


## The line indices of the Changes diff's changed rows whose text has `text`
## (or `also`).
func _diff_indices(session: RepoSession, text: String, also: String = "") -> PackedInt32Array:
	var out: PackedInt32Array = PackedInt32Array()
	for line: Dictionary in session.diff_lines(0, 400):
		var line_text: String = String(line.get("text", ""))
		if int(line.get("kind", 0)) >= 2 and (line_text.contains(text) or (not also.is_empty() and line_text.contains(also))):
			out.append(int(line["index"]))
	return out


## The row of the Changes diff showing line `index`.
func _diff_row(session: RepoSession, index: int) -> int:
	var lines: Array = session.diff_lines(0, 400)
	for row: int in lines.size():
		if int((lines[row] as Dictionary).get("index", -1)) == index:
			return row
	return 0


## Under `rows`' cursor row, in the window (where Space opens its menu).
static func _under_cursor(rows: VirtualList) -> Vector2:
	return rows.get_global_rect().position + Vector2(0.0, rows.row_top(rows.cursor) - rows.scroll_offset() \
			+ rows.row_height())


## The diff's gutter and first columns, for the crop.
func _gutter(view: ChangesView) -> Rect2:
	var rect: Rect2 = view.diff_view().get_global_rect()
	return Rect2(rect.position, Vector2(minf(rect.size.x, 420.0), minf(rect.size.y, 300.0)))


func _build_repo(repo: String) -> void:
	DirAccess.make_dir_recursive_absolute(repo)
	_git(repo, ["init", "-q", "-b", "main"])
	_git(repo, ["config", "user.name", "Ada"])
	_git(repo, ["config", "user.email", "ada@example.com"])
	for file: String in FILES:
		_write(repo.path_join(file), "\n".join(PARSER) + "\n" if file == "parser.gd" else "# %s\n" % file)
	_git(repo, ["add", "."])
	_git(repo, ["commit", "-q", "-m", "base"])
	for file: String in FILES:
		if file == "parser.gd":
			var lines: PackedStringArray = PARSER.duplicate()
			lines[3] = "\tfor word: String in text.strip_edges().split(\" \", false):"
			lines[13] = "\tif not tokens.is_empty():\n\t\ttokens.pop_front()"
			_write(repo.path_join(file), "\n".join(lines) + "\n")
		else:
			_write(repo.path_join(file), "# %s\nchanged\n" % file)


static func _write(path: String, text: String) -> void:
	var handle: FileAccess = FileAccess.open(path, FileAccess.WRITE)
	handle.store_string(text)
	handle.close()


static func _git(repo: String, args: PackedStringArray) -> String:
	var output: Array = []
	OS.execute("git", PackedStringArray(["-C", repo]) + args, output, true)
	return String(output[0]).strip_edges() if not output.is_empty() else ""


func _move_mouse(at: Vector2, held: bool = false, relative: Vector2 = Vector2.ZERO) -> void:
	var motion: InputEventMouseMotion = InputEventMouseMotion.new()
	motion.relative = relative
	if held:
		motion.button_mask = MOUSE_BUTTON_MASK_LEFT
	motion.position = at
	motion.global_position = at
	get_viewport().push_input(motion, true)


func _mouse_button(at: Vector2, pressed: bool) -> void:
	var click: InputEventMouseButton = InputEventMouseButton.new()
	click.button_index = MOUSE_BUTTON_LEFT
	click.pressed = pressed
	if pressed:
		click.button_mask = MOUSE_BUTTON_MASK_LEFT
	click.position = at
	click.global_position = at
	get_viewport().push_input(click, true)


## Whether the selected file's diff and its line states are in (or no file
## is selected).
func _diff_settled() -> bool:
	var info: Dictionary = _page.session.diff_info()
	if String(info.get("path", "")).is_empty():
		return true
	return String(info.get("state", "")) == "ready" and String(info.get("states", "")) != "loading" \
			and _page.changes().diff_view().row_count() > 0


## Shoots `chip`'s tooltip card drawn in below it (an off-screen window
## shows no tooltips).
func _hover_card(chip: CommitGroupChip, step: String) -> void:
	var panel: PanelContainer = PanelContainer.new()
	panel.theme_type_variation = &"TooltipPanel"
	panel.add_child(chip.call(&"_make_custom_tooltip", chip.tooltip_text) as Control)
	_page.add_child(panel)
	panel.top_level = true
	panel.position = chip.get_global_rect().position + Vector2(8, chip.size.y + 6)
	print("  %s: %s" % [step, " | ".join(chip.tooltip_lines())])
	await _shot(step, null, _page.changes().commit_box(), panel)
	panel.queue_free()


## The window, with `popup` drawn in at `_anchor` and its items printed, then
## a 2x crop of the chips and `box` (and `extra`).
func _shot(step: String, popup: PopupMenu, box: Control, extra: Control = null, region: Rect2 = Rect2()) -> void:
	await _until(_diff_settled, "the diff", 15.0)
	await _frames(20)
	await RenderingServer.frame_post_draw
	var image: Image = root.get_texture().get_image()
	var bounds: Rect2i = Rect2i(Vector2i.ZERO, image.get_size())
	var area: Rect2i = Rect2i(box.get_global_rect())
	var chips: CommitGroupChips = _page.changes().group_chips()
	if chips.visible:
		area = area.merge(Rect2i(chips.get_global_rect()))
	if extra != null:
		area = area.merge(Rect2i(extra.get_global_rect()))
	if region.has_area():
		area = area.merge(Rect2i(region))
	if popup != null and popup.visible:
		var menu: Image = popup.get_texture().get_image()
		menu.convert(image.get_format())
		var where: Vector2i = Vector2i(_anchor)
		where.x = clampi(where.x, 0, maxi(0, image.get_width() - menu.get_width()))
		where.y = clampi(where.y, 0, maxi(0, image.get_height() - menu.get_height()))
		image.blit_rect(menu, Rect2i(Vector2i.ZERO, menu.get_size()), where)
		area = area.merge(Rect2i(where, menu.get_size()))
		for i: int in popup.item_count:
			if popup.is_item_separator(i):
				continue
			var line: String = popup.get_item_text(i)
			if popup.is_item_disabled(i):
				line += "  (disabled: %s)" % popup.get_item_tooltip(i)
			print("  %s: %s" % [step, line])
	elif popup != null:
		printerr("commit_groups_screenshots: %s: the menu did not open" % step)
	_step += 1
	var path: String = _out.path_join("%02d-%s.png" % [_step, step])
	image.save_png(path)
	area = area.grow(8).intersection(bounds)
	var crop: Image = image.get_region(area)
	crop.resize(crop.get_width() * 2, crop.get_height() * 2, Image.INTERPOLATE_NEAREST)
	crop.save_png(_out.path_join("%02d-%s-2x.png" % [_step, step]))
	print("SHOT ", path)
	var names: PackedStringArray = PackedStringArray()
	for chip: CommitGroupChip in chips.chips() if chips.visible else []:
		var texts: Dictionary = chip.texts()
		names.append("%s%s%s %s%s" % ["[" if chip.selected else "", "! " if bool(texts["warning"]) else "",
				texts["number"], texts["name"], "]" if chip.selected else ""])
	var commit_box: CommitBox = _page.changes().commit_box()
	print("  chips: %s" % (", ".join(names) if not names.is_empty() else "(hidden)"))
	print("  box: \"%s\" · %s · strip \"%s\"" % [commit_box.summary(), commit_box.button_text(),
			commit_box.undo_text()])
	var list: ChangeList = _page.changes().list()
	var rows: PackedStringArray = PackedStringArray()
	for row: int in list.row_count():
		rows.append(String(list.row(row).get("path", "")))
	print("  list [%s]: %s · header \"%s\" · diff [%s]" % [list.group_label, ", ".join(rows),
			_page.changes().list_header().text(), _page.changes().diff_view().group_label])
	if not commit_box.output_text().is_empty():
		print("  output: ", commit_box.output_text().strip_edges().replace("\n", " | "))


func _until(condition: Callable, what: String = "", seconds: float = 30.0) -> void:
	var deadline: int = Time.get_ticks_msec() + int(seconds * 1000.0)
	while not bool(condition.call()) and Time.get_ticks_msec() < deadline:
		await get_tree().process_frame
	if not bool(condition.call()):
		var chips: CommitGroupChips = _page.changes().group_chips() if _page != null else null
		printerr("commit_groups_screenshots: timed out after shot %d: %s (groups %s, strip \"%s\", busy %s)" % [_step,
				what, chips.groups().size() if chips != null else -1,
				_page.changes().commit_box().undo_text() if _page != null else "",
				_page.changes().commit_box().is_busy() if _page != null else false])


func _frames(count: int) -> void:
	for frame: int in count:
		await get_tree().process_frame
