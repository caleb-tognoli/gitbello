extends SmokeTest
## Find in file. Ctrl+F in the Changes diff opens the find bar (the list
## keeps its filter); typing counts the matches over the whole file, folded
## gaps included, and lands on the first from the caret; Enter opens the gap
## a match sits in and shows it, F3 and Shift+F3 step and wrap, an option
## narrows the matches, another file is searched with the bar still open,
## and Escape leaves the caret (editing) at the match. Regex finds, a bad
## pattern says so, and Ctrl+H's replace row replaces one match and all of
## them through the draft (`_check_regex_and_replace`). Then the Blame:
## Ctrl+F finds in its lines. First the code and interface sizes
## (`_check_code_size`). Counting, the options and side by side are core's
## (`find_in_file`, `diff::find`). Fixture `repo-22`; GDScript
## only writes find.txt and notes.txt, the app runs git.
## Skipped without `--fixtures`.

const MAIN: PackedScene = preload("res://app/main/main.tscn")

var _diff: DiffView = null


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("diff_find_smoke: no --fixtures, skipped")
		return
	var repo: String = fixtures.path_join("repo-22")
	var file: String = repo.path_join("find.txt")
	write_file(file, _lines([]))

	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	expect(ActionRegistry.context_for(&"diff.find_next") == &"Find", "the find bar's keys have their own context")
	for id: StringName in [&"diff.find_next", &"diff.find_previous"]:
		for text: String in Actions.get_action(id).default_shortcuts:
			expect(Actions.conflicts(id, text).is_empty(), "default %s of %s clashes" % [text, id])
	# Before a repository opens no diff is shown (Changes then selects its
	# first file).
	expect(not Actions.is_enabled(&"view.zoom_in"), "Zoom in is greyed with no file shown")
	expect_eq(Actions.disabled_reason(&"view.zoom_in"), "Select a file", "its reason")
	var page: RepoTab = main.open_repo(repo)
	var session: RepoSession = page.session
	# app.txt and notes.txt come with the fixture.
	expect(await wait_until(func() -> bool: return session.change_count() == 3), "find.txt is a new change")
	await _check_code_size(main, page)
	session.pick_all(false)
	session.pick_files(PackedStringArray(["find.txt"]), true)
	session.commit("Add find.txt", "", false)
	expect(await wait_until(func() -> bool: return session.change_count() == 2), "find.txt is committed")
	write_file(file, _lines([10, 60]))
	expect(await wait_until(func() -> bool: return session.change_count() == 3), "find.txt changed")

	page.show_view(WorktreeView.View.CHANGES)
	var view: ChangesView = page.changes()
	var list: ChangeList = view.list()
	_select(list, "find.txt")
	_diff = view.diff_view()
	expect(await wait_until(func() -> bool: return _diff.row_count() > 10), "the diff loads")
	var find: DiffFind = _diff.find
	expect(find != null, "the Changes diff has a find bar")

	# Ctrl+F on the list still filters it.
	list.grab_focus()
	press("Ctrl+F")
	await get_tree().process_frame
	expect(not find.is_open(), "Ctrl+F on the list does not open the find bar")
	_diff.grab_focus()
	await get_tree().process_frame

	# Ctrl+F in the diff: the bar, its field focused.
	press("Ctrl+F")
	await get_tree().process_frame
	expect(find.is_open(), "Ctrl+F in the diff opens the find bar")
	expect(find.field().text_box().has_focus(), "with its field focused")
	expect(Actions.is_visible(&"diff.find_next"), "Next match in file shows while it is open")

	# l35 lies far from both hunks: only the old file has it.
	type_text("l35")
	expect(await wait_until(func() -> bool: return find.count_text() == "1/1"), "one match: %s" % find.count_text())
	expect_eq(_diff.find_current.x, -1, "it sits in a folded gap, not shown yet")
	press("Enter")
	expect(await wait_until(func() -> bool: return _diff.find_current.x >= 0), "Enter opens its gap")
	var row: int = _diff.find_current.x
	expect_eq(_diff.line_text(row), "l35", "and shows the match")
	expect_eq(Vector2i(_diff.find_current.z, _diff.find_current.w), Vector2i(0, 3), "its columns")
	expect(PackedInt32Array(_diff.line(row).get("found", PackedInt32Array())) == PackedInt32Array([0, 3]),
			"the row carries the match")

	# Several matches: F3 steps and wraps, Shift+F3 goes back.
	find.field().set_text("l1")
	# l1, l10 and L10 (case ignored), l11..l19, l100.
	expect(await wait_until(func() -> bool: return find.match_count() == 13), "13 matches: %d" % find.match_count())
	var first: int = find.current_index()
	if _diff.find_current.x < 0:
		# Typing landed on a match in a folded gap: F3 opens it first.
		press("F3")
		expect(await wait_until(func() -> bool: return _diff.find_current.x >= 0 and find.current_index() == first),
				"F3 opens the gap of the match typing landed on")
	press("F3")
	expect(await wait_until(func() -> bool: return find.current_index() == (first + 1) % 13), "F3 steps on")
	for i: int in 12:
		press("F3")
		await get_tree().process_frame
	expect(await wait_until(func() -> bool: return find.current_index() == first), "and wraps round")
	press("Shift+F3")
	expect(await wait_until(func() -> bool: return find.current_index() == posmod(first - 1, 13)),
			"Shift+F3 goes back: %d" % find.current_index())
	expect(find.count_text().ends_with("/13"), "the count says where: %s" % find.count_text())

	# An option narrows the matches (the rest is core's, find_in_file).
	find.field().set_option("match_case", true)
	expect(await wait_until(func() -> bool: return find.match_count() == 12), "Match case: %d" % find.match_count())
	find.field().set_option("match_case", false)
	expect(await wait_until(func() -> bool: return find.match_count() == 13), "13 again")

	# Another file with the bar open: searched from its top.
	write_file(repo.path_join("notes.txt"), "l1 in notes\nmore\n")
	expect(await wait_until(func() -> bool: return session.change_count() == 3), "notes.txt still changed")
	_select(list, "notes.txt")
	expect(await wait_until(func() -> bool: return find.is_open() and find.match_count() == 1),
			"the bar stays open and counts notes.txt's match: %d" % find.match_count())
	_select(list, "find.txt")
	expect(await wait_until(func() -> bool: return find.match_count() == 13), "back on find.txt")

	# Escape: the bar closes, the caret goes to the match, and typing edits.
	find.field().set_text("l35")
	expect(await wait_until(func() -> bool: return find.match_count() == 1), "l35 again")
	press("F3")
	expect(await wait_until(func() -> bool: return _diff.find_current.x >= 0), "l35 is current")
	var at: Vector4i = _diff.find_current
	# Match case on: the next bar to open, in any view, takes it.
	find.field().set_option("match_case", true)
	expect(await wait_until(func() -> bool: return find.match_count() == 1), "l35 with Match case")
	find.field().text_box().grab_focus()
	press("Escape")
	await get_tree().process_frame
	expect(not find.is_open(), "Escape closes the bar")
	expect(_diff.has_focus(), "the diff has the focus")
	expect_eq(_diff.selection_caret(), Vector2i(at.x, at.z), "the caret is at the match")
	expect(_diff.is_editing(), "and keys edit there")
	expect_eq(_diff.find_current.x, -1, "no current match")
	expect(not _diff.line(at.x).has("found"), "the matches are no longer tinted")
	expect(not Actions.is_visible(&"diff.find_next"), "Next match in file is gone")
	# Ctrl+F again: the last text.
	press("Ctrl+F")
	await get_tree().process_frame
	expect(find.is_open() and find.field().text() == "l35", "Ctrl+F opens it with the last text")
	press("Escape")
	await get_tree().process_frame
	# With the caret moved off where Find left it: the word there.
	press("Down")
	await get_tree().process_frame
	press("Ctrl+F")
	await get_tree().process_frame
	expect_eq(find.field().text(), "l36", "Ctrl+F takes the word at the caret")
	find.field().set_text("l3")
	find.field().text_box().grab_focus()
	press("Escape")
	await get_tree().process_frame
	press("Ctrl+F")
	await get_tree().process_frame
	expect_eq(find.field().text(), "l3", "not the word Find stopped in, right after Escape")
	press("Escape")
	await get_tree().process_frame

	await _check_regex_and_replace(main, session, find)

	# The blame: Ctrl+F finds in its lines.
	page.active_view().open_file_history("find.txt")
	var file_view: FileView = page.active_view().file_view()
	var blame: BlameView = file_view.blame_view()
	expect(await wait_until(func() -> bool: return blame.row_count() == 100),
			"the blame of find.txt shows")
	blame.grab_focus()
	await get_tree().process_frame
	press("Ctrl+F")
	await get_tree().process_frame
	expect(blame.find != null and blame.find.is_open(), "Ctrl+F in the blame opens its find bar")
	expect(blame.find.field().options() == PackedStringArray(["match_case"]),
			"the blame's bar opens with the last find's options: %s" % blame.find.field().options())
	expect_eq(blame.find.field().options_badge().count, 1, "its badge counts Match case")
	blame.find.field().set_text("L60")
	expect(await wait_until(func() -> bool: return blame.find.match_count() == 1 and _found_row(blame) == 59),
			"the blame finds L60 on its line: %d" % _found_row(blame))
	# Options changed here reach the Changes bar, on and off.
	blame.find.field().set_option("match_case", false)
	blame.find.field().set_option("whole_word", true)
	expect(await wait_until(func() -> bool: return blame.find.match_count() == 1), "L60 as a whole word")
	press("Escape")
	await get_tree().process_frame
	expect(not blame.find.is_open(), "Escape closes it")
	page.show_view(WorktreeView.View.CHANGES)
	_diff.grab_focus()
	await get_tree().process_frame
	press("Ctrl+F")
	await get_tree().process_frame
	expect(find.is_open(), "Ctrl+F opens the Changes bar again")
	expect(find.field().options() == PackedStringArray(["whole_word"]),
			"with the blame's last options, Match case off: %s" % find.field().options())
	expect_eq(find.field().options_badge().count, 1, "its badge counts Whole word")
	press("Escape")
	await get_tree().process_frame


## The code size and the interface size (from the former
## `code_size_smoke`): Settings → Interface's rows match core's limits;
## Ctrl+wheel over the Changes diff steps the code size (rows, characters
## and the Markdown preview's code follow, it saves, the open Settings row
## follows) and stops at the ends; the zoom actions are greyed with no diff
## shown and step and reset the code size over a text diff; the interface
## size applies live (the window's scale, an open popup closed).
func _check_code_size(main: Main, page: RepoTab) -> void:
	var limits: Dictionary = Core.size_limits()
	var default_size: int = int(limits["code_default"])
	expect_eq(default_size, AppTheme.DEFAULT_CODE_SIZE, "the theme's default code size is core's")
	expect_eq(Core.set_settings({"code_size": default_size, "interface_size": 100}), "", "the sizes save")
	expect(not Core.set_settings({"code_size": int(limits["code_max"]) + 1}).is_empty(), "a code size past the range is refused")
	expect(not Core.set_settings({"interface_size": 120}).is_empty(), "an interface size not offered is refused")
	for category: Array in SettingsWindow.CATEGORIES:
		for row: Array in category[1]:
			if row[0] == &"code_size":
				expect_eq([row[3][0], row[3][1]], [int(limits["code_min"]), int(limits["code_max"])], "the Code size row's range is core's")
			elif row[0] == &"interface_size":
				expect_eq(PackedInt32Array(row[4]), limits["interface_sizes"] as PackedInt32Array, "the Interface size row offers core's sizes")

	var window: Window = get_window()
	# A larger interface grows the window: later tests in the shard expect
	# the size they had.
	var window_size: Vector2i = window.size
	var screen: float = ThemeManager.screen_scale(window)
	expect(is_equal_approx(window.content_scale_factor, screen), "100% is the screen's own scale")
	page.show_view(WorktreeView.View.CHANGES)
	var view: ChangesView = page.changes()
	var diff: DiffView = view.diff_view()
	view.list().grab_focus()
	await get_tree().process_frame

	var list: ChangeList = view.list()
	for i: int in list.row_count():
		if list.path_at(i) == "app.txt":
			list.select_only(i)
	expect(await wait_until(func() -> bool: return diff.row_count() > 0 and diff.is_visible_in_tree()), "app.txt's diff loads")
	expect_eq(diff.row_height(), 20.0, "rows are 20 px at the default size")
	var narrow: float = diff._char_width
	_wheel(diff, MOUSE_BUTTON_WHEEL_UP)
	expect_eq(int(Core.settings()["code_size"]), default_size + 1, "Ctrl+wheel up saves a larger code size")
	expect_eq(diff.get_theme_font_size(&"font_size", DiffView.DIFF_THEME_TYPE), default_size + 1, "the diff's text grows")
	expect(diff.row_height() > 20.0, "its rows grow with it")
	expect(diff._char_width > narrow, "its characters are measured again (the caret's columns)")
	expect_eq(main.get_theme_font_size(&"code_font_size", &"MarkdownDiff"), default_size + 1, "the Markdown preview's code follows")
	_wheel(diff, MOUSE_BUTTON_WHEEL_DOWN)
	_wheel(diff, MOUSE_BUTTON_WHEEL_DOWN)
	expect_eq(int(Core.settings()["code_size"]), default_size - 1, "Ctrl+wheel down makes it smaller")
	for i: int in 30:
		_wheel(diff, MOUSE_BUTTON_WHEEL_DOWN)
	expect_eq(int(Core.settings()["code_size"]), int(limits["code_min"]), "it stops at the smallest size")
	var scrolled: float = diff.scroll_offset()
	var plain: InputEventMouseButton = InputEventMouseButton.new()
	plain.button_index = MOUSE_BUTTON_WHEEL_DOWN
	plain.pressed = true
	diff._gui_input(plain)
	expect_eq(int(Core.settings()["code_size"]), int(limits["code_min"]), "the wheel alone does not size the code")
	expect(diff.scroll_offset() >= scrolled, "the wheel alone still scrolls")

	diff.grab_focus()
	await get_tree().process_frame
	expect(Actions.is_enabled(&"view.zoom_in"), "Zoom in runs on a text diff")
	expect(Actions.run_action(&"view.zoom_in"), "Zoom in runs")
	expect_eq(ThemeManager.code_size, int(limits["code_min"]) + 1, "Zoom in steps the code size")
	expect(Actions.run_action(&"view.zoom_reset"), "Reset zoom runs")
	expect_eq(int(Core.settings()["code_size"]), default_size, "Reset zoom brings back the default")
	expect_eq(diff.row_height(), 20.0, "and the default rows")

	# Settings: the Code size row follows Ctrl+wheel; the Interface size
	# applies live.
	expect(Actions.run_action(&"app.settings"), "Settings opens")
	var settings: SettingsWindow = main.settings_window()
	expect(await wait_until(func() -> bool: return settings.visible), "the settings window shows")
	settings.show_category("Diff")
	var code: SpinBox = settings.get_control(&"code_size") as SpinBox
	expect_eq(code.value, float(default_size), "the Code size row shows the size")
	_wheel(diff, MOUSE_BUTTON_WHEEL_UP)
	expect_eq(code.value, float(default_size + 1), "the open row follows Ctrl+wheel")
	expect(settings.get_revert_button(&"code_size").visible, "a changed size can be reverted")
	settings.get_revert_button(&"code_size").pressed.emit()
	expect_eq(ThemeManager.code_size, default_size, "revert applies the default size")
	code.value = 16
	expect_eq(ThemeManager.code_size, 16, "the row applies the size")
	settings.get_revert_button(&"code_size").pressed.emit()

	var popup: PopupMenu = PopupMenu.new()
	popup.add_item("Probe")
	main.add_child(popup)
	popup.popup(Rect2i(Vector2i(40, 40), Vector2i(100, 30)))
	await get_tree().process_frame
	var interface: OptionButton = settings.get_control(&"interface_size") as OptionButton
	var at: int = (limits["interface_sizes"] as PackedInt32Array).find(125)
	interface.select(at)
	interface.item_selected.emit(at)
	expect_eq(int(Core.settings()["interface_size"]), 125, "the interface size saves")
	expect(is_equal_approx(window.content_scale_factor, screen * 1.25), "it applies at once (%s)" % window.content_scale_factor)
	expect(not popup.visible, "a popup open at the old scale closes")
	var least: Vector2i = Vector2i((Vector2(Main.MIN_WINDOW_SIZE) * window.content_scale_factor).ceil())
	var usable: Vector2i = DisplayServer.screen_get_usable_rect(window.current_screen).size
	if usable.x > 0 and usable.y > 0:
		least = least.min(usable)
	expect_eq(window.min_size, least, "the window's minimum size follows the scale")
	expect(not ThemeManager.apply_scale(window), "applying the same scale again changes nothing")
	settings.get_revert_button(&"interface_size").pressed.emit()
	expect(is_equal_approx(window.content_scale_factor, screen), "revert brings back 100%")
	window.size = window_size
	popup.queue_free()
	settings.hide()
	Core.set_settings({"code_size": default_size, "interface_size": 100})


## Regex in the bar (a bad pattern says so), then Ctrl+H's replace row:
## Enter replaces a match through the draft, Ctrl+Alt+Enter replaces all and
## toasts how many, with those left on removed lines. Leaves the bar closed
## with Match case alone on, as it found it, and the draft discarded.
## Matching and replacing are core's (`diff::find`, `draft`, `find_in_file`).
func _check_regex_and_replace(main: Main, session: RepoSession, find: DiffFind) -> void:
	expect(Actions.conflicts(&"diff.replace", "Ctrl+H").is_empty(), "Ctrl+H clashes with nothing")
	expect(Actions.conflicts(&"diff.replace_all", "Ctrl+Alt+Enter").is_empty(),
			"Replace all's Ctrl+Alt+Enter leaves Absorb's alone")
	_diff.grab_focus()
	await get_tree().process_frame
	press("Ctrl+F")
	await get_tree().process_frame
	find.field().set_option("regex", true)
	find.field().set_text("^L[16]0$")
	expect(await wait_until(func() -> bool: return find.match_count() == 2), "a regex finds L10 and L60: %d" % find.match_count())
	find.field().set_text("(")
	expect(await wait_until(func() -> bool: return find.pattern_error_label().visible),
			"a bad regex says why under the field")
	expect(not find.pattern_error().is_empty() and find.count_text().is_empty(), "with no count")
	find.field().set_text("^L[16]0$")
	expect(await wait_until(func() -> bool: return find.match_count() == 2 and not find.pattern_error_label().visible),
			"a good one hides the line again")
	find.field().set_text("^nothing$")
	expect(await wait_until(func() -> bool: return find.count_text() == "0/0"), "no match: %s" % find.count_text())

	# Ctrl+H: the replace row, its field focused.
	_diff.grab_focus()
	await get_tree().process_frame
	expect(Actions.is_enabled(&"diff.replace"), "Replace in file runs on the Changes diff")
	press("Ctrl+H")
	await get_tree().process_frame
	expect(find.is_replacing(), "Ctrl+H shows the replace row")
	expect(find.replace_field().text_box().has_focus(), "with its field focused")
	find.field().set_option("regex", false)
	find.field().set_text("l35")
	expect(await wait_until(func() -> bool: return find.match_count() == 1), "l35 once")
	find.replace_field().set_text("m35")
	find.replace_field().text_box().grab_focus()
	# Its gap is open from the start: Enter replaces it; the old line, now a
	# removed one, keeps the match.
	press("Enter")
	expect(await wait_until(func() -> bool: return _shows_line("m35")), "Enter replaces it")
	expect(bool(session.draft_status().get("dirty", false)), "as an unsaved edit")
	expect(await wait_until(func() -> bool: return find.match_count() == 1),
			"the removed l35 still matches: %d" % find.match_count())

	# Replace all: L10 and L60 are the file's; l10 and l60 removed lines.
	find.field().set_option("match_case", false)
	find.field().set_option("regex", true)
	find.field().set_text("^l([16]0)$")
	expect(await wait_until(func() -> bool: return find.match_count() == 4), "four matches: %d" % find.match_count())
	find.replace_field().set_text("x$1")
	find.replace_field().text_box().grab_focus()
	press("Ctrl+Alt+Enter")
	expect(await wait_until(func() -> bool: return main.toasts().toast_texts().has("2 matches replaced")),
			"Ctrl+Alt+Enter replaces all and says so: %s" % [main.toasts().toast_texts()])
	expect(main.toasts().toast_notes().has("2 more only in removed lines"),
			"with the removed lines' matches under it: %s" % [main.toasts().toast_notes()])
	expect(await wait_until(func() -> bool: return find.match_count() == 2), "the removed lines' are left: %d" % find.match_count())

	session.discard_draft()
	find.field().set_option("regex", false)
	find.field().set_option("match_case", true)
	press("Escape")
	await get_tree().process_frame
	expect(not find.is_open() and not find.is_replacing(), "Escape closes the bar and its replace row")


func _shows_line(text: String) -> bool:
	for row: int in _diff.row_count():
		if _diff.line_text(row) == text:
			return true
	return false


func _found_row(view: DiffView) -> int:
	return view.find_current.x


func _select(list: ChangeList, path: String) -> void:
	for i: int in list.row_count():
		if list.path_at(i) == path:
			list.grab_focus()
			list.select_only(i)


## `l1`..`l100`, one per line, `changed` lines upper-cased.
static func _lines(changed: Array[int]) -> String:
	var out: PackedStringArray = PackedStringArray()
	for n: int in range(1, 101):
		out.append(("L%d" if n in changed else "l%d") % n)
	return "\n".join(out) + "\n"


func _wheel(target: Control, button: MouseButton) -> void:
	var wheel: InputEventMouseButton = InputEventMouseButton.new()
	wheel.button_index = button
	# Cmd on macOS, Ctrl elsewhere (is_command_or_control_pressed).
	wheel.meta_pressed = OS.get_name() == "macOS"
	wheel.ctrl_pressed = not wheel.meta_pressed
	wheel.pressed = true
	target._gui_input(wheel)
